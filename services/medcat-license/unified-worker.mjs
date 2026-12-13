import publicLicensing from './worker.mjs';
import {handleAdmin, ORIGIN, ADMIN_ROOT} from './admin-worker.mjs';

export const LEGACY_ORIGIN = 'https://license.maintaindev.id.vn';

export default {
  fetch(request, env) {
    const url = new URL(request.url);
    // Keep the original public API, including response semantics, available on both
    // custom domains. The legacy hostname never exposes administrative routes.
    if (url.origin === ORIGIN && (url.pathname === '/admin' || url.pathname.startsWith(ADMIN_ROOT))) {
      return handleAdmin(request, env);
    }
    if (url.origin === LEGACY_ORIGIN || url.origin === ORIGIN) return publicLicensing.fetch(request, env);
    // No alternate hostname can serve the admin console, public API or asset binding.
    return new Response(null, {status:404,headers:{'Cache-Control':'no-store','X-Content-Type-Options':'nosniff'}});
  },
};
