import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import assert from 'node:assert/strict';

if (process.platform !== 'win32') throw new Error('Windows NSIS verification is required.');
const root = fileURLToPath(new URL('../', import.meta.url));
const version = JSON.parse(fs.readFileSync(path.join(root, 'package.json'), 'utf8')).version;
const tools = path.join(root, 'src-tauri/target/.tauri/NSIS');
const compiler = path.join(tools, 'makensis.exe');
const hash = file => crypto.createHash('sha256').update(fs.readFileSync(file)).digest('hex');
const toolFiles = directory => fs.readdirSync(directory, { withFileTypes: true }).flatMap(entry => {
  const file = path.join(directory, entry.name);
  assert(!fs.lstatSync(file).isSymbolicLink(), 'NSIS cache must not contain links.');
  return entry.isDirectory() ? toolFiles(file) : [[path.relative(tools, file).split(path.sep).join('/'), hash(file)]];
});
const verifyTools = () => {
  const files = toolFiles(tools).sort((a, b) => a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0);
  assert.equal(crypto.createHash('sha256').update(JSON.stringify(files)).digest('hex'), '7c7697abdba55d2c3af0c61fefd4fdccc88f20f6cf6bd6985d8a4b890aa27930', 'NSIS 3.11 cache differs from its verified 442-file manifest.');
};
verifyTools();
const fixture = fs.mkdtempSync(path.join(root, '.analysis/installer-removal-'));
const ns = value => value.replaceAll('$', '$$').replaceAll('"', '$\\"');
const hook = fs.readFileSync(path.join(root, 'src-tauri/installer/hooks.nsh'), 'utf8');
const extract = (pattern, label) => {
  const matches = [...hook.matchAll(pattern)];
  assert.equal(matches.length, 1, label);
  return matches[0][0];
};
const functions = extract(/^!macro DockSlateRemovalFunctions\r?\n[\s\S]*?^!macroend/gm, 'removal initialization');
const pre = extract(/^!macro NSIS_HOOK_PREUNINSTALL\r?\n[\s\S]*?^!macroend/gm, 'pre-uninstall');
const post = extract(/^!macro NSIS_HOOK_POSTUNINSTALL\r?\n[\s\S]*?^!macroend/gm, 'post-uninstall');
const maintenance = extract(/^  System::Call 'kernel32::SetEnvironmentVariableW\(w "DOCKSLATE_SETUP_MAINTENANCE", w "1"\)'$/gm, 'installer maintenance marker');
assert(hook.includes('!define MUI_CUSTOMFUNCTION_UNGUIINIT un.DockSlateRemovalMode'));
assert(hook.includes('SetEnvironmentVariableW(w "DOCKSLATE_SETUP_MAINTENANCE", p 0)'));
const run = (file, args = [], env = {}) => {
  const result = spawnSync(file, args, { cwd: fixture, windowsHide: true, timeout: 30000, encoding: 'utf8', env: { ...process.env, DOCKSLATE_SETUP_MAINTENANCE: '', ...env } });
  if (result.error) throw result.error;
  return result;
};
const compile = (name, source) => {
  const file = path.join(fixture, name + '.nsi');
  fs.writeFileSync(file, '\uFEFF' + source);
  verifyTools();
  const result = run(compiler, ['/V2', file]);
  assert.equal(result.status, 0, result.stdout + result.stderr);
};
const common = `Unicode true
RequestExecutionLevel user
!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "FileFunc.nsh"
!define RESULT "${ns(path.join(fixture, 'result.ini'))}"
`;
compile('helper', common + `
Name "DockSlate synthetic removal helper"
OutFile "${ns(path.join(fixture, 'helper.exe'))}"
SilentInstall silent
Section
 WriteINIStr "\${RESULT}" "result" "helper" "called"
 ReadINIStr $0 "\${RESULT}" "input" "exit"
 SetErrorLevel $0
SectionEnd
`);
compile('fixture', common + `
Name "DockSlate isolated removal verification"
OutFile "${ns(path.join(fixture, 'fixture.exe'))}"
InstallDir "${ns(fixture)}"
!define MAINBINARYNAME "helper"
!define PRODUCTNAME "DockSlate synthetic fixture"
!define VERSION "${version}"
!define DOCKSLATE_INSTALLER_KEY "Software\\DockSlateSyntheticNeverCreated"
Var UpdateMode
Var PassiveMode
Var DeleteAppDataCheckboxState
Var DockSlateRemovalInteractive
Var DockSlateSetupResult
Var DockSlatePathMode
Var DockSlatePathExit
!macro CheckIfAppIsRunning BINARY PRODUCT
 WriteINIStr "\${RESULT}" "result" "closeApp" "called"
!macroend
${functions}
${pre}
${post}
!define MUI_CUSTOMFUNCTION_UNGUIINIT un.DockSlateRemovalMode
!define MUI_PAGE_CUSTOMFUNCTION_PRE un.SkipConfirm
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "Korean"
!insertmacro MUI_LANGUAGE "English"
!include "${ns(path.join(root, 'src-tauri/installer/Korean.nsh'))}"
!include "${ns(path.join(root, 'src-tauri/installer/English.nsh'))}"
Function .onInit
 StrCpy $INSTDIR "${ns(fixture)}"
 WriteUninstaller "$INSTDIR\\uninstall.exe"
 SetErrorLevel 0
 Quit
FunctionEnd
Function un.onInit
 StrCpy $INSTDIR "${ns(fixture)}"
 \${GetOptions} $CMDLINE "/UPDATE" $UpdateMode
 \${IfNot} \${Errors}
  StrCpy $UpdateMode 1
 \${EndIf}
 ClearErrors
 \${GetOptions} $CMDLINE "/P" $PassiveMode
 \${IfNot} \${Errors}
  StrCpy $PassiveMode 1
 \${EndIf}
 ClearErrors
FunctionEnd
Function un.SkipConfirm
 \${If} $PassiveMode = 1
  Abort
 \${EndIf}
FunctionEnd
Function un.DockSlateUpdateUserPath
 WriteINIStr "\${RESULT}" "result" "path" "removed"
 StrCpy $DockSlatePathExit 0
FunctionEnd
Function un.DockSlateNotifyEnvironment
 WriteINIStr "\${RESULT}" "result" "notify" "called"
FunctionEnd
Section
SectionEnd
Section Uninstall
 !insertmacro NSIS_HOOK_PREUNINSTALL
 WriteINIStr "\${RESULT}" "result" "filesRemoved" "1"
 WriteINIStr "\${RESULT}" "result" "deleteAppData" $DeleteAppDataCheckboxState
 !insertmacro NSIS_HOOK_POSTUNINSTALL
 SetAutoClose true
 SetErrorLevel 0
SectionEnd
`);
assert.equal(run(path.join(fixture, 'fixture.exe'), ['/S']).status, 0);
compile('maintenance', common + `
Name "DockSlate isolated setup inheritance verification"
OutFile "${ns(path.join(fixture, 'maintenance.exe'))}"
SilentInstall silent
Section
 ${maintenance}
 ExecWait '"${ns(path.join(fixture, 'uninstall.exe'))}" _?=${ns(fixture)}' $0
 SetErrorLevel $0
SectionEnd
`);
const checks = [];
for (const [name, args, env, helperExit, expected] of [
  ['standalone', [], {}, 0, { helper: true, files: true, path: true, data: '1', status: 0 }],
  ['update-argument', ['/UPDATE'], {}, 0, { helper: false, files: true, path: false, data: '0', status: 0 }],
  ['inherited-update', [], { DOCKSLATE_SETUP_MAINTENANCE: '1' }, 0, { helper: false, files: true, path: false, data: '0', status: 0 }],
  ['passive-rejected', ['/P'], {}, 0, { helper: false, files: false, path: false, status: 2 }],
  ['silent-rejected', ['/S'], {}, 0, { helper: false, files: false, path: false, status: 2 }],
  ['cancel-preserves-app', [], {}, 2, { helper: true, files: false, path: false, status: 2 }],
  ['failure-preserves-app', [], {}, 1, { helper: true, files: false, path: false, status: 2 }],
  ['installer-child-keeps-data', null, {}, 0, { helper: false, files: true, path: false, data: '0', status: 0 }],
]) {
  fs.writeFileSync(path.join(fixture, 'result.ini'), `[input]\r\nexit=${helperExit}\r\n`);
  const result = args ? run(path.join(fixture, 'uninstall.exe'), [...args, '_?=' + fixture], env) : run(path.join(fixture, 'maintenance.exe'));
  const iniBytes = fs.readFileSync(path.join(fixture, 'result.ini'));
  const ini = iniBytes[0] === 255 ? iniBytes.toString('utf16le') : iniBytes.toString('utf8');
  assert.equal(result.status, expected.status, `${name}: exit ${result.status}: ${result.stderr}`);
  assert.equal(ini.includes('helper=called'), expected.helper, name + ': helper');
  assert.equal(ini.includes('filesRemoved=1'), expected.files, name + ': app files');
  assert.equal(ini.includes('path=removed'), expected.path, name + ': PATH');
  if (expected.data) assert(ini.includes('deleteAppData=' + expected.data), name + ': app settings');
  checks.push(name);
  console.log(name + ': passed');
}
const receipt = path.join(root, '.analysis/installer-removal-verification.json');
const result = {
  checks, realWslCommands: 0, realUserDataDeleted: false,
  tool: { version: 'NSIS 3.11', source: 'https://github.com/tauri-apps/binary-releases/releases/download/nsis-3.11/nsis-3.11.zip', utilityVersion: '0.5.3', utilitySource: 'https://github.com/tauri-apps/nsis-tauri-utils/releases/download/nsis_tauri_utils-v0.5.3/nsis_tauri_utils.dll', manifestSha256: '7c7697abdba55d2c3af0c61fefd4fdccc88f20f6cf6bd6985d8a4b890aa27930' },
  hooksSha256: hash(path.join(root, 'src-tauri/installer/hooks.nsh')),
};
fs.writeFileSync(receipt, JSON.stringify(result, null, 2) + '\n');
assert.equal(path.dirname(fs.realpathSync(fixture)), fs.realpathSync(path.join(root, '.analysis')));
assert(path.basename(fixture).startsWith('installer-removal-'));
fs.rmSync(fixture, { recursive: true });
console.log(JSON.stringify({ receipt, ...result }, null, 2));
