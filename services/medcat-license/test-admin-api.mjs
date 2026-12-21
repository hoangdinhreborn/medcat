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
  const rateKeys = [];
  const hooks = {beforeSharedBind: null};
  const time = () => now;
  const env = {
    MEDCAT_LICENSE_SECRET: randomBytes(32).toString('hex'),
    LICENSE_ACTIVATION_LIMITER: {async limit({key}) {rateKeys.push(key); return {success: true};}},
    TELEMETRY_LIMITER: {async limit({key}) {rateKeys.push(key); return {success: true};}},
    DB: {
      withSession(mode) {
        sessions.push(mode);
        return {prepare: sql => ({
          all: async () => ({results: db.prepare(sql).all()}),
          bind: (...values) => {
          const stmt = db.prepare(sql);
          const args = sql.includes('?1') ? [Object.fromEntries(values.map((val, i) => [`?${i + 1}`, val]))] : values;
          return {
            first: async () => {
              if (sql.startsWith('INSERT INTO shared_license_devices') && hooks.beforeSharedBind) {
                const fn = hooks.beforeSharedBind;
                hooks.beforeSharedBind = null;
                fn();
              }
              return stmt.get(...args) ?? null;
            },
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
  return {db, sessions, env, admin, time, shift: millis => now += millis, publicApi, rateKeys, hooks};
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
  assert.deepEqual(await expect(f.admin(), 200), {activationRequired: false, licenses: []});
  const invite = await expect(f.admin({action: 'create'}), 201);
  assert.deepEqual(Object.keys(invite).sort(), ['code', 'licenseId', 'status']);
  assert.match(invite.licenseId, /^mcl_[A-Za-z0-9_-]{22}$/u);
  assert.match(invite.code, /^mci_[A-Za-z0-9_-]{43}$/u);
  assert.equal(invite.status, 'unactivated');
  const row = f.db.prepare('SELECT * FROM licenses').get();
  assert.equal(row.invite_hash, createHash('sha256').update(invite.code).digest('hex'));
  const record = {licenseId: invite.licenseId, createdAt: f.time(), days: 14, activatedAt: null, expiresAt: null, bound: false, status: 'unactivated', mode: 'trial', deviceCount: 0, revealable: false};
  assert.deepEqual(await expect(f.admin(), 200), {activationRequired: false, licenses: [record]});
  f.shift(day * 20);
  const active = await expect(activate(f, invite.code), 200);
  assert.equal(active.expiresAt, f.time() + day * 14);
  await expect(activate(f, invite.code, deviceB), 403);
  assert.deepEqual(await expect(f.admin(), 200), {activationRequired: false, licenses: [{...record,
    activatedAt: f.time(), expiresAt: active.expiresAt, bound: true, deviceCount: 1, status: 'active'}]});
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

test('shared codes keep a fixed expiry, create distinct per-device tokens and recover retries', async t => {
  const f = fixture(t);
  const code = 'Nhom-KiemThu_47';
  const expiresAt = f.time()+14*day;
  const created = await expect(f.admin({action:'createShared', code, expiresAt}), 201);
  const {licenseId} = created;
  assert.deepEqual(created, {licenseId,mode:'shared',status:'active',code,expiresAt});
  assert.deepEqual(await expect(f.admin({action:'createShared', code, expiresAt}),409),{error:'code_in_use'});
  assert.deepEqual(await expect(f.admin({action:'reveal', licenseId}),200),{licenseId,mode:'shared',code,expiresAt});
  const before = (await expect(f.admin(),200)).licenses[0];
  assert.deepEqual(before,{licenseId,mode:'shared',status:'active',days:null,createdAt:f.time(),expiresAt,activatedAt:null,deviceCount:0,bound:false,revealable:true});
  f.shift(3*day);
  await expect(activate(f,code.toLowerCase()),403);
  const [a,b] = await Promise.all([expect(activate(f,code),200),expect(activate(f,code,deviceB),200)]);
  assert.equal(a.expiresAt,expiresAt);
  assert.equal(b.expiresAt,expiresAt);
  assert.notEqual(a.licenseToken,b.licenseToken);
  assert.equal((await expect(activate(f,code),200)).licenseToken,a.licenseToken);
  await expect(check(f,a.licenseToken,deviceB),403);
  await expect(check(f,b.licenseToken,deviceB),200);
  assert.deepEqual((await expect(f.admin(),200)).licenses[0],{...before,activatedAt:f.time(),deviceCount:2,bound:true});
  const persisted = JSON.stringify([f.db.prepare('SELECT * FROM shared_licenses').all(),f.db.prepare('SELECT * FROM shared_license_devices').all()]);
  for (const raw of [code, deviceA, deviceB, a.licenseToken, b.licenseToken]) assert.ok(!persisted.includes(raw));
  assert.equal(f.rateKeys.length,4);
  assert.ok(f.sessions.every(mode=>mode==='first-primary'));
});

test('shared expiry, renewal and revocation gate reveal and every device', async t => {
  const f = fixture(t);
  const expiresAt = f.time()+day;
  const {licenseId,code} = await expect(f.admin({action:'createShared',expiresAt}),201);
  assert.match(code,/^mcs_[A-Za-z0-9_-]{43}$/u);
  const post = (action, extra={}, status=200) => expect(f.admin({action,licenseId,...extra}),status);
  const a = await expect(activate(f,code),200);
  await post('extend',{days:5},409);
  await post('unbind',{},409);
  f.shift(day-1);
  assert.equal((await expect(check(f,a.licenseToken),200)).validUntil,expiresAt);
  f.shift(1);
  await expect(activate(f,code,deviceB),403);
  await expect(check(f,a.licenseToken),403);
  await post('reveal',{},409);
  assert.equal((await expect(f.admin(),200)).licenses[0].revealable,false);
  await post('setExpiry',{expiresAt:f.time()},400);
  const renewed = await post('setExpiry',{expiresAt:f.time()+2*day});
  assert.equal(renewed.status,'active');
  assert.equal((await post('reveal')).code,code);
  assert.equal((await expect(check(f,a.licenseToken),200)).expiresAt,renewed.expiresAt);
  assert.equal((await expect(activate(f,code,deviceB),200)).expiresAt,renewed.expiresAt);
  await post('revoke');
  const stored = f.db.prepare('SELECT code_iv, code_ciphertext FROM shared_licenses').get();
  assert.equal(stored.code_iv,null);
  assert.equal(stored.code_ciphertext,null);
  await expect(activate(f,code,deviceB),403);
  await expect(check(f,a.licenseToken),403);
  await post('reveal',{},409);
  await post('setExpiry',{expiresAt:f.time()+day},409);
});

test('shared ciphertext cannot be moved between licenses or read after tampering', async t => {
  const f = fixture(t);
  const expiresAt = f.time()+day;
  const first = await expect(f.admin({action:'createShared',code:'First-code_12345',expiresAt}),201);
  const second = await expect(f.admin({action:'createShared',code:'Second-code_12345',expiresAt}),201);
  const get = id => f.db.prepare('SELECT code_iv,code_ciphertext FROM shared_licenses WHERE id=?').get(id);
  const patch = (id,iv,ciphertext) => f.db.prepare('UPDATE shared_licenses SET code_iv=?,code_ciphertext=? WHERE id=?').run(iv,ciphertext,id);
  const a = get(first.licenseId), b = get(second.licenseId);
  assert.notEqual(a.code_iv,b.code_iv);
  patch(second.licenseId,a.code_iv,a.code_ciphertext);
  assert.deepEqual(await expect(f.admin({action:'reveal',licenseId:second.licenseId}),503),{error:'unavailable'});
  const flipped = (a.code_ciphertext[0] === '0' ? '1' : '0')+a.code_ciphertext.slice(1);
  patch(first.licenseId,a.code_iv,flipped);
  assert.deepEqual(await expect(f.admin({action:'reveal',licenseId:first.licenseId}),503),{error:'unavailable'});
});

test('shared code activation fails closed on abuse limits and revoke/expiry races', async t => {
  const f = fixture(t);
  const code = 'Dung-cho_NhieuMay';
  const {licenseId} = await expect(f.admin({action:'createShared',code,expiresAt:f.time()+day}),201);
  const original = f.env.LICENSE_ACTIVATION_LIMITER;
  delete f.env.LICENSE_ACTIVATION_LIMITER;
  await expect(activate(f,code),503);
  // Existing high-entropy one-device invitations are not changed by the rate limiter.
  const trial = await expect(f.admin({action:'create'}),201);
  await expect(activate(f,trial.code),200);
  f.env.LICENSE_ACTIVATION_LIMITER = {async limit(){return {success:false};}};
  const denied = await activate(f,code);
  assert.equal(denied.status,429);
  assert.equal(denied.headers.get('Retry-After'),'60');
  f.env.LICENSE_ACTIVATION_LIMITER = original;
  f.hooks.beforeSharedBind = () => f.db.prepare('UPDATE shared_licenses SET expires_at=? WHERE id=?').run(f.time(),licenseId);
  await expect(activate(f,code),403);
  await expect(f.admin({action:'setExpiry',licenseId,expiresAt:f.time()+day}),200);
  f.hooks.beforeSharedBind = () => f.db.prepare('UPDATE shared_licenses SET revoked_at=?, code_iv=NULL, code_ciphertext=NULL WHERE id=?').run(f.time(),licenseId);
  await expect(activate(f,code),403);
  assert.equal(f.db.prepare('SELECT count(*) AS n FROM shared_license_devices').get().n,0);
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
  const goodExpiry = f.time()+day;
  for (const body of [{action:'createShared',expiresAt:'tomorrow'}, {action:'createShared',expiresAt:f.time()},
    {action:'createShared',expiresAt:f.time()+3651*day}, {action:'createShared',expiresAt:goodExpiry,code:'fewerchars'},
    {action:'createShared',expiresAt:goodExpiry,code:'Ace-12345678\n'}, {action:'createShared',expiresAt:goodExpiry,code:'mci_'+'x'.repeat(43)},
    {action:'createShared',expiresAt:goodExpiry,code:'x'.repeat(65)}, {action:'createShared',expiresAt:goodExpiry,code:'Códẽ-KhongHopLe_55'},
    {action:'createShared',expiresAt:goodExpiry,days:1}, {action:'create',expiresAt:goodExpiry},
    {action:'reveal',licenseId:'mcl_'+'x'.repeat(22),expiresAt:goodExpiry}]) await expect(f.admin(body),400);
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

test('admin can toggle global activation mode and public /v1/mode reflects it fail-closed', async t => {
  const f = fixture(t);
  assert.deepEqual(await expect(f.publicApi('mode', {}), 200), {
    activationRequired: false,
    serverTime: f.time(),
    validUntil: f.time() + 300_000,
  });
  for (const bad of [
    {action: 'setActivationMode'},
    {action: 'setActivationMode', activationRequired: '1'},
    {action: 'setActivationMode', activationRequired: true, days: 1},
    {action: 'create', activationRequired: true},
  ]) {
    await expect(f.admin(bad), 400);
  }
  assert.deepEqual(await expect(f.admin({action: 'setActivationMode', activationRequired: true}), 200), {activationRequired: true});
  assert.deepEqual(await expect(f.admin(), 200), {activationRequired: true, licenses: []});
  assert.deepEqual(await expect(f.publicApi('mode', {}), 200), {
    activationRequired: true,
    serverTime: f.time(),
    validUntil: f.time() + 300_000,
  });
  assert.deepEqual(await expect(f.admin({action: 'setActivationMode', activationRequired: false}), 200), {activationRequired: false});
  assert.deepEqual(await expect(f.publicApi('mode', {}), 200), {
    activationRequired: false,
    serverTime: f.time(),
    validUntil: f.time() + 300_000,
  });
  f.db.prepare("UPDATE settings SET value = 'corrupt' WHERE key = 'activation_required'").run();
  assert.deepEqual(await expect(f.publicApi('mode', {}), 503), {error: 'unavailable'});
  assert.deepEqual(await expect(f.admin(), 503), {error: 'unavailable'});
});

test('usage telemetry hashes devices, tracks tool runs and serves aggregated admin analytics', async t => {
  const f = fixture(t);
  const trial = await expect(f.admin({action: 'create', days: 7}), 201);
  const granted = await expect(activate(f, trial.code, deviceA), 200);
  await expect(check(f, granted.licenseToken, deviceA), 200);

  assert.deepEqual(await expect(f.publicApi('telemetry', {
    kind: 'heartbeat',
    deviceId: deviceA,
    appVersion: '3.0.21',
    licenseMode: 'active',
  }), 200), {ok: true});

  assert.deepEqual(await expect(f.publicApi('telemetry', {
    kind: 'run',
    deviceId: deviceB,
    appVersion: '3.0.21',
    licenseMode: 'free',
    tool: 'cls',
    outcome: 'finished',
    total: 50,
    done: 45,
    failed: 2,
    skipped: 3,
  }), 200), {ok: true});

  // Shift forward 2 days and record another run on deviceB.
  f.shift(2 * day);
  assert.deepEqual(await expect(f.publicApi('telemetry', {
    kind: 'run',
    deviceId: deviceB,
    appVersion: '3.0.22',
    licenseMode: 'free',
    tool: 'lookup',
    outcome: 'failed',
    total: 10,
    done: 0,
    failed: 10,
    skipped: 0,
  }), 200), {ok: true});

  // Raw deviceId must never appear in telemetry storage.
  const storedDevices = f.db.prepare('SELECT device_hash, app_version, license_mode FROM device_activity').all();
  assert.equal(storedDevices.length, 2);
  assert.ok(storedDevices.every(row => row.device_hash !== deviceA && row.device_hash !== deviceB && row.device_hash.length === 64));
  // deviceA stays 'trial' rather than downgrading to 'other'.
  assert.ok(storedDevices.some(row => row.license_mode === 'trial' && row.app_version === '3.0.21'));
  assert.ok(storedDevices.some(row => row.license_mode === 'free' && row.app_version === '3.0.22'));

  // Reject invalid telemetry shapes/counts without writing.
  for (const bad of [
    {kind: 'heartbeat', deviceId: 'short', appVersion: '3.0.21', licenseMode: 'free'},
    {kind: 'run', deviceId: deviceB, appVersion: '3.0.21', licenseMode: 'free', tool: 'cls', outcome: 'finished', total: 5, done: 4, failed: 2, skipped: 0},
    {kind: 'run', deviceId: deviceB, appVersion: '3.0.21', licenseMode: 'free', tool: 'unknown', outcome: 'finished', total: 5, done: 5, failed: 0, skipped: 0},
    {kind: 'heartbeat', deviceId: deviceB, appVersion: '3.0.21', licenseMode: 'free', patientName: 'leak'},
  ]) {
    await expect(f.publicApi('telemetry', bad), 400);
  }

  const analytics = await expect(f.admin(undefined, {url: `${origin}/admin/api/analytics`, method: 'GET'}), 200);
  assert.equal(analytics.summary.totalDevices, 2);
  assert.equal(analytics.summary.activeDevices24h, 1);
  assert.equal(analytics.summary.activeDevices7d, 2);
  assert.equal(analytics.summary.totalRuns, 2);
  assert.equal(analytics.summary.totalRowsTotal, 60);
  assert.equal(analytics.summary.totalRowsDone, 45);
  assert.equal(analytics.summary.totalRowsFailed, 12);
  assert.equal(analytics.summary.licenses.total, 1);
  assert.equal(analytics.summary.licenses.active, 1);
  assert.equal(analytics.dailyActivity.length, 30);
  assert.equal(analytics.byTool.length, 5);
  const clsStats = analytics.byTool.find(t => t.tool === 'cls');
  assert.deepEqual({runs: clsStats.runs, finished: clsStats.finished, rowsDone: clsStats.rowsDone, rowsFailed: clsStats.rowsFailed, rowsSkipped: clsStats.rowsSkipped},
    {runs: 1, finished: 1, rowsDone: 45, rowsFailed: 2, rowsSkipped: 3});
  const lookupStats = analytics.byTool.find(t => t.tool === 'lookup');
  assert.deepEqual({runs: lookupStats.runs, failedRuns: lookupStats.failedRuns, rowsFailed: lookupStats.rowsFailed},
    {runs: 1, failedRuns: 1, rowsFailed: 10});

  await expect(f.admin(undefined, {url: `${origin}/admin/api/analytics?days=7`, method: 'GET'}), 404);
  await expect(f.admin({kind: 'run'}, {url: `${origin}/admin/api/analytics`, method: 'POST'}), 405);
});
