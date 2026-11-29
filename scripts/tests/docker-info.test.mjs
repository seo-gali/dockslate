import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import http from 'node:http';
import {createHash} from 'node:crypto';
import {spawn} from 'node:child_process';
import test from 'node:test';

const nativeRoot=path.resolve('src-tauri/target/windows-docker');
const executable=path.join(nativeRoot,'docker.exe');
const manifestFile=path.join(nativeRoot,'manifest.json');
const available=process.platform==='win32'&&fs.existsSync(manifestFile)&&fs.existsSync(executable);

test('bundled Docker CLI info preserves server errors even when its process exits successfully', {skip:!available,timeout:30000}, async()=>{
  const manifest=JSON.parse(fs.readFileSync(manifestFile,'utf8'));
  const entry=manifest.files.find(file=>file.file==='docker.exe');
  assert(entry);
  const bytes=fs.readFileSync(executable);
  assert.equal(bytes.length,entry.bytes);
  assert.equal(createHash('sha256').update(bytes).digest('hex'),entry.sha256);
  const analysis=path.resolve('.analysis');fs.mkdirSync(analysis,{recursive:true});
  const profile=fs.mkdtempSync(path.join(analysis,'docker-info-fixture-'));
  const requests=[];
  let fail=false;
  const info={ID:'fixture-source-engine',OSType:'linux',OperatingSystem:'Docker Desktop',Name:'docker-desktop',ServerVersion:'29.8.2',Plugins:{Volume:['local'],Network:['bridge']},Warnings:[]};
  const server=http.createServer((request,response)=>{
    requests.push({method:request.method,path:request.url});
    response.setHeader('API-Version','1.55');response.setHeader('OSType','linux');
    if(request.url==='/_ping'){response.end('OK');return;}
    response.setHeader('Content-Type','application/json');
    if(/^\/(v[\d.]+\/)?info$/.test(request.url)){
      response.statusCode=fail?500:200;
      response.end(JSON.stringify(fail?{message:'fixture backend unavailable example-private-value'}:info));
    }else{response.statusCode=404;response.end('{}');}
  });
  await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
  const env={...process.env,DOCKER_CONFIG:profile,NO_PROXY:'127.0.0.1'};
  for(const key of ['DOCKER_HOST','DOCKER_CONTEXT','DOCKER_TLS','DOCKER_TLS_VERIFY','DOCKER_CERT_PATH','DOCKER_API_VERSION','DOCKER_CUSTOM_HEADERS','HTTP_PROXY','HTTPS_PROXY','ALL_PROXY'])delete env[key];
  const cli=()=>new Promise((resolve,reject)=>{
    const child=spawn(executable,['--host','tcp://127.0.0.1:'+server.address().port,'info','--format','{{json .}}'],{env,windowsHide:true,stdio:['ignore','pipe','pipe']});
    let stdout='',stderr='';
    const timer=setTimeout(()=>{child.kill();reject(Error('Docker info fixture deadline exceeded'));},10000);
    child.on('error',error=>{clearTimeout(timer);reject(error);});
    child.stdout.on('data',chunk=>{stdout+=chunk;if(stdout.length>1000000)child.kill();});
    child.stderr.on('data',chunk=>{stderr+=chunk;if(stderr.length>1000000)child.kill();});
    child.on('close',code=>{clearTimeout(timer);resolve({code,stdout,stderr});});
  });
  try{
    const success=await cli();assert.equal(success.code,0,success.stderr);
    const value=JSON.parse(success.stdout);assert.equal(value.ID,info.ID);assert.equal(value.OSType,'linux');assert(!value.ServerErrors?.length);
    fail=true;
    const failure=await cli();
    if(failure.code===0){const value=JSON.parse(failure.stdout);assert.equal(value.ID,'');assert.equal(value.OSType,'');assert(value.ServerErrors.some(message=>message.includes('fixture backend unavailable')));}
    else assert.match(failure.stderr,/fixture backend unavailable/);
    assert(requests.length>=4);
    assert(requests.every(request=>['GET','HEAD'].includes(request.method)&&/^\/(?:_ping|(?:v[\d.]+\/)?info)$/.test(request.path)));
  }finally{
    server.closeAllConnections();await new Promise(resolve=>server.close(resolve));
    assert.equal(path.dirname(profile),analysis);assert(!fs.lstatSync(profile).isSymbolicLink());fs.rmSync(profile,{recursive:true});
  }
});
