// Public, invite-only MedCat licensing front door + anonymous usage telemetry. No Medinet credentials or PHI.
import {isActivationCode, isTrialCode, rootKey, sharedCodeHash, tag} from './shared-crypto.mjs';

const DAY_MS = 86_400_000;
const VN_OFFSET_MS = 7 * 3_600_000;
const LEASE_MS = 300_000;
const MAX_BODY = 1024;
const MAX_ROWS = 100_000;
const utf8 = new TextEncoder();
const tokenPattern = /^mct_[A-Za-z0-9_-]{43}$/u;
const devicePattern = /^[A-Za-z0-9_-]{16,128}$/u;
const versionPattern = /^\d{1,4}\.\d{1,4}\.\d{1,4}(?:-[A-Za-z0-9.-]{1,16})?$/u;
const TOOLS = new Set(['lookup', 'conclusion', 'cls', 'workplace', 'intake']);
const OUTCOMES = new Set(['finished', 'paused', 'failed', 'stopped']);
const MODES = new Set(['free', 'active', 'trial', 'shared', 'other']);
const match = (pattern, value) => typeof value === 'string' && !/[^\x21-\x7e]/u.test(value) && pattern.test(value);
const hex = bytes => Array.from(bytes, n => n.toString(16).padStart(2, '0')).join('');
const countInt = (value, max = MAX_ROWS) => Number.isSafeInteger(value) && value >= 0 && value <= max;
const vnDay = ms => new Date(ms + VN_OFFSET_MS).toISOString().slice(0, 10);

async function digest(value) {
  return hex(new Uint8Array(await crypto.subtle.digest('SHA-256', utf8.encode(value))));
}
async function mac(key, context, value) {
  return new Uint8Array(await crypto.subtle.sign('HMAC', key, utf8.encode(`${context}\0${value}`)));
}
function b64url(bytes) {
  return btoa(String.fromCharCode(...bytes)).replaceAll('+', '-').replaceAll('/', '_').replace(/=+$/u, '');
}
function json(status, value) {
  const headers = {'Content-Type': 'application/json; charset=utf-8', 'Cache-Control': 'no-store', 'X-Content-Type-Options': 'nosniff'};
  if (status === 405) headers.Allow = 'POST';
  if (status === 429) headers['Retry-After'] = '60';
  return new Response(JSON.stringify(value), {status, headers});
}

function validTelemetry(body) {
  const keys = Object.keys(body);
  if (!['heartbeat', 'run'].includes(body.kind) || !match(devicePattern, body.deviceId)
    || !match(versionPattern, body.appVersion) || !MODES.has(body.licenseMode)) return false;
  if (body.kind === 'heartbeat') return keys.length === 4;
  return keys.length === 10 && TOOLS.has(body.tool) && OUTCOMES.has(body.outcome)
    && countInt(body.total) && countInt(body.done, body.total)
    && countInt(body.failed, body.total) && countInt(body.skipped, body.total)
    && body.done + body.failed + body.skipped <= body.total;
}

async function readRequest(request, mode) {
  const limit = request.headers.get('content-length');
  if (limit !== null && (!/^\d{1,8}$/u.test(limit) || Number(limit) > MAX_BODY)) return [413];
  const contentType = request.headers.get('content-type');
  if (contentType === null || contentType.split(';', 1)[0].trim().toLowerCase() !== 'application/json' || !request.body) return [400];
  const reader = request.body.getReader();
  const data = new Uint8Array(MAX_BODY);
  let length = 0;
  try {
    while (true) {
      const read = await reader.read();
      if (read.done) break;
      if (length + read.value.byteLength > MAX_BODY) {
        void reader.cancel().catch(() => {});
        return [413];
      }
      data.set(read.value, length);
      length += read.value.byteLength;
    }
    if (limit !== null && Number(limit) !== length) return [400];
    const body = JSON.parse(new TextDecoder('utf-8', {fatal: true}).decode(data.subarray(0, length)));
    if (body === null || typeof body !== 'object' || Array.isArray(body)) return [400];
    if (mode === null) return Object.keys(body).length === 0 ? [0, body] : [400];
    if (mode === 'telemetry') return validTelemetry(body) ? [0, body] : [400];
    if (Object.keys(body).length !== 2
      || !Object.hasOwn(body, 'deviceId') || !Object.hasOwn(body, mode) || !match(devicePattern, body.deviceId)
      || !(mode === 'code' ? isActivationCode(body.code) : match(tokenPattern, body.licenseToken))) return [400];
    return [0, body];
  } catch {
    return [400];
  } finally {
    reader.releaseLock();
  }
}

async function readActivationRequired(db) {
  const row = await db.prepare(`SELECT value FROM settings WHERE key = ?1`).bind('activation_required').first();
  if (!row) return false;
  if (row.value === '1') return true;
  if (row.value === '0') return false;
  throw new Error('setting');
}

function lease(row, now) {
  if (!row || !Number.isSafeInteger(row.expires_at) || row.expires_at <= now) return null;
  return {licenseId: row.id, serverTime: now, expiresAt: row.expires_at,
    validUntil: Math.min(now + LEASE_MS, row.expires_at)};
}

async function recordDeviceSeen(db, key, deviceId, licenseMode, now, appVersion = null) {
  try {
    const deviceHash = hex(await tag(key, 'medcat.telemetry.device.v1', deviceId));
    const day = vnDay(now);
    const version = appVersion ?? 'unknown';
    await db.prepare(`INSERT INTO device_activity(device_hash, app_version, license_mode, first_seen_at, last_seen_at)
      VALUES(?1, ?2, ?3, ?4, ?4)
      ON CONFLICT(device_hash) DO UPDATE SET
        app_version = CASE WHEN ?5 = 1 THEN excluded.app_version ELSE device_activity.app_version END,
        license_mode = CASE WHEN excluded.license_mode IN ('trial', 'shared') THEN excluded.license_mode ELSE device_activity.license_mode END,
        last_seen_at = max(device_activity.last_seen_at, excluded.last_seen_at)`)
      .bind(deviceHash, version, licenseMode, now, appVersion ? 1 : 0).first();
    await db.prepare(`INSERT OR IGNORE INTO daily_active_devices(day, device_hash) VALUES(?1, ?2)`)
      .bind(day, deviceHash).first();
  } catch {
    // Passive telemetry must never interfere with license verification.
  }
}

async function recordTelemetry(db, key, input, now) {
  const deviceHash = hex(await tag(key, 'medcat.telemetry.device.v1', input.deviceId));
  const storedMode = input.licenseMode === 'active' ? 'other' : input.licenseMode;
  const day = vnDay(now);
  const isRun = input.kind === 'run';
  const total = isRun ? input.total : 0;
  const done = isRun ? input.done : 0;
  const failed = isRun ? input.failed : 0;
  await db.prepare(`INSERT INTO device_activity(device_hash, app_version, license_mode, first_seen_at, last_seen_at, run_count, rows_total, rows_done, rows_failed)
    VALUES(?1, ?2, ?3, ?4, ?4, ?5, ?6, ?7, ?8)
    ON CONFLICT(device_hash) DO UPDATE SET
      app_version = excluded.app_version,
      license_mode = CASE WHEN device_activity.license_mode IN ('trial', 'shared') AND excluded.license_mode = 'other'
        THEN device_activity.license_mode ELSE excluded.license_mode END,
      last_seen_at = max(device_activity.last_seen_at, excluded.last_seen_at),
      run_count = device_activity.run_count + excluded.run_count,
      rows_total = device_activity.rows_total + excluded.rows_total,
      rows_done = device_activity.rows_done + excluded.rows_done,
      rows_failed = device_activity.rows_failed + excluded.rows_failed`)
    .bind(deviceHash, input.appVersion, storedMode, now, isRun ? 1 : 0, total, done, failed).first();
  await db.prepare(`INSERT OR IGNORE INTO daily_active_devices(day, device_hash) VALUES(?1, ?2)`)
    .bind(day, deviceHash).first();
  if (isRun) {
    const finished = input.outcome === 'finished' ? 1 : 0;
    const failedRun = input.outcome === 'failed' ? 1 : 0;
    await db.prepare(`INSERT INTO daily_usage_stats(day, tool, runs_count, finished_count, failed_runs_count, rows_total, rows_done, rows_failed, rows_skipped)
      VALUES(?1, ?2, 1, ?3, ?4, ?5, ?6, ?7, ?8)
      ON CONFLICT(day, tool) DO UPDATE SET
        runs_count = daily_usage_stats.runs_count + 1,
        finished_count = daily_usage_stats.finished_count + excluded.finished_count,
        failed_runs_count = daily_usage_stats.failed_runs_count + excluded.failed_runs_count,
        rows_total = daily_usage_stats.rows_total + excluded.rows_total,
        rows_done = daily_usage_stats.rows_done + excluded.rows_done,
        rows_failed = daily_usage_stats.rows_failed + excluded.rows_failed,
        rows_skipped = daily_usage_stats.rows_skipped + excluded.rows_skipped`)
      .bind(day, input.tool, finished, failedRun, input.total, input.done, input.failed, input.skipped).first();
  }
  return {ok: true};
}

async function activateTrial(db, key, input, time) {
  const [inviteHash, deviceMac] = await Promise.all([digest(input.code), mac(key, 'device-v1', input.deviceId)]);
  const deviceHash = hex(deviceMac);
  const existing = await db.prepare(`SELECT id, generation FROM licenses WHERE invite_hash=? AND revoked_at IS NULL`)
    .bind(inviteHash).first();
  if (existing === null) return null;
  const token = 'mct_' + b64url(await mac(key, 'token-v1', `${existing.id}\0${existing.generation}\0${deviceHash}`));
  const tokenHash = await digest(token);
  const now = time();
  // SQL is the authority: even concurrent first requests, rebinding, expiry, or revocation
  // cannot make a stale handler bind a device based on the preparatory SELECT.
  const row = await db.prepare(`UPDATE licenses SET
      activated_at = COALESCE(activated_at, ?1),
      expires_at = COALESCE(expires_at, ?1 + trial_days * ${DAY_MS}),
      device_hash = ?2, token_hash = ?3
      WHERE id = ?4 AND invite_hash = ?5 AND generation = ?6 AND revoked_at IS NULL
      AND (expires_at IS NULL OR expires_at > ?1)
      AND (device_hash IS NULL OR (device_hash = ?2 AND token_hash = ?3))
      RETURNING id, expires_at`)
    .bind(now, deviceHash, tokenHash, existing.id, inviteHash, existing.generation).first();
  const grant = lease(row, now);
  if (grant === null || grant.validUntil <= time()) return null;
  await recordDeviceSeen(db, key, input.deviceId, 'trial', now);
  return {...grant, licenseToken: token};
}

async function activateShared(db, key, input, time) {
  const [codeHash, deviceMac] = await Promise.all([sharedCodeHash(key, input.code), tag(key, 'medcat.shared.device.v1', input.deviceId)]);
  const deviceHash = hex(deviceMac);
  const existing = await db.prepare(`SELECT id FROM shared_licenses WHERE code_hmac = ?1 AND revoked_at IS NULL AND expires_at > ?2`)
    .bind(codeHash, time()).first();
  if (!existing) return null;
  const token = 'mct_' + b64url(await tag(key, 'medcat.shared.token.v1', `${existing.id}\0${deviceHash}`));
  const tokenHash = await digest(token);
  const now = time();
  // INSERT/RETURNING is the linearization point: recheck revocation, expiry and
  // code lookup atomically, and make retries on one device idempotent.
  const row = await db.prepare(`INSERT INTO shared_license_devices (license_id, device_hash, token_hash, activated_at)
    SELECT id, ?2, ?3, ?4 FROM shared_licenses
     WHERE id = ?1 AND code_hmac = ?5 AND revoked_at IS NULL AND expires_at > ?4
    ON CONFLICT(license_id, device_hash) DO UPDATE SET token_hash = excluded.token_hash
     WHERE shared_license_devices.token_hash = excluded.token_hash
    RETURNING license_id AS id, (SELECT expires_at FROM shared_licenses WHERE id = ?1) AS expires_at`)
    .bind(existing.id, deviceHash, tokenHash, now, codeHash).first();
  const grant = lease(row, now);
  if (grant === null || grant.validUntil <= time()) return null;
  await recordDeviceSeen(db, key, input.deviceId, 'shared', now);
  return {...grant, licenseToken: token};
}

async function check(db, key, input, time) {
  const [tokenHash, deviceMac, sharedDeviceMac] = await Promise.all([
    digest(input.licenseToken), mac(key, 'device-v1', input.deviceId), tag(key, 'medcat.shared.device.v1', input.deviceId),
  ]);
  const now = time();
  const row = await db.prepare(`SELECT id, expires_at, 'trial' AS kind FROM licenses
      WHERE token_hash=?1 AND device_hash=?2 AND revoked_at IS NULL AND expires_at>?4
      UNION ALL
      SELECT s.id, s.expires_at, 'shared' AS kind FROM shared_license_devices AS d JOIN shared_licenses AS s ON s.id=d.license_id
      WHERE d.token_hash=?1 AND d.device_hash=?3 AND s.revoked_at IS NULL AND s.expires_at>?4 LIMIT 1`)
    .bind(tokenHash, hex(deviceMac), hex(sharedDeviceMac), now).first();
  const grant = lease(row, now);
  if (grant === null || grant.validUntil <= time()) return null;
  await recordDeviceSeen(db, key, input.deviceId, row.kind, now);
  return grant;
}

export function createHandler(time = Date.now) {
  return async (request, env) => {
    const url = new URL(request.url);
    if (url.protocol !== 'https:') return json(400, {error: 'invalid_request'});
    const isActivate = url.pathname === '/v1/activate';
    const isMode = url.pathname === '/v1/mode';
    const isTelemetry = url.pathname === '/v1/telemetry';
    if (url.search || (!isActivate && !isMode && !isTelemetry && url.pathname !== '/v1/check')) return json(404, {error: 'not_found'});
    if (request.method !== 'POST') return json(405, {error: 'invalid_request'});
    const [error, input] = await readRequest(request, isMode ? null : isTelemetry ? 'telemetry' : isActivate ? 'code' : 'licenseToken');
    if (error) return json(error, {error: 'invalid_request'});
    try {
      const source = request.headers.get('CF-Connecting-IP');
      const client = source && /^[0-9A-Fa-f:.]{1,45}$/u.test(source) ? source : 'unknown';
      if (isTelemetry) {
        const {success} = await env.TELEMETRY_LIMITER.limit({key: `telemetry:${client}`});
        if (!success) return json(429, {error: 'rate_limited'});
      }
      // Each check starts on the primary. Never accept a stale replica grant after revocation.
      const db = env.DB.withSession('first-primary');
      if (isMode) {
        const now = time();
        const activationRequired = await readActivationRequired(db);
        return json(200, {activationRequired, serverTime: now, validUntil: now + LEASE_MS});
      }
      const trial = isActivate && isTrialCode(input.code);
      if (isActivate && !trial) {
        // Human-selected codes need strict rate limiting. Fail closed if this
        // production binding is omitted; legacy high-entropy trial codes are unchanged.
        const {success} = await env.LICENSE_ACTIVATION_LIMITER.limit({key: `shared:${client}`});
        if (!success) return json(429, {error: 'rate_limited'});
      }
      const key = await rootKey(env.MEDCAT_LICENSE_SECRET);
      if (isTelemetry) {
        return json(200, await recordTelemetry(db, key, input, time()));
      }
      const grant = await (isActivate ? (trial ? activateTrial : activateShared) : check)(db, key, input, time);
      return grant === null ? json(403, {error: 'denied'}) : json(200, grant);
    } catch {
      // No request contents, secrets, IDs, or transient SDK error details in public output or logs.
      return json(503, {error: 'unavailable'});
    }
  };
}

export default {fetch: createHandler()};
