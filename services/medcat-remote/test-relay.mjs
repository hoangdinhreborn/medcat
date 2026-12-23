import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import test from 'node:test';
import {buildAssets, FILES} from './build-assets.mjs';
import {digest, EIGHT_HOURS, FRESH_MS, GRANT_MS, ORIGIN, TWO_HOURS} from './protocol.mjs';
import worker, {RelayShare} from './worker.mjs';

const A = '1'.repeat(32);
const B = '2'.repeat(32);
const DESKTOP = '3'.repeat(64);
const CODE = '4'.repeat(64);
const WRONG = '5'.repeat(64);
const EXEC = '43c3a9b0-7159-45cd-8ebd-6d2dd4b2e1c4';
const EXEC2 = 'ee0b5660-2554-4d92-955b-78086d306a45';
const REV = '6'.repeat(32);
const REV2 = '7'.repeat(32);
const desktop = (action, id = A) => `/api/desktop/${id}/${action}`;
const browser = (action, id = A) => `/s/${id}/api/${action}`;

class FakeStorage {
  values = new Map();
  deadline = null;
  next = Promise.resolve();
  fail = false;

  transaction(callback) {
    const result = this.next.then(async () => {
      const values = structuredClone(this.values);
      let deadline = this.deadline;
      const answer = await callback({
        get: async (key) => values.get(key),
        put: async (key, value) => values.set(key, value),
        delete: async (key) => values.delete(key),
        setAlarm: async (at) => { deadline = at; },
        deleteAlarm: async () => { deadline = null; },
      });
      if (this.fail) {
        this.fail = false;
        throw new Error('Synthetic commit failure');
      }
      this.values = values;
      this.deadline = deadline;
      return answer;
    });
    this.next = result.catch(() => {});
    return result;
  }

  get record() { return Array.from(this.values.values())[0]; }
}

function setup(t, hours = '2') {
  let now = 1_800_000_000_000;
  t.mock.method(Date, 'now', () => now);
  const objects = new Map();
  const limiter = () => ({calls: [], accept: true, async limit({key}) {
    this.calls.push(key);
    return {success: this.accept};
  }});
  const env = {
    RELAY_ENABLED: 'pilot-v1', RELAY_SESSION_HOURS: hours,
    REGISTER_LIMITER: limiter(), REGISTER_BUDGET: limiter(), API_LIMITER: limiter(),
    SHARES: {
      idFromName: (name) => ({name, equals: (id) => name === id.name}),
      get(id) {
        if (!objects.has(id.name)) {
          const storage = new FakeStorage();
          objects.set(id.name, {storage, object: new RelayShare({id, storage}, env)});
        }
        const {object} = objects.get(id.name);
        return {fetch: object.fetch.bind(object)};
      },
    },
    ASSETS: {async fetch(request) {
      assert.deepEqual([...request.headers], []);
      return new Response(new URL(request.url).pathname, {headers: {'Cache-Control': 'public', 'Access-Control-Allow-Origin': '*'}});
    }},
  };
  const fetch = (path, {body, method, auth, cookie, origin, headers, raw, ip = '203.0.113.22', base = ORIGIN} = {}) => {
    const h = new Headers(headers);
    if (ip) h.set('CF-Connecting-IP', ip);
    if (auth) h.set('Authorization', `Bearer ${auth}`);
    if (cookie) h.set('Cookie', cookie);
    if (origin) h.set('Origin', origin);
    if (body !== undefined && !h.has('Content-Type')) h.set('Content-Type', 'application/json');
    return worker.fetch(new Request(base + path, {
      method: method ?? (body !== undefined || raw !== undefined ? 'POST' : 'GET'), headers: h,
      ...(raw instanceof ReadableStream ? {duplex: 'half'} : {}), body: raw ?? (body !== undefined ? JSON.stringify(body) : undefined),
    }), env);
  };
  const send = (action, body, {id = A, auth = DESKTOP} = {}) => fetch(desktop(action, id), {body, auth});
  const open = async (id = A, auth = DESKTOP, code = CODE) => send('open', {pairProof: await digest(code)}, {id, auth});
  const pair = (id = A, code = CODE) => fetch(browser('pair', id), {body: {code}, origin: ORIGIN});
  const status = (cookie, id = A) => fetch(browser('status', id), {cookie});
  const control = (action, body, cookie, id = A) => fetch(browser(action, id), {body, cookie, origin: ORIGIN});
  const object = (id = A) => objects.get(id);
  const advance = (ms) => { now += ms; };
  return {env, fetch, send, open, pair, status, control, object, advance};
}

const progress = (overrides = {}) => ({
  phase: 'running', total: 10, processed: 2, failed: 1, fileIndex: 1, fileCount: 2,
  execution: EXEC, canRequestStart: false, ...overrides,
});
const sync = (p = progress(), reviewToken = null, startPending = false) => ({progress: p, reviewToken, startPending});
const review = progress({phase: 'review', execution: null, canRequestStart: true});
const cookieOf = (res) => res.headers.get('Set-Cookie').split(';')[0];

async function connected(h, body = sync()) {
  assert.equal((await h.open()).status, 204);
  assert.equal((await h.send('sync', body)).status, 200);
  const res = await h.pair();
  assert.equal(res.status, 204);
  return cookieOf(res);
}

test('closed-by-default origin and route allowlist; no direct asset bypass', async (t) => {
  const h = setup(t);
  for (const path of ['/', '/debug', '/index.html', '/api/status', `/s/${A}`, `/s/${A}/?x=1`, `/s/${A.toUpperCase()}a/`, '/files/a', `/api/desktop/${A}/status`]) {
    assert.equal((await h.fetch(path)).status, 404, path);
  }
  for (const base of ['http://remote.maintaindev.id.vn', 'https://remote.maintaindev.id.vn.evil.test', 'https://debug.workers.dev']) {
    assert.equal((await h.fetch(`/s/${A}/`, {base})).status, 404);
  }
  const page = await h.fetch(`/s/${A}/`, {cookie: 'ignored=example', headers: {Range: 'bytes=0-1'}});
  assert.equal(page.status, 200);
  assert.equal(await page.text(), '/index.html');
  assert.match(page.headers.get('Content-Security-Policy'), /frame-ancestors 'none'/u);
  assert.equal(page.headers.get('Access-Control-Allow-Origin'), null);
  assert.match(page.headers.get('Cache-Control'), /no-store/u);
  assert.equal(page.headers.get('Referrer-Policy'), 'no-referrer');
  assert.equal((await h.fetch('/style.css')).headers.get('Content-Type'), 'text/css; charset=utf-8');
  assert.equal(await (await h.fetch('/app.js', {method: 'HEAD'})).text(), '');
  assert.equal((await h.fetch(browser('pair'), {method: 'OPTIONS'})).status, 405);
  h.env.RELAY_ENABLED = 'off';
  assert.equal((await h.open()).status, 404);
  assert.equal((await h.fetch(`/s/${A}/`)).status, 404);
  h.env.RELAY_ENABLED = 'pilot-v1';
  delete h.env.REGISTER_BUDGET;
  assert.equal((await h.open()).status, 404);
});

test('all release assets are copied byte-for-byte from the existing UI', async () => {
  await buildAssets();
  for (const file of FILES) {
    assert.deepEqual(await readFile(new URL(`./.assets/${file}`, import.meta.url)),
      await readFile(new URL(`../../apps/tong-hop/src-tauri/src/mobile_remote_web/${file}`, import.meta.url)));
  }
});

test('one-use pairing, hash-only storage, scoped cookies and separate named objects', async (t) => {
  const h = setup(t);
  assert.equal((await h.open(A)).status, 204);
  assert.equal((await h.open(A)).status, 409);
  assert.equal((await h.open(A, WRONG)).status, 401);
  assert.equal((await h.open(B, WRONG, WRONG)).status, 204);
  assert.equal((await h.pair(B, CODE)).status, 401);
  assert.equal((await h.pair()).status, 503);
  assert.equal(h.object().storage.record.pairProof, await digest(CODE));
  await h.send('sync', sync());
  h.advance(FRESH_MS);
  assert.equal((await h.pair()).status, 503);
  await h.send('sync', sync());
  const raced = await Promise.all([h.pair(), h.pair()]);
  assert.deepEqual(raced.map((res) => res.status).sort(), [204, 401]);
  const paired = raced.find((res) => res.status === 204);
  assert.equal(paired.headers.get('X-Relay-Lifetime-Ms'), null);
  assert.match(paired.headers.get('Set-Cookie'), new RegExp(`^__Host-MedCatRemote-${A}=[a-f0-9]{64}; Path=/; Max-Age=7190; HttpOnly; Secure; SameSite=Strict$`, 'u'));
  const cookie = cookieOf(paired);
  const token = cookie.split('=')[1];
  const record = h.object().storage.record;
  assert.equal(record.desktop, await digest(DESKTOP));
  assert.equal(record.browser, await digest(token));
  assert.equal(record.pairProof, null);
  for (const raw of [DESKTOP, CODE, token]) assert.ok(!JSON.stringify(record).includes(raw));
  await h.send('sync', sync());
  assert.deepEqual(await (await h.status(cookie)).json(), {paired: true, pendingApproval: false, progress: progress(), startPending: false});
  assert.equal((await h.status(cookie, B)).status, 401);
  assert.equal((await h.status(cookie.replace(A, B), B)).status, 401);
  assert.equal((await h.status(`${cookie}; ${cookie}`)).status, 401);
  assert.equal((await h.send('close', {}, {id: B})).status, 401);
});

test('rejects wrong origin, encoding, methods, malformed and over-limit input before creating objects', async (t) => {
  const h = setup(t);
  const pairProof = await digest(CODE);
  assert.equal((await h.fetch(desktop('open'), {body: {pairProof}, auth: DESKTOP, origin: ORIGIN})).status, 403);
  assert.equal((await h.fetch(desktop('open'), {body: {pairProof}, auth: DESKTOP, ip: null})).status, 503);
  assert.equal((await h.fetch(desktop('open'), {body: {pairProof}, auth: 'A'.repeat(64)})).status, 401);
  for (const raw of [`{"pairProof":"${pairProof}","\\u0070airProof":"${pairProof}"}`, `{"pairProof":"${pairProof}","pairProof":"${pairProof}"}`, '{', '[]', 'null']) {
    assert.equal((await h.fetch(desktop('open'), {raw, auth: DESKTOP, headers: {'Content-Type': 'application/json'}})).status, 400);
  }
  assert.equal((await h.send('open', {pairProof, name: 'test only'})).status, 400);
  assert.equal((await h.fetch(desktop('open'), {body: {pairProof}, auth: DESKTOP, headers: {'Content-Type': 'text/plain'}})).status, 415);
  assert.equal((await h.fetch(desktop('open'), {body: {pairProof}, auth: DESKTOP, headers: {'Content-Encoding': 'gzip'}})).status, 415);
  const stream = new ReadableStream({start(controller) { controller.enqueue(new Uint8Array(1100)); controller.close(); }});
  assert.equal((await h.fetch(desktop('open'), {raw: stream, auth: DESKTOP, headers: {'Content-Type': 'application/json'}})).status, 413);
  assert.equal((await h.fetch(browser('pair'), {body: {code: CODE}, origin: 'https://elsewhere.test'})).status, 403);
  assert.equal((await h.fetch(browser('pair'), {body: {code: CODE}})).status, 403);
  assert.equal((await h.fetch(browser('pair'), {body: {code: CODE}, origin: ORIGIN, headers: {'Sec-Fetch-Site': 'same-site'}})).status, 403);
  assert.equal(h.object(), undefined);
  await h.open();
  for (const p of [null, progress({phase: 'name'}), progress({total: -1}), progress({processed: 20}), progress({total: 2 ** 32}), progress({failed: 10.5}), progress({fileCount: 0}), progress({execution: EXEC.toUpperCase()}), progress({canRequestStart: true}), progress({extra: 'synthetic'})]) {
    assert.equal((await h.send('sync', sync(p))).status, 400, JSON.stringify(p));
  }
  assert.equal((await h.send('sync', sync(progress(), REV))).status, 400);
});

test('registration and API budgets are separate, required and fail closed', async (t) => {
  const h = setup(t);
  h.env.REGISTER_LIMITER.accept = false;
  const denied = await h.open();
  assert.equal(denied.status, 429);
  assert.equal(denied.headers.get('Retry-After'), '60');
  assert.deepEqual(h.env.REGISTER_BUDGET.calls, []);
  h.env.REGISTER_LIMITER.accept = true;
  h.env.REGISTER_BUDGET.accept = false;
  assert.equal((await h.open()).status, 429);
  assert.deepEqual(h.env.REGISTER_BUDGET.calls, ['pilot-open']);
  assert.equal(h.object(), undefined);
  h.env.REGISTER_BUDGET.accept = true;
  assert.equal((await h.open()).status, 204);
  h.env.API_LIMITER.accept = false;
  assert.equal((await h.send('sync', sync())).status, 429);
  assert.equal((await h.pair()).status, 429);
  h.env.API_LIMITER.limit = async () => { throw new Error('Unavailable binding'); };
  assert.equal((await h.pair()).status, 503);
});

test('stop is scoped to current execution and committed only once even with concurrent sync', async (t) => {
  const h = setup(t);
  const cookie = await connected(h);
  assert.equal((await h.control('stop', {execution: EXEC2}, cookie)).status, 409);
  const submissions = await Promise.all([h.control('stop', {execution: EXEC}, cookie), h.control('stop', {execution: EXEC}, cookie)]);
  assert.deepEqual(submissions.map((res) => res.status).sort(), [204, 409]);
  const results = await Promise.all([h.send('sync', sync()), h.send('sync', sync())]);
  const decoded = await Promise.all(results.map((res) => res.json()));
  assert.deepEqual(decoded.filter(({command}) => command !== null), [{paired: true, command: {kind: 'stop', execution: EXEC}}]);
  assert.equal((await h.control('stop', {execution: EXEC}, cookie)).status, 409);
  assert.equal((await h.send('sync', sync(progress({execution: EXEC2})))).status, 200);
  assert.equal((await h.control('stop', {execution: EXEC2}, cookie)).status, 204);
  assert.deepEqual(await (await h.send('sync', sync())).json(), {paired: true, command: null});
  assert.equal((await h.control('stop', {execution: EXEC}, cookie)).status, 409);
});

test('start request binds the last advertised review and never stores the raw review token', async (t) => {
  const h = setup(t);
  const cookie = await connected(h, sync(review, REV));
  assert.equal((await h.control('request-start', {}, cookie)).status, 409);
  const status = await (await h.status(cookie)).json();
  assert.deepEqual(status, {paired: true, pendingApproval: false, progress: review, startPending: false});
  await h.send('sync', sync(review, REV2));
  assert.equal((await h.control('request-start', {}, cookie)).status, 409);
  await h.status(cookie);
  assert.equal((await h.control('request-start', {}, cookie)).status, 204);
  assert.equal((await h.control('request-start', {}, cookie)).status, 409);
  assert.equal((await (await h.status(cookie)).json()).startPending, true);
  assert.equal(h.object().storage.record.reviewHash, await digest(REV2));
  assert.ok(!JSON.stringify(h.object().storage.record).includes(REV2));
  assert.deepEqual(await (await h.send('sync', sync(review, REV2))).json(), {paired: true, command: {kind: 'requestStart', reviewToken: REV2}});
  assert.deepEqual(await (await h.send('sync', sync(review, REV2, true))).json(), {paired: true, command: null});
  assert.equal((await (await h.status(cookie)).json()).startPending, true);
  await h.send('sync', sync(review, REV2));
  assert.equal((await h.control('request-start', {}, cookie)).status, 409);
  await h.send('sync', sync(review, REV));
  await h.status(cookie);
  assert.equal((await h.control('request-start', {}, cookie)).status, 204);
  assert.deepEqual(await (await h.send('sync', sync(review, REV2))).json(), {paired: true, command: null});
});

test('failed storage commit never discloses a command before durable consumption', async (t) => {
  const h = setup(t);
  const cookie = await connected(h);
  assert.equal((await h.control('stop', {execution: EXEC}, cookie)).status, 204);
  h.object().storage.fail = true;
  assert.equal((await h.send('sync', sync())).status, 503);
  assert.deepEqual((await (await h.send('sync', sync())).json()).command, {kind: 'stop', execution: EXEC});
  assert.equal((await (await h.send('sync', sync())).json()).command, null);
});

test('stale heartbeat, command expiration, QR/session deadlines and alarm cleanup', async (t) => {
  const h = setup(t);
  const cookie = await connected(h);
  h.advance(1_000);
  assert.equal((await h.control('stop', {execution: EXEC}, cookie)).status, 204);
  h.advance(FRESH_MS - 1_001);
  assert.equal((await h.send('sync', sync())).status, 200);
  assert.equal((await h.control('stop', {execution: EXEC}, cookie)).status, 409);
  h.advance(FRESH_MS);
  await h.object().object.alarm();
  assert.equal(h.object().storage.record.progress, null);
  assert.equal((await h.status(cookie)).status, 503);
  assert.equal((await h.control('stop', {execution: EXEC2}, cookie)).status, 409);
  assert.deepEqual(await (await h.send('sync', sync(progress({execution: EXEC2})))).json(), {paired: true, command: null});
  assert.equal((await h.control('stop', {execution: EXEC2}, cookie)).status, 204);
  h.advance(FRESH_MS);
  assert.deepEqual(await (await h.send('sync', sync(progress({execution: EXEC2})))).json(), {paired: true, command: null});
  assert.equal((await h.open(B)).status, 204);
  const grantAt = h.object(B).storage.deadline;
  assert.equal(grantAt, Date.now() + GRANT_MS);
  h.advance(GRANT_MS);
  await h.object(B).object.alarm();
  assert.equal((await h.pair(B)).status, 401);
  assert.deepEqual(Object.keys(h.object(B).storage.record), ['purgeAt']);
  h.advance(TWO_HOURS - GRANT_MS);
  assert.equal((await h.status(cookie)).status, 401);
  assert.equal((await h.send('sync', sync())).status, 401);
  assert.deepEqual(Object.keys(h.object().storage.record), ['purgeAt']);
  h.advance(EIGHT_HOURS);
  await h.object().object.alarm();
  assert.equal(h.object().storage.record, undefined);
  assert.equal(h.object().storage.deadline, null);
});

test('close revokes immediately; wrong-object dispatch is rejected; eight hours is a hard maximum', async (t) => {
  const h = setup(t, '8');
  const cookie = await connected(h);
  assert.equal(h.object().storage.record.expiresAt, Date.now() + EIGHT_HOURS);
  const wrongObject = await h.object().object.fetch(new Request(ORIGIN + desktop('sync', B), {method: 'POST', body: '{}'}));
  assert.equal(wrongObject.status, 404);
  assert.equal((await h.send('close', {})).status, 204);
  assert.equal((await h.status(cookie)).status, 401);
  assert.equal((await h.control('stop', {execution: EXEC}, cookie)).status, 401);
  assert.equal((await h.pair()).status, 401);
  assert.equal((await h.open()).status, 409);
  assert.deepEqual(Object.keys(h.object().storage.record), ['purgeAt']);
});
