import assert from 'node:assert/strict';
import fs from 'node:fs';
import { launch } from './e2e/harness.mjs';

const { page, close } = await launch();
const results = [];
const only = process.argv[2];
const pages = ['Overview', 'Containers', 'Images', 'Resources', 'Builds', 'Disk Manager', 'Settings'];
const counts = () => page.evaluate('window.__e2e.counts()');
const count = command => page.evaluate(`window.__e2e.count(${JSON.stringify(command)})`);
const openDetail = async () => { await page.press('.container-table .name-button'); await page.wait('detail dialog', `!!document.querySelector('.container-dialog')?.getClientRects().length`); await page.pause(250); };
const closeDetail = async () => { await page.click('.detail-heading button'); await page.wait('detail closed', `!document.querySelector('.container-dialog')`); };
const tab = name => page.evaluate(`(()=>{const b=[...document.querySelectorAll('.detail-tabs button')].find(b=>b.textContent.trim()===${JSON.stringify(name)});b.click();})()`);
const metric = async name => { await page.send('Performance.enable'); await page.send('HeapProfiler.collectGarbage'); return (await page.send('Performance.getMetrics')).metrics.find(item => item.name === name).value; };

async function scenario(name, run) {
  if (only && !name.includes(only)) return;
  const before = page.exceptions.length;
  const started = Date.now();
  try {
    const evidence = await run();
    assert.deepEqual(page.exceptions.slice(before), [], 'uncaught exceptions');
    results.push({ name, passed: true, ms: Date.now() - started, evidence });
    console.log('PASS', name, evidence ? JSON.stringify(evidence) : '');
  } catch (error) {
    results.push({ name, passed: false, ms: Date.now() - started, error: error.message });
    console.log('FAIL', name, '-', error.message.split('\n').slice(0, 6).join(' | '));
  }
}

try {
  await scenario('every page renders in both languages without unmocked commands', async () => {
    for (const language of ['ko', 'en']) {
      await page.open({ language });
      for (let index = 0; index < pages.length; index++) await page.go(index, pages[index]);
      assert.deepEqual(await page.evaluate('window.__e2e.state.unknown'), []);
    }
  });

  await scenario('English UI has no Korean text or accessible names', async () => {
    await page.open({ language: 'en' });
    const leaks = [];
    for (let index = 0; index < pages.length; index++) {
      await page.go(index, pages[index]);
      await page.pause(300);
      leaks.push(...await page.evaluate(`(()=>{const out=[];const root=document.querySelector('[data-page="${pages[index]}"]');for(const e of [root,...root.querySelectorAll('*')]){for(const a of ['aria-label','data-tooltip','placeholder','title'])if(/[가-힣]/.test(e.getAttribute(a)??''))out.push(e.getAttribute(a));for(const n of e.childNodes)if(n.nodeType===3&&/[가-힣]/.test(n.textContent)&&!e.closest('select'))out.push(n.textContent.trim());}return [...new Set(out)];})()`));
    }
    assert.deepEqual(leaks, []);
  });

  await scenario('tooltip disappears with the element it describes', async () => {
    await page.open();
    await page.go(1, 'Containers');
    await openDetail();
    await page.point('.detail-heading button');
    await page.wait('tooltip', `!!document.querySelector('[role="tooltip"]')?.getClientRects().length`);
    await page.press('.detail-heading button');
    await page.wait('detail closed', `!document.querySelector('.container-dialog')`);
    await page.pause(200);
    assert.equal(await page.evaluate(`!!document.querySelector('[role="tooltip"]')?.getClientRects().length`), false, 'tooltip left on screen');
  });

  await scenario('row menu follows its button on scroll and closes on Escape and outside press', async () => {
    await page.open({ containers: 60, height: 600 });
    await page.go(1, 'Containers');
    const visible = `!!document.querySelector('[role="menu"]')?.getClientRects().length`;
    const gap = () => page.evaluate(`(()=>{const m=document.querySelector('[role="menu"]:popover-open');if(!m)return null;const b=document.querySelector('.row-menu > button[aria-expanded="true"]').getBoundingClientRect(),r=m.getBoundingClientRect();return Math.min(Math.abs(r.top-b.bottom),Math.abs(b.top-r.bottom));})()`);
    await page.press('.row-menu > button');
    await page.wait('menu', visible);
    await page.pause(300);
    await page.evaluate(`(()=>{for(const e of document.querySelectorAll('.main-content,.container-list .table-wrap'))e.scrollTop+=40;})()`);
    await page.pause(300);
    const distance = await gap();
    assert.ok(distance === null || distance <= 2, `menu detached by ${distance}px`);
    await page.key('Escape');
    await page.wait('escape closes menu', `!(${visible})`);
    await page.press('.row-menu > button');
    await page.wait('menu', visible);
    await page.press('.page-header h1');
    await page.wait('outside press closes menu', `!(${visible})`);
    await page.press('.row-menu > button');
    await page.wait('menu reopens', visible);
    await page.key('ArrowDown');
    await page.press('.row-menu > button[aria-expanded="true"]');
    await page.wait('trigger toggles closed', `!(${visible})`);
  });

  await scenario('Escape closes only the topmost layer and focus returns', async () => {
    await page.open();
    await page.go(1, 'Containers');
    await openDetail();
    await page.click('.detail-actions button:last-child');
    await page.wait('confirm', `!!document.querySelector('[aria-labelledby="confirm-title"]')`);
    await page.wait('preview ready', `!document.querySelector('.acknowledgement input').disabled`);
    assert.equal((await counts()).tokens, 1);
    await page.key('Escape');
    await page.wait('confirm closed', `!document.querySelector('[aria-labelledby="confirm-title"]')`);
    assert.equal(await page.evaluate(`!!document.querySelector('.container-dialog')`), true, 'detail closed with the confirm dialog');
    await page.wait('token discarded', `window.__e2e.counts().tokens===0`);
    await page.key('Escape');
    await page.wait('detail closed', `!document.querySelector('.container-dialog')`);
    assert.equal(await page.evaluate(`document.activeElement?.classList.contains('name-button')`), true, 'focus was not restored');
  });

  await scenario('modal keeps keyboard focus inside and page inert', async () => {
    await page.open();
    await page.go(1, 'Containers');
    await openDetail();
    for (let index = 0; index < 30; index++) {
      await page.key('Tab');
      assert.ok(await page.evaluate(`!document.activeElement || document.activeElement===document.body || !!document.activeElement.closest('[role="dialog"],dialog')`), 'focus escaped the dialog');
    }
    await closeDetail();
  });

  await scenario('200 detail open and close cycles leak no listeners, streams, terminals or DOM', async () => {
    await page.open();
    await page.go(1, 'Containers');
    const cycle = async () => {
      await openDetail();
      await tab('로그');
      await page.wait('log line', `document.querySelector('.logs')?.textContent.includes('first line')`);
      await tab('터미널');
      await page.wait('terminal button', `!!document.querySelector('.terminal-panel .button.primary:not(:disabled)')`);
      await page.click('.terminal-panel .button.primary');
      await page.wait('session', `window.__e2e.counts().terminals===1`);
      await closeDetail();
    };
    for (let index = 0; index < 5; index++) await cycle();
    await page.pause(500);
    const before = { ...await counts(), nodes: await metric('Nodes'), js: await metric('JSEventListeners'), heap: await metric('JSHeapUsedSize') };
    for (let index = 0; index < 200; index++) await cycle();
    await page.pause(500);
    const after = { ...await counts(), nodes: await metric('Nodes'), js: await metric('JSEventListeners'), heap: await metric('JSHeapUsedSize') };
    assert.equal(after.streams, 0, 'log streams left open');
    assert.equal(after.terminals, 0, 'terminal sessions left open');
    assert.equal(after.listeners, before.listeners, 'tauri listeners grew');
    assert.ok(after.js <= before.js + 20, `DOM listeners grew ${before.js} -> ${after.js}`);
    assert.ok(after.nodes <= before.nodes * 1.2 + 200, `DOM nodes grew ${before.nodes} -> ${after.nodes}`);
    assert.ok(after.heap <= before.heap + 8e6, `heap grew ${before.heap} -> ${after.heap}`);
    return { before, after };
  });

  await scenario('5000 containers stay responsive', async () => {
    await page.open({ containers: 5000, images: 500 });
    const started = Date.now();
    await page.go(1, 'Containers');
    await page.wait('rows', `document.querySelectorAll('.container-table tbody tr[data-container-id]').length>0`, 30000);
    const firstRender = Date.now() - started;
    const typing = await page.evaluate(`(async()=>{const input=document.querySelector('[data-page="Containers"] input[type=search]');const set=Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set;let worst=0;for(const value of ['s','se','ser','service-4','service-49','service-499','service-4999']){const start=performance.now();set.call(input,value);input.dispatchEvent(new Event('input',{bubbles:true}));await new Promise(r=>requestAnimationFrame(()=>setTimeout(r)));worst=Math.max(worst,performance.now()-start);}return worst;})()`);
    await page.wait('one match', `document.querySelectorAll('.container-table tbody tr[data-container-id]').length===1`);
    const metricsCalls = await count('containers_metrics');
    assert.ok(firstRender < 3000, `first render ${firstRender}ms`);
    assert.ok(typing < 250, `slowest keystroke ${typing}ms`);
    return { firstRenderMs: firstRender, slowestKeystrokeMs: Math.round(typing), metricsCalls };
  });

  await scenario('1000 engine events are coalesced', async () => {
    await page.open({ containers: 100 });
    await page.wait('subscribed', `window.__e2e.counts().events===1`);
    await page.pause(1500);
    const before = await count('docker_events_snapshot');
    await page.evaluate(`(async()=>{const id=[...window.__e2e.state.events][0];for(let i=0;i<1000;i++){window.__e2e.emit('docker-engine-events',{streamId:id,state:'changed',mask:1<<(i%5)});if(i%50===0)await new Promise(r=>setTimeout(r,20));}})()`);
    await page.pause(1500);
    const requests = await count('docker_events_snapshot') - before;
    assert.ok(requests >= 1 && requests <= 6, `${requests} snapshot requests`);
    assert.equal((await counts()).events, 1);
    return { events: 1000, snapshotRequests: requests };
  });

  await scenario('rapid repeated clicks send one container action', async () => {
    await page.open();
    await page.go(1, 'Containers');
    await page.evaluate(`window.__e2e.state.delay.container_action=300`);
    await page.evaluate(`(()=>{const b=document.querySelector('.container-table tbody tr[data-container-id] .cell-actions .icon-button');for(let i=0;i<20;i++)b.click();})()`);
    await page.pause(800);
    assert.equal(await count('container_action'), 1);
  });

  await scenario('failing backend commands show an error and recover', async () => {
    await page.open();
    await page.go(1, 'Containers');
    await page.evaluate(`window.__e2e.state.fail.add('container_action')`);
    await page.click('.container-table tbody tr[data-container-id] .cell-actions .icon-button');
    await page.wait('error banner', `!!document.querySelector('[data-page="Containers"] [role="alert"]')`);
    await page.evaluate(`(()=>{window.__e2e.state.fail.clear();for(const c of ['containers_list','container_logs_start','container_inspect','terminal_open','images_list'])window.__e2e.state.fail.add(c);})()`);
    await page.click('.container-table .name-button');
    await page.wait('detail dialog', `!!document.querySelector('.container-dialog')`);
    for (const name of ['로그', '터미널', '상세 JSON', '파일', '프로세스', '바뀐 파일']) { await tab(name); await page.pause(100); }
    await closeDetail();
    await page.click('.app-topbar button[data-refresh]');
    await page.wait('list error', `!!document.querySelector('[data-page="Containers"] [role="alert"]')`);
    await page.evaluate(`window.__e2e.state.fail.clear()`);
    await page.click('.app-topbar button[data-refresh]');
    await page.wait('recovered', `!document.querySelector('[data-page="Containers"] .notice.error')`);
    assert.deepEqual(await counts().then(value => [value.streams, value.terminals]), [0, 0]);
  });

  await scenario('log flood stays bounded', async () => {
    await page.open();
    await page.go(1, 'Containers');
    await openDetail();
    await tab('로그');
    await page.wait('stream', `window.__e2e.counts().streams===1`);
    const elapsed = await page.evaluate(`(async()=>{const id=[...window.__e2e.state.streams][0];const container=window.__e2e.state.containers[0].id;const start=performance.now();for(let i=1;i<=3000;i++){window.__e2e.emit('container-log-stream',{streamId:id,id:container,state:'streaming',content:'line '+i+' '+'x'.repeat(200)+'\\n',reset:false,truncated:false,sequence:i});if(i%100===0)await new Promise(r=>requestAnimationFrame(r));}await new Promise(r=>setTimeout(r,200));return performance.now()-start;})()`);
    const lines = await page.evaluate(`document.querySelector('.logs').textContent.split('\\n').filter(Boolean).length`);
    assert.ok(lines <= 300, `${lines} lines retained`);
    assert.ok(await page.evaluate(`document.querySelector('.logs').textContent.includes('line 3000')`));
    await closeDetail();
    return { lines, ms: Math.round(elapsed) };
  });

  await scenario('image pull progress and Docker Hub search', async () => {
    await page.open({ language: 'en', pullMs: 300 });
    await page.go(2, 'Images');
    await page.evaluate(`[...document.querySelectorAll('[data-page="Images"] [role="tab"]')][1].click()`);
    await page.evaluate(`(()=>{const i=document.querySelector('#registry-search');Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set.call(i,'nginx');i.dispatchEvent(new Event('input',{bubbles:true}));i.form.requestSubmit();})()`);
    await page.wait('results', `document.querySelectorAll('.registry-search-panel tbody tr').length===25`);
    await page.click('.registry-search-panel tbody button');
    await page.click('.pull-form button[type=submit]');
    await page.wait('pull dialog', `!!document.querySelector('.image-pull-dialog')`);
    await page.wait('pull done', `!document.querySelector('.image-pull-dialog footer button').disabled`);
    await page.key('Escape');
    await page.wait('pull dialog closed', `!document.querySelector('.image-pull-dialog')`);
  });

  await scenario('a published port reaches other devices only after it is allowed', async () => {
    await page.open();
    await page.evaluate(`(()=>{const s=window.__e2e.state;const c=s.containers[0];c.publishedPorts=[{privatePort:80,publicPort:8080,protocol:'tcp',ip:'0.0.0.0'}];s.hostPorts.ports=[{container:c.name,containerId:c.id,guestAddress:'0.0.0.0',port:8080,containerPort:80,protocol:'tcp',state:'notAllowed',bindings:[],loopbackListening:true}];})()`);
    await page.go(6, 'Settings');
    await page.evaluate(`[...document.querySelectorAll('[data-page="Settings"] [role="tab"]')].find(b=>b.textContent.trim()==='Windows 포트').click()`);
    const table = `document.querySelector('.host-port-table')`;
    const button = label => `[...(${table}?.querySelectorAll('button')??[])].find(b=>b.textContent.trim()===${JSON.stringify(label)})`;
    const confirm = async () => {
      await page.wait('confirm', `!!document.querySelector('.acknowledgement input')`);
      await page.click('.acknowledgement input');
      await page.evaluate(`[...document.querySelector('[aria-labelledby="confirm-title"]').querySelectorAll('button')].pop().click()`);
      await page.wait('closed', `!document.querySelector('[aria-labelledby="confirm-title"]')`);
    };
    await page.wait('allow button', `!!${button('다른 기기 허용')}`, 5000);
    assert.equal(await page.evaluate(`${table}.textContent.includes('192.168.0.10')`), false);
    await page.evaluate(`${button('다른 기기 허용')}.click()`);
    await confirm();
    await page.wait('remote address', `${table}.textContent.includes('192.168.0.10:8080')`);
    await page.evaluate(`${button('허용 해제')}.click()`);
    await confirm();
    await page.wait('blocked again', `!!${button('다른 기기 허용')}&&!${table}.textContent.includes('192.168.0.10')`);
  });

  await scenario('layout has no horizontal overflow at the minimum window', async () => {
    const overflow = [];
    for (const language of ['ko', 'en']) {
      await page.open({ language, width: 900, height: 620 });
      for (let index = 0; index < pages.length; index++) {
        await page.go(index, pages[index]);
        await page.pause(200);
        const value = await page.evaluate(`(()=>{const m=document.querySelector('.main-content');return m.scrollWidth-m.clientWidth;})()`);
        if (value > 1) overflow.push(`${language} ${pages[index]} +${value}px`);
        const hidden = await page.evaluate(`[...document.querySelectorAll('.table-wrap td.cell-actions button')].filter(b=>b.getClientRects().length).filter(b=>{const r=b.getBoundingClientRect(),w=b.closest('.table-wrap').getBoundingClientRect();return r.left<w.left-1||r.right>w.right+1;}).length`);
        if (hidden) overflow.push(`${language} ${pages[index]} ${hidden} row actions off screen`);
      }
    }
    assert.deepEqual(overflow, []);
  });
} finally {
  await close();
  fs.mkdirSync('.analysis', { recursive: true });
  fs.writeFileSync('.analysis/e2e-ui.json', JSON.stringify({ observedAt: new Date().toISOString(), mockedBackend: true, results }, null, 2));
}
const failed = results.filter(item => !item.passed).length;
console.log(`${results.length - failed}/${results.length} passed`);
process.exitCode = failed ? 1 : 0;
