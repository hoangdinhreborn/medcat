// Optional integration smoke in local workerd, with no remote bindings or credentials.
import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import {createRequire} from 'node:module';
import {fileURLToPath} from 'node:url';
import {buildAssets} from './build-assets.mjs';
import {digest, ORIGIN} from './protocol.mjs';

const require = createRequire(new URL('../medcat-license/package.json', import.meta.url));
const {Miniflare, convertV4MiniflareOptions} = require('miniflare');
const config = JSON.parse(await readFile(new URL('./wrangler.jsonc', import.meta.url), 'utf8'));
await buildAssets();
const dir = fileURLToPath(new URL('./', import.meta.url));
const mf = new Miniflare(convertV4MiniflareOptions({
  host: '127.0.0.1', port: 0,
  workers: [{
    name: 'medcat-remote-local-test',
    modulesRoot: dir,
    modules: [config.main, 'protocol.mjs'].map((path) => ({type: 'ESModule', path: dir + path})),
    compatibilityDate: config.compatibility_date,
    bindings: {...config.vars, RELAY_ENABLED: 'pilot-v1'},
    durableObjects: {SHARES: {className: 'RelayShare', useSQLite: true}},
    ratelimits: Object.fromEntries(config.ratelimits.map(({name, ...binding}) => [name, binding])),
    assets: {directory: dir + config.assets.directory, binding: 'ASSETS', run_worker_first: true,
      routerConfig: {has_user_worker: true}, assetConfig: {html_handling: 'none', not_found_handling: 'none'}},
  }],
}));
const id = '1'.repeat(32);
const bearer = '2'.repeat(64);
const code = '3'.repeat(64);
const execution = '43c3a9b0-7159-45cd-8ebd-6d2dd4b2e1c4';
const sync = {progress: {phase: 'running', total: 2, processed: 0, failed: 0, fileIndex: null,
  fileCount: null, execution, canRequestStart: false}, reviewToken: null, startPending: false};
const fetch = (path, {body, headers = {}} = {}) => mf.dispatchFetch(ORIGIN + path, {
  method: body === undefined ? 'GET' : 'POST',
  headers: {'CF-Connecting-IP': '203.0.113.19', ...(body === undefined ? {} : {'Content-Type': 'application/json'}), ...headers},
  body: body === undefined ? undefined : JSON.stringify(body),
});
const desktop = (action, body) => fetch(`/api/desktop/${id}/${action}`, {body, headers: {Authorization: `Bearer ${bearer}`}});
const mobile = (action, body, cookie) => fetch(`/s/${id}/api/${action}`, {body,
  headers: {...(cookie ? {Cookie: cookie} : {}), ...(body === undefined ? {} : {Origin: ORIGIN})}});
try {
  const missing = await fetch('/');
  assert.equal(missing.status, 404, await missing.text());
  const landing = await fetch(`/s/${id}/`);
  assert.equal(landing.status, 200);
  assert.match(await landing.text(), /MedCat/u);
  assert.equal((await desktop('open', {pairProof: await digest(code)})).status, 204);
  assert.equal((await desktop('sync', sync)).status, 200);
  const pair = await mobile('pair', {code});
  assert.equal(pair.status, 204);
  const cookie = pair.headers.get('Set-Cookie').split(';')[0];
  assert.equal((await mobile('status', undefined, cookie)).status, 200);
  assert.equal((await mobile('stop', {execution}, cookie)).status, 204);
  assert.deepEqual(await (await desktop('sync', sync)).json(), {paired: true, command: {kind: 'stop', execution}});
  assert.deepEqual(await (await desktop('sync', sync)).json(), {paired: true, command: null});
  assert.equal((await desktop('close', {})).status, 204);
  assert.equal((await mobile('status', undefined, cookie)).status, 401);
  console.log('Local workerd smoke passed (assets, SQLite DO transactions, alarm scheduling and rate-limit bindings)');
} finally {
  await mf.dispose();
}
