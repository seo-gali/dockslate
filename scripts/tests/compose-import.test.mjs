import assert from 'node:assert/strict';
import fs from 'node:fs';
import test from 'node:test';
import vm from 'node:vm';
import ts from 'typescript';

const compiled = ts.transpileModule(fs.readFileSync('src/ComposeImport.tsx', 'utf8'), { compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 } }).outputText;

function harness() {
  const slots = [], calls = [], handlers = {};
  let index = 0;
  const react = {
    useState(initial) {
      const position = index++;
      if (!(position in slots)) slots[position] = initial;
      return [slots[position], value => { slots[position] = typeof value === 'function' ? value(slots[position]) : value; }];
    },
    useRef(initial) {
      const position = index++;
      if (!(position in slots)) slots[position] = { current: initial };
      return slots[position];
    },
    useEffect() {},
  };
  const selected = { token: 'selection', kind: 'compose', path: 'D:/demo/compose.yaml' };
  handlers.compose_pick_file = () => selected;
  handlers.compose_preview = () => ({ token: selected.token, project: 'demo', hasBuild: true });
  handlers.compose_build_start = () => ({ id: 'job', operation: 'build', state: 'running' });
  handlers.compose_pick_env_file = () => ({ path: 'D:/demo/deploy/production.env' });
  const exports = {};
  vm.runInNewContext(compiled, { exports, require: name => name === 'react' ? react : name === './api' ? { backend: async (command, args) => { calls.push({ command, args }); return handlers[command]?.(args); } } : { errorMessage: String, t: String } });
  return { calls, handlers, render() { index = 0; return exports.useComposeImport(); } };
}

test('selecting Compose waits for configuration approval and a separate build request', async () => {
  const h = harness();
  await h.render().choose('compose');
  assert.deepEqual(h.calls.map(call => call.command), ['compose_pick_file']);
  await h.render().load();
  assert.equal(h.calls.length, 1);
  h.render().setTrusted(true);
  await h.render().load();
  assert.equal(h.calls.at(-1).command, 'compose_preview');
  assert.equal(h.calls.at(-1).args.approved, true);
  assert.equal(h.render().job, null);
  await h.render().build();
  assert.equal(h.calls.at(-1).command, 'compose_build_start');
});

test('choosing an environment file rechecks the configuration and clears required input fields', async () => {
  const h = harness();
  await h.render().choose('compose');
  h.render().setTrusted(true);
  h.handlers.compose_preview = () => ({ missingVariable: 'POSTGRES_PASSWORD' });
  await h.render().load();
  assert.deepEqual(Array.from(h.render().requiredVariables), ['POSTGRES_PASSWORD']);
  assert.equal(h.render().selection.token, 'selection');
  assert.equal(h.calls.some(call => call.command === 'compose_discard'), false);
  h.handlers.compose_preview = () => ({ token: 'selection', project: 'demo' });
  await h.render().chooseEnvironment();
  assert.equal(h.render().error, null);
  assert.equal(h.render().requiredVariables.length, 0);
  assert.equal(h.render().environmentPath, 'D:/demo/deploy/production.env');
  assert.deepEqual(h.calls.slice(-2).map(call => call.command), ['compose_pick_env_file', 'compose_preview']);
  assert.equal(h.render().preview.project, 'demo');
  await h.render().discard();
  assert.equal(h.render().selection, null);
  assert.equal(h.render().environmentPath, null);
});

test('required Compose values can be supplied in the same file flow before build or run', async () => {
  const h = harness();
  h.handlers.compose_preview = ({ values }) => {
    if (!values?.POSTGRES_PASSWORD) return { missingVariable: 'POSTGRES_PASSWORD' };
    if (!values?.DUCKDNS_TOKEN) return { missingVariable: 'DUCKDNS_TOKEN' };
    return { token: 'selection', hasBuild: true };
  };
  await h.render().choose('compose');
  h.render().setTrusted(true);
  await h.render().load();
  await h.render().load({ POSTGRES_PASSWORD: 'fixture-password' });
  assert.deepEqual(Array.from(h.render().requiredVariables), ['POSTGRES_PASSWORD', 'DUCKDNS_TOKEN']);
  assert.equal(h.render().preview, null);
  assert.equal(h.render().error, null);
  await h.render().load({ POSTGRES_PASSWORD: 'fixture-password', DUCKDNS_TOKEN: 'fixture-token' });
  assert.equal(h.render().preview.token, 'selection');
  assert(h.calls.every(call => ['compose_pick_file', 'compose_preview'].includes(call.command)));
  h.render().editValues();
  assert.equal(h.render().preview, null);
  assert.equal(h.render().requiredVariables.length, 2);
});

test('a failed Compose build can retry the same confirmed configuration', async () => {
  for (const retryState of ['running', 'completed']) {
    for (const failureCount of [1, 2, 3]) {
      for (let faults = 0; faults < 2 ** failureCount; faults++) {
        const h = harness();
        await h.render().choose('compose');
        h.render().setTrusted(true);
        await h.render().load();
        for (let attempt = 0; attempt < failureCount; attempt++) {
          const rejects = (faults & (1 << attempt)) !== 0;
          h.handlers.compose_build_start = () => {
            if (rejects) throw new Error('Fixture failed');
            return { id: `failed-${attempt}`, operation: 'build', state: 'failed', error: 'Fixture failed' };
          };
          await h.render().build();
          assert.equal(h.render().preview.token, 'selection');
          if (rejects) assert.match(h.render().error, /Fixture failed/);
          else assert.equal(h.render().job.state, 'failed');
        }
        h.handlers.compose_build_start = () => ({ id: 'retry', operation: 'build', state: retryState });
        await h.render().build();
        assert.equal(h.render().job.id, 'retry');
        assert.equal(h.render().job.state, retryState);
        assert.equal(h.render().error, null);
        const [pick, preview, ...builds] = h.calls;
        assert.equal(pick.command, 'compose_pick_file');
        assert.equal(preview.command, 'compose_preview');
        assert.equal(builds.length, failureCount + 1);
        assert(builds.every(call => call.command === 'compose_build_start' && call.args.id === 'selection'));
      }
    }
  }
});

test('image-only Compose can prepare a missing image and still waits for run approval', async () => {
  const h = harness();
  h.handlers.compose_preview = () => ({ token: 'selection', hasBuild: false });
  h.handlers.compose_run_preview = () => ({ missingImages: ['postgres:18'] });
  h.handlers.compose_pull_start = () => ({ id: 'pull', operation: 'pull', state: 'completed' });
  h.handlers.compose_run_start = () => ({ id: 'run', operation: 'run', state: 'running' });
  await h.render().choose('compose');
  h.render().setTrusted(true);
  await h.render().load();
  await h.render().build();
  assert(!h.calls.some(call => call.command === 'compose_build_start'));
  await h.render().prepareRun();
  assert.deepEqual(h.render().missingImages, ['postgres:18']);
  assert.equal(h.render().approval, null);
  await h.render().pull();
  assert.equal(h.calls.at(-1).command, 'compose_pull_start');
  assert.deepEqual(h.calls.at(-1).args.references, ['postgres:18']);
  h.handlers.compose_run_preview = () => ({ previewToken: 'approval' });
  await h.render().prepareRun();
  await h.render().run();
  assert(!h.calls.some(call => call.command === 'compose_run_start'));
  h.render().setAcknowledged(true);
  await h.render().run();
  assert.equal(h.calls.at(-1).command, 'compose_run_start');
});
