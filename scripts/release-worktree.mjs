import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import { githubRoot, repository, sha256, verifyBytes } from './release-github.mjs';

export const requestFile = '.github/release-request.json';
export const approvalFile = '.github/release-approval.json';
export const sourceFiles = [
  'package.json', 'pnpm-lock.yaml', 'src-tauri/Cargo.toml', 'src-tauri/Cargo.lock',
  'src-tauri/tauri.conf.json', 'licenses/inventory.json', 'licenses/THIRD_PARTY_NOTICES.md',
];
export const notesFor = version => 'docs/releases/v' + version + '.md';
export const receiptFor = version => 'docs/results/public-distribution-' + version + '.json';
export const scansFor = version => 'docs/results/virustotal-' + version + '.json';
export const recordFor = version => 'docs/results/release-' + version + '.json';
export const packageNames = version => [
  'DockSlate_' + version + '_x64-setup.exe', 'DockSlate-' + version + '-windows-x64.zip',
  'DockSlate-' + version + '-third-party-licenses.zip',
];
export const validVersion = value => typeof value === 'string' && /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/.test(value);
export const cargoVersionPatterns = {
  'src-tauri/Cargo.toml': /^(version = )"(\d+\.\d+\.\d+)"/m,
  'src-tauri/Cargo.lock': /(name = "dockslate"\r?\nversion = )"(\d+\.\d+\.\d+)"/,
};
export const noticeVersion = /^(DockSlate )(\d+\.\d+\.\d+)(?= · Windows x64)|^(\*\*\[[^\r\n]+\]\(https:\/\/seo-gali\.github\.io\/dockslate\/downloads\/DockSlate-)(\d+\.\d+\.\d+)(?=-third-party-licenses\.zip\)\*\*$)/gm;

export function worktree(root) {
  const locate = file => path.join(root, file);
  const read = file => fs.readFileSync(locate(file), 'utf8').replace(/^\uFEFF/, '');
  const json = file => JSON.parse(read(file));
  const write = (file, contents) => {
    fs.mkdirSync(path.dirname(locate(file)), { recursive: true });
    fs.writeFileSync(locate(file), contents);
  };
  const writeJson = (file, contents) => {
    const temporary = file + '.' + randomUUID() + '.tmp';
    write(temporary, JSON.stringify(contents, null, 2) + '\n');
    fs.renameSync(locate(temporary), locate(file));
  };
  const gitBytes = (...args) => execFileSync('git', args, { cwd: root, windowsHide: true, maxBuffer: 8 * 1024 * 1024 });
  const git = (...args) => gitBytes(...args).toString('utf8').trim();
  const exists = file => fs.existsSync(locate(file));
  function requireMain() {
    assert.equal(path.resolve(git('rev-parse', '--show-toplevel')), root, 'Run the release automation from the expected repository');
    assert.equal(git('branch', '--show-current'), 'main', 'Release automation requires main');
    const remote = git('config', '--get', 'remote.origin.url');
    assert([githubRoot, githubRoot + '.git', 'git@github.com:' + repository + '.git'].includes(remote), 'Unexpected origin for DockSlate');
  }

  function requireChangesWithin(files) {
    const scope = new Set(files);
    const trackedChanges = gitBytes('diff', '--name-only', '-z', 'HEAD').toString('utf8').split('\0').filter(Boolean);
    const stagedChanges = gitBytes('diff', '--cached', '--name-only', '-z').toString('utf8').split('\0').filter(Boolean);
    for (const file of [...trackedChanges, ...stagedChanges]) assert(scope.has(file), 'Commit or set aside unrelated change first: ' + file);
  }
  function commitAndPush(files, message) {
    requireMain();
    requireChangesWithin(files);
    const tracked = new Set(gitBytes('ls-files', '-z', '--', ...files).toString('utf8').split('\0'));
    const paths = files.filter(file => exists(file) || tracked.has(file));
    if (paths.length) git('add', '--', ...paths);
    git('diff', '--cached', '--check');
    if (git('diff', '--cached', '--name-only')) git('commit', '-m', message);
    const commit = git('rev-parse', 'HEAD');
    git('push', 'origin', commit + ':refs/heads/main');
    return commit;
  }
  return { root, locate, read, json, write, writeJson, git, gitBytes, exists, requireMain, requireChangesWithin, commitAndPush };
}

function compareVersion(left, right) {
  assert(validVersion(left) && validVersion(right), 'Invalid package or site version');
  const a = left.split('.').map(BigInt), b = right.split('.').map(BigInt);
  for (let i = 0; i < a.length; i++) if (a[i] !== b[i]) return a[i] > b[i] ? 1 : -1;
  return 0;
}

export function prepareRelease(tree, version, suppliedNotes) {
  tree.requireMain();
  const previous = tree.json('site/release.json').version;
  assert(compareVersion(version, previous) > 0, 'The candidate must be newer than the version on the site');
  if (tree.exists(requestFile)) assert.equal(tree.json(requestFile).version, version, 'Finish the existing release request first');
  const app = tree.json('package.json');
  assert(compareVersion(version, app.version) >= 0, 'The candidate must not downgrade the working copy');
  const tauri = tree.json('src-tauri/tauri.conf.json');
  const inventory = tree.json('licenses/inventory.json');
  const setVersion = object => {
    assert([app.version, previous, version].includes(object.version), 'Version mismatch in release metadata');
    object.version = version;
  };
  setVersion(tauri);
  const updateRust = (file, pattern) => {
    const text = tree.read(file);
    assert(pattern.test(text), 'Cannot find DockSlate version in ' + file);
    return text.replace(pattern, (_, prefix, actual) => {
      assert([app.version, previous, version].includes(actual), 'Version mismatch in ' + file);
      return prefix + '"' + version + '"';
    });
  };
  const cargo = updateRust('src-tauri/Cargo.toml', cargoVersionPatterns['src-tauri/Cargo.toml']);
  const cargoLock = updateRust('src-tauri/Cargo.lock', cargoVersionPatterns['src-tauri/Cargo.lock']);
  const notices = tree.read('licenses/THIRD_PARTY_NOTICES.md');
  assert.equal([...notices.matchAll(noticeVersion)].length, 2, 'Missing the current version or download link in third-party notices');
  const updatedNotices = notices.replace(noticeVersion, (_, title, versionInTitle, link, versionInLink) => {
    const actual = versionInTitle ?? versionInLink;
    assert([app.version, previous, version].includes(actual), 'Version mismatch in third-party notices');
    return (title ?? link) + version;
  });
  setVersion(app);
  for (const [file, content] of [['pnpm-lock.yaml', tree.read('pnpm-lock.yaml')], ['src-tauri/Cargo.toml', cargo], ['src-tauri/Cargo.lock', cargoLock]]) {
    const entry = inventory.inputs.find(item => item.file === file);
    assert.equal(entry?.normalization, 'LF', 'Missing license inventory input: ' + file);
    entry.sha256 = sha256(content.replaceAll('\r\n', '\n')).toLowerCase();
  }
  let notes;
  const noteFile = notesFor(version);
  if (suppliedNotes) {
    notes = fs.readFileSync(path.resolve(suppliedNotes), 'utf8').replace(/^\uFEFF/, '').trim();
    assert(notes && Buffer.byteLength(notes) <= 32000, 'Provide release notes of 1 to 32000 bytes');
  } else if (!tree.exists(noteFile)) {
    const subjects = tree.git('log', '--no-merges', '-30', '--format=%s', 'v' + previous + '..HEAD', '--', 'src', 'src-tauri', 'scripts');
    notes = subjects ? subjects.split('\n').map(subject => '- ' + subject).join('\n') : '이 버전의 변경 내용은 GitHub의 소스 커밋에서 확인할 수 있습니다.';
  }
  tree.writeJson('package.json', app);
  tree.writeJson('src-tauri/tauri.conf.json', tauri);
  tree.write('src-tauri/Cargo.toml', cargo);
  tree.write('src-tauri/Cargo.lock', cargoLock);
  tree.write('licenses/THIRD_PARTY_NOTICES.md', updatedNotices);
  tree.writeJson('licenses/inventory.json', inventory);
  if (notes) tree.write(noteFile, '# DockSlate ' + version + '\n\n' + notes + '\n');
  tree.writeJson(requestFile, { version, previousVersion: previous });
  return { version, previousVersion: previous, notes: noteFile };
}

export const pageDocs = ['README.md', 'docs/README.md', 'docs/DEVELOPMENT.md', 'docs/PAGES.md', 'docs/REQUEST_STATUS.md', 'docs/results/code-signing.md'];
export const siteFiles = (version, priorLicense) => [
  'docs/downloads/' + priorLicense, requestFile, approvalFile, receiptFor(version), scansFor(version), 'site/release.json',
  'downloads/SHA256SUMS.txt', recordFor(version), ...pageDocs,
];

function updateCurrentDocs(tree, previous, version, unverified) {
  const warning = unverified ? '백신 검사 미완료' : '백신 검사 기록 공개';
  for (const file of pageDocs) {
    if (!tree.exists(file)) continue;
    const source = tree.read(file);
    let inCurrent = false;
    const content = source.split('\n').map(line => {
      if (line.trimEnd() === '## 현재 공개 파일') inCurrent = true;
      else if (line.startsWith('## ')) inCurrent = false;
      const current = /현재 배포본은|현재 공개 배포본은|현재 파일·백신·원격 게시의 기준|개발판 고지|현재 공개판|현재 다운로드 버튼|다운로드 카드에 표시하고|현재 공개 \*\*|현재 \[0\.|공개 파일은 \*\*/.test(line);
      if (file === 'docs/REQUEST_STATUS.md' && inCurrent && /^\| \[백신 검사·공개 (승인|기록)\]/.test(line)) {
        return '| [백신 검사·공개 기록](results/virustotal-' + version + '.json) | ' + warning + ' 상태와 파일별 SHA-256 |';
      }
      if (file === 'docs/REQUEST_STATUS.md' && inCurrent && /제작·(화면 검사|검증)\]/.test(line)) {
        return '| [' + version + ' 제작·검증](results/release-' + version + '.json) | Windows 빌드, 패키지 검증과 홈페이지 게시 기록 |';
      }
      if (file === 'docs/results/code-signing.md' && line.startsWith('현재 공개 **')) {
        return '현재 공개 **' + version + '**는 미서명 개발판이다. [공개 기록](public-distribution-' + version + '.json)과 [파일별 백신 기록](virustotal-' + version + '.json)에 SHA-256과 검사 상태를 기록한다.';
      }
      if (file === 'docs/README.md' && line.startsWith('| [' + previous + ' 공개·파일 대조]')) {
        if (source.includes('| [' + version + ' 공개·파일 대조]')) return line;
        return '| [' + version + ' 공개·파일 대조](results/public-distribution-' + version + '.json) · [제작·검사](results/release-' + version + '.json) | Windows 배포 파일 |\n' + line;
      }
      if (!current && !(file === 'docs/REQUEST_STATUS.md' && inCurrent)) return line;
      const next = line.replaceAll(previous, version);
      if (unverified) return next;
      return next.replace('백신 검사 미완료', warning).replace('백신 검사는 미완료입니다.', '백신 검사 기록을 공개했습니다.')
        .replace('은 백신 검사 미완료를', '은 백신 검사 결과를');
    }).join('\n');
    tree.write(file, content);
  }
}

export function activateSite(tree, old, release, receipt, scanRecord, checksums, archive) {
  const version = release.version;
  const current = tree.json('site/release.json');
  if (current.version !== old.version) assert.deepEqual(current, release, 'The current site release changed during publication');
  const legacy = 'docs/downloads/' + old.licenses.file;
  verifyBytes(archive, old.licenses);
  if (tree.exists(legacy)) verifyBytes(fs.readFileSync(tree.locate(legacy)), old.licenses);
  else tree.write(legacy, archive);
  if (tree.exists(requestFile)) {
    assert.equal(tree.json(requestFile).version, version, 'The release request belongs to a different version');
    fs.unlinkSync(tree.locate(requestFile));
  }
  if (tree.exists(approvalFile)) {
    assert.equal(tree.json(approvalFile).version, version, 'The publication approval belongs to a different version');
    fs.unlinkSync(tree.locate(approvalFile));
  }
  tree.writeJson(receiptFor(version), receipt);
  tree.writeJson(scansFor(version), scanRecord);
  tree.writeJson('site/release.json', release);
  tree.write('downloads/SHA256SUMS.txt', checksums);
  updateCurrentDocs(tree, old.version, version, scanRecord.status === 'blocked');
}
