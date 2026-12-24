import {handleAdminApi} from './admin-api.mjs';

export const ORIGIN = 'https://medcat.maintaindev.id.vn';
// Legacy licensing hostname kept for backward-compatible /v1/* requests only.
export const LEGACY_ORIGIN = 'https://license.maintaindev.id.vn';
export const ADMIN_ROOT = '/admin/';
const encoder = new TextEncoder();
const CONTENT_TYPES = new Map([
  ['.html', 'text/html; charset=utf-8'],
  ['.js', 'text/javascript; charset=utf-8'],
  ['.css', 'text/css; charset=utf-8'],
  ['.txt', 'text/plain; charset=utf-8'],
  ['.json', 'application/json; charset=utf-8'],
  ['.svg', 'image/svg+xml'],
  ['.png', 'image/png'],
  ['.ico', 'image/x-icon'],
  ['.woff2', 'font/woff2'],
]);
const security = {
  'Cache-Control': 'no-store',
  // Next.js App Router static export embeds bootstrap hydration scripts inside HTML.
  'Content-Security-Policy': "default-src 'none'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self'; connect-src 'self'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'",
  'Referrer-Policy': 'no-referrer',
  'X-Content-Type-Options': 'nosniff',
  'X-Frame-Options': 'DENY',
  'Permissions-Policy': 'camera=(), microphone=(), geolocation=()',
};
const base64 = x => Uint8Array.from(atob(x.replaceAll('-', '+').replaceAll('_', '/')), c => c.charCodeAt(0));
const object = part => JSON.parse(new TextDecoder('utf-8',{fatal:true}).decode(base64(part)));
const reject = (status, text) => new Response(text, {status, headers:{...security, 'Content-Type':'text/plain; charset=utf-8'}});

export function accessConfig(env) {
  try {
    const cfg = JSON.parse(env.MEDCAT_ADMIN_ACCESS);
    if (!/^[a-z0-9][a-z0-9-]{0,62}$/.test(cfg.team) || !/^[a-f0-9]{64}$/.test(cfg.aud) || typeof cfg.email !== 'string' || cfg.email.length > 254 || !/^[^\s@]+@[^\s@]+$/.test(cfg.email)) return null;
    return {issuer:`https://${cfg.team}.cloudflareaccess.com`, aud:cfg.aud, email:cfg.email.toLowerCase()};
  } catch { return null; }
}

const keyCache = new Map();
async function loadKeys(issuer) {
  const cached = keyCache.get(issuer);
  if (cached && Date.now() < cached.until) return cached.keys;
  // Cloudflare Workers can reject redirect:'error' without a compatibility flag.
  // Manual mode never follows a redirect; accept only the exact endpoint's 200.
  const r = await fetch(`${issuer}/cdn-cgi/access/certs`, {redirect:'manual', signal:AbortSignal.timeout(4000)});
  if (r.status !== 200) throw new Error('keys unavailable');
  const text = await r.text();
  if (text.length > 32768) throw new Error('invalid keys');
  const {keys} = JSON.parse(text);
  if (!Array.isArray(keys) || keys.length > 16) throw new Error('invalid keys');
  keyCache.set(issuer, {keys, until:Date.now()+60_000});
  return keys;
}

export function accessCredential(headers) {
  const assertion = headers.get('Cf-Access-Jwt-Assertion');
  if (assertion !== null) return assertion;
  // Access can deliver the application assertion as a cookie. It receives the
  // same full cryptographic validation; reject ambiguous cookie values.
  const cookie = headers.get('Cookie');
  if (!cookie || cookie.length > 16384) return null;
  const values = cookie.split(';').map(part => part.trim()).filter(part => part.startsWith('CF_Authorization='));
  return values.length === 1 ? values[0].slice('CF_Authorization='.length) : null;
}

export async function authorized(jwt, cfg, keys = loadKeys, now = Math.floor(Date.now()/1000)) {
  return await accessProblem(jwt, cfg, keys, now) === null;
}

async function accessProblem(jwt, cfg, keys = loadKeys, now = Math.floor(Date.now()/1000)) {
  if (!cfg || !jwt || jwt.length > 8192 || !/^[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+$/.test(jwt)) return 'A02';
  try {
    const [h,p,s] = jwt.split('.');
    const header = object(h), claims = object(p);
    if (header.alg !== 'RS256' || typeof header.kid !== 'string' || !/^[A-Za-z0-9_-]{1,128}$/.test(header.kid) || header.crit !== undefined) return 'A02';
    if (claims.iss !== cfg.issuer || !Array.isArray(claims.aud) || !claims.aud.includes(cfg.aud)) return 'A03';
    if (!Number.isSafeInteger(claims.exp) || claims.exp <= now || !Number.isSafeInteger(claims.iat) || claims.iat > now + 30
      || (claims.nbf !== undefined && (!Number.isSafeInteger(claims.nbf) || claims.nbf > now))) return 'A04';
    let published;
    try { published = await keys(cfg.issuer); } catch { return 'A05'; }
    const jwk = published.find(k => k.kid === header.kid && k.kty === 'RSA' && (k.alg === undefined || k.alg === 'RS256'));
    if (!jwk) return 'A05';
    const key = await crypto.subtle.importKey('jwk', jwk, {name:'RSASSA-PKCS1-v1_5',hash:'SHA-256'},false,['verify']);
    if (!await crypto.subtle.verify('RSASSA-PKCS1-v1_5',key,base64(s),encoder.encode(`${h}.${p}`))) return 'A02';
    if (claims.type !== 'app' || typeof claims.sub !== 'string' || !claims.sub
      || typeof claims.email !== 'string' || claims.email.toLowerCase() !== cfg.email) return 'A06';
    return null;
  } catch { return 'A02'; }
}

function resolveAdminAsset(pathname) {
  if (!pathname.startsWith(ADMIN_ROOT)) return null;
  const sub = pathname.slice(ADMIN_ROOT.length);
  if (!sub) return ['/index.html', CONTENT_TYPES.get('.html')];
  if (sub.includes('..') || sub.includes('\\') || sub === 'index.html' || sub.endsWith('/')) return null;
  const extMatch = /\.[a-z0-9]+$/iu.exec(sub);
  if (!extMatch) return null;
  const mime = CONTENT_TYPES.get(extMatch[0].toLowerCase());
  if (!mime) return null;
  if (!/^(?:_next\/static\/[A-Za-z0-9_.-]+(?:\/[A-Za-z0-9_.-]+)+|favicon\.ico)$/u.test(sub)) {
    return null;
  }
  return [`/${sub}`, mime];
}

export async function handleAdmin(request, env) {
  const url = new URL(request.url);
  if (url.origin !== ORIGIN || url.search) return reject(404,'Không tìm thấy.');
  if (url.pathname === '/admin' && request.method === 'GET') {
    return new Response(null,{status:308,headers:{...security,Location:ADMIN_ROOT}});
  }
  const asset = request.method === 'GET' ? resolveAdminAsset(url.pathname) : null;
  const api = url.pathname === '/admin/api/licenses' || url.pathname === '/admin/api/analytics';
  if (!asset && !api) return reject(404,'Không tìm thấy.');
  const cfg = accessConfig(env);
  if (!cfg) return reject(503,'Trang quản trị chưa cấu hình đăng nhập.');
  const assertion = accessCredential(request.headers);
  if (!assertion) return reject(403,'Không nhận được phiên Cloudflare Access. Hãy mở lại trang trong cửa sổ ẩn danh. (A01)');
  const problem = await accessProblem(assertion,cfg);
  if (problem) return reject(403,`Phiên Cloudflare Access không được MedCat xác minh. Hãy đăng nhập lại bằng email quản trị. (${problem})`);
  if (api) {
    const response = await handleAdminApi(request, env, {origin:ORIGIN});
    const headers = new Headers(response.headers);
    for (const [k,v] of Object.entries(security)) headers.set(k,v);
    return new Response(response.body,{status:response.status,headers});
  }
  const [path,type] = asset;
  // Fetch from the private assets binding only after Access validation. Do not
  // forward cookies, assertion headers or any requested path to this binding.
  const response = await env.ASSETS.fetch(new Request(ORIGIN+path));
  if (!response.ok) return reject(404,'Không tìm thấy.');
  return new Response(response.body,{headers:{...security,'Content-Type':type}});
}
