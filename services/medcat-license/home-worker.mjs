export const ORIGIN = 'https://medcat.maintaindev.id.vn';
export const HOME_ROOT = '/_home/';

// Static files the public homepage may load from the shared assets binding.
// Paths are relative to the admin-dist directory; the homepage build is staged
// into admin-dist/_home by stage-admin.mjs. Nothing else is reachable.
const HOME_CONTENT_TYPES = new Map([
  ['.html', 'text/html; charset=utf-8'],
  ['.js', 'text/javascript; charset=utf-8'],
  ['.css', 'text/css; charset=utf-8'],
  ['.png', 'image/png'],
  ['.svg', 'image/svg+xml'],
  ['.ico', 'image/x-icon'],
  ['.woff2', 'font/woff2'],
  ['.txt', 'text/plain; charset=utf-8'],
]);

const HOME_SECURITY = {
  'Cache-Control': 'public, max-age=300',
  // The homepage ships one tiny inline bootstrap script (js class + embedded
  // release manifest). Everything else loads from this origin under /_home/.
  'Content-Security-Policy': "default-src 'none'; script-src 'self' 'unsafe-inline'; style-src 'self'; font-src 'self'; img-src 'self' data:; connect-src 'self'; base-uri 'none'; frame-ancestors 'none'; form-action 'none'",
  'Referrer-Policy': 'no-referrer',
  'X-Content-Type-Options': 'nosniff',
  'X-Frame-Options': 'DENY',
  'Permissions-Policy': 'camera=(), microphone=(), geolocation=()',
};

export function homeAsset(pathname) {
  if (pathname === '/') return ['_home/index.html', 'text/html; charset=utf-8'];
  if (!pathname.startsWith(HOME_ROOT)) return null;
  const sub = pathname.slice(HOME_ROOT.length);
  if (!sub || sub.includes('..') || sub.includes('\\') || sub.startsWith('/')) return null;
  const match = /\.[a-z0-9]+$/iu.exec(sub);
  if (!match) return null;
  const mime = HOME_CONTENT_TYPES.get(match[0].toLowerCase());
  if (!mime) return null;
  if (sub === 'index.html') return ['_home/index.html', mime];
  if (/^icon\.png$/u.test(sub)) return [`_home/${sub}`, mime];
  if (/^assets\/[A-Za-z0-9_-]+\.(?:js|css|woff2)$/u.test(sub)) return [`_home/${sub}`, mime];
  if (/^licenses\/[A-Za-z0-9_-]+\.txt$/u.test(sub)) return [`_home/${sub}`, mime];
  return null;
}

function rejectHome(status, text) {
  return new Response(text, {
    status,
    headers: {
      ...HOME_SECURITY,
      'Cache-Control': 'no-store',
      'Content-Type': 'text/plain; charset=utf-8',
    },
  });
}

/**
 * Serves the public homepage at `/` and its static assets under `/_home/`.
 * The homepage is anonymous; it never touches D1, session helpers or Access.
 */
export async function handleHome(request, env) {
  const url = new URL(request.url);
  if (url.origin !== ORIGIN || url.search) return rejectHome(404, 'Không tìm thấy.');
  if (request.method !== 'GET' && request.method !== 'HEAD') {
    return rejectHome(405, 'Phương thức không hỗ trợ.');
  }
  const asset = homeAsset(url.pathname);
  if (!asset) return rejectHome(404, 'Không tìm thấy.');
  const [path, type] = asset;
  let response;
  try {
    response = await env.ASSETS.fetch(new Request(ORIGIN + '/' + path, { method: 'GET', redirect: 'manual' }));
  } catch {
    return rejectHome(503, 'Tạm thời không phục vụ được.');
  }
  if (response.status === 404) return rejectHome(404, 'Không tìm thấy.');
  if (!response.ok) return rejectHome(503, 'Tạm thời không phục vụ được.');
  return new Response(request.method === 'HEAD' ? null : response.body, {
    headers: {
      ...HOME_SECURITY,
      'Content-Type': type,
      'Cache-Control': type.startsWith('text/html') ? 'no-cache' : HOME_SECURITY['Cache-Control'],
    },
  });
}
