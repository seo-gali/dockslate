import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { connectDebugger, waitFor, pause } from '../native-verification.mjs';

const root = fileURLToPath(new URL('../../', import.meta.url));
const types = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.svg': 'image/svg+xml' };
const chromePaths = [process.env.CHROME_PATH, 'C:/Program Files/Google/Chrome/Application/chrome.exe', 'C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe', '/usr/bin/google-chrome'];

export async function launch() {
  const dist = path.join(root, 'dist');
  if (!fs.existsSync(path.join(dist, 'index.html'))) throw new Error('Run the frontend build first');
  const server = http.createServer((request, response) => {
    const name = decodeURIComponent(new URL(request.url, 'http://local').pathname).slice(1) || 'index.html';
    const file = path.resolve(dist, name);
    if (!file.startsWith(path.resolve(dist) + path.sep) || !fs.existsSync(file) || fs.statSync(file).isDirectory()) { response.writeHead(404).end(); return; }
    response.writeHead(200, { 'content-type': types[path.extname(file)] ?? 'application/octet-stream' });
    fs.createReadStream(file).pipe(response);
  });
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  const url = `http://127.0.0.1:${server.address().port}/`;
  const profile = fs.mkdtempSync(path.join(os.tmpdir(), 'dockslate-e2e-'));
  const executable = chromePaths.find(value => value && fs.existsSync(value));
  if (!executable) throw new Error('Chrome or Edge is required (set CHROME_PATH)');
  const browser = spawn(executable, ['--headless=new', '--remote-debugging-port=0', `--user-data-dir=${profile}`, '--no-first-run', '--disable-background-timer-throttling', 'about:blank'], { stdio: 'ignore' });
  const exited = new Promise(resolve => browser.once('exit', resolve));
  let client;
  const close = async () => {
    client?.close(); browser.kill(); await exited; server.close();
    fs.rmSync(profile, { recursive: true, force: true, maxRetries: 20, retryDelay: 100 });
  };
  try {
    const portFile = path.join(profile, 'DevToolsActivePort');
    await waitFor('browser port', () => fs.existsSync(portFile) && fs.readFileSync(portFile, 'utf8').includes('\n'), 20000);
    const port = Number(fs.readFileSync(portFile, 'utf8').split('\n')[0]);
    const target = (await (await fetch(`http://127.0.0.1:${port}/json/list`)).json()).find(item => item.type === 'page');
    client = await connectDebugger(target.webSocketDebuggerUrl);
  } catch (error) { await close(); throw error; }

  const mock = fs.readFileSync(new URL('./mock-backend.js', import.meta.url), 'utf8').trim().replace(/;$/, '');
  let script;
  const page = {
    ...client, pause,
    async open({ containers = 12, images = 8, pullMs = 50, language = 'ko', width = 1280, height = 800, storage = {} } = {}) {
      if (script) await client.send('Page.removeScriptToEvaluateOnNewDocument', { identifier: script });
      const values = { 'dockslate.language': language, ...storage };
      ({ identifier: script } = await client.send('Page.addScriptToEvaluateOnNewDocument', { source: `if(location.protocol!=='about:'){if(!sessionStorage.getItem('e2e.ready')){localStorage.clear();sessionStorage.setItem('e2e.ready','1');for(const [k,v] of Object.entries(${JSON.stringify(values)}))localStorage.setItem(k,v);}\n${mock}(${JSON.stringify({ containers, images, pullMs })});}` }));
      await client.send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: false });
      await client.send('Page.navigate', { url: 'about:blank' });
      await client.send('Page.navigate', { url });
      await waitFor('app shell', () => client.evaluate(`!!document.querySelector('nav button') && !!document.querySelector('[data-page="Overview"] h1')`), 30000);
      await client.evaluate(`sessionStorage.removeItem('e2e.ready')`);
    },
    wait: (description, expression, timeout = 15000) => waitFor(description, () => client.evaluate(expression), timeout),
    async go(index, name) {
      await client.evaluate(`document.querySelectorAll('nav button')[${index}].click()`);
      await waitFor(name, () => client.evaluate(`(()=>{const e=document.querySelector('[data-page="${name}"]');return !!e&&!e.hidden&&!!e.querySelector('h1')})()`), 15000);
    },
    click: selector => client.evaluate(`(()=>{const e=[...document.querySelectorAll(${JSON.stringify(selector)})].find(e=>e.getClientRects().length&&!e.disabled);if(!e)throw new Error('No clickable '+${JSON.stringify(selector)});e.click();})()`),
    async point(selector) {
      const box = await client.evaluate(`(()=>{const e=[...document.querySelectorAll(${JSON.stringify(selector)})].find(e=>e.getClientRects().length);if(!e)throw new Error('Not visible '+${JSON.stringify(selector)});e.scrollIntoView({block:'nearest'});const r=e.getBoundingClientRect();return {x:r.x+r.width/2,y:r.y+r.height/2};})()`);
      await client.send('Input.dispatchMouseEvent', { type: 'mouseMoved', ...box });
      return box;
    },
    async press(selector) {
      const box = await page.point(selector);
      for (const type of ['mousePressed', 'mouseReleased']) await client.send('Input.dispatchMouseEvent', { type, ...box, button: 'left', clickCount: 1 });
    },
    async key(key, code = key) {
      const virtual = { Escape: 27, Tab: 9, ArrowDown: 40, ArrowRight: 39, ArrowLeft: 37, Enter: 13 }[key];
      for (const type of ['rawKeyDown', 'keyUp']) await client.send('Input.dispatchKeyEvent', { type, key, code, windowsVirtualKeyCode: virtual });
    },
  };
  return { page, close };
}
