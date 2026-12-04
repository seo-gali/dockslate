import test from 'node:test';
import assert from 'node:assert/strict';
import { connectDebugger, observeWslPreviewResponses } from '../native-verification.mjs';

class DebuggerSocket extends EventTarget {
  static OPEN = 1;
  static current;
  readyState = 0;
  constructor() {
    super(); DebuggerSocket.current = this;
    queueMicrotask(() => { this.readyState = 1; this.dispatchEvent(new Event('open')); });
  }
  receive(value) { this.dispatchEvent(new MessageEvent('message', { data: JSON.stringify(value) })); }
  send(value) {
    const request = JSON.parse(value);
    if (request.method.endsWith('.enable')) queueMicrotask(() => this.receive({ id: request.id, result: {} }));
    this.last = request;
  }
  close() { this.readyState = 3; this.dispatchEvent(new Event('close')); }
}

test('debugger rejects remote sockets before connecting', async () => {
  await assert.rejects(connectDebugger('ws://example.com/devtools'), /local debugger/);
  await assert.rejects(connectDebugger('http://localhost/devtools'), /local debugger/);
  await assert.rejects(connectDebugger('ws://name:password@localhost/devtools'), /local debugger/);
});

test('protocol responses, IPC timing and pending requests are handled on close', async t => {
  const original = globalThis.WebSocket; globalThis.WebSocket = DebuggerSocket;
  t.after(() => { globalThis.WebSocket = original; });
  const connection = await connectDebugger('ws://127.0.0.1/devtools');
  t.after(() => connection.close());
  const socket = DebuggerSocket.current;
  const evaluated = connection.evaluate('1');
  socket.receive({ id: socket.last.id, result: { result: { value: 1 } } });
  assert.equal(await evaluated, 1);
  const rejected = connection.send('Fail');
  socket.receive({ id: socket.last.id, error: { message: 'denied' } });
  await assert.rejects(rejected, /denied/);
  const event = (method, params) => socket.receive({ method, params });
  event('Network.requestWillBeSent', { requestId: 'one', request: { method: 'POST', url: 'http://ipc.localhost/dashboard_snapshot' } });
  event('Network.loadingFinished', { requestId: 'one' });
  assert.equal(connection.calls[0].command, 'dashboard_snapshot');
  assert.ok(connection.calls[0].durationMs >= 0);
  assert.ok(connection.calls[0].finishedAt >= connection.calls[0].observedAt);
  const pending = connection.send('NoResponse');
  socket.close();
  await assert.rejects(pending, /closed/);
  await assert.rejects(connection.send('AfterClose'), /closed/);
});

test('explicit cleanup rejects unfinished requests instead of leaving promises pending', async t => {
  const original = globalThis.WebSocket; globalThis.WebSocket = DebuggerSocket;
  t.after(() => { globalThis.WebSocket = original; });
  const connection = await connectDebugger('ws://localhost/devtools');
  const pending = connection.send('NoResponse');
  connection.close();
  await assert.rejects(pending, /Verification ended/);
});

test('native verification reads only successful WSL preview bodies and validates each supported encoding', async t => {
  const original = globalThis.WebSocket; globalThis.WebSocket = DebuggerSocket;
  t.after(() => { globalThis.WebSocket = original; });
  const client = await connectDebugger('ws://localhost/devtools');
  t.after(() => client.close());
  observeWslPreviewResponses(client);
  const socket = DebuggerSocket.current;
  const preview = { checks: [{ name: 'fixture' }] };
  let sequence = 0;
  for (const command of ['wsl_preview', 'containers_list']) {
    for (const method of ['Network.loadingFinished', 'Network.loadingFailed']) {
      for (const base64 of [false, true]) {
        for (const body of [JSON.stringify(preview), JSON.stringify(JSON.stringify(preview)), '{"checks":null}']) {
          const requestId = String(++sequence);
          socket.receive({ method: 'Network.requestWillBeSent', params: { requestId, request: { method: 'POST', url: 'http://ipc.localhost/' + command } } });
          const previous = socket.last;
          socket.receive({ method, params: { requestId } });
          const call = client.calls.at(-1);
          if (command !== 'wsl_preview' || method === 'Network.loadingFailed') {
            assert.equal(socket.last, previous);
            assert.equal(call.bodyRead, undefined);
            continue;
          }
          assert.equal(socket.last.method, 'Network.getResponseBody');
          assert.equal(socket.last.params.requestId, requestId);
          socket.receive({ id: socket.last.id, result: { body: base64 ? Buffer.from(body).toString('base64') : body, base64Encoded: base64 } });
          await call.bodyRead;
          if (body.includes('"checks":null')) assert.match(call.responseReadError, /no checks/);
          else assert.deepEqual(call.preview, preview);
        }
      }
    }
  }
});
