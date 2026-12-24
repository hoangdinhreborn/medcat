import assert from 'node:assert/strict';
import test from 'node:test';
import {HOME_ROOT, ORIGIN, handleHome, homeAsset} from './home-worker.mjs';
import {LEGACY_ORIGIN} from './admin-worker.mjs';
import unifiedWorker from './unified-worker.mjs';

const poison = new Proxy({}, {get() { throw new Error('unexpected binding access'); }});

function assets(map) {
  const opened = [];
  return {
    opened,
    async fetch(request) {
      const path = new URL(request.url).pathname;
      opened.push(path);
      const body = map[path];
      return body === undefined ? new Response(null, {status: 404}) : new Response(body, {status: 200, headers: {'Content-Type': 'application/octet-stream'}});
    },
  };
}

test('homepage allowlist only exposes the built HTML, hashed assets and licenses', () => {
  assert.deepEqual(homeAsset('/'), ['_home/index.html', 'text/html; charset=utf-8']);
  assert.deepEqual(homeAsset('/_home/index.html'), ['_home/index.html', 'text/html; charset=utf-8']);
  assert.deepEqual(homeAsset('/_home/assets/index-Ab_12.js'), ['_home/assets/index-Ab_12.js', 'text/javascript; charset=utf-8']);
  assert.deepEqual(homeAsset('/_home/icon.png'), ['_home/icon.png', 'image/png']);
  assert.deepEqual(homeAsset('/_home/licenses/OFL.txt'), ['_home/licenses/OFL.txt', 'text/plain; charset=utf-8']);
  for (const path of [
    '/_home/', '/_home', '/_home/../index.html', '/_home/assets/../../secret',
    '/_home/assets/', '/_home/assets/a/b.js', '/_home/index.txt', '/_home/download.exe',
    '/_home/licenses/..%2findex.html', '/_home/assets/a.svg', '/index.html', '/_home/assets/a.png',
  ]) {
    assert.equal(homeAsset(path), null, path);
  }
});

test('homepage is anonymous, never touches D1, and enforces method, query and origin', async () => {
  const bindings = {
    DB: poison,
    MEDCAT_ADMIN_ACCESS: poison,
    MEDCAT_LICENSE_SECRET: poison,
    ASSETS: assets({'/_home/index.html': '<!doctype html><title>MedCat</title>', '/_home/icon.png': 'png'}),
  };
  const get = path => unifiedWorker.fetch(new Request(ORIGIN + path), bindings);
  const page = await get('/');
  assert.equal(page.status, 200);
  assert.match(page.headers.get('Content-Type'), /text\/html/);
  assert.equal(page.headers.get('Cache-Control'), 'no-cache');
  assert.equal(page.headers.get('Referrer-Policy'), 'no-referrer');
  assert.equal(page.headers.get('X-Content-Type-Options'), 'nosniff');
  assert.match(page.headers.get('Content-Security-Policy'), /script-src 'self' 'unsafe-inline'/);

  const icon = await get('/_home/icon.png');
  assert.equal(icon.status, 200);
  assert.equal(icon.headers.get('Content-Type'), 'image/png');
  assert.match(icon.headers.get('Cache-Control'), /public, max-age=300/);
  assert.equal(await icon.text(), 'png');

  const head = await unifiedWorker.fetch(new Request(ORIGIN + '/', {method: 'HEAD'}), bindings);
  assert.equal(head.status, 200);
  assert.equal(await head.text(), '');

  assert.equal((await unifiedWorker.fetch(new Request(ORIGIN + '/', {method: 'POST'}), bindings)).status, 405);
  assert.equal((await get('/?x=1')).status, 404);
  assert.equal((await get('/_home/missing.js')).status, 404);
  assert.equal((await get('/_home/assets/sub/hidden.css')).status, 404);
  assert.equal((await get('/_home/assets/missing.css')).status, 404);
  assert.equal((await unifiedWorker.fetch(new Request(LEGACY_ORIGIN + '/'), bindings)).status, 404);
  assert.equal((await unifiedWorker.fetch(new Request('https://other.example.test/'), bindings)).status, 404);
  assert.deepEqual(bindings.ASSETS.opened, ['/_home/index.html', '/_home/icon.png', '/_home/index.html', '/_home/assets/missing.css']);
});

test('homepage rejects unresolvable assets without leaking the binding error', async () => {
  const failing = {async fetch() { throw new Error('binding failure'); }};
  const response = await unifiedWorker.fetch(new Request(ORIGIN + '/'), {ASSETS: failing});
  assert.equal(response.status, 503);
  assert.equal(response.headers.get('Cache-Control'), 'no-store');
  const missing = await handleHome(new Request(ORIGIN + '/_home/icon.png'), {ASSETS: assets({})});
  assert.equal(missing.status, 404);
});
