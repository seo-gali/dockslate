import assert from 'node:assert/strict';
import fs from 'node:fs';
import { cargoVersionPatterns, noticeVersion, validVersion } from './release-worktree.mjs';

const file = name => new URL('../' + name, import.meta.url);
const read = name => fs.readFileSync(file(name), 'utf8');
const json = name => JSON.parse(read(name));
const app = json('package.json');
const desktop = json('src-tauri/tauri.conf.json');
const installer = json('src-tauri/tauri.installer.conf.json');
const lock = 'pnpm-lock.yaml';

assert(/^pnpm@\d+\.\d+\.\d+\+sha512\.[a-f0-9]{128}$/.test(app.packageManager), 'Pin pnpm with its SHA-512 in package.json');
assert(fs.existsSync(file(lock)), 'The pnpm lock file is required');
for (const other of ['package-lock.json', 'npm-shrinkwrap.json', 'yarn.lock', 'bun.lock', 'bun.lockb']) {
  assert(!fs.existsSync(file(other)), 'Conflicting package manager lock file: ' + other);
}

const commands = [...Object.values(app.scripts), ...Object.entries(desktop.build)
  .filter(([name]) => name.startsWith('before')).map(([, command]) => command)];
for (const command of commands) {
  const script = typeof command === 'string' ? command : command.script;
  assert(typeof script === 'string' && !/(^|[\s;&|/\\])(?:npm|npx)(?:\.cmd|\.exe)?(?=[\s;&|]|$)/i.test(script), 'Use pnpm in package and desktop entry points');
}

assert(validVersion(app.version), 'package.json must have a Windows release version');
const expected = app.version;
assert.equal(desktop.version, expected, 'Tauri app version differs from package.json');
assert.equal(installer.version ?? desktop.version, expected, 'Installer version differs from package.json');
for (const [name, pattern] of Object.entries(cargoVersionPatterns)) {
  assert.equal(pattern.exec(read(name))?.[2], expected, name + ' version differs from package.json');
}
const notices = [...read('licenses/THIRD_PARTY_NOTICES.md').matchAll(noticeVersion)].map(match => match[2] ?? match[4]);
assert.deepEqual(notices, [expected, expected], 'Notice heading and source ZIP must match the app version');
console.log(JSON.stringify({ packageManager: app.packageManager.split('+')[0], version: expected, versionFields: 7 }));
