import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { setTimeout as sleep } from 'node:timers/promises';

export const repository = 'seo-gali/dockslate';
export const githubRoot = 'https://github.com/' + repository;
export const pagesRoot = 'https://seo-gali.github.io/dockslate/';
export const sha256 = bytes => createHash('sha256').update(bytes).digest('hex').toUpperCase();
export const validCommit = value => typeof value === 'string' && /^[a-f0-9]{40}$/.test(value);
const limit = 512 * 1024 * 1024;

export function verifyBytes(bytes, file) {
  assert.equal(bytes.length, file.bytes, 'Size mismatch: ' + file.file);
  assert.equal(sha256(bytes), file.sha256, 'SHA-256 mismatch: ' + file.file);
  return bytes;
}

async function collect(response, length) {
  assert(Number.isSafeInteger(length) && length > 0 && length <= limit, 'Invalid recorded download length');
  assert(response.ok && response.body, 'Download failed with HTTP ' + response.status);
  let size = 0;
  const chunks = [];
  for await (const chunk of response.body) {
    size += chunk.length;
    assert(size <= length, 'Download exceeds its recorded size');
    chunks.push(Buffer.from(chunk));
  }
  return Buffer.concat(chunks, size);
}

export function releaseGitHub({ token, request = fetch, pollMs = token ? 20000 : 120000, waitMs = 70 * 60000 }) {
  const apiRoot = 'https://api.github.com/repos/' + repository;
  const headers = { Accept: 'application/vnd.github+json', 'User-Agent': 'DockSlate-release-automation', 'X-GitHub-Api-Version': '2022-11-28' };
  if (token) headers.Authorization = 'Bearer ' + token;
  async function api(route, { method = 'GET', body, allowMissing = false } = {}) {
    const response = await request(apiRoot + route, {
      method, headers: body ? { ...headers, 'Content-Type': 'application/json' } : headers,
      body: body ? JSON.stringify(body) : undefined, signal: AbortSignal.timeout(30000),
    });
    if (allowMissing && response.status === 404) return null;
    assert(response.ok, 'GitHub ' + method + ' ' + route + ' returned HTTP ' + response.status);
    assert.notEqual(response.status, 204, 'Expected GitHub JSON response');
    return response.json();
  }

  async function wait(name, check) {
    const deadline = Date.now() + waitMs;
    do {
      const result = await check();
      if (result) return result;
      await sleep(pollMs);
    } while (Date.now() < deadline);
    throw Error('Timed out waiting for ' + name + '. Run the same command to resume.');
  }

  function workflows(names, commit) {
    assert(validCommit(commit), 'Invalid workflow commit');
    const completed = new Map();
    async function resultFor(name) {
      if (completed.has(name)) return completed.get(name);
      const list = '/actions/workflows/' + name + '/runs?branch=main&event=push&head_sha=' + commit + '&per_page=10';
      const result = await api(list, { allowMissing: true });
      const run = result?.workflow_runs.find(item => item.head_sha === commit && item.head_branch === 'main' && item.event === 'push');
      if (!run || run.status !== 'completed') return null;
      assert(Number.isSafeInteger(run.id), 'Invalid GitHub run ID');
      assert(run.conclusion === 'success', name + ' ' + run.conclusion + ': ' + githubRoot + '/actions/runs/' + run.id);
      const verified = { id: run.id, url: githubRoot + '/actions/runs/' + run.id, sourceCommit: commit, conclusion: run.conclusion };
      completed.set(name, verified);
      return verified;
    }
    return wait(names.join(', ') + ' for ' + commit, async () => {
      const runs = await Promise.all(names.map(resultFor));
      return runs.every(Boolean) ? runs : null;
    });
  }

  async function artifact(run, localArchive) {
    const list = await api('/actions/runs/' + run.id + '/artifacts?per_page=100');
    const packages = list.artifacts.filter(item => item.name === 'DockSlate-Windows-packages');
    assert.equal(packages.length, 1, 'Expected one Windows package artifact for the build run');
    const asset = packages[0];
    assert(!asset.expired && Number.isSafeInteger(asset.id) && asset.id > 0 && asset.workflow_run?.head_sha === run.sourceCommit, 'Artifact does not belong to the verified commit');
    assert(/^sha256:[a-f0-9]{64}$/.test(asset.digest), 'GitHub artifact SHA-256 is missing');
    const receipt = { file: 'windows-packages.zip', id: asset.id, bytes: asset.size_in_bytes, sha256: asset.digest.slice(7).toUpperCase() };
    const url = apiRoot + '/actions/artifacts/' + asset.id + '/zip';
    assert(Number.isSafeInteger(receipt.bytes) && receipt.bytes > 0 && receipt.bytes <= limit, 'Invalid recorded artifact length');
    if (localArchive) return { bytes: verifyBytes(localArchive(receipt), receipt), receipt: { ...receipt, url } };
    assert(token, 'Download the verified Actions artifact from ' + run.url + '/artifacts/' + asset.id + ' and rerun build with --artifact FILE.');
    const response = await request(url, { headers, signal: AbortSignal.timeout(180000) });
    return { bytes: verifyBytes(await collect(response, receipt.bytes), receipt), receipt: { ...receipt, url } };
  }

  function downloadUrl(version, file) {
    return githubRoot + '/releases/download/v' + version + '/' + encodeURIComponent(file);
  }

  async function download(url, file) {
    const response = await request(url, { signal: AbortSignal.timeout(180000) });
    return verifyBytes(await collect(response, file.bytes), file);
  }

  async function upload(release, file, bytes) {
    const url = new URL(release.upload_url.split('{')[0]);
    assert(url.origin === 'https://uploads.github.com' && url.pathname === '/repos/' + repository + '/releases/' + release.id + '/assets',
      'Invalid GitHub release upload destination');
    url.searchParams.set('name', file.file);
    const response = await request(url, {
      method: 'POST', headers: { ...headers, 'Content-Type': 'application/octet-stream' },
      redirect: 'error', body: verifyBytes(bytes, file), signal: AbortSignal.timeout(180000),
    });
    assert(response.ok, 'GitHub asset upload returned HTTP ' + response.status + ' for ' + file.file + '. Run the same command to resume.');
    return response.json();
  }

  return { api, workflows, wait, artifact, download, downloadUrl, upload, request };
}

export function sameRemoteAsset(asset, file) {
  return asset?.name === file.file && asset.size === file.bytes && asset.digest === 'sha256:' + file.sha256.toLowerCase() && asset.state === 'uploaded';
}
