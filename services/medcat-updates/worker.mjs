import {FEED_PATH, HISTORY_PATH, INSTALLER, ORIGIN, parseHistory, parseManifest, releasePath} from './protocol.mjs';

const release = /^\/updates\/releases\/([0-9]{1,9}\.[0-9]{1,9}\.[0-9]{1,9})\/MedCat-Windows-x64\.exe$/u;
const common = {'Cache-Control': 'no-store', 'Referrer-Policy': 'no-referrer', 'X-Content-Type-Options': 'nosniff'};
function error(status, extra = {}) {
  return new Response(null, {status, headers: {...common, ...extra}});
}
export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    if (url.origin !== ORIGIN || request.url.includes('?')) return error(404);
    const path = url.pathname;
    const feed = path === FEED_PATH;
    const history = path === HISTORY_PATH;
    const metadata = feed || history;
    if (!metadata) {
      const match = release.exec(path);
      if (!match) return error(404);
      try { if (releasePath(match[1]) !== path) return error(404); } catch { return error(404); }
    }
    if (request.method !== 'GET' && request.method !== 'HEAD') return error(405, {Allow: 'GET, HEAD'});
    let asset;
    try {
      // No incoming cookies, credentials, Range or conditional headers are forwarded.
      // Asset paths have already matched our exact URL allowlist.
      asset = await env.ASSETS.fetch(new Request(ORIGIN + path, {method: metadata ? 'GET' : request.method, redirect: 'manual'}));
    } catch { return error(503); }
    if (asset.status !== 200) return asset.status === 404 ? error(404) : error(503);
    if (metadata) {
      let bytes;
      try {
        bytes = await asset.arrayBuffer();
        if (feed) parseManifest(bytes);
        else parseHistory(bytes);
      } catch { return error(503); }
      return new Response(request.method === 'HEAD' ? null : bytes, {headers: {
        ...common, 'Content-Type': 'application/json; charset=utf-8', 'Content-Length': String(bytes.byteLength),
      }});
    }
    const headers = new Headers({...common,
      'Content-Type': 'application/octet-stream',
      'Content-Disposition': `attachment; filename="${INSTALLER}"`,
      'Cache-Control': 'public, max-age=31536000, immutable, no-transform',
    });
    const length = asset.headers.get('content-length');
    if (length !== null && /^[0-9]+$/u.test(length)) headers.set('Content-Length', length);
    const etag = asset.headers.get('etag');
    if (etag !== null) headers.set('ETag', etag);
    return new Response(request.method === 'HEAD' ? null : asset.body, {headers});
  },
};
