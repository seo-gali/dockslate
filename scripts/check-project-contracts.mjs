import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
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
const rootFiles = ['.gitattributes', '.gitignore', 'AGENTS.md', 'README.md', 'package.json', 'pnpm-lock.yaml', 'tsconfig.json', 'vite.config.ts'];
const tracked = execFileSync('git', ['ls-files', '--cached', '--others', '--exclude-standard', '-z'], { cwd: file('.'), encoding: 'utf8', windowsHide: true }).split('\0');
const strays = tracked.filter(name => name && !name.includes('/') && !rootFiles.includes(name) && fs.existsSync(file(name)));
assert.deepEqual(strays, [], 'Keep new files out of the repository root: ' + strays.join(', '));

for (const name of fs.readdirSync(file('src'), { recursive: true }).filter(name => name.endsWith('.css'))) {
  for (const [declaration] of read('src/' + name.replaceAll('\\', '/')).matchAll(/(?<![\w-])(?:transition|animation)(?:-duration)?\s*:[^;}]*/g)) {
    const slow = [...declaration.matchAll(/(?<![\w.])(\d*\.?\d+)(ms|s)\b/g)].some(([, value, unit]) => value * (unit === 's' ? 1000 : 1) > 150);
    assert(!slow || /infinite/.test(declaration), `State transitions must stay within 150ms: src/${name}: ${declaration}`);
  }
}
console.log(JSON.stringify({ packageManager: app.packageManager.split('+')[0], version: expected, versionFields: 7 }));
