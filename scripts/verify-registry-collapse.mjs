import fs from 'node:fs';
import { connectNative, waitFor as poll } from './native-verification.mjs';

const [portFile] = process.argv.slice(2);
if (process.platform !== 'win32' || !portFile) throw new Error('Provide the real Windows DockSlate WebView2 port file');
const client = await connectNative(portFile);
const { evaluate, calls, close } = client;
const requireFact = (value, message) => { if (!value) throw new Error(message); };
const waitFor = (description, query, timeout = 120000) => poll(description, query, timeout);
const activePage = 'main [data-page]:not([hidden])';
const serialCalls = values => values.map(({ command, observedAt, finishedAt, durationMs, failed, responseReadError }) => ({ command, observedAt, finishedAt, durationMs, failed: failed || undefined, responseReadError }));
const nav = async name => {
  await evaluate(`(() => { window.getSelection()?.removeAllRanges(); const button=[...document.querySelectorAll('nav button')].find(item=>item.textContent.trim()===${JSON.stringify(name)}); if(!button || button.disabled) throw new Error('Navigation unavailable'); button.click(); })()`);
  await waitFor(`active ${name}`, () => evaluate(`document.querySelector('${activePage}')?.getAttribute('data-page')===${JSON.stringify(name)}`));
};
const clickText = async (scope, text) => {
  await evaluate(`(() => { const button=[...document.querySelectorAll(${JSON.stringify(`${scope} button`)})].find(item=>item.textContent.trim()===${JSON.stringify(text)}); if(!button || button.disabled) throw new Error('Control unavailable: '+${JSON.stringify(text)}); button.click(); })()`);
};

try {
 await nav('Images');
 if(await evaluate("document.querySelector('#registry-search-body').hidden")) await clickText('.registry-search-panel','펼치기');
 const before=await evaluate("({term:document.querySelector('#registry-search').value,rows:[...document.querySelectorAll('.registry-search-panel tbody tr')].map(r=>r.textContent),height:document.querySelector('.registry-search-panel').getBoundingClientRect().height})");
 requireFact(before.rows.length>0,'Actual Hub results required');const start=calls.length;
 await clickText('.registry-search-panel','접기');
 const collapsed=await evaluate("({hidden:document.querySelector('#registry-search-body').hidden,height:document.querySelector('.registry-search-panel').getBoundingClientRect().height})");
 await nav('Overview');await nav('Images');await clickText('.registry-search-panel','펼치기');
 const after=await evaluate("({term:document.querySelector('#registry-search').value,rows:[...document.querySelectorAll('.registry-search-panel tbody tr')].map(r=>r.textContent)})");
 requireFact(collapsed.hidden && collapsed.height<before.height && before.term===after.term && JSON.stringify(before.rows)===JSON.stringify(after.rows) && calls.length===start,'Collapse did not preserve actual results or caused a backend read');
 fs.writeFileSync('docs/results/registry-collapse-e2e.json',JSON.stringify({completed:true,before,collapsed,after,backendCalls:serialCalls(calls.slice(start)),mockData:false,observedAt:new Date().toISOString()},null,2));
 console.log('Actual populated Hub search collapses, preserves results and does not read the backend.');
}finally{close();}
