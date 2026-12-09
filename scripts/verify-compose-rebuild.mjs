import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import { execFile } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { promisify } from 'node:util';
import { connectNative, waitFor } from './native-verification.mjs';

const [sessionFile, approval] = process.argv.slice(2);
assert(sessionFile && approval === '--isolated-fixture', 'Usage: node scripts/verify-compose-rebuild.mjs SESSION_JSON --isolated-fixture');
const session = JSON.parse(fs.readFileSync(sessionFile, 'utf8').replace(/^\uFEFF/, ''));
assert(path.resolve(session.profile).startsWith(path.resolve('.analysis/compose-rebuild-webview-')));
assert.equal(crypto.createHash('sha256').update(fs.readFileSync(session.artifact)).digest('hex').toUpperCase(), session.sha256);
const app = await connectNative(session.portFile);
const fixture = fs.mkdtempSync(path.resolve('.analysis/file-import-fixture-rebuild-'));
const id = crypto.randomBytes(8).toString('hex');
const project = 'dockslate-rebuild-' + id;
const image = project + ':probe';
const dockerfile = path.join(fixture, 'Dockerfile');
const compose = path.join(fixture, 'compose.yaml');
const volume = project + '_state';
const network = project + '_default';
const report = { artifactSha256: session.sha256, fixture, project, checks: [], completed: false };
const invoke = app.invoke;
const exec = promisify(execFile);
const check = (name, details = {}) => { report.checks.push({ name, ...details }); console.log(name); };
const panel = '[data-page=Builds] .image-build-panel';
const click = (selector, label) => app.evaluate(`(() => {
  const item = [...document.querySelectorAll(${JSON.stringify(selector)})].find(element => element.textContent.trim() === ${JSON.stringify(label)});
  if (!item || item.disabled) throw Error(${JSON.stringify(label)});
  item.click();
})()`);
const ready = () => waitFor('file controls ready', () => app.evaluate(`!!document.querySelector('${panel}[aria-busy=false]')`));
const choose = async (label, file) => {
  await click(panel + ' button', label);
  await exec(path.join(process.env.SystemRoot, 'System32/WindowsPowerShell/v1.0/powershell.exe'),
    ['-NoProfile', '-File', path.resolve('scripts/select-native-import-file.ps1'), '-TargetProcessId', String(session.pid), '-Path', file],
    { windowsHide: true, timeout: 30000 });
  await ready();
};
const configure = async () => {
  await choose('Compose 파일 선택', compose);
  await app.evaluate(`document.querySelector('${panel} .check-label input').click()`);
  await click(panel + ' button', '구성 확인');
  await waitFor('required env prompt', () => app.evaluate("!!document.querySelector('input[name=FIXTURE_VALUE]')"));
  await choose('환경 파일 선택', path.join(fixture, 'probe.env'));
  await waitFor('Compose configuration', () => app.evaluate(`document.querySelector('${panel} .project-identity code')?.textContent === ${JSON.stringify(project)}`));
};
const job = async status => {
  const result = await waitFor(status, () => app.evaluate(`(() => {
    const result = document.querySelector('[data-compose-state]');
    return result?.innerText.includes(${JSON.stringify(status)}) && result.dataset.composeState !== 'running' ? { state: result.dataset.composeState, text: result.innerText } : null;
  })()`), 150000);
  assert.equal(result.state, 'completed', result.text);
  await ready();
};
const run = async updating => {
  await click(panel + ' button', '실행 미리보기');
  const text = await waitFor('execution approval', () => app.evaluate("document.querySelector('.confirm-dialog')?.innerText"));
  if (updating) for (const name of ['재사용 리소스:', volume, network]) assert(text.includes(name), text);
  await app.evaluate("document.querySelector('.confirm-dialog .acknowledgement input').click()");
  await click('.confirm-dialog button', updating ? '서비스 업데이트 및 시작' : '서비스 생성 및 시작');
  await job('Compose 실행');
};
const snapshot = async () => {
  const [containers, images, volumes, networks] = await Promise.all(['containers_list', 'images_list', 'volumes_list', 'networks_list'].map(command => invoke(command)));
  return { containers, images, volumes, networks };
};
let baseline;
const fixtureImages = new Set();
try {
  await waitFor('owned engine ready', async () => (await invoke('engine_status')).state === 'connected', 120000);
  baseline = await snapshot();
  const runtime = await invoke('runtime_status');
  assert(runtime.keeperVerified && runtime.distribution === 'DockSlate', 'Owned runtime required');
  const { stdout: rootfs } = await exec(path.join(process.env.SystemRoot, 'System32/wsl.exe'),
    ['-d', 'DockSlate', '-u', 'root', '--exec', '/usr/bin/tar', '-chf', '-', '-C', '/',
      'usr/bin/dash', 'usr/bin/cat', 'lib64/ld-linux-x86-64.so.2', 'lib/x86_64-linux-gnu/libc.so.6'],
    { encoding: 'buffer', maxBuffer: 8 * 1024 * 1024, timeout: 30000, windowsHide: true });
  fs.writeFileSync(path.join(fixture, 'probe-rootfs.tar'), rootfs);
  fs.writeFileSync(dockerfile, `FROM scratch\nADD probe-rootfs.tar /\nLABEL io.dockslate.rebuild-fixture="${id}"\n`);
  fs.writeFileSync(path.join(fixture, 'probe.env'), 'FIXTURE_VALUE=selected\n');
  fs.writeFileSync(compose, [
    'name: ' + project, 'services:', '  probe:', '    image: ' + image, '    build: .',
    '    environment:', '      FIXTURE_VALUE: ${FIXTURE_VALUE:?Select probe.env}',
    '    command: ' + JSON.stringify(['/usr/bin/dash', '-ec', 'test "$$FIXTURE_VALUE" = selected; test -s /state/proof || /usr/bin/cat /proc/sys/kernel/random/uuid >/state/proof; /usr/bin/cat /state/proof']),
    '    volumes:', '      - state:/state', 'volumes:', '  state: {}', '',
  ].join('\n'));
  await waitFor('main navigation', () => app.evaluate("!!document.querySelector('nav')"));
  await click('nav button', '빌드');
  await waitFor('Builds tabs', () => app.evaluate("!!document.querySelector('[data-page=Builds] [role=tab]')"));
  await app.evaluate("document.querySelector('[data-page=Builds] [role=tab]').click()");
  await ready();
  await configure();
  await click(panel + ' button', 'Compose 빌드');
  await job('Compose 빌드');
  await run(false);
  const first = await snapshot();
  const original = first.containers.find(row => row.name === project + '-probe-1');
  const originalVolume = first.volumes.find(row => row.name === volume);
  const originalNetwork = first.networks.find(row => row.name === network);
  assert(original && originalVolume && originalNetwork, 'Initial project did not create all resources');
  const marker = async container => {
    await waitFor('fixture command finishes', async () => (await invoke('container_inspect', { id: container.id })).State.Status === 'exited');
    const info = await invoke('container_inspect', { id: container.id });
    assert.equal(info.State.ExitCode, 0);
    assert(info.Config.Env.includes('FIXTURE_VALUE=selected'));
    const logs = JSON.stringify(await invoke('container_logs', { id: container.id }));
    const marker = logs.match(/[a-f0-9-]{36}/)?.[0];
    assert(marker, 'Stored fixture UUID was not read');
    return marker;
  };
  const stored = await marker(original);
  const firstImage = first.images.find(row => row.tags.includes(image));
  assert(firstImage);
  fixtureImages.add(firstImage.id);
  check('Selected env file was applied to the initial Compose service');
  await click(panel + ' button', '파일 선택 닫기');
  fs.appendFileSync(dockerfile, 'LABEL io.dockslate.rebuild-version=second\n');
  await configure();
  await click(panel + ' button', 'Compose 빌드');
  await job('Compose 빌드');
  const built = await snapshot();
  assert(built.containers.some(row => row.id === original.id));
  const updatedImage = built.images.find(row => row.tags.includes(image));
  assert(updatedImage && updatedImage.id !== firstImage.id);
  fixtureImages.add(updatedImage.id);
  check('Same Compose file rebuilt its tag without recreating the service');
  await run(true);
  const updated = await snapshot();
  const replacement = updated.containers.find(row => row.name === original.name);
  assert(replacement && replacement.id !== original.id);
  assert.equal(await marker(replacement), stored);
  const updatedVolume = updated.volumes.find(row => row.name === volume);
  assert.equal(updatedVolume?.createdAt, originalVolume.createdAt);
  assert.equal(updatedVolume.mountpoint, originalVolume.mountpoint);
  assert(updated.networks.some(row => row.name === network && row.id === originalNetwork.id));
  check('Approved update replaced the container and retained the original volume contents and network ID');
  await click(panel + ' button', '파일 선택 닫기');
  const other = path.join(fixture, 'other.yaml');
  fs.writeFileSync(other, [
    'name: ' + project + '-other', 'services:', '  other:', '    image: ' + image,
    '    volumes:', '      - state:/state', 'volumes:', '  state:', '    name: ' + volume, '',
  ].join('\n'));
  await choose('Compose 파일 선택', other);
  await app.evaluate(`document.querySelector('${panel} .check-label input').click()`);
  await click(panel + ' button', '구성 확인');
  await waitFor('other project preview', () => app.evaluate(`!!document.querySelector('${panel} .project-identity')`));
  await click(panel + ' button', '실행 미리보기');
  const conflict = await waitFor('unrelated volume rejection', () => app.evaluate(`document.querySelector('${panel} [role=alert]')?.textContent`));
  assert(conflict.includes(volume) && conflict.includes('소유권'), conflict);
  assert(!(await invoke('containers_list')).some(row => row.name === project + '-other-other-1'));
  check('An unrelated project with the same volume name was blocked before execution');
  assert.equal(app.exceptions.length, 0);
  report.completed = true;
} catch (error) {
  report.failure = String(error.stack ?? error);
  process.exitCode = 1;
} finally {
  if (baseline) try {
    const current = await snapshot();
    const tagged = current.images.find(row => row.tags.includes(image));
    if (tagged) fixtureImages.add(tagged.id);
    for (const imageId of fixtureImages) {
      assert(!baseline.images.some(row => row.id === imageId));
      if (!current.images.some(row => row.id === imageId)) continue;
      let preview;
      try {
        preview = await invoke('image_removal_preview', { id: imageId, deleteReferencingContainers: true });
      } catch (error) {
        if (String(error).startsWith('Error: Docker HTTP 404: No such image:')) continue;
        throw error;
      }
      assert(preview.eligible && preview.containers.every(row => row.name === project + '-probe-1'
        && row.state === 'exited' && !baseline.containers.some(original => original.id === row.id)));
      const result = await invoke('image_removal_execute', { token: preview.token, approved: true });
      assert(result.deleted.includes(imageId) && !result.failed.length);
    }
    const bridge = current.networks.find(row => row.name === network);
    if (bridge) {
      assert(!baseline.networks.some(row => row.id === bridge.id));
      const preview = await invoke('network_delete_preview', { id: bridge.id });
      assert(preview.token && preview.network.id === bridge.id);
      const result = await invoke('network_delete_execute', { token: preview.token, approved: true });
      assert(result.deleted.includes(bridge.id));
    }
    const state = current.volumes.find(row => row.name === volume);
    if (state) {
      assert(state.labels?.['com.docker.compose.project'] === project && !baseline.volumes.some(row => row.name === volume));
      const preview = await invoke('volume_destructive_preview', { name: volume, kind: 'delete' });
      assert(preview.eligible && preview.token);
      const result = await invoke('volume_execute', { token: preview.token, approved: true });
      assert.equal(result.state, 'completed');
    }
    const final = await snapshot();
    for (const kind of Object.keys(baseline)) {
      const keys = rows => rows.map(row => row.id ?? row.name).sort();
      assert.deepEqual(keys(final[kind]), keys(baseline[kind]));
    }
    check('Only isolated fixture resources were removed');
  } catch (error) {
    report.completed = false;
    report.cleanupFailure = String(error.stack ?? error);
    console.error(report.cleanupFailure);
    process.exitCode = 1;
  }
  app.close();
  fs.writeFileSync('.analysis/compose-rebuild-e2e.json', JSON.stringify(report, null, 2) + '\n');
  if (report.failure) console.error(report.failure);
}
