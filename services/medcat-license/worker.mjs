// Public, invite-only MedCat licensing front door. No Medinet credentials or PHI.
import {isActivationCode, isTrialCode, rootKey, sharedCodeHash, tag} from './shared-crypto.mjs';

const DAY_MS = 86_400_000;
const LEASE_MS = 300_000;
const MAX_BODY = 1024;
const utf8 = new TextEncoder();
const tokenPattern = /^mct_[A-Za-z0-9_-]{43}$/u;
const devicePattern = /^[A-Za-z0-9_-]{16,128}$/u;
const match = (pattern, value) => typeof value === 'string' && !/[^\x21-\x7e]/u.test(value) && pattern.test(value);
const hex = bytes => Array.from(bytes, n => n.toString(16).padStart(2, '0')).join('');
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

async function readRequest(request, field) {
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
    if (field === null) return Object.keys(body).length === 0 ? [0, body] : [400];
    if (Object.keys(body).length !== 2
      || !Object.hasOwn(body, 'deviceId') || !Object.hasOwn(body, field) || !match(devicePattern, body.deviceId)
      || !(field === 'code' ? isActivationCode(body.code) : match(tokenPattern, body.licenseToken))) return [400];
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
  return grant === null || grant.validUntil <= time() ? null : {...grant, licenseToken: token};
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
  return grant === null || grant.validUntil <= time() ? null : {...grant, licenseToken: token};
}

async function check(db, key, input, time) {
  const [tokenHash, deviceMac, sharedDeviceMac] = await Promise.all([
    digest(input.licenseToken), mac(key, 'device-v1', input.deviceId), tag(key, 'medcat.shared.device.v1', input.deviceId),
  ]);
  const now = time();
  const row = await db.prepare(`SELECT id, expires_at FROM licenses
      WHERE token_hash=?1 AND device_hash=?2 AND revoked_at IS NULL AND expires_at>?4
      UNION ALL
      SELECT s.id, s.expires_at FROM shared_license_devices AS d JOIN shared_licenses AS s ON s.id=d.license_id
      WHERE d.token_hash=?1 AND d.device_hash=?3 AND s.revoked_at IS NULL AND s.expires_at>?4 LIMIT 1`)
    .bind(tokenHash, hex(deviceMac), hex(sharedDeviceMac), now).first();
  const grant = lease(row, now);
  return grant === null || grant.validUntil <= time() ? null : grant;
}

export function createHandler(time = Date.now) {
  return async (request, env) => {
    const url = new URL(request.url);
    if (url.protocol !== 'https:') return json(400, {error: 'invalid_request'});
    const isActivate = url.pathname === '/v1/activate';
    const isMode = url.pathname === '/v1/mode';
    if (url.search || (!isActivate && !isMode && url.pathname !== '/v1/check')) return json(404, {error: 'not_found'});
    if (request.method !== 'POST') return json(405, {error: 'invalid_request'});
    const [error, input] = await readRequest(request, isMode ? null : isActivate ? 'code' : 'licenseToken');
    if (error) return json(error, {error: 'invalid_request'});
    try {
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
        const source = request.headers.get('CF-Connecting-IP');
        const client = source && /^[0-9A-Fa-f:.]{1,45}$/u.test(source) ? source : 'unknown';
        const {success} = await env.LICENSE_ACTIVATION_LIMITER.limit({key: `shared:${client}`});
        if (!success) return json(429, {error: 'rate_limited'});
      }
      const key = await rootKey(env.MEDCAT_LICENSE_SECRET);
      const grant = await (isActivate ? (trial ? activateTrial : activateShared) : check)(db, key, input, time);
      return grant === null ? json(403, {error: 'denied'}) : json(200, grant);
    } catch {
      // No request contents, secrets, IDs, or transient SDK error details in public output or logs.
      return json(503, {error: 'unavailable'});
    }
  };
}

export default {fetch: createHandler()};
