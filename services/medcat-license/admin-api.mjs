// Call only after the admin Worker's Cloudflare Access JWT authorization.
// The origin and custom header below are browser CSRF defenses, not authentication.
import {decryptSharedCode, encryptSharedCode, isSharedCode, rootKey, sharedCodeHash} from './shared-crypto.mjs';

const MAX_BODY = 1024;
const MAX_DAYS = 3650;
const DAY_MS = 86_400_000;
const DEFAULT_DAYS = 14;
const FULL_ID = /^mcl_[A-Za-z0-9_-]{22}$/u;
const ALLOWED_KEYS = new Set(['action', 'licenseId', 'days', 'code', 'expiresAt', 'activationRequired']);
const STATUS_SQL = `CASE
  WHEN revoked_at IS NOT NULL THEN 'revoked'
  WHEN expires_at IS NULL THEN 'unactivated'
  WHEN expires_at <= ?1 THEN 'expired'
  WHEN device_hash IS NULL THEN 'unbound'
  ELSE 'active' END`;

function json(status, data) {
  const headers = {
    'Content-Type': 'application/json; charset=utf-8',
    'Cache-Control': 'no-store',
    'X-Content-Type-Options': 'nosniff',
  };
  if (status === 405) headers.Allow = 'GET, POST';
  return new Response(JSON.stringify(data), {status, headers});
}

async function readInput(request) {
  const length = request.headers.get('content-length');
  if (length !== null && (!/^\d{1,8}$/u.test(length) || Number(length) > MAX_BODY)) {
    return {error: 413};
  }
  const type = request.headers.get('content-type')?.split(';', 1)[0].trim().toLowerCase();
  const encoding = request.headers.get('content-encoding');
  if (type !== 'application/json' || (encoding !== null && encoding !== 'identity') || !request.body) {
    return {error: 400};
  }
  const reader = request.body.getReader();
  try {
    const bytes = new Uint8Array(MAX_BODY);
    let size = 0;
    for (;;) {
      const chunk = await reader.read();
      if (chunk.done) break;
      if (size + chunk.value.byteLength > MAX_BODY) {
        void reader.cancel().catch(() => {});
        return {error: 413};
      }
      bytes.set(chunk.value, size);
      size += chunk.value.byteLength;
    }
    if (length !== null && Number(length) !== size) return {error: 400};
    return {value: JSON.parse(new TextDecoder('utf-8', {fatal: true}).decode(bytes.subarray(0, size)))};
  } catch {
    return {error: 400};
  } finally {
    reader.releaseLock();
  }
}

function validInput(input) {
  if (!input || typeof input !== 'object' || Array.isArray(input) || !Object.hasOwn(input, 'action')
      || Object.keys(input).some(key => !ALLOWED_KEYS.has(key))) return false;
  const hasId = Object.hasOwn(input, 'licenseId');
  const hasDays = Object.hasOwn(input, 'days');
  const hasCode = Object.hasOwn(input, 'code');
  const hasExpiry = Object.hasOwn(input, 'expiresAt');
  const hasMode = Object.hasOwn(input, 'activationRequired');
  const validDays = Number.isSafeInteger(input.days) && input.days >= 1 && input.days <= MAX_DAYS;
  const validExpiry = Number.isSafeInteger(input.expiresAt) && input.expiresAt > 0;
  if (input.action === 'setActivationMode') {
    return !hasId && !hasDays && !hasCode && !hasExpiry && typeof input.activationRequired === 'boolean';
  }
  if (hasMode) return false;
  if (input.action === 'createShared') return !hasId && !hasDays && validExpiry && (!hasCode || isSharedCode(input.code));
  if (hasCode) return false;
  if (input.action === 'create') return !hasId && !hasExpiry && (!hasDays || validDays);
  if (!hasId || typeof input.licenseId !== 'string' || input.licenseId.length !== 26 || !FULL_ID.test(input.licenseId)) return false;
  if (input.action === 'setExpiry') return !hasDays && validExpiry;
  if (hasExpiry) return false;
  if (input.action === 'extend') return hasDays && validDays;
  return (input.action === 'unbind' || input.action === 'revoke' || input.action === 'reveal') && !hasDays;
}

function issue(prefix, size) {
  const random = crypto.getRandomValues(new Uint8Array(size));
  return prefix + btoa(String.fromCharCode(...random)).replaceAll('+', '-').replaceAll('/', '_').replace(/=+$/u, '');
}

async function inviteHash(code) {
  const hash = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(code));
  return Array.from(new Uint8Array(hash), byte => byte.toString(16).padStart(2, '0')).join('');
}

async function readActivationRequired(db) {
  const row = await db.prepare(`SELECT value FROM settings WHERE key = ?1`).bind('activation_required').first();
  if (!row) return false;
  if (row.value === '1') return true;
  if (row.value === '0') return false;
  throw new Error('setting');
}

async function listLicenses(db, now) {
  const activationRequired = await readActivationRequired(db);
  const {results} = await db.prepare(`WITH listed AS (
    SELECT id AS licenseId, ${STATUS_SQL} AS status, 'trial' AS mode,
      trial_days AS days, created_at AS createdAt, activated_at AS activatedAt, expires_at AS expiresAt,
      device_hash IS NOT NULL AS trialBound, 0 AS revealable FROM licenses
    UNION ALL
    SELECT id, CASE WHEN revoked_at IS NOT NULL THEN 'revoked' WHEN expires_at <= ?1 THEN 'expired' ELSE 'active' END,
      'shared', NULL, created_at, NULL, expires_at, 0, revoked_at IS NULL AND expires_at > ?1 AND code_ciphertext IS NOT NULL
      FROM shared_licenses ORDER BY createdAt DESC, licenseId LIMIT 1000
  ) SELECT licenseId, status, mode, days, createdAt, expiresAt, revealable,
    CASE WHEN mode = 'trial' THEN activatedAt ELSE
      (SELECT min(activated_at) FROM shared_license_devices WHERE license_id = licenseId) END AS activatedAt,
    CASE WHEN mode = 'trial' THEN trialBound ELSE
      (SELECT count(*) FROM shared_license_devices WHERE license_id = licenseId) END AS deviceCount
    FROM listed ORDER BY createdAt DESC, licenseId`).bind(now).all();
  return {activationRequired, licenses: results.map(row => ({...row, bound: row.deviceCount > 0, revealable: row.revealable === 1}))};
}

async function mutate(db, input, now, secret, time) {
  const {action, licenseId, days, expiresAt} = input;
  switch (action) {
    case 'setActivationMode': {
      const row = await db.prepare(`INSERT INTO settings(key, value, updated_at) VALUES(?1, ?2, ?3)
        ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at
        RETURNING value`)
        .bind('activation_required', input.activationRequired ? '1' : '0', now).first();
      if (!row) throw new Error('mode');
      return {activationRequired: row.value === '1'};
    }
    case 'createShared': {
      const code = input.code ?? issue('mcs_', 32);
      const id = issue('mcl_', 16);
      const key = await rootKey(secret);
      const hash = await sharedCodeHash(key, code);
      const {iv, ciphertext} = await encryptSharedCode(key, id, code, hash);
      const current = time();
      const row = await db.prepare(`INSERT INTO shared_licenses(id, code_hmac, code_iv, code_ciphertext, created_at, expires_at)
        SELECT ?1, ?2, ?3, ?4, ?5, ?6 WHERE ?6 > ?5 AND NOT EXISTS (SELECT 1 FROM licenses WHERE id = ?1)
        ON CONFLICT(code_hmac) DO NOTHING
        RETURNING id AS licenseId, 'shared' AS mode, 'active' AS status, expires_at AS expiresAt`)
        .bind(id, hash, iv, ciphertext, current, expiresAt).first();
      return row ? {...row, code} : null;
    }
    case 'reveal': {
      const row = await db.prepare(`SELECT id, code_hmac, code_iv, code_ciphertext, expires_at
        FROM shared_licenses WHERE id = ?1 AND revoked_at IS NULL AND expires_at > ?2 AND code_ciphertext IS NOT NULL`)
        .bind(licenseId, now).first();
      if (!row) return null;
      const code = await decryptSharedCode(await rootKey(secret), row);
      return time() < row.expires_at ? {licenseId, mode: 'shared', expiresAt: row.expires_at, code} : null;
    }
    case 'setExpiry':
      return db.prepare(`UPDATE shared_licenses SET expires_at = ?1
        WHERE id = ?2 AND revoked_at IS NULL AND code_ciphertext IS NOT NULL AND ?1 > ?3
        RETURNING id AS licenseId, 'shared' AS mode, expires_at AS expiresAt, 'active' AS status`)
        .bind(expiresAt, licenseId, now).first();
    case 'create': {
      const code = issue('mci_', 32);
      const id = issue('mcl_', 16);
      const row = await db.prepare(`INSERT INTO licenses(id, invite_hash, trial_days, created_at)
        VALUES(?1, ?2, ?3, ?4) RETURNING id AS licenseId, 'unactivated' AS status`)
        .bind(id, await inviteHash(code), days ?? DEFAULT_DAYS, now).first();
      if (!row) throw new Error('create');
      return {...row, code};
    }
    case 'extend':
      return db.prepare(`UPDATE licenses SET expires_at = max(?1, expires_at) + ?2
        WHERE id = ?3 AND activated_at IS NOT NULL AND revoked_at IS NULL
        AND max(?1, expires_at) + ?2 <= ?4
        RETURNING id AS licenseId, expires_at AS expiresAt, ${STATUS_SQL} AS status`)
        .bind(now, days * DAY_MS, licenseId, now + MAX_DAYS * DAY_MS).first();
    case 'unbind': {
      const code = issue('mci_', 32);
      const row = await db.prepare(`UPDATE licenses SET invite_hash = ?2, device_hash = NULL,
        token_hash = NULL, generation = generation + 1 WHERE id = ?3 AND revoked_at IS NULL
        RETURNING id AS licenseId, expires_at AS expiresAt, ${STATUS_SQL} AS status`)
        .bind(now, await inviteHash(code), licenseId).first();
      return row ? {...row, code} : null;
    }
    case 'revoke': {
      const row = await db.prepare(`UPDATE licenses SET revoked_at = COALESCE(revoked_at, ?1),
        token_hash = NULL, device_hash = NULL WHERE id = ?2
        RETURNING id AS licenseId, 'revoked' AS status`).bind(now, licenseId).first();
      if (row) return row;
      return db.prepare(`UPDATE shared_licenses SET revoked_at = COALESCE(revoked_at, ?1),
        code_iv = NULL, code_ciphertext = NULL WHERE id = ?2
        RETURNING id AS licenseId, 'shared' AS mode, 'revoked' AS status`).bind(now, licenseId).first();
    }
  }
  throw new Error('action');
}

export async function handleAdminApi(request, env, {origin, time = Date.now} = {}) {
  const url = new URL(request.url);
  if (url.protocol !== 'https:' || url.origin !== origin) return json(403, {error: 'forbidden'});
  if (url.pathname !== '/admin/api/licenses' || url.search) return json(404, {error: 'not_found'});
  if (request.method !== 'GET' && request.method !== 'POST') return json(405, {error: 'invalid_request'});

  let input;
  if (request.method === 'POST') {
    if (request.headers.get('origin') !== origin || request.headers.get('x-medcat-admin') !== '1') {
      return json(403, {error: 'forbidden'});
    }
    const parsed = await readInput(request);
    if (parsed.error || !validInput(parsed.value)) return json(parsed.error || 400, {error: 'invalid_request'});
    input = parsed.value;
  }
  try {
    const now = time();
    if (!Number.isSafeInteger(now) || now < 0 || now > Number.MAX_SAFE_INTEGER - MAX_DAYS * DAY_MS) throw new Error('time');
    if (input?.expiresAt && (input.expiresAt <= now || input.expiresAt > now + MAX_DAYS * DAY_MS)) return json(400, {error: 'invalid_request'});
    const db = env.DB.withSession('first-primary');
    if (!input) return json(200, await listLicenses(db, now));
    const result = await mutate(db, input, now, env.MEDCAT_LICENSE_SECRET, time);
    if (!result) return json(409, {error: input.action === 'createShared' ? 'code_in_use' : 'not_eligible'});
    return json(input.action === 'create' || input.action === 'createShared' ? 201 : 200, result);
  } catch {
    // Never disclose SQL, binding errors, codes, credentials, or IDs through error responses or logs.
    return json(503, {error: 'unavailable'});
  }
}
