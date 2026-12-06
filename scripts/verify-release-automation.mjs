import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { runRelease } from './release-windows.mjs';
import { githubRoot, pagesRoot, repository, sha256 } from './release-github.mjs';
import { approvalFile, notesFor, packageNames, pageDocs, receiptFor, recordFor, requestFile, sourceFiles, worktree } from './release-worktree.mjs';

const root = fileURLToPath(new URL('../', import.meta.url));
const previous = JSON.parse(fs.readFileSync(path.join(root, 'site/release.json'))).version;
const version = previous.split('.').map((part, index) => index === 2 ? String(BigInt(part) + 1n) : part).join('.');
const names = packageNames(version);
const analysis = path.join(root, '.analysis');
fs.mkdirSync(analysis, { recursive: true });
const sandbox = fs.mkdtempSync(path.join(analysis, 'release-automation-e2e-'));
const repo = path.join(sandbox, 'repository');
const remote = path.join(sandbox, 'remote.git');
fs.mkdirSync(repo);
const tree = worktree(fs.realpathSync(repo));
const git = (...args) => tree.git(...args);
const remoteGit = (...args) => git('--git-dir=' + remote, ...args);
const asFile = (file, bytes) => ({ file, bytes: bytes.length, sha256: sha256(bytes) });
const json = value => Response.json(value);
const token = 'release-automation-fixture';
const tag = 'v' + version;
const releaseId = 4001;
const archiveId = 3001;
const hostedPublication = process.env.DOCKSLATE_RELEASE_E2E_HOSTED === '1';

git('init', '--initial-branch=main');
git('init', '--bare', '--initial-branch=main', remote);
git('config', 'user.name', 'DockSlate Release E2E');
git('config', 'user.email', 'release-e2e@example.invalid');
git('config', 'core.autocrlf', 'false');
git('config', 'commit.gpgsign', 'false');
git('config', 'core.hooksPath', path.join(sandbox, 'empty-hooks'));
git('config', 'core.excludesFile', path.join(sandbox, 'empty-excludes'));
git('remote', 'add', 'origin', githubRoot + '.git');
git('config', 'url.' + pathToFileURL(remote).href + '.insteadOf', githubRoot + '.git');

for (const file of [...sourceFiles, ...pageDocs, '.github/workflows/windows-packages.yml', 'docs/downloads/THIRD_PARTY_NOTICES.md',
  'scripts/build-site.mjs', 'scripts/release-assets.mjs']) tree.write(file, fs.readFileSync(path.join(root, file)));
fs.cpSync(path.join(root, 'site'), tree.locate('site'), { recursive: true });
tree.write('.gitignore', '.analysis/\nsite-dist/\n');
const oldBytes = Buffer.from('fixture license archive for the previous release');
const oldLicense = asFile(packageNames(previous)[2], oldBytes);
const historic = packageNames('0.1.5')[2];
assert.notEqual(historic, oldLicense.file);
tree.write('docs/downloads/' + historic, 'fixture preserved historic license archive');
tree.writeJson('site/release.json', { version: previous, licenses: oldLicense });
tree.writeJson(receiptFor(previous), { files: [oldLicense] });
git('add', '.');
git('commit', '-m', 'test: seed a published release');
git('tag', 'v' + previous);
tree.write('src/fixture.ts', 'export const fixture = true;\n');
git('add', 'src/fixture.ts');
git('commit', '-m', 'fix: keep marked version in release notes');

const deliveries = new Map(names.map(file => [file, Buffer.from('fixture ' + file)]));
deliveries.set('SHA256SUMS.txt', Buffer.from(names.map(file => sha256(deliveries.get(file)) + '  ' + file).join('\n') + '\n'));
const evidence = [];
const scheduled = new Set();
const uploaded = [];
const verifiedLegacy = new Set();
const workflowIds = { 'workflow-pins.yml': 101, 'windows-packages.yml': 102, 'pages.yml': 103, 'publish-windows.yml': 104 };
let sourceCommit;
let pendingWorkflowRegistration = true;
let remoteTag;
let release;
let archive;
let builtPages;
let siteCommit;
let tagWrites = 0;
let releaseCreates = 0;
let releasePublishes = 0;
let damagedArchive = true;
let failedSourceCheck = true;
let rejectUpload = true;
let damagedPublicDownload = true;
let stalePage = true;
let hostedInvocations = 0;
let publishingOnRunner = false;

function buildArchive() {
  const payload = path.join(sandbox, 'windows-payload');
  fs.mkdirSync(payload);
  const metadata = {
    'artifacts.json': { version, archiveContentVerified: true, files: names.map(file => asFile(file, deliveries.get(file))) },
    'build-receipt.json': {
      version, sourceCommit, worktreeModified: false, artifacts: ['dockslate.exe', 'docker.exe'].map(name => {
        const { bytes, sha256: digest } = asFile(name, Buffer.from('fixture ' + name));
        return { name, bytes, sha256: digest };
      }),
      checks: { windowsReleaseBuildExit: 0, rustCheckExit: 0, frontendBuildExit: 0 },
    },
  };
  for (const [name, bytes] of deliveries) fs.writeFileSync(path.join(payload, name), bytes);
  for (const [name, value] of Object.entries(metadata)) fs.writeFileSync(path.join(payload, name), JSON.stringify(value));
  const archiveFile = path.join(sandbox, 'windows-artifact.zip');
  execFileSync('tar', ['-a', '-cf', archiveFile, '-C', payload, ...deliveries.keys(), ...Object.keys(metadata)], { windowsHide: true });
  return fs.readFileSync(archiveFile);
}

async function request(raw, options = {}) {
  const url = new URL(raw);
  const method = options.method ?? 'GET';
  const isApi = url.origin === 'https://api.github.com';
  const isUpload = url.origin === 'https://uploads.github.com';
  const authenticated = isUpload || (isApi && (!hostedPublication || publishingOnRunner));
  assert.equal(new Headers(options.headers).get('authorization'), authenticated ? 'Bearer ' + token : null);
  if (isApi && !authenticated) assert.equal(method, 'GET');
  if (isApi || isUpload) {
    const apiPath = '/repos/' + repository;
    assert(url.pathname.startsWith(apiPath + '/'));
    const route = url.pathname.slice(apiPath.length);
    const workflow = /^\/actions\/workflows\/([^/]+)\/runs$/.exec(route);
    if (workflow) {
      const name = workflow[1];
      if (name === 'windows-packages.yml' && pendingWorkflowRegistration) {
        pendingWorkflowRegistration = false;
        return new Response(null, { status: 404 });
      }
      assert.equal(url.searchParams.get('branch'), 'main');
      assert.equal(url.searchParams.get('event'), 'push');
      const commit = url.searchParams.get('head_sha');
      if (name === 'pages.yml') {
        assert.equal(commit, remoteGit('log', '-1', '--format=%H', '--', 'site/release.json'));
        assert(release && !release.draft);
        assert.equal(tree.exists(requestFile), false);
        siteCommit = commit;
      } else if (name !== 'publish-windows.yml') {
        assert.equal(commit, publishingOnRunner ? sourceCommit : remoteGit('rev-parse', 'main'));
        assert.equal(JSON.parse(remoteGit('show', commit + ':' + requestFile)).version, version);
        sourceCommit = commit;
      }
      assert(workflowIds[name]);
      const key = name + ':' + commit;
      const seen = scheduled.has(key);
      scheduled.add(key);
      let conclusion = name === 'workflow-pins.yml' && failedSourceCheck ? 'failure' : 'success';
      if (name === 'publish-windows.yml' && seen) {
        assert.equal(commit, remoteGit('log', '-1', '--format=%H', '--', approvalFile));
        assert.equal(JSON.parse(remoteGit('show', commit + ':' + approvalFile)).sourceCommit, sourceCommit);
        publishingOnRunner = true;
        hostedInvocations++;
        try {
          await runRelease(['publish-approved'], { root: repo, token, request, pollMs: 5, waitMs: 2000, hosted: true });
        } catch (error) {
          assert.match(error.message, /upload returned HTTP 503|SHA-256 mismatch/);
          conclusion = 'failure';
        } finally {
          publishingOnRunner = false;
        }
      }
      const run = { id: workflowIds[name], head_branch: 'main', event: 'push', conclusion };
      return json({ workflow_runs: [{ ...run, head_sha: '1'.repeat(40), status: 'completed' },
        { ...run, head_sha: commit, status: seen ? 'completed' : 'in_progress' }] });
    }
    if (route === '/actions/runs/102/artifacts') {
      archive ??= buildArchive();
      return json({ artifacts: [{ id: archiveId, name: 'DockSlate-Windows-packages', size_in_bytes: archive.length,
        digest: 'sha256:' + sha256(archive).toLowerCase(), workflow_run: { head_sha: sourceCommit }, expired: false }] });
    }
    if (route === '/actions/artifacts/' + archiveId + '/zip') {
      if (!damagedArchive) return new Response(archive);
      const invalid = Buffer.from(archive);
      invalid[0] ^= 1;
      return new Response(invalid);
    }
    if (route === '/git/ref/tags/' + tag) return remoteTag ? json(remoteTag) : new Response(null, { status: 404 });
    if (route === '/git/refs' && method === 'POST') {
      const body = JSON.parse(options.body);
      assert.deepEqual(body, { ref: 'refs/tags/' + tag, sha: sourceCommit });
      remoteGit('update-ref', body.ref, body.sha);
      remoteTag = { object: { sha: body.sha, type: 'commit' } };
      tagWrites++;
      return json(remoteTag);
    }
    if (route === '/releases/tags/' + tag) return release && !release.draft ? json(release) : new Response(null, { status: 404 });
    if (route === '/releases' && method === 'GET') return json(release ? [release] : []);
    if (route === '/releases' && method === 'POST') {
      const body = JSON.parse(options.body);
      assert(body.draft && body.prerelease && body.tag_name === tag && body.target_commitish === sourceCommit);
      assert(body.body.includes('fix: keep marked version in release notes'));
      assert(body.body.includes('백신 검사 미완료'));
      release = { ...body, id: releaseId, upload_url: 'https://uploads.github.com' + apiPath + '/releases/' + releaseId + '/assets{?name,label}', assets: [] };
      releaseCreates++;
      return json(release);
    }
    if (route === '/releases/' + releaseId + '/assets' && method === 'POST') {
      const file = url.searchParams.get('name');
      assert(!release.assets.some(asset => asset.name === file) && release.draft);
      assert.deepEqual(options.body, deliveries.get(file));
      if (file === names[1] && rejectUpload) return new Response(null, { status: 503 });
      const asset = { name: file, size: options.body.length, digest: 'sha256:' + sha256(options.body).toLowerCase(), state: 'uploaded' };
      release.assets.push(asset);
      uploaded.push(file);
      return json(asset);
    }
    if (route === '/releases/' + releaseId && method === 'PATCH') {
      assert.equal(release.assets.length, deliveries.size);
      assert.deepEqual(JSON.parse(options.body), { draft: false, prerelease: true, make_latest: 'false' });
      release.draft = false;
      releasePublishes++;
      return json(release);
    }
    if (route === '/releases/' + releaseId && method === 'GET') return json(release);
  }
  if (url.href === githubRoot + '/releases/download/v' + previous + '/' + oldLicense.file) return new Response(oldBytes);
  const downloadPrefix = githubRoot + '/releases/download/' + tag + '/';
  if (url.href.startsWith(downloadPrefix)) {
    assert(release && !release.draft);
    const bytes = deliveries.get(url.href.slice(downloadPrefix.length));
    assert(bytes);
    if (damagedPublicDownload && url.href.endsWith('/' + names[0])) return new Response(Buffer.alloc(bytes.length));
    return new Response(bytes);
  }
  if (url.href.startsWith(pagesRoot)) {
    assert(siteCommit);
    const name = url.pathname.slice(new URL(pagesRoot).pathname.length);
    if (!name && stalePage) {
      stalePage = false;
      return new Response('stale website');
    }
    if (!builtPages) {
      const saved = globalThis.fetch;
      globalThis.fetch = request;
      try { await import(pathToFileURL(tree.locate('scripts/build-site.mjs')).href); }
      finally { globalThis.fetch = saved; }
      builtPages = true;
    }
    const found = tree.locate('site-dist/' + (name || 'index.html'));
    assert(fs.existsSync(found), 'Missing generated Pages fixture: ' + name);
    if (name.endsWith('-third-party-licenses.zip') || name.endsWith('THIRD_PARTY_NOTICES.md')) verifiedLegacy.add(name);
    return new Response(method === 'HEAD' ? null : fs.readFileSync(found));
  }
  throw Error('Unexpected fixture request: ' + method + ' ' + url.origin + url.pathname);
}

const run = (...args) => runRelease(args, { root: repo, token: hostedPublication ? '' : token, request, pollMs: 5, waitMs: 2000 });
await run('prepare', version);
assert.equal(tree.json('package.json').version, version);
assert.deepEqual(fs.readFileSync(tree.locate('pnpm-lock.yaml')), fs.readFileSync(path.join(root, 'pnpm-lock.yaml')));
assert.equal(tree.json('src-tauri/tauri.conf.json').version, version);
assert(tree.read('src-tauri/Cargo.toml').includes('version = "' + version + '"'));
assert(tree.read('src-tauri/Cargo.lock').includes('name = "dockslate"\nversion = "' + version + '"'));
for (const file of ['pnpm-lock.yaml', 'src-tauri/Cargo.toml', 'src-tauri/Cargo.lock']) {
  assert.equal(tree.json('licenses/inventory.json').inputs.find(entry => entry.file === file).sha256, sha256(tree.read(file).replaceAll('\r\n', '\n')).toLowerCase());
}
assert(tree.read(notesFor(version)).includes('fix: keep marked version in release notes'));
evidence.push('Aligned application, installer, lockfile, notice and inventory versions, with notes generated from Git history');
await assert.rejects(run('build', version), /workflow-pins.yml failure/);
const failedCommit = remoteGit('rev-parse', 'main');
tree.write('src/fixture.ts', 'export const fixture = false;\n');
git('add', 'src/fixture.ts');
git('commit', '-m', 'fix: test recovery with a corrected source commit');
failedSourceCheck = false;
const build = ['build', version];
if (hostedPublication) {
  await assert.rejects(run(...build), /rerun build with --artifact/);
  const local = path.join(sandbox, 'downloaded-artifact.zip');
  const invalid = Buffer.from(archive);
  invalid[0] ^= 1;
  fs.writeFileSync(local, invalid);
  build.push('--artifact', local);
  await assert.rejects(run(...build), /SHA-256 mismatch/);
  fs.writeFileSync(local, archive);
} else {
  await assert.rejects(run(...build), /SHA-256 mismatch/);
}
assert.notEqual(remoteGit('rev-parse', 'main'), failedCommit);
assert(JSON.parse(remoteGit('show', 'main:' + requestFile)).retryFrom);
assert.equal(tree.json('site/release.json').version, previous);
damagedArchive = false;
const candidate = await run(...build);
assert.equal(candidate.sourceCommit, remoteGit('rev-parse', 'main'));
assert.equal(candidate.files.length, 4);
assert.equal(candidate.scanFiles.length, 4);
assert(!fs.existsSync(path.join(candidate.directory, 'windows-packages.zip')));
evidence.push('Exact-commit Actions polling, corrected source rebuilt after a failed check, corrupt artifact rejected, verified artifact downloaded');
await assert.rejects(run('publish', version, '--approve', '0'.repeat(64), '--unverified'), /exact approval SHA-256/);
const incorrectScans = tree.locate('.analysis/incorrect-scans.json');
tree.writeJson('.analysis/incorrect-scans.json', { version, files: candidate.scanFiles.map(file => ({ ...file, sha256: '0'.repeat(64) })) });
await assert.rejects(run('publish', version, '--approve', candidate.approvalSha256, '--scans', incorrectScans), /mismatched antivirus report/);
assert.equal(tagWrites, 0);
const publish = ['publish', version, '--approve', candidate.approvalSha256, '--unverified'];
await assert.rejects(run(...publish), hostedPublication ? /publish-windows.yml failure/ : /upload returned HTTP 503/);
assert.deepEqual(uploaded, [names[0]]);
assert.equal(tree.json('site/release.json').version, previous);
rejectUpload = false;
await assert.rejects(run(...publish), hostedPublication ? /publish-windows.yml failure/ : /SHA-256 mismatch/);
assert.equal(tree.json('site/release.json').version, previous);
damagedPublicDownload = false;
const result = await run(...publish);
const repeated = await run(...publish);
assert.deepEqual(result, repeated);
assert.deepEqual(uploaded, [...names, 'SHA256SUMS.txt']);
assert.equal(tagWrites, 1);
assert.equal(releaseCreates, 1);
assert.equal(releasePublishes, 1);
assert.equal(remoteGit('rev-parse', tag), sourceCommit);
assert.equal(remoteGit('rev-parse', 'main'), result.evidenceCommit);
assert.equal(tree.json('site/release.json').version, version);
assert.equal(tree.json(recordFor(version)).websitePublished, true);
assert.equal(tree.exists(requestFile), false);
assert.equal(tree.exists(approvalFile), false);
assert.equal(hostedInvocations, hostedPublication ? 3 : 0);
assert.deepEqual(tree.read('docs/README.md').split('\n').filter(line => line.startsWith('| [' + version + ' 공개·파일 대조]')).length, 1);
assert.equal(result.website.verifiedDownloads, 4);
assert.equal(result.website.legacyLicenseRoutes, 4);
assert.equal(result.website.verifiedNoticeRoutes, 2);
assert.equal(verifiedLegacy.size, 6);
assert.equal(git('status', '--porcelain'), '');
evidence.push('Invalid approval and scan report blocked, draft upload resumed, corrupt public download rejected, exact tag and public downloads verified, real Pages generator used, notice URLs preserved, request removed, repeated publish produced no extra writes');

const report = {
  passed: true, simulatedGitHub: true, productionPublished: false, hostedPublication, version, fixture: sandbox,
  sourceCommit, siteCommit, evidenceCommit: result.evidenceCommit, evidence,
};
const reportFile = hostedPublication ? 'release-automation-hosted-e2e.json' : 'release-automation-e2e.json';
fs.writeFileSync(path.join(analysis, reportFile), JSON.stringify(report, null, 2) + '\n');
console.log(JSON.stringify(report, null, 2));
