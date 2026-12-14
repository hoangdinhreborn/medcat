import assert from 'node:assert/strict';
import {randomBytes} from 'node:crypto';
import {readFileSync} from 'node:fs';
import {DatabaseSync} from 'node:sqlite';
import test from 'node:test';
import {admin, parseArgs} from './admin.mjs';
import {createHandler} from './worker.mjs';
import {ORIGIN} from './admin-worker.mjs';
import unifiedWorker, {LEGACY_ORIGIN} from './unified-worker.mjs';

const deviceA = 'fixture-device-a-123456789';
const deviceB = 'fixture-device-b-123456789';
const day = 86_400_000;
const schema = readFileSync(new URL('./schema.sql', import.meta.url), 'utf8');

function fixture(t) {
  const db = new DatabaseSync(':memory:');
  db.exec(schema);
  t.after(() => db.close());
  let now = 1_800_000_000_000;
  const state = {beforeBind: null, sessions: []};
  const env = {MEDCAT_LICENSE_SECRET: randomBytes(32).toString('hex'), DB: {
    withSession(mode) {
      state.sessions.push(mode);
      return {prepare: sql => ({bind: (...args) => ({first: async () => {
        if (sql.startsWith('UPDATE') && state.beforeBind) {
          const fn = state.beforeBind;
          state.beforeBind = null;
          fn();
        }
        const statement = db.prepare(sql);
        // D1 uses SQLite's numeric placeholders; node:sqlite uses an object for ?NNN.
        const named = sql.includes('?1');
        return (named ? statement.get(Object.fromEntries(args.map((v,i) => [`?${i+1}`, v]))) : statement.get(...args)) ?? null;
      }})})};
    },
  }};
  const handler = createHandler(() => now);
  function call(path, input, options = {}) {
    const {url = 'https://medcat.test', headers = {'Content-Type':'application/json'}, method = 'POST', ...rest} = options;
    const body = input === undefined ? undefined : typeof input === 'string' || input instanceof ReadableStream ? input : JSON.stringify(input);
    return handler(new Request(url+path, {method, headers, body, ...(input instanceof ReadableStream ? {duplex:'half'} : {}), ...rest}), env);
  }
  return {db, env, state, call, advance: millis => now += millis, now: () => now,
    cli: (...args) => admin(parseArgs(args), sql => db.prepare(sql).all(), now)};
}

async function outcome(response, status) {
  const r = await response;
  assert.equal(r.status, status);
  assert.equal(r.headers.get('Cache-Control'), 'no-store');
  return r.json();
}

const activate = (f, code, deviceId = deviceA) => f.call('/v1/activate', {code, deviceId});
const check = (f, licenseToken, deviceId = deviceA) => f.call('/v1/check', {licenseToken, deviceId});

test('first activation starts 14 days; retries recover same token; no plaintext stored', async t => {
  const f = fixture(t);
  const inv = f.cli('create');
  assert.equal(inv.days, 14);
  assert.equal(inv.devices, 1);
  assert.match(inv.code, /^mci_[A-Za-z0-9_-]{43}$/u);
  assert.match(inv.licenseId, /^mcl_[A-Za-z0-9_-]{22}$/u);
  assert.equal(f.cli('list')[0].status, 'unactivated');
  f.advance(day * 30);
  const a = await outcome(activate(f, inv.code), 200);
  assert.deepEqual(Object.keys(a).sort(), ['expiresAt','licenseId','licenseToken','serverTime','validUntil']);
  assert.equal(a.expiresAt, f.now()+14*day);
  assert.equal(a.validUntil, f.now()+300_000);
  f.advance(day);
  const b = await outcome(activate(f, inv.code), 200);
  assert.equal(b.licenseToken, a.licenseToken);
  assert.equal(b.expiresAt, a.expiresAt);
  const {licenseToken, ...lease} = b;
  assert.deepEqual(await outcome(check(f, licenseToken), 200), lease);
  assert.deepEqual(await outcome(check(f, licenseToken, deviceB), 403), {error:'denied'});
  const persisted = JSON.stringify(f.db.prepare('SELECT * FROM licenses').get());
  for (const raw of [inv.code, deviceA, a.licenseToken]) assert.ok(!persisted.includes(raw));
  assert.ok(f.state.sessions.every(mode => mode === 'first-primary'));
});

test('legacy activation grants survive the unified HTTPS hostname migration', async t => {
  const f = fixture(t);
  const invite = f.cli('create');
  const legacy = await outcome(f.call('/v1/activate', {code:invite.code, deviceId:deviceA}, {url:LEGACY_ORIGIN}), 200);
  const call = (origin, path, body) => unifiedWorker.fetch(new Request(origin+path, {
    method:'POST', headers:{'content-type':'application/json'}, body:JSON.stringify(body),
  }), f.env);
  for (const origin of [LEGACY_ORIGIN,ORIGIN]) {
    const grant = await outcome(call(origin, '/v1/check', {licenseToken:legacy.licenseToken, deviceId:deviceA}), 200);
    assert.equal(grant.licenseId,legacy.licenseId);
    assert.equal(grant.expiresAt,legacy.expiresAt);
    const replay = await outcome(call(origin, '/v1/activate', {code:invite.code, deviceId:deviceA}), 200);
    assert.equal(replay.licenseToken,legacy.licenseToken);
    await outcome(call(origin, '/v1/check', {licenseToken:legacy.licenseToken, deviceId:deviceB}), 403);
  }
  assert.equal((await call('https://other.example.test','/v1/check',{licenseToken:legacy.licenseToken,deviceId:deviceA})).status,404);
});

test('a race cannot bind different devices to one invitation', async t => {
  const f = fixture(t);
  const code = f.cli('create').code;
  const results = await Promise.all([activate(f, code), activate(f, code, deviceB)]);
  assert.deepEqual(results.map(r => r.status).sort(), [200, 403]);
  assert.equal(f.cli('list')[0].status, 'active');
});

test('SQL guards reject activation that raced with admin unbind or revoke', async t => {
  const f = fixture(t);
  const {code, licenseId} = f.cli('create');
  let recovery;
  f.state.beforeBind = () => { recovery = f.cli('unbind', licenseId); };
  await outcome(activate(f, code), 403);
  const grant = await outcome(activate(f, recovery.code, deviceB), 200);
  assert.equal(grant.licenseId, licenseId);
  f.state.beforeBind = () => f.cli('revoke', licenseId);
  await outcome(activate(f, recovery.code, deviceB), 403);
  await outcome(check(f, grant.licenseToken, deviceB), 403);
});

test('expired licenses can extend; unbind preserves expiry and invalidates old credentials', async t => {
  const f = fixture(t);
  const {code, licenseId} = f.cli('create', '--days', '2');
  const g = await outcome(activate(f, code), 200);
  const masked = f.cli('list')[0].ref;
  assert.notEqual(masked, licenseId);
  f.advance(2*day-3);
  assert.equal((await outcome(check(f, g.licenseToken), 200)).validUntil, g.expiresAt);
  f.advance(3);
  await outcome(check(f, g.licenseToken), 403);
  assert.equal(f.cli('list')[0].status, 'expired');
  const expires = f.cli('extend', masked, '--days', '7').expiresAt;
  assert.equal(expires, f.now()+7*day);
  await outcome(check(f, g.licenseToken), 200);
  const replacement = f.cli('unbind', masked);
  assert.equal(f.cli('list')[0].status, 'unbound');
  await outcome(check(f, g.licenseToken), 403);
  await outcome(activate(f, code), 403);
  const next = await outcome(activate(f, replacement.code, deviceB), 200);
  assert.notEqual(next.licenseToken, g.licenseToken);
  assert.equal(next.expiresAt, expires);
  assert.equal(f.cli('revoke', masked).status, 'revoked');
  await outcome(check(f, next.licenseToken, deviceB), 403);
  assert.throws(() => f.cli('extend', masked, '--days', '1'));
});

test('public routes reject malformed, oversized, non-TLS, and admin requests', async t => {
  const f = fixture(t);
  await outcome(f.call('/admin/create', {}), 404);
  await outcome(f.call('/v1/activate?secret=fixture', {}), 404);
  await outcome(f.call('/v1/activate', undefined, {method:'GET'}), 405);
  await outcome(f.call('/v1/activate', {}, {url:'http://medcat.test'}), 400);
  await outcome(f.call('/v1/activate', {}, {headers:{'Content-Type':'text/plain'}}), 400);
  await outcome(f.call('/v1/activate', 'x'.repeat(1025)), 413);
  await outcome(f.call('/v1/activate', {}, {headers:{'Content-Type':'application/json','Content-Length':'1025'}}), 413);
  const stream = new ReadableStream({start(c) {c.enqueue(new Uint8Array(900)); c.enqueue(new Uint8Array(126)); c.close();}});
  await outcome(f.call('/v1/activate', stream), 413);
  await outcome(f.call('/v1/check', {licenseToken:'x',deviceId:deviceA,password:'must-not-pass'}), 400);
  await outcome(f.call('/v1/mode', undefined, {method:'GET'}), 405);
  await outcome(f.call('/v1/mode?extra=1', {}), 404);
  await outcome(f.call('/v1/mode', {deviceId: deviceA}), 400);
  await outcome(f.call('/v1/mode', {}, {url:'http://medcat.test'}), 400);
  assert.equal(f.cli('list').length, 0);
});

test('admin rejects malformed refs and invalid durations and defaults to local', t => {
  const f = fixture(t);
  const {licenseId} = f.cli('create');
  assert.equal(parseArgs(['create']).remote, false);
  assert.equal(parseArgs(['--remote','list']).remote, true);
  assert.throws(() => parseArgs(['--local','--remote','list']));
  assert.throws(() => f.cli('create','--days','3651'));
  assert.throws(() => f.cli('revoke', "' OR 1=1"));
  assert.throws(() => f.cli('extend', licenseId, '--days', '7'));
  assert.equal(f.cli('list').length, 1);
});
