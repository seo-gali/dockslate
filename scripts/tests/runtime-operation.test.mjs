import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import test from 'node:test';
import { build } from 'vite';

test('runtime keeps finished failures in dated history while active and fresh failures remain visible', async t => {
  const root = path.resolve('.analysis');
  fs.mkdirSync(root, { recursive: true });
  const fixture = fs.mkdtempSync(path.join(root, 'runtime-history-test-'));
  t.after(() => {
    assert.equal(path.dirname(fs.realpathSync(fixture)), fs.realpathSync(root));
    fs.rmSync(fixture, { recursive: true });
  });
  await build({ configFile: false, logLevel: 'silent', build: { ssr: path.resolve('src/runtime.tsx'), outDir: fixture, emptyOutDir: false, rollupOptions: { output: { entryFileNames: 'runtime.mjs' } } } });
  const { RuntimePanel } = await import(pathToFileURL(path.join(fixture, 'runtime.mjs')).href);
  const render = (state, operation, notice = null) => renderToStaticMarkup(createElement(RuntimePanel, { runtime: {
    query: { data: { state, distribution: 'DockSlate', installPath: 'fixture-path', message: 'fixture-current-state', blockedReasons: [], retryableInstallation: false, operation }, loading: false },
    preview: null, busy: false, preparing: false, controlsDisabled: false, operation: notice, setOperation() {},
  } }));
  const failure = { state: 'failed', message: 'Failed to connect to bus: No such file or directory', startedAt: 1000, updatedAt: 2000, completedAt: 3000 };
  const recovered = render('running', failure);
  assert.match(recovered, /<summary>이전 작업 실패/);
  assert.match(recovered, /<time dateTime="1970-01-01T00:00:03.000Z"/);
  assert.match(recovered, /<details class="runtime-diagnostics"><summary>이전 작업 실패/);
  assert(!recovered.includes('<dt>최근 작업</dt>'));
  assert.equal(recovered.split(failure.message).length - 1, 1);
  const fresh = render('running', failure, { tone: 'danger', message: 'fixture-fresh-stop-failure' });
  assert.match(fresh, /fixture-fresh-stop-failure/);
  assert(fresh.indexOf('fixture-fresh-stop-failure') < fresh.indexOf('이전 작업 실패'));
  const active = render('starting', { state: 'starting', message: 'fixture-active-start' });
  assert.match(active, /<dt>최근 작업<\/dt><dd>fixture-active-start/);
  assert(!active.includes('이전 작업 실패'));
  const legacy = render('running', { state: 'failed', message: 'fixture-legacy-failure' });
  assert.match(legacy, /이전 작업 실패/);
  assert(!legacy.includes('<time'));
  assert.doesNotThrow(() => render('running', { ...failure, completedAt: 1e99 }));
  for (const state of ['failed', 'unsupported']) {
    const blocked = render(state, null);
    assert.match(blocked, /<button[^>]*>.*?엔진 초기화 후 다시 설치…<\/button>/);
    assert.match(blocked, /컨테이너·이미지·볼륨이 삭제됩니다/);
  }
  for (const state of ['running', 'stopped', 'not_installed', 'installing']) {
    assert(!render(state, null).includes('엔진 초기화 후 다시 설치…'));
  }
});
