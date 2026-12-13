import assert from 'node:assert/strict';
import {createHash, randomBytes} from 'node:crypto';
import {readFileSync} from 'node:fs';
import {DatabaseSync} from 'node:sqlite';
import test from 'node:test';
import {handleAdminApi} from './admin-api.mjs';
import {createHandler} from './worker.mjs';

const day = 86_400_000;
const schema = readFileSync(new URL('./schema.sql', import.meta.url), 'utf8');
const origin = 'https://admin.medcat.test';
const adminHeaders = {'Content-Type': 'application/json', Origin: origin, 'X-Medcat-Admin': '1'};
const deviceA = 'fixture-random-device-a';
const deviceB = 'fixture-random-device-b';

function fixture(t) {
  const db = new DatabaseSync(':memory:');
  db.exec(schema);
  t.after(() => db.close());
  let now = 1_800_000_000_000;
  const sessions = [];
  const time = () => now;
  const env = {
    MEDCAT_LICENSE_SECRET: randomBytes(32).toString('hex'),
    DB: {
      withSession(mode) {
        sessions.push(mode);
        return {prepare: sql => ({bind: (...values) => {
          const stmt = db.prepare(sql);
          const args = sql.includes('?1') ? [Object.fromEntries(values.map((val, i) => [`?${i + 1}`, val]))] : values;
          return {
            first: async () => stmt.get(...args) ?? null,
            all: async () => ({results: stmt.all(...args)}),
          };
        }})};
      },
    },
  };
  const publicHandler = createHandler(time);
  function admin(body, {url = `${origin}/admin/api/licenses`, method = body === undefined ? 'GET' : 'POST', headers = adminHeaders} = {}) {
    if (body !== undefined && typeof body !== 'string' && !(body instanceof ReadableStream) && !ArrayBuffer.isView(body)) {
      body = JSON.stringify(body);
    }
    return handleAdminApi(new Request(url, {method, headers, body, ...(body instanceof ReadableStream ? {duplex: 'half'} : {})}), env, {origin, time});
  }
  function publicApi(path, body) {
    return publicHandler(new Request('https://license.medcat.test/v1/' + path, {
      method: 'POST', headers: {'Content-Type': 'application/json'}, body: JSON.stringify(body),
    }), env);
  }
  return {db, sessions, env, admin, time, shift: millis => now += millis, publicApi};
}

async function expect(promise, status) {
  const response = await promise;
  assert.equal(response.status, status);
  assert.equal(response.headers.get('cache-control'), 'no-store');
  assert.match(response.headers.get('content-type'), /^application\/json\b/u);
  assert.equal(response.headers.get('access-control-allow-origin'), null);
  if (status === 405) assert.equal(response.headers.get('allow'), 'GET, POST');
  return response.json();
}

const check = (f, licenseToken, deviceId = deviceA) => f.publicApi('check', {licenseToken, deviceId});
const activate = (f, code, deviceId = deviceA) => f.publicApi('activate', {code, deviceId});

// Authentication belongs to the calling Worker. These fixtures start after that check;
// the API additionally rejects non-origin-matching/cross-site POSTs before D1.
test('list is read-only, protects invite data, and creates a 14-day invite compatible with public checkout', async t => {
  const f = fixture(t);
  assert.deepEqual(await expect(f.admin(), 200), {licenses: []});
  const invite = await expect(f.admin({action: 'create'}), 201);
  assert.deepEqual(Object.keys(invite).sort(), ['code', 'licenseId', 'status']);
  assert.match(invite.licenseId, /^mcl_[A-Za-z0-9_-]{22}$/u);
  assert.match(invite.code, /^mci_[A-Za-z0-9_-]{43}$/u);
  assert.equal(invite.status, 'unactivated');
  const row = f.db.prepare('SELECT * FROM licenses').get();
  assert.equal(row.invite_hash, createHash('sha256').update(invite.code).digest('hex'));
  const record = {licenseId: invite.licenseId, createdAt: f.time(), days: 14, activatedAt: null, expiresAt: null, bound: false, status: 'unactivated'};
  assert.deepEqual(await expect(f.admin(), 200), {licenses: [record]});
  f.shift(day * 20);
  const active = await expect(activate(f, invite.code), 200);
  assert.equal(active.expiresAt, f.time() + day * 14);
  await expect(activate(f, invite.code, deviceB), 403);
  assert.deepEqual(await expect(f.admin(), 200), {licenses: [{...record,
    activatedAt: f.time(), expiresAt: active.expiresAt, bound: true, status: 'active'}]});
  assert.ok(f.sessions.every(mode => mode === 'first-primary'));
});

test('extend from expiry or now; unbind rotates invite and keeps expiry; revoke is permanent', async t => {
  const f = fixture(t);
  const {licenseId, code} = await expect(f.admin({action: 'create', days: 7}), 201);
  const post = (action, extra = {}, status = 200) => expect(f.admin({action, licenseId, ...extra}), status);
  await post('extend', {days: 30}, 409);
  const first = await expect(activate(f, code), 200);
  assert.equal(first.expiresAt, f.time() + 7 * day);
  const extended = await post('extend', {days: 3});
  assert.equal(extended.expiresAt, first.expiresAt + 3 * day);
  await post('extend', {days: 3650}, 409);
  f.shift(11 * day);
  await expect(check(f, first.licenseToken), 403);
  assert.equal((await expect(f.admin(), 200)).licenses[0].status, 'expired');
  const renewed = await post('extend', {days: 30});
  assert.equal(renewed.expiresAt, f.time() + 30 * day);
  assert.equal((await expect(check(f, first.licenseToken), 200)).expiresAt, renewed.expiresAt);
  const moved = await post('unbind');
  assert.notEqual(moved.code, code);
  assert.equal(moved.expiresAt, renewed.expiresAt);
  assert.equal(moved.status, 'unbound');
  await expect(activate(f, code), 403);
  await expect(check(f, first.licenseToken), 403);
  const second = await expect(activate(f, moved.code, deviceB), 200);
  assert.equal(second.licenseId, licenseId);
  assert.equal(second.expiresAt, renewed.expiresAt);
  assert.notEqual(second.licenseToken, first.licenseToken);
  assert.equal((await post('revoke')).status, 'revoked');
  const revokedAt = f.time();
  f.shift(day);
  await post('revoke');
  assert.equal(f.db.prepare('SELECT revoked_at FROM licenses').get().revoked_at, revokedAt);
  await post('extend', {days: 30}, 409);
  await post('unbind', {}, 409);
  await expect(check(f, second.licenseToken, deviceB), 403);
  await expect(activate(f, moved.code, deviceB), 403);
  assert.equal((await expect(f.admin(), 200)).licenses[0].status, 'revoked');
});

test('malformed, cross-origin, and oversized requests never touch D1', async t => {
  const f = fixture(t);
  const create = {action: 'create'};
  for (const badOrigin of [undefined, 'https://admin.medcat.test.evil.test', 'https://other.test', 'null']) {
    const headers = {...adminHeaders, Origin: badOrigin};
    if (badOrigin === undefined) delete headers.Origin;
    await expect(f.admin(create, {headers}), 403);
  }
  for (const value of [undefined, '0', 'true', '1, 1']) {
    const headers = {...adminHeaders, 'X-Medcat-Admin': value};
    if (value === undefined) delete headers['X-Medcat-Admin'];
    await expect(f.admin(create, {headers}), 403);
  }
  await expect(f.admin(create, {url: 'https://other.test/admin/api/licenses'}), 403);
  await expect(f.admin(undefined, {url: 'http://admin.medcat.test/admin/api/licenses'}), 403);
  await expect(f.admin(undefined, {url: `${origin}/admin/api/licenses?q=mci_example`}), 404);
  await expect(f.admin(undefined, {method: 'OPTIONS'}), 405);
  for (const body of [null, [], '{broken', {}, {action: 'delete'}, {action: 'create', licenseId: 'mcl_fake'},
    {action: 'create', email: 'fake@example.test'}, {action: 'create', days: '14'}, {action: 'create', days: 1.5},
    {action: 'create', days: 0}, {action: 'create', days: 3651}, {action: 'create', days: null},
    {action: 'extend', licenseId: 'mcl_' + 'x'.repeat(22)}, {action: 'unbind', licenseId: 'mcl_' + 'x'.repeat(12)},
    {action: 'revoke', licenseId: 'mcl_' + 'x'.repeat(22) + '\n'}, {action: 'revoke', licenseId: 'mcl_' + 'x'.repeat(22), days: 1}]) {
    await expect(f.admin(body), 400);
  }
  await expect(f.admin(create, {headers: {...adminHeaders, 'Content-Type': 'text/plain'}}), 400);
  await expect(f.admin(create, {headers: {...adminHeaders, 'Content-Encoding': 'gzip'}}), 400);
  await expect(f.admin(create, {headers: {...adminHeaders, 'Content-Length': '7'}}), 400);
  await expect(f.admin(create, {headers: {...adminHeaders, 'Content-Length': '1025'}}), 413);
  await expect(f.admin(Uint8Array.of(0xc3, 0x81, 0x80)), 400);
  await expect(f.admin(new ReadableStream({start(controller) {
    controller.enqueue(new Uint8Array(700).fill(32));
    controller.enqueue(new Uint8Array(325).fill(32));
    controller.close();
  }})), 413);
  assert.equal(f.sessions.length, 0);
  assert.equal(f.db.prepare('SELECT count(*) AS total FROM licenses').get().total, 0);
});

test('database errors and ineligible mutations expose only safe errors', async t => {
  const f = fixture(t);
  const missing = 'mcl_' + 'x'.repeat(22);
  assert.deepEqual(await expect(f.admin({action: 'unbind', licenseId: missing}), 409), {error: 'not_eligible'});
  f.env.DB.withSession = () => { throw new Error('provider detail: mci_do_not_expose'); };
  assert.deepEqual(await expect(f.admin(), 503), {error: 'unavailable'});
  assert.deepEqual(await expect(f.admin({action: 'create'}), 503), {error: 'unavailable'});
});
