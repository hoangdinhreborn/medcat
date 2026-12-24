import publicLicensing from './worker.mjs';
import {handleAdmin, ORIGIN, ADMIN_ROOT, LEGACY_ORIGIN} from './admin-worker.mjs';
import {handleHome} from './home-worker.mjs';

export default {
  fetch(request, env) {
    const url = new URL(request.url);
    // Keep the original public API, including response semantics, available on both
    // custom domains. The legacy hostname never exposes administrative routes.
    if (url.origin === ORIGIN && (url.pathname === '/admin' || url.pathname.startsWith(ADMIN_ROOT))) {
      return handleAdmin(request, env);
    }
    // Anonymous download homepage and its static assets. Only the canonical host
    // serves it; no D1 or admin bindings are touched on this path.
    if (url.origin === ORIGIN && (url.pathname === '/' || url.pathname.startsWith('/_home/'))) {
      return handleHome(request, env);
    }
    if (url.origin === LEGACY_ORIGIN || url.origin === ORIGIN) return publicLicensing.fetch(request, env);
    // No alternate hostname can serve the admin console, public API or asset binding.
    return new Response(null, {status:404,headers:{'Cache-Control':'no-store','X-Content-Type-Options':'nosniff'}});
  },
};
