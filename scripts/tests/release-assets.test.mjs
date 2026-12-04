import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { createHash } from 'node:crypto';
import { execFileSync } from 'node:child_process';
import { readPublishedRelease, stagePublishedAssets } from '../release-assets.mjs';

const json = (file, value) => fs.writeFileSync(file, JSON.stringify(value));
function fixture(t) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'dockslate-release-check-'));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  for (const directory of ['site', 'docs/results', 'downloads', 'licenses', 'stage']) fs.mkdirSync(path.join(root, directory), { recursive: true });
  const asset = (directory, file, body) => {
    fs.writeFileSync(path.join(root, directory, file), body);
    return { file, bytes: Buffer.byteLength(body), sha256: createHash('sha256').update(body).digest('hex').toUpperCase() };
  };
  const release = { version: '0.1.9', installer: asset('downloads', 'setup.exe', 'inert installer fixture'), zip: asset('downloads', 'portable.zip', 'inert zip fixture'), licenses: asset('downloads', 'licenses.zip', 'inert legal fixture') };
  const sums = asset('downloads', 'SHA256SUMS.txt', ['installer', 'zip', 'licenses'].map(key => release[key].sha256 + '  ' + release[key].file).join('\n') + '\n');
  const notice = asset('licenses', 'THIRD_PARTY_NOTICES.md', 'Source archive: licenses.zip');
  const git = args => execFileSync('git', args, { cwd: root, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'], windowsHide: true }).trim();
  git(['init', '--quiet']); git(['config', 'core.autocrlf', 'false']); git(['add', 'downloads', 'licenses']);
  git(['-c', 'user.name=Fixture', '-c', 'user.email=fixture@invalid', '-c', 'commit.gpgsign=false', '-c', 'core.hooksPath=' + path.join(root, '.git/empty-hooks'), 'commit', '--quiet', '-m', 'inert fixture']);
  const sourceCommit = git(['rev-parse', 'HEAD']);
  release.notices = { ...notice, sourceCommit };
  const assets = [...['installer', 'zip', 'licenses'].map(key => release[key]), sums];
  const receipt = { published: true, version: release.version, files: assets, github: { tag: 'v0.1.9', sourceCommit, assets: assets.map(({file, ...entry}) => ({ name: file, ...entry })) }, virusTotal: { files: ['installer', 'zip'].map(key => ({ sha256: release[key].sha256, completed: true, detections: 0, totalEngines: 50 })) } };
  const save = () => { json(path.join(root, 'site/release.json'), release); json(path.join(root, 'docs/results/public-distribution-0.1.9.json'), receipt); };
  save();
  return { root, release, receipt, save, git, stage: path.join(root, 'stage') };
}

test('published checksums can use an explicit pinned source without accepting an unrelated checksum file', async t => {
  const f = fixture(t);
  fs.mkdirSync(path.join(f.root, '.github'));
  fs.copyFileSync(path.join(f.root, 'downloads/SHA256SUMS.txt'), path.join(f.root, '.github/release019-SHA256SUMS.txt'));
  fs.writeFileSync(path.join(f.root, 'downloads/SHA256SUMS.txt'), 'previous public release checksums');
  f.git(['add', 'downloads/SHA256SUMS.txt', '.github']);
  f.git(['-c', 'user.name=Fixture', '-c', 'user.email=fixture@invalid', '-c', 'commit.gpgsign=false', '-c', 'core.hooksPath=' + path.join(f.root, '.git/empty-hooks'), 'commit', '--quiet', '-m', 'inert checksum source']);
  f.release.notices.sourceCommit = f.receipt.github.sourceCommit = f.git(['rev-parse', 'HEAD']);
  f.save();
  const rejected = path.join(f.root, 'rejected'); fs.mkdirSync(rejected);
  await assert.rejects(stagePublishedAssets(f.root, readPublishedRelease(f.root), rejected), /differs/);
  f.receipt.github.checksumSourcePath = '.github/release019-SHA256SUMS.txt'; f.save();
  assert.deepEqual(await stagePublishedAssets(f.root, readPublishedRelease(f.root), f.stage), ['local', 'local', 'local', 'git', 'git']);
  for (const source of ['../SHA256SUMS.txt', '.github/config.json', 'main:downloads/SHA256SUMS.txt']) {
    f.receipt.github.checksumSourcePath = source; f.save(); assert.throws(() => readPublishedRelease(f.root), /checksum source path/);
  }
});

test('published assets survive a different development version and missing old local downloads', async t => {
  const f = fixture(t);
  json(path.join(f.root, 'package.json'), { version: '0.1.10' });
  fs.rmSync(path.join(f.root, 'downloads/setup.exe'));
  fs.writeFileSync(path.join(f.root, 'downloads/SHA256SUMS.txt'), 'different development checksums');
  const origins = await stagePublishedAssets(f.root, readPublishedRelease(f.root), f.stage);
  assert.deepEqual(origins, ['git', 'local', 'local', 'git', 'git']);
  assert.equal(fs.existsSync(path.join(f.root, 'downloads/setup.exe')), false);
});

test('unpublished, mismatched, and detected releases are refused', t => {
  const f = fixture(t);
  f.receipt.published = false; f.save(); assert.throws(() => readPublishedRelease(f.root), /already published/);
  f.receipt.published = true; f.receipt.virusTotal.files[0].detections = 1; f.save(); assert.throws(() => readPublishedRelease(f.root), /antivirus/);
  f.receipt.virusTotal.files[0].detections = 0; f.release.installer.bytes++; f.save(); assert.throws(() => readPublishedRelease(f.root), /differs/);
});

test('an inner app detection requires a matching explicit approval and prerelease', t => {
  const f = fixture(t);
  const app = {file:'DockSlate.exe',sha256:'A'.repeat(64),completed:true,detections:1,totalEngines:71,detectionVendors:['DeepInstinct']};
  f.receipt.virusTotal.files.push(app); f.receipt.github.prerelease = true; f.save();
  assert.throws(() => readPublishedRelease(f.root), /explicit approval/);
  const approval = {userApproved:true,sha256:app.sha256,detections:1,vendor:'DeepInstinct'};
  f.receipt.virusTotal.publicationApproval = approval; f.save();
  assert.doesNotThrow(() => readPublishedRelease(f.root));
  for (const change of [{userApproved:false},{sha256:'B'.repeat(64)},{detections:2},{vendor:'Other'}]) {
    f.receipt.virusTotal.publicationApproval = {...approval,...change}; f.save();
    assert.throws(() => readPublishedRelease(f.root), /explicit approval/);
  }
  f.receipt.virusTotal.publicationApproval = approval; f.receipt.github.prerelease = false; f.save();
  assert.throws(() => readPublishedRelease(f.root), /explicit approval/);
  f.receipt.github.prerelease = true; f.receipt.virusTotal.files[0].detections = 1; f.save();
  assert.throws(() => readPublishedRelease(f.root), /antivirus/);
});

test('portable detection requires exact approval while installer detections remain blocked', t => {
  const f = fixture(t);
  const scan = f.receipt.virusTotal.files[1];
  Object.assign(scan, {file:f.release.zip.file,detections:1,detectionVendors:['DeepInstinct']});
  f.receipt.github.prerelease = true;
  f.save(); assert.throws(() => readPublishedRelease(f.root), /antivirus|approval/);
  const approval = {userApproved:true,sha256:scan.sha256,detections:1,vendor:'DeepInstinct'};
  f.receipt.virusTotal.publicationApprovals = [approval]; f.save();
  assert.doesNotThrow(() => readPublishedRelease(f.root));
  for (const change of [{userApproved:false},{sha256:'B'.repeat(64)},{detections:2},{vendor:'Other'}]) {
    f.receipt.virusTotal.publicationApprovals = [{...approval,...change}]; f.save();
    assert.throws(() => readPublishedRelease(f.root), /antivirus|approval/);
  }
  f.receipt.virusTotal.publicationApprovals = [approval];
  f.receipt.github.prerelease = false; f.save();
  assert.throws(() => readPublishedRelease(f.root), /antivirus|approval/);
  f.receipt.github.prerelease = true; scan.detectionVendors.push('Other'); f.save();
  assert.throws(() => readPublishedRelease(f.root), /antivirus|approval/);
  scan.detectionVendors = ['DeepInstinct'];
  f.receipt.virusTotal.files[0].detections = 1;
  f.receipt.virusTotal.publicationApprovals.push({...approval,sha256:f.release.installer.sha256}); f.save();
  assert.throws(() => readPublishedRelease(f.root), /antivirus/);
});

test('tampered and oversized local assets fail without falling back to older bytes', async t => {
  const f = fixture(t), published = readPublishedRelease(f.root);
  const file = path.join(f.root, 'downloads/setup.exe');
  fs.writeFileSync(file, 'x'.repeat(f.release.installer.bytes));
  await assert.rejects(stagePublishedAssets(f.root, published, f.stage), /differs/);
  assert.equal(fs.existsSync(path.join(f.stage, 'setup.exe')), false);
  fs.writeFileSync(file, 'x'.repeat(f.release.installer.bytes + 1));
  await assert.rejects(stagePublishedAssets(f.root, published, f.stage), /exceeds/);
  assert.equal(fs.existsSync(path.join(f.stage, 'setup.exe')), false);
});

test('unsafe names and unpinned notices are refused before acquiring assets', t => {
  const f = fixture(t);
  f.release.installer.file = '../setup.exe'; f.save(); assert.throws(() => readPublishedRelease(f.root), /metadata/);
  f.release.installer.file = 'setup.exe'; f.release.notices.sourceCommit = 'main'; f.save(); assert.throws(() => readPublishedRelease(f.root), /source commit/);
});

for (const version of ['0.1.16', '0.1.17', '0.1.18', '0.1.19', '0.1.20', '0.1.21', '0.1.22', '0.1.23', '0.1.24', '0.1.25', '0.1.26', '0.1.27', '0.1.28']) test(`${version} unverified publication requires four exact files and prerelease approval`, t => {
  const f = fixture(t);
  f.release.version = f.receipt.version = version;
  f.receipt.github.tag = 'v' + version; f.receipt.github.prerelease = true;
  for (const [key, name] of [['installer', `DockSlate_${version}_x64-setup.exe`], ['zip', `DockSlate-${version}-windows-x64.zip`]]) {
    const old = f.release[key].file;
    fs.renameSync(path.join(f.root, 'downloads', old), path.join(f.root, 'downloads', name));
    f.release[key].file = name;
    f.receipt.github.assets.find(x => x.name === old).name = name;
  }
  f.receipt.virusTotal = { status: 'blocked', files: [f.release.installer, f.release.zip, {file:'DockSlate.exe',bytes:11,sha256:'A'.repeat(64)}, {file:'bin/docker.exe',bytes:12,sha256:'B'.repeat(64)}].map(x => ({...x,completed:false,detections:null,totalEngines:null})) };
  const save = () => { f.save(); json(path.join(f.root, `docs/results/public-distribution-${f.release.version}.json`), f.receipt); };
  save(); assert.throws(() => readPublishedRelease(f.root), /antivirus/);
  f.receipt.virusTotal.unverifiedPublicationApproval = {userApproved:true,version,files:f.receipt.virusTotal.files.map(({file,bytes,sha256})=>({file,bytes,sha256}))};
  save(); assert.equal(readPublishedRelease(f.root).unverifiedAntivirus, true);
  const baseline = structuredClone(f.receipt.virusTotal);
  for (const change of [
    scans => { scans.unverifiedPublicationApproval.userApproved = false; },
    scans => { scans.unverifiedPublicationApproval.version = '0.1.15'; },
    scans => { scans.unverifiedPublicationApproval.files[0].sha256 = 'F'.repeat(64); },
    scans => { scans.unverifiedPublicationApproval.files[0].bytes++; },
    scans => { scans.unverifiedPublicationApproval.files.pop(); },
    scans => { scans.files[0].completed = true; scans.files[0].detections = 1; },
    scans => { scans.files[0].sha256 = scans.unverifiedPublicationApproval.files[0].sha256 = 'F'.repeat(64); },
    scans => { scans.files[0].bytes++; scans.unverifiedPublicationApproval.files[0].bytes++; },
  ]) {
    f.receipt.virusTotal = structuredClone(baseline); change(f.receipt.virusTotal); save();
    assert.throws(() => readPublishedRelease(f.root), /antivirus|count/);
  }
  f.receipt.virusTotal = baseline; f.receipt.github.prerelease = false; save();
  assert.throws(() => readPublishedRelease(f.root), /antivirus/);
  f.receipt.github.prerelease = true; f.release.version = f.receipt.version = '0.1.29'; f.receipt.github.tag = 'v0.1.29'; save();
  assert.throws(() => readPublishedRelease(f.root), /antivirus/);
});
