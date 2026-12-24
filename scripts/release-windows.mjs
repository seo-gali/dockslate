import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { execFileSync } from 'node:child_process';
import { parseArgs } from 'node:util';
import { validatePublishedRelease } from './release-assets.mjs';
import { githubRoot, pagesRoot, releaseGitHub, sameRemoteAsset, sha256, validCommit, verifyBytes } from './release-github.mjs';
import { activateSite, approvalFile, notesFor, packageNames, prepareRelease, receiptFor, recordFor, requestFile, siteFiles, sourceFiles, validVersion, worktree } from './release-worktree.mjs';

const defaultRoot = fileURLToPath(new URL('../', import.meta.url));
const sumName = 'SHA256SUMS.txt';
const stateFile = version => '.analysis/release-automation/' + version + '/state.json';
const packageMetadata = ['artifacts.json', 'build-receipt.json'];
const asFile = (file, bytes) => ({ file, bytes: bytes.length, sha256: sha256(bytes) });

function packageCandidate(tree, state) {
  const folder = state.folder;
  assert(/^\.analysis\/release-automation\/[0-9.]+\/delivery-[A-Za-z0-9]+$/.test(folder), 'Invalid local delivery path');
  const read = name => fs.readFileSync(tree.locate(folder + '/' + name));
  const [manifest, build] = packageMetadata.map(name => JSON.parse(read(name).toString('utf8')));
  assert.equal(build.version, state.version);
  assert.equal(build.sourceCommit, state.sourceCommit);
  assert.equal(build.worktreeModified, false, 'Windows packages must come from the committed source');
  assert.equal(build.checks?.windowsReleaseBuildExit, 0, 'Windows release build did not pass');
  assert.equal(build.checks?.rustCheckExit, 0, 'Rust source check did not pass');
  assert.equal(build.checks?.frontendBuildExit, 0, 'Frontend build did not pass');
  assert(manifest.version === state.version && manifest.archiveContentVerified === true, 'Portable packaging verification did not pass');
  const names = packageNames(state.version);
  const packages = names.map(name => asFile(name, read(name)));
  assert.deepEqual(manifest.files, packages, 'Package receipt differs from local files');
  const checksums = asFile(sumName, read(sumName));
  const sumText = read(sumName).toString('utf8').replaceAll('\r\n', '\n');
  assert.equal(sumText, packages.map(file => file.sha256 + '  ' + file.file).join('\n') + '\n', 'Invalid package checksum table');
  const binaries = [['DockSlate.exe', 'dockslate.exe'], ['bin/docker.exe', 'docker.exe']].map(([file, name]) => {
    const found = build.artifacts.filter(item => item.name === name);
    assert.equal(found.length, 1, 'Missing executable receipt: ' + name);
    assert(/^[A-F0-9]{64}$/.test(found[0].sha256) && Number.isSafeInteger(found[0].bytes) && found[0].bytes > 0,
      'Invalid executable receipt: ' + name);
    return { file, bytes: found[0].bytes, sha256: found[0].sha256 };
  });
  const files = [...packages, checksums];
  const scanFiles = [packages[0], packages[1], ...binaries];
  const notes = tree.gitBytes('show', state.sourceCommit + ':' + notesFor(state.version));
  const candidateSha256 = sha256(JSON.stringify({ version: state.version, sourceCommit: state.sourceCommit, files, scanFiles, notes: sha256(notes) }));
  return { files, scanFiles, notes: notes.toString('utf8').trim(), candidateSha256, read };
}

function extractArtifact(tree, state, archive) {
  const parent = path.posix.dirname(stateFile(state.version));
  fs.mkdirSync(tree.locate(parent), { recursive: true });
  const folder = fs.mkdtempSync(tree.locate(parent + '/delivery-'));
  const archiveFile = path.join(folder, 'windows-packages.zip');
  fs.writeFileSync(archiveFile, verifyBytes(archive.bytes, archive.receipt), { flag: 'wx' });
  const tar = (...args) => execFileSync('tar', args, { cwd: folder, windowsHide: true, maxBuffer: 128 * 1024 * 1024 });
  try {
    const names = [...packageNames(state.version), sumName, ...packageMetadata];
    const entries = tar('-tf', archiveFile).toString('utf8').trim().split(/\r?\n/);
    assert.deepEqual(entries.toSorted(), names.toSorted(), 'Unexpected Windows artifact entries');
    for (const name of names) {
      fs.writeFileSync(path.join(folder, name), tar('-xOf', archiveFile, name), { flag: 'wx' });
    }
  } finally {
    fs.unlinkSync(archiveFile);
  }
  return path.relative(tree.root, folder).split(path.sep).join('/');
}

async function buildDelivery(tree, gh, state, progress, archivePath) {
  const [ci, build] = await gh.workflows(['workflow-pins.yml', 'windows-packages.yml'], state.sourceCommit);
  progress('Windows 빌드 완료. 아티팩트 다운로드 및 대조 중 · ' + build.url);
  const archive = await gh.artifact(build, archivePath && (receipt => {
    const file = fs.lstatSync(archivePath);
    assert(file.isFile() && file.size === receipt.bytes, 'The local artifact differs from the recorded size');
    return fs.readFileSync(archivePath);
  }));
  return { ...state, folder: extractArtifact(tree, state, archive), ci, build, artifact: archive.receipt };
}

async function buildRelease(tree, gh, version, progress, archivePath) {
  tree.requireMain();
  const request = tree.json(requestFile);
  assert.equal(request.version, version, 'Prepare this version before building');
  assert.equal(tree.json('package.json').version, version, 'Package version differs from release request');
  const file = stateFile(version);
  let prior = tree.exists(file) ? tree.json(file) : null;
  const head = tree.git('rev-parse', 'HEAD');
  assert(tree.git('cat-file', '-t', 'HEAD:.github/workflows/windows-packages.yml') === 'blob',
    'Commit the Windows package workflow before building');
  const paths = [...sourceFiles, requestFile, notesFor(version)];
  tree.requireChangesWithin(paths);
  if (prior && head !== prior.sourceCommit) {
    assert(!prior.candidateSha256, 'The verified candidate already pins a different source commit');
    tree.writeJson(requestFile, { ...request, retryFrom: head });
    prior = null;
  }
  if (prior) tree.requireChangesWithin([]);
  const sourceCommit = tree.commitAndPush(paths, 'build: prepare DockSlate ' + version);
  assert(validCommit(sourceCommit));
  let state = prior ?? { version, sourceCommit, previousVersion: request.previousVersion };
  tree.writeJson(file, state);
  if (!state.folder) {
    progress('푸시 완료. 소스 검사와 Windows 패키지 Actions 대기 중 · ' + sourceCommit);
    state = await buildDelivery(tree, gh, state, progress, archivePath);
  }
  const candidate = packageCandidate(tree, state);
  if (state.candidateSha256) assert.equal(candidate.candidateSha256, state.candidateSha256, 'The stored release candidate has changed');
  state.candidateSha256 = candidate.candidateSha256;
  tree.writeJson(file, state);
  return { version, sourceCommit, workflow: state.build.url, directory: tree.locate(state.folder), files: candidate.files, scanFiles: candidate.scanFiles, approvalSha256: candidate.candidateSha256 };
}

function readScans(state, candidate, options) {
  if (options.unverified) {
    return {
      version: state.version, status: 'blocked',
      reason: 'Public prerelease requested with incomplete antivirus analysis.',
      files: candidate.scanFiles.map(file => ({ ...file, completed: false, detections: null, totalEngines: null })),
      unverifiedPublicationApproval: {
        mechanism: 'release-automation-v1', userApproved: true, version: state.version, sourceCommit: state.sourceCommit,
        candidateSha256: candidate.candidateSha256, files: candidate.scanFiles,
      },
    };
  }
  const scans = JSON.parse(fs.readFileSync(path.resolve(options.scans), 'utf8').replace(/^\uFEFF/, ''));
  return validateScans(state, candidate, scans);
}

function validateScans(state, candidate, scans) {
  assert.equal(scans.version, state.version, 'Scan report version differs from the release');
  assert.equal(scans.files?.length, candidate.scanFiles.length, 'Scan report must cover all four executable delivery files');
  for (const expected of candidate.scanFiles) {
    const matching = scans.files.filter(scan => scan.file === expected.file && scan.bytes === expected.bytes && scan.sha256?.toUpperCase() === expected.sha256);
    assert.equal(matching.length, 1, 'Missing or mismatched antivirus report: ' + expected.file);
    const scan = matching[0];
    assert(scan.completed === true && Number.isSafeInteger(scan.totalEngines) && scan.totalEngines > 0, 'Incomplete antivirus report: ' + expected.file);
    assert(Number.isSafeInteger(scan.detections) && scan.detections >= 0 && scan.detections <= scan.totalEngines, 'Invalid antivirus detection count: ' + expected.file);
  }
  assert(!scans.unverifiedPublicationApproval, 'Use --unverified for an explicit incomplete antivirus publication');
  return scans;
}

function publicationMetadata(tree, state, candidate, scans) {
  const [installer, zip, licenses] = candidate.files;
  const notice = tree.gitBytes('show', state.sourceCommit + ':licenses/THIRD_PARTY_NOTICES.md');
  assert(notice.toString('utf8').includes(licenses.file), 'Release notices link to a different license archive');
  const release = {
    version: state.version, notices: { ...asFile('THIRD_PARTY_NOTICES.md', notice), sourceCommit: state.sourceCommit },
    installer, zip, licenses,
  };
  const receipt = {
    version: state.version, published: true, files: candidate.files.slice(0, 3), virusTotal: scans,
    github: {
      tag: 'v' + state.version, sourceCommit: state.sourceCommit, binaryBuildSourceCommit: state.sourceCommit,
      prerelease: true, draft: false, checksumSourcePath: 'release-asset',
      assets: candidate.files.map(({ file, ...entry }) => ({ name: file, ...entry })),
    },
  };
  validatePublishedRelease(release, receipt);
  return { release, receipt };
}

async function findRelease(gh, tag) {
  const published = await gh.api('/releases/tags/' + tag, { allowMissing: true });
  if (published) return published;
  for (let page = 1; ; page++) {
    const entries = await gh.api('/releases?per_page=100&page=' + page);
    const draft = entries.find(entry => entry.tag_name === tag);
    if (draft || entries.length < 100) return draft;
  }
}

async function publishAssets(gh, state, candidate, scans) {
  const tag = 'v' + state.version;
  const route = '/git/ref/tags/' + tag;
  let reference = await gh.api(route, { allowMissing: true });
  if (!reference) {
    reference = await gh.api('/git/refs', { method: 'POST', body: { ref: 'refs/tags/' + tag, sha: state.sourceCommit } });
  }
  assert(reference.object.type === 'commit' && reference.object.sha === state.sourceCommit, 'The release tag already points to a different object');
  const security = scans.status === 'blocked' ? '미서명 개발판 · 백신 검사 미완료' : '미서명 개발판 · 백신 검사 기록 공개';
  const flagged = scans.files.filter(scan => scan.detections > 0).map(scan => '\n- `' + scan.file + '`: ' + scan.detectionVendors[0] + ' 탐지 ' + scan.detections + '/' + scan.totalEngines).join('');
  const body = candidate.notes + '\n\n' + security + (flagged && ' (오탐 여부 미확인)\n' + flagged) + '\n\n[검증 기록](' + githubRoot + '/blob/main/' + recordFor(state.version) + ')\n';
  let release = await findRelease(gh, tag);
  if (!release) release = await gh.api('/releases', {
    method: 'POST', body: { tag_name: tag, target_commitish: state.sourceCommit, name: 'DockSlate ' + state.version, draft: true, prerelease: true, make_latest: 'false', body },
  });
  assert(Number.isSafeInteger(release.id) && release.tag_name === tag && release.prerelease && release.body === body, 'Existing release differs from the approved prerelease');
  assert(release.assets.every(asset => candidate.files.some(file => file.file === asset.name)), 'Existing release has unexpected assets');
  for (const file of candidate.files) {
    let asset = release.assets.find(current => current.name === file.file);
    if (!asset) {
      assert(release.draft, 'The published release is missing ' + file.file);
      asset = await gh.upload(release, file, candidate.read(file.file));
    }
    assert(sameRemoteAsset(asset, file), 'Existing GitHub asset differs from the candidate: ' + file.file);
  }
  if (release.draft) await gh.api('/releases/' + release.id, { method: 'PATCH', body: { draft: false, prerelease: true, make_latest: 'false' } });
  return verifyPublicRelease(gh, state, candidate);
}

async function verifyPublicRelease(gh, state, candidate) {
  const tag = 'v' + state.version;
  const reference = await gh.api('/git/ref/tags/' + tag);
  assert(reference.object.type === 'commit' && reference.object.sha === state.sourceCommit, 'Public tag differs from the approved commit');
  const published = await gh.api('/releases/tags/' + tag);
  assert(published.draft === false && published.prerelease === true && published.assets.length === candidate.files.length, 'GitHub prerelease was not published completely');
  for (const file of candidate.files) {
    assert(sameRemoteAsset(published.assets.find(asset => asset.name === file.file), file), 'Published asset digest differs: ' + file.file);
    await gh.download(gh.downloadUrl(state.version, file.file), file);
  }
  return { id: published.id, url: githubRoot + '/releases/tag/' + tag, assets: candidate.files.map(file => ({ ...file, url: gh.downloadUrl(state.version, file.file) })) };
}

async function publishApproved(tree, gh, progress) {
  tree.requireMain();
  const approval = tree.json(approvalFile);
  assert(validVersion(approval.version) && validCommit(approval.sourceCommit), 'Invalid release approval');
  const request = tree.gitBytes('show', approval.sourceCommit + ':' + requestFile);
  assert.equal(JSON.parse(request).version, approval.version, 'Approval does not match a release request');
  const state = await buildDelivery(tree, gh, { version: approval.version, sourceCommit: approval.sourceCommit }, progress);
  const candidate = packageCandidate(tree, state);
  assert.equal(approval.candidateSha256, candidate.candidateSha256, 'Approved artifact differs from the verified candidate');
  const scans = approval.unverified ? readScans(state, candidate, { unverified: true }) : validateScans(state, candidate, approval.scans);
  publicationMetadata(tree, state, candidate, scans);
  return publishAssets(gh, state, candidate, scans);
}

async function publishThroughActions(tree, gh, state, candidate, options, scans) {
  const approval = {
    version: state.version, sourceCommit: state.sourceCommit, candidateSha256: candidate.candidateSha256,
    ...(options.unverified ? { unverified: true } : { scans }),
  };
  if (tree.exists(approvalFile)) assert.deepEqual(tree.json(approvalFile), approval, 'Another release publication is already requested');
  else tree.writeJson(approvalFile, approval);
  const commit = tree.commitAndPush([approvalFile], 'build: approve DockSlate ' + state.version + ' publication');
  await gh.workflows(['publish-windows.yml'], commit);
  return verifyPublicRelease(gh, state, candidate);
}

async function verifyWebsite(tree, gh, release, candidate, pages, previousLicense) {
  const url = pagesRoot + '?release=' + encodeURIComponent(release.version) + '&commit=' + pages.sourceCommit;
  const html = await gh.wait('the published downloads page', async () => {
    const response = await gh.request(url, { signal: AbortSignal.timeout(30000), cache: 'no-store' });
    if (!response.ok) return null;
    const text = await response.text();
    const released = '<span class="version-tag">v' + release.version + '</span>';
    return text.includes(released) && candidate.files.every(file => text.includes(gh.downloadUrl(release.version, file.file))) ? text : null;
  });
  for (const asset of [release.installer, release.zip]) assert(html.includes(asset.sha256), 'Website checksum is missing: ' + asset.file);
  const query = '?commit=' + pages.sourceCommit;
  await gh.download(pagesRoot + 'downloads/' + sumName + query, candidate.files.at(-1));
  await gh.download(pagesRoot + 'downloads/' + release.notices.file + query, release.notices);
  const legacyNotice = tree.gitBytes('show', pages.sourceCommit + ':docs/downloads/' + release.notices.file);
  await gh.download(pagesRoot + 'docs/downloads/' + release.notices.file, asFile(release.notices.file, legacyNotice));
  const archives = fs.readdirSync(tree.locate('docs/downloads')).filter(name => /^DockSlate-\d+\.\d+\.\d+-third-party-licenses\.zip$/.test(name));
  assert(archives.includes(previousLicense.file), 'Previous license archive was not preserved');
  const routes = archives.flatMap(file => ['downloads/', 'docs/downloads/'].map(directory => ({ file, route: pagesRoot + directory + file })));
  for (const { file, route } of routes) {
    if (file === previousLicense.file) await gh.download(route, previousLicense);
    else {
      const response = await gh.request(route, { method: 'HEAD', signal: AbortSignal.timeout(30000) });
      assert(response.ok, 'Historical license download missing: ' + route);
    }
  }
  return { url: pagesRoot, run: pages, verifiedDownloads: candidate.files.length, legacyLicenseRoutes: routes.length, verifiedNoticeRoutes: 2 };
}

async function publishRelease(tree, gh, version, options, progress, token) {
  tree.requireMain();
  const state = tree.json(stateFile(version));
  assert.equal(state.version, version);
  assert(validCommit(state.sourceCommit) && state.build?.conclusion === 'success' && state.ci?.conclusion === 'success', 'Successful build and source checks are required');
  const candidate = packageCandidate(tree, state);
  assert.equal(state.candidateSha256, candidate.candidateSha256, 'The stored release candidate has changed');
  assert.equal(options.approve?.toUpperCase(), candidate.candidateSha256, 'Pass the exact approval SHA-256 printed by build');
  assert(Boolean(options.scans) !== Boolean(options.unverified), 'Specify exactly one of --scans or --unverified');
  const scans = readScans(state, candidate, options);
  const { release, receipt } = publicationMetadata(tree, state, candidate, scans);
  const old = tree.json('site/release.json');
  assert([state.previousVersion, version].includes(old.version), 'The site switched to a different release');
  const previousLicense = tree.json(receiptFor(state.previousVersion)).files.find(file => file.file.endsWith('-third-party-licenses.zip'));
  assert.equal(previousLicense?.file, packageNames(state.previousVersion)[2], 'Missing verified previous license archive');
  const recordPath = recordFor(version);
  const statePath = stateFile(version);
  const committedSite = JSON.parse(tree.gitBytes('show', 'HEAD:site/release.json').toString('utf8'));
  const alreadyStaged = committedSite.version === version;
  const paths = siteFiles(version, previousLicense.file);
  if (alreadyStaged) assert.deepEqual(committedSite, release, 'Committed site files do not match the public release');
  else {
    assert.equal(committedSite.version, state.previousVersion, 'The committed site release changed during publication');
    assert.deepEqual(committedSite.licenses, previousLicense, 'The previous license archive differs from its public receipt');
  }
  tree.requireChangesWithin(alreadyStaged ? [recordPath] : paths);
  const previousArchive = await gh.download(gh.downloadUrl(state.previousVersion, previousLicense.file), previousLicense);
  progress('공개 파일 후보 확인 완료. GitHub Release와 다운로드 검증 중 · v' + version);
  const published = alreadyStaged ? await verifyPublicRelease(gh, state, candidate)
    : token && !tree.exists(approvalFile) ? await publishAssets(gh, state, candidate, scans)
    : await publishThroughActions(tree, gh, state, candidate, options, scans);
  receipt.github = { ...receipt.github, url: published.url, releaseId: published.id };
  receipt.checks = { publishedBytesVerified: true, tagVerified: true };
  const record = { version, published: true, build: state.build, ci: state.ci, artifact: state.artifact, candidateSha256: candidate.candidateSha256, publicRelease: published, virusTotal: scans };
  if (!alreadyStaged) {
    activateSite(tree, committedSite, release, receipt, scans, candidate.read(sumName), previousArchive);
    assert.deepEqual(tree.json('site/release.json'), release, 'Staged site files do not match the public release');
    tree.writeJson(recordPath, { ...record, websitePublished: false });
    state.siteCommit = tree.commitAndPush(paths, 'docs: publish DockSlate ' + version + ' downloads');
    tree.writeJson(statePath, state);
  } else {
    const siteCommit = tree.git('log', '-1', '--format=%H', '--', 'site/release.json');
    if (!state.siteCommit) {
      tree.commitAndPush([recordPath], 'docs: publish DockSlate ' + version + ' downloads');
      state.siteCommit = siteCommit;
      tree.writeJson(statePath, state);
    }
    assert.equal(state.siteCommit, siteCommit, 'The website release commit differs from the saved state');
  }
  progress('Release 다운로드 검증 완료. Pages 게시 대기 중 · ' + state.siteCommit);
  const [pages] = await gh.workflows(['pages.yml'], state.siteCommit);
  progress('Pages 게시 완료. 실제 다운로드 주소와 이전 고지 검증 중 · ' + pages.url);
  const website = await verifyWebsite(tree, gh, release, candidate, pages, previousLicense);
  tree.writeJson(recordPath, { ...record, websitePublished: true, website });
  const evidenceCommit = tree.commitAndPush([recordPath], 'docs: verify DockSlate ' + version + ' public downloads');
  return { version, published: published.url, website, evidenceCommit, releaseRequestRemoved: !tree.exists(requestFile) };
}

export async function runRelease(args, { root = defaultRoot, token = process.env.GH_TOKEN, request, pollMs, waitMs, progress = () => {}, hosted = process.env.GITHUB_ACTIONS === 'true' } = {}) {
  const { positionals, values } = parseArgs({
    args, allowPositionals: true,
    options: { notes: { type: 'string' }, artifact: { type: 'string' }, approve: { type: 'string' }, scans: { type: 'string' }, unverified: { type: 'boolean' } },
  });
  const [phase, version] = positionals;
  if (phase === 'publish-approved') {
    assert(hosted && token && positionals.length === 1 && !Object.keys(values).length, 'Run publish-approved only in the publication workflow');
    return publishApproved(worktree(fs.realpathSync(root)), releaseGitHub({ token, request, pollMs, waitMs }), progress);
  }
  assert(positionals.length === 2 && ['prepare', 'build', 'publish'].includes(phase) && validVersion(version),
    'Usage: node scripts/release-windows.mjs prepare|build|publish VERSION [--notes FILE] [--artifact FILE] [--approve SHA256 --scans FILE|--unverified]');
  const allowed = { prepare: ['notes'], build: ['artifact'], publish: ['approve', 'scans', 'unverified'] }[phase];
  assert(Object.keys(values).every(option => allowed.includes(option)), 'Option does not apply to ' + phase);
  const tree = worktree(fs.realpathSync(root));
  if (phase === 'prepare') {
    assert(!tree.exists(stateFile(version)), 'This release already has a build state');
    return prepareRelease(tree, version, values.notes);
  }
  const gh = releaseGitHub({ token, request, pollMs, waitMs });
  if (phase === 'build') return buildRelease(tree, gh, version, progress, values.artifact);
  return publishRelease(tree, gh, version, values, progress, token);
}

if (process.argv[1] && pathToFileURL(path.resolve(process.argv[1])).href === import.meta.url) {
  try {
    console.log(JSON.stringify(await runRelease(process.argv.slice(2), { progress: console.error }), null, 2));
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
