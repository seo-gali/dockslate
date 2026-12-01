import assert from 'node:assert/strict';
import fs from 'node:fs';
import vm from 'node:vm';
import test from 'node:test';
import ts from 'typescript';

const source = fs.readFileSync(new URL('../../src/queries.ts', import.meta.url), 'utf8');
const settle = () => new Promise(resolve => setImmediate(resolve));
function harness(input = source) {
  const calls = [], effects = [], stops = [];
  const engine = { state: 'connected', cpuCount: 2, memoryTotalBytes: 4e9 };
  const data = { engine_status: engine, overview: { engine }, containers_list: [], images_list: [], disk_usage: {}, runtime_status: {}, wsl_inventory: { disks: [] }, volumes_list: [], networks_list: [], installer_setup_mode: false, builds_snapshot: { builders: [], selectedBuilder: '' } };
  const handlers = {};
  const backend = async (command, args) => {
    calls.push({ command, args });
    if (handlers[command]) return handlers[command](args);
    if (command === 'dashboard_snapshot' || command === 'docker_events_snapshot') return Object.fromEntries(Object.entries(data).filter(([key]) => key !== 'builds_snapshot' && (key !== 'wsl_inventory' || args?.includeWsl !== false)).map(([key, value]) => [key, { Ok: value }]));
    if (command === 'containers_metrics') return { samples: args.ids.map(id => ({ id, cpuPercent: 1 })), engineCpuCount: 2, memoryTotalBytes: 4e9 };
    return data[command];
  };
  const react = {
    useCallback: callback => callback,
    useState: initial => [initial, () => {}],
    useEffect: effect => effects.push(effect),
    useSyncExternalStore: (subscribe, snapshot) => { stops.push(subscribe(() => {})); return snapshot(); },
  };
  const exports = {};
  vm.runInNewContext(ts.transpileModule(input, { compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 } }).outputText, {
    exports, require: name => name === 'react' ? react : name === './ipc/client' ? { backend } : { errorMessage: String }, console,
  });
  return { api: exports, calls, data, handlers, flush: async () => { for (const effect of effects.splice(0)) effect(); await settle(); }, stop: () => { for (const stop of stops.splice(0)) stop(); } };
}

test('startup skips unvisited WSL, BuildKit and container metrics', async () => {
  const h = harness();
  h.api.useBackendQuery('engine_status');
  h.api.useBackendQuery('builds_snapshot', undefined, false);
  await h.flush();
  assert.deepEqual(h.calls.map(value => value.command), ['dashboard_snapshot']);
  assert.equal(h.calls[0].args.includeWsl, false);
  h.api.useBackendQuery('wsl_inventory');
  await h.flush();
  assert.equal(h.calls.at(-1).command, 'wsl_inventory');
  assert.equal(h.api.useBackendQuery('wsl_inventory').loading, false);
  h.api.useBackendQuery('builds_snapshot');
  await h.flush();
  assert.equal(h.calls.at(-1).command, 'builds_snapshot');
  assert.equal(h.api.useBackendQuery('builds_snapshot').loading, false);
  await h.api.refreshDashboard();
  assert.equal(h.calls.findLast(call => call.command === 'dashboard_snapshot').args.includeWsl, true);
  h.stop();
});

test('a WSL tab opened during startup finishes its deferred read', async () => {
  const h = harness();
  let release;
  h.handlers.dashboard_snapshot = () => new Promise(resolve => { release = resolve; });
  h.api.useBackendQuery('engine_status'); await h.flush();
  h.api.useBackendQuery('wsl_inventory'); await h.flush();
  release(Object.fromEntries(Object.entries(h.data).filter(([key]) => !['wsl_inventory', 'builds_snapshot'].includes(key)).map(([key, value]) => [key, { Ok: value }])));
  await settle();
  assert.equal(h.calls.filter(call => call.command === 'wsl_inventory').length, 1);
  assert.equal(h.api.useBackendQuery('wsl_inventory').loading, false);
  h.stop();
});

test('an explicit build poll works before the build page has mounted', async () => {
  const h = harness();
  h.api.useBackendQuery('engine_status'); await h.flush();
  const query = h.api.useBackendQuery('builds_snapshot', undefined, false);
  const value = await query.poll();
  assert.equal(value, h.data.builds_snapshot);
  assert.equal(h.calls.filter(call => call.command === 'builds_snapshot').length, 1);
  h.stop();
});

test('superseded build reads retry once and release loading after a full refresh', async () => {
  const h = harness();
  h.api.useBackendQuery('engine_status'); await h.flush();
  let release;
  h.handlers.builds_snapshot = () => new Promise(resolve => { release = resolve; });
  const query = h.api.useBackendQuery('builds_snapshot'); await h.flush();
  const poll = query.poll();
  await h.api.refreshDashboard();
  delete h.handlers.builds_snapshot;
  release({ builders: [{ name: 'old' }] });
  await poll; await settle();
  assert.equal(h.calls.filter(call => call.command === 'builds_snapshot').length, 2);
  assert.equal(h.api.useBackendQuery('builds_snapshot').data, h.data.builds_snapshot);
  assert.equal(h.api.useBackendQuery('builds_snapshot').loading, false);
  h.stop();
});

test('metrics run only for visible consumers and resume on return', async () => {
  const h = harness(); h.data.containers_list = [{ id: 'db', state: 'running' }];
  h.api.useBackendQuery('engine_status'); await h.flush();
  assert.equal(h.calls.filter(call => call.command === 'containers_metrics').length, 0);
  h.api.useContainerMetrics(); await h.flush();
  assert.equal(h.calls.filter(call => call.command === 'containers_metrics').length, 1);
  h.stop();
  await h.api.refreshDockerChanges(1);
  assert.equal(h.calls.filter(call => call.command === 'containers_metrics').length, 1);
  h.api.useContainerMetrics(); await h.flush();
  assert.equal(h.calls.filter(call => call.command === 'containers_metrics').length, 2);
  h.stop();
});

test('an empty engine shows zero container usage without a WSL metrics command', async () => {
  const h = harness(); h.api.useBackendQuery('engine_status'); await h.flush();
  h.api.useContainerMetrics(); await h.flush();
  const value = h.api.useContainerMetrics();
  assert.equal(value.data.samples.length, 0);
  assert.equal(value.data.engineCpuCount, 2);
  assert.equal(value.data.memoryTotalBytes, 4e9);
  assert.equal(h.calls.filter(call => call.command === 'containers_metrics').length, 0);
  h.stop();
});

test('returning during an obsolete metrics request queues a fresh measurement', async () => {
  const h = harness(); h.data.containers_list = [{ id: 'db', state: 'running' }];
  h.api.useBackendQuery('engine_status'); await h.flush();
  let release;
  h.handlers.containers_metrics = () => new Promise(resolve => { release = resolve; });
  h.api.useContainerMetrics(); await h.flush(); h.stop();
  await h.api.refreshDockerChanges(1);
  h.api.useContainerMetrics(); await h.flush();
  delete h.handlers.containers_metrics;
  release({ samples: [{ id: 'old' }] }); await settle();
  assert.equal(h.calls.filter(call => call.command === 'containers_metrics').length, 2);
  const value = h.api.useContainerMetrics();
  assert.equal(value.loading, false);
  assert.equal(value.data.samples[0].id, 'db');
  h.stop();
});

test('event changes pass their merged mask and leave unrelated query data intact', async () => {
  const h = harness(); h.api.useBackendQuery('engine_status'); await h.flush();
  const before = h.api.useBackendQuery('images_list').data;
  let release;
  h.handlers.docker_events_snapshot = args => args.mask === 8 ? new Promise(resolve => { release = resolve; }) : Promise.resolve({ volumes_list: { Ok: [] }, disk_usage: { Ok: {} }, overview: { Ok: {} } });
  const first = h.api.refreshDockerChanges(8); await settle();
  const second = h.api.refreshDockerChanges(4);
  release({ containers_list: { Ok: [] }, networks_list: { Ok: [] } });
  await first; await second;
  assert.deepEqual(h.calls.filter(call => call.command === 'docker_events_snapshot').map(call => call.args.mask), [8, 4]);
  assert.equal(h.api.useBackendQuery('images_list').data, before);
  h.stop();
});

test('first-file builds wait for a valid builder and block unavailable selections', async () => {
  const input = fs.readFileSync(new URL('../../src/ImageBuild.tsx', import.meta.url), 'utf8');
  for (const selection of [{ builders: [{ name: 'default' }], selectedBuilder: 'default' }, { builders: [], selectedBuilder: '' }, { builders: [{ name: 'default' }], selectedBuilder: 'default', selectionError: 'unavailable' }]) {
    const calls = [], exports = {};
    vm.runInNewContext(ts.transpileModule(input, { compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 } }).outputText, {
      exports, require: name => name === 'react' ? { useState: value => [value, () => {}], useRef: value => ({ current: value }), useEffect: () => {} } : name === './api' ? {
        useBackendQuery: (command, _, enabled) => { assert.equal(enabled, false); return { data: null, poll: async () => { calls.push('poll'); return selection; } }; },
        backend: async command => { calls.push(command); return { state: 'running' }; },
      } : { errorMessage: String },
    });
    await exports.useImageBuild(undefined, false).start({ contextPath: 'C:/fixture', dockerfile: 'Dockerfile', tag: 'fixture:latest' });
    assert.deepEqual(calls, selection.builders.length && !selection.selectionError ? ['poll', 'image_build_start'] : ['poll']);
  }
});
