import assert from 'node:assert/strict';
import fs from 'node:fs';
import test from 'node:test';
import vm from 'node:vm';
import ts from 'typescript';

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
  handlers.compose_preview = () => ({ token: selected.token, project: 'demo' });
  handlers.compose_build_start = () => ({ id: 'job', operation: 'build', state: 'running' });
  handlers.compose_pick_env_file = () => ({ path: 'D:/demo/deploy/production.env' });
  const exports = {};
  const compiled = ts.transpileModule(fs.readFileSync('src/ComposeImport.tsx', 'utf8'), { compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 } }).outputText;
  vm.runInNewContext(compiled, { exports, require: name => name === 'react' ? react : name === './api' ? { backend: async (command, args) => { calls.push({ command, args }); return handlers[command]?.(args); } } : { errorMessage: String } });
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

test('a failed preview keeps its file selection and environment selection clears the old error', async () => {
  const h = harness();
  await h.render().choose('compose');
  h.render().setTrusted(true);
  h.handlers.compose_preview = () => { throw Error('POSTGRES_PASSWORD missing'); };
  await h.render().load();
  assert.match(h.render().error, /POSTGRES_PASSWORD/);
  assert.equal(h.render().selection.token, 'selection');
  assert.equal(h.calls.some(call => call.command === 'compose_discard'), false);
  await h.render().chooseEnvironment();
  assert.equal(h.render().error, null);
  assert.equal(h.render().environmentPath, 'D:/demo/deploy/production.env');
  h.handlers.compose_preview = () => ({ token: 'selection', project: 'demo' });
  await h.render().load();
  assert.equal(h.render().preview.project, 'demo');
  await h.render().discard();
  assert.equal(h.render().selection, null);
  assert.equal(h.render().environmentPath, null);
});
