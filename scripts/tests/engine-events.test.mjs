import assert from 'node:assert/strict';
import fs from 'node:fs';
import { spawnSync } from 'node:child_process';
import test from 'node:test';

const python = process.env.DOCKSLATE_TEST_PYTHON ?? 'python';
const available = spawnSync(python, ['--version'], { windowsHide: true }).status === 0;
const source = fs.readFileSync(new URL('../../src-tauri/src/engine_events.rs', import.meta.url), 'utf8');
const follow = /const FOLLOW: &str = r#"([\s\S]*?)"#;/.exec(source)?.[1];

test('Docker events preserve lines and idle reads across HTTP framing and every body split', { skip: !available }, () => {
  assert.ok(follow);
  const result = spawnSync(python, ['-I', '-c', `
import http.client, json, socket, sys, textwrap
source = sys.stdin.read()
request = source.index("connection.request('GET', '/v' + sys.argv[1] + '/events?filters=' + filters)")
block = textwrap.dedent(source[source.index('\\n', request) + 1:source.index("        send('ready', 31)", request)])
events = [
    {"Type": "container", "Action": "start", "Actor": {"Attributes": {"name": "한글"}}},
    {"Type": "image", "Action": "tag"},
]
lines = [(json.dumps(event, ensure_ascii=False) + '\\n').encode() for event in events]
body = b''.join(lines)
for chunked in (True, False):
    for split in range(1, len(body)):
        client, server = socket.socketpair()
        client.settimeout(10)
        connection = http.client.HTTPConnection('localhost', timeout=10)
        connection.sock = client
        try:
            connection.request('GET', '/events')
            server.recv(65536)
            headers = b'Transfer-Encoding: chunked\\r\\n' if chunked else b'Connection: close\\r\\n'
            server.sendall(b'HTTP/1.1 200 OK\\r\\n' + headers + b'\\r\\n')
            for part in (body[:split], body[split:]):
                server.sendall(('%x\\r\\n' % len(part)).encode() + part + b'\\r\\n' if chunked else part)
            scope = {'connection': connection}
            exec(block, scope)
            assert client.gettimeout() is None
            assert [scope['response'].readline(65537) for _ in lines] == lines
            scope['response'].close()
        finally:
            connection.close()
            server.close()
print('chunked and close-delimited event streams passed')
`], { input: follow, encoding: 'utf8', windowsHide: true, timeout: 10000 });
  assert.ifError(result.error);
  assert.equal(result.status, 0, result.stderr);
  assert.match(result.stdout, /chunked and close-delimited event streams passed/);
});
