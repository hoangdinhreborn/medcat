export const ORIGIN = 'https://remote.maintaindev.id.vn';
export const PILOT_GATE = 'pilot-v1';
export const GRANT_MS = 5 * 60_000;
export const FRESH_MS = 10_000;
export const COMMAND_MS = 10_000;
export const TWO_HOURS = 2 * 60 * 60_000;
export const EIGHT_HOURS = 4 * TWO_HOURS;
const BODY_LIMIT = 1024;
const MAX_COUNT = 0xffff_ffff;
const PHASES = new Set(['preparing', 'review', 'running', 'stopping', 'stopped', 'paused', 'finished', 'failed']);
const PROGRESS_KEYS = ['phase', 'total', 'processed', 'failed', 'fileIndex', 'fileCount', 'execution', 'canRequestStart'];
const DESKTOP = /^\/api\/desktop\/([a-f0-9]{32})\/(open|sync|close)$/u;
const BROWSER = /^\/s\/([a-f0-9]{32})\/api\/(pair|status|stop|request-start)$/u;
const LANDING = /^\/s\/([a-f0-9]{32})\/$/u;
const UUID = /^[a-f0-9]{8}-[a-f0-9]{4}-[a-f0-9]{4}-[a-f0-9]{4}-[a-f0-9]{12}$/u;
const ASSETS = new Map([
  ['/index.html', 'text/html; charset=utf-8'],
  ['/app.js', 'text/javascript; charset=utf-8'],
  ['/style.css', 'text/css; charset=utf-8'],
]);
const SECURITY = {
  'Cache-Control': 'no-store, max-age=0',
  'Content-Security-Policy': "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; base-uri 'none'; frame-ancestors 'none'; form-action 'none'",
  'Cross-Origin-Resource-Policy': 'same-origin',
  'Permissions-Policy': 'camera=(), microphone=(), geolocation=()',
  'Referrer-Policy': 'no-referrer',
  'Strict-Transport-Security': 'max-age=31536000',
  'X-Content-Type-Options': 'nosniff',
  'X-Frame-Options': 'DENY',
  'X-Robots-Tag': 'noindex, nofollow, noarchive',
};

export function reply(status, body = null, headers = {}) {
  return new Response(body, {status, headers: {...SECURITY, ...headers}});
}

export function json(data) {
  return reply(200, JSON.stringify(data), {'Content-Type': 'application/json; charset=utf-8'});
}

export function route(raw) {
  const {pathname} = new URL(raw);
  if (raw !== ORIGIN + pathname) return null;
  const desktop = DESKTOP.exec(pathname);
  if (desktop) return {id: desktop[1], action: desktop[2], desktop: true, method: 'POST'};
  const browser = BROWSER.exec(pathname);
  if (browser) return {id: browser[1], action: browser[2], desktop: false, method: browser[2] === 'status' ? 'GET' : 'POST'};
  const asset = LANDING.test(pathname) ? '/index.html' : pathname === '/app.js' || pathname === '/style.css' ? pathname : null;
  return asset && {asset, contentType: ASSETS.get(asset)};
}

export function apiOrigin(request, desktop) {
  const origin = request.headers.get('Origin');
  const site = request.headers.get('Sec-Fetch-Site');
  if (desktop) return origin === null && site === null;
  return (site === null || site === 'same-origin') &&
    (request.method === 'POST' ? origin === ORIGIN : origin === null || origin === ORIGIN);
}

function isHex(value, length) {
  return typeof value === 'string' && value.length === length && !/[^a-f0-9]/u.test(value);
}
function isUuid(value) {
  return typeof value === 'string' && value.length === 36 && UUID.test(value);
}
function exact(value, keys) {
  return value !== null && typeof value === 'object' && !Array.isArray(value) &&
    Object.keys(value).length === keys.length && keys.every((key) => Object.hasOwn(value, key));
}
function count(value) {
  return Number.isInteger(value) && value >= 0 && value <= MAX_COUNT;
}
function progress(p) {
  return exact(p, PROGRESS_KEYS) && PHASES.has(p.phase) && count(p.total) &&
    count(p.processed) && p.processed <= p.total && count(p.failed) && p.failed <= p.total &&
    (p.fileCount === null || count(p.fileCount)) &&
    (p.fileIndex === null || (count(p.fileIndex) && p.fileIndex > 0 && p.fileIndex <= p.fileCount)) &&
    (p.execution === null || isUuid(p.execution)) && typeof p.canRequestStart === 'boolean' &&
    (!p.canRequestStart || p.phase === 'review');
}
export function validBody(action, body) {
  switch (action) {
    case 'open': return exact(body, ['pairProof']) && isHex(body.pairProof, 64);
    case 'sync': return exact(body, ['progress', 'reviewToken', 'startPending']) && progress(body.progress) &&
      (body.progress.canRequestStart ? isHex(body.reviewToken, 32) : body.reviewToken === null) &&
      typeof body.startPending === 'boolean' && (!body.startPending || body.progress.phase === 'review');
    case 'pair': return exact(body, ['code']) && isHex(body.code, 64);
    case 'stop': return exact(body, ['execution']) && isUuid(body.execution);
    case 'close':
    case 'request-start': return exact(body, []);
    default: return false;
  }
}

export async function readJson(request) {
  if (!/^application\/json(?:\s*;\s*charset=utf-8)?$/iu.test(request.headers.get('Content-Type') ?? '') ||
      request.headers.has('Content-Encoding')) return {error: 415};
  const length = request.headers.get('Content-Length');
  if (length !== null && !/^\d{1,10}$/u.test(length)) return {error: 400};
  if (length !== null && Number(length) > BODY_LIMIT) return {error: 413};
  if (!request.body) return {error: 400};
  const reader = request.body.getReader();
  const bytes = new Uint8Array(BODY_LIMIT);
  let size = 0;
  try {
    for (;;) {
      const {done, value} = await reader.read();
      if (done) break;
      if (value.byteLength > BODY_LIMIT - size) {
        void reader.cancel().catch(() => {});
        return {error: 413};
      }
      bytes.set(value, size);
      size += value.byteLength;
    }
    if (length !== null && Number(length) !== size) return {error: 400};
    const text = new TextDecoder('utf-8', {fatal: true, ignoreBOM: true}).decode(bytes.subarray(0, size));
    const body = JSON.parse(text);
    // All protocol field names are unique even across nested objects. Scan
    // JSON string tokens rather than accepting JSON.parse's last-key-wins.
    const names = new Set();
    for (const token of text.matchAll(/"(?:[^"\\]|\\.)*"/gsu)) {
      if (!/^\s*:/u.test(text.slice(token.index + token[0].length))) continue;
      const key = JSON.parse(token[0]);
      if (names.has(key)) return {error: 400};
      names.add(key);
    }
    return {body};
  } catch {
    return {error: 400};
  }
}

export function desktopSecret(request) {
  const header = request.headers.get('Authorization');
  const token = header?.startsWith('Bearer ') ? header.slice(7) : null;
  return isHex(token, 64) ? token : null;
}

const cookieName = (id) => `__Host-MedCatRemote-${id}`;
export function browserSecret(request, id) {
  const value = request.headers.get('Cookie');
  if (!value || value.length > 16_384) return null;
  const prefix = `${cookieName(id)}=`;
  const matches = value.split(';').map((part) => part.trim()).filter((part) => part.startsWith(prefix));
  if (matches.length !== 1) return null;
  const token = matches[0].slice(prefix.length);
  return isHex(token, 64) ? token : null;
}

export function makeCookie(id, token, lifetime) {
  return `${cookieName(id)}=${token}; Path=/; Max-Age=${Math.ceil(lifetime / 1000)}; HttpOnly; Secure; SameSite=Strict`;
}

const asHex = (bytes) => Array.from(bytes, (byte) => byte.toString(16).padStart(2, '0')).join('');
export const newSecret = () => asHex(crypto.getRandomValues(new Uint8Array(32)));
export async function digest(token) {
  return asHex(new Uint8Array(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(token))));
}
export function sameDigest(candidate, expected) {
  if (!candidate || !expected) return false;
  let difference = 0;
  for (let i = 0; i < 64; i++) difference |= candidate.charCodeAt(i) ^ expected.charCodeAt(i);
  return difference === 0;
}
