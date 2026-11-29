import fs from 'node:fs';
import {createHash} from 'node:crypto';
const source='https://api.github.com/repos/seo-gali/dockslate/actions/jobs/141399160972/logs';
const result={source,originalRunId:46279803132,fixedRunId:46279959577,fixCommit:'799b2ce6e3963d2474cd22d20e4c583d9f25ecc8',lines:[]};
try {
 const response=await fetch(source,{headers:{Authorization:'Bearer '+process.env.GH_TOKEN,Accept:'application/vnd.github+json'},redirect:'manual',signal:AbortSignal.timeout(30000)});
 let downloaded=response;
 if(response.status===302){const url=new URL(response.headers.get('location'));if(url.protocol!=='https:'||!['.blob.core.windows.net','.githubusercontent.com'].some(s=>url.hostname.endsWith(s)))throw Error('Unexpected log download host');downloaded=await fetch(url,{signal:AbortSignal.timeout(30000)});}
 result.status=downloaded.status;
 if(downloaded.ok){const bytes=Buffer.from(await downloaded.arrayBuffer());if(bytes.length>10*1024*1024)throw Error('Log exceeded limit');result.sha256=createHash('sha256').update(bytes).digest('hex');result.lines=bytes.toString('utf8').split('\n').filter(l=>/panicked|os error|FAILED|runtime::removal::tests/.test(l)).slice(-26).map(l=>l.slice(0,700));}
} catch(error){result.error=error.message;}
fs.mkdirSync('.analysis',{recursive:true});fs.writeFileSync('.analysis/release021-ci-diagnostic.json',JSON.stringify(result,null,2)+'\n');
console.log(JSON.stringify(result));
