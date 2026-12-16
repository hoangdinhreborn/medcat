import {
  apiOrigin, browserSecret, COMMAND_MS, desktopSecret, digest, EIGHT_HOURS, FRESH_MS,
  GRANT_MS, json, makeCookie, newSecret, ORIGIN, PILOT_GATE, readJson, reply, route,
  sameDigest, TWO_HOURS, validBody,
} from './protocol.mjs';

const STATE = 'relay-v1';
// A share is bounded even if a client claims unlimited distinct executions.
const MAX_COMMANDS = 512;

function enabled(env) {
  return env.RELAY_ENABLED === PILOT_GATE && (env.RELAY_SESSION_HOURS === '2' || env.RELAY_SESSION_HOURS === '8') &&
    typeof env.SHARES?.idFromName === 'function' &&
    [env.REGISTER_LIMITER, env.REGISTER_BUDGET, env.API_LIMITER].every((binding) => typeof binding?.limit === 'function');
}

async function serveAsset(request, env, target) {
  if (request.method !== 'GET' && request.method !== 'HEAD') return reply(405, null, {Allow: 'GET, HEAD'});
  // Don't forward cookies, Range, or conditional and identity headers to assets.
  const asset = await env.ASSETS.fetch(new Request(ORIGIN + target.asset, {redirect: 'manual'}));
  if (asset.status !== 200) return reply(503);
  if (request.method === 'HEAD') await asset.body?.cancel();
  return reply(200, request.method === 'HEAD' ? null : asset.body, {'Content-Type': target.contentType});
}

export default {
  async fetch(request, env) {
    try {
      const target = route(request.url);
      if (!target || !enabled(env)) return reply(404);
      if (target.asset) return await serveAsset(request, env, target);
      if (request.method !== target.method) return reply(405, null, {Allow: target.method});
      if (!apiOrigin(request, target.desktop)) return reply(403);

      // CF overwrites this header at its public edge; never trust forwarded IP
      // headers supplied by the request. Do not put IPs into the DO payload.
      const ip = request.headers.get('CF-Connecting-IP');
      if (!ip || ip.length > 64 || !/^[a-f0-9:.]{3,64}$/iu.test(ip)) return reply(503);
      if (target.action === 'open') {
        if (!(await env.REGISTER_LIMITER.limit({key: ip})).success ||
            !(await env.REGISTER_BUDGET.limit({key: 'pilot-open'})).success) return reply(429, null, {'Retry-After': '60'});
      } else if (!(await env.API_LIMITER.limit({key: ip})).success) {
        return reply(429, null, {'Retry-After': '60'});
      }

      const token = target.desktop ? desktopSecret(request) : browserSecret(request, target.id);
      if (!token && target.action !== 'pair') return reply(401);
      let body = null;
      if (target.method === 'POST') {
        const parsed = await readJson(request);
        if (parsed.error) return reply(parsed.error);
        if (!validBody(target.action, parsed.body)) return reply(400);
        body = parsed.body;
      }
      const secret = target.action === 'pair' ? newSecret() : null;
      const [credential, browserHash, reviewHash] = await Promise.all([
        digest(target.action === 'pair' ? body.code : token),
        secret === null ? null : digest(secret),
        body?.reviewToken ? digest(body.reviewToken) : null,
      ]);
      // The DO is addressable only by this binding, not by any network route.
      // Never forward raw desktop/QR/browser credentials or arbitrary headers.
      if (target.action === 'pair') body = null;
      const object = env.SHARES.get(env.SHARES.idFromName(target.id));
      const result = await object.fetch(new Request(request.url, {
        method: 'POST', body: JSON.stringify({credential, browserHash, reviewHash, body}),
        headers: {'Content-Type': 'application/json'},
      }));
      if (secret !== null && result.status === 204) {
        const lifetime = Number(result.headers.get('X-Relay-Lifetime-Ms'));
        if (!Number.isSafeInteger(lifetime) || lifetime <= 0 || lifetime > EIGHT_HOURS) return reply(503);
        return reply(204, null, {'Set-Cookie': makeCookie(target.id, secret, lifetime)});
      }
      return result;
    } catch {
      // No user input, credential, or payload in errors or logs.
      return reply(503);
    }
  },
};

function nextAlarm(s) {
  if (!s) return null;
  if (!s.desktop) return s.purgeAt;
  return Math.min(s.expiresAt, s.pairProof ? s.grantUntil : Infinity,
    s.progress ? s.syncedAt + FRESH_MS : Infinity,
    s.command?.until ?? Infinity, s.startEchoUntil ?? Infinity);
}

function clean(record, now) {
  if (!record || now >= record.purgeAt) return [null, Boolean(record)];
  if (!record.desktop) return [record, false];
  if (now >= record.expiresAt || (record.pairProof && now >= record.grantUntil)) {
    return [{purgeAt: record.purgeAt}, true];
  }
  let dirty = false;
  if (record.progress && (now < record.syncedAt || now >= record.syncedAt + FRESH_MS)) {
    record.progress = null;
    record.syncedAt = null;
    record.reviewHash = null;
    record.reviewSeen = null;
    record.command = null;
    record.startPending = false;
    record.startEchoUntil = null;
    dirty = true;
  }
  if (record.command && now >= record.command.until) {
    record.command = null;
    dirty = true;
  }
  if (record.startEchoUntil !== null && now >= record.startEchoUntil) {
    record.startEchoUntil = null;
    dirty = true;
  }
  return [record, dirty];
}

function stopAllowed(p, execution) {
  return (p.phase === 'preparing' || p.phase === 'running') && p.execution === execution;
}
function startAllowed(p, reviewHash, startPending) {
  return p.phase === 'review' && p.canRequestStart && reviewHash !== null && !startPending;
}
function commandKey(kind, scope) {
  return `${kind}:${scope}`;
}

export class RelayShare {
  constructor(ctx, env) {
    this.ctx = ctx;
    this.env = env;
  }

  async fetch(request) {
    // An internal caller cannot dispatch one share path to a different object.
    const r = route(request.url);
    if (!enabled(this.env) || !r?.id || request.method !== 'POST' ||
        !this.env.SHARES.idFromName(r.id).equals(this.ctx.id)) return reply(404);
    const input = await request.json();
    return await this.update((s, now, set) => this.execute(s, now, set, r, input));
  }

  async update(operation) {
    return await this.ctx.storage.transaction(async (tx) => {
      const stored = await tx.get(STATE);
      const now = Date.now();
      let [record, dirty] = clean(stored, now);
      const write = (value) => { record = value; dirty = true; };
      const result = operation(record, now, write);
      if (dirty) {
        if (record) await tx.put(STATE, record);
        else await tx.delete(STATE);
        const deadline = nextAlarm(record);
        if (deadline === null) await tx.deleteAlarm();
        else await tx.setAlarm(deadline);
      }
      return result;
    });
  }

  async alarm() {
    await this.update((record, _now, set) => {
      // Re-arm the next deadline even for a delayed/retried obsolete alarm.
      set(record);
    });
  }

  execute(s, now, set, {action, desktop}, {credential, browserHash, reviewHash, body}) {
    if (action === 'open') {
      if (s) return s.desktop && !sameDigest(credential, s.desktop) ? reply(401) : reply(409);
      set({
        desktop: credential, pairProof: body.pairProof, grantUntil: now + GRANT_MS, browser: null,
        expiresAt: now + (this.env.RELAY_SESSION_HOURS === '8' ? EIGHT_HOURS : TWO_HOURS), purgeAt: now + EIGHT_HOURS,
        progress: null, syncedAt: null, reviewHash: null, reviewSeen: null, startPending: false, startEchoUntil: null,
        command: null, consumed: [],
      });
      return reply(204);
    }
    if (!s?.desktop) return reply(401);
    if (action === 'pair') {
      if (!sameDigest(credential, s.pairProof)) return reply(401);
      if (!s.progress) return reply(503);
      s.pairProof = null;
      s.grantUntil = null;
      s.browser = browserHash;
      set(s);
      return reply(204, null, {'X-Relay-Lifetime-Ms': String(s.expiresAt - now)});
    }
    if (!sameDigest(credential, desktop ? s.desktop : s.browser)) return reply(401);
    if (action === 'close') {
      set({purgeAt: s.purgeAt});
      return reply(204);
    }
    if (action === 'sync') {
      const {progress, startPending, reviewToken} = body;
      // Recheck delivery against the *incoming* desktop projection. A heartbeat
      // cannot claim an old queued action after changing phase or revision.
      let command = null;
      const queued = s.command;
      if (queued?.kind === 'stop' && stopAllowed(progress, queued.scope)) {
        command = {kind: 'stop', execution: queued.scope};
      } else if (queued?.kind === 'requestStart' && startAllowed(progress, reviewHash, startPending) &&
                 sameDigest(reviewHash, queued.scope)) {
        command = {kind: 'requestStart', reviewToken};
        s.startEchoUntil = queued.until;
      }
      if (reviewHash !== s.reviewHash || progress.phase !== 'review' || startPending) {
        s.reviewSeen = null;
        s.startEchoUntil = null;
      }
      s.command = null;
      s.progress = progress;
      s.syncedAt = now;
      s.reviewHash = reviewHash;
      s.startPending = startPending;
      // A durable commit consumes the command before the response becomes visible.
      set(s);
      return json({paired: s.browser !== null, command});
    }
    if (!s.progress) return reply(action === 'status' ? 503 : 409);
    if (action === 'status') {
      const startPending = s.startPending || s.command?.kind === 'requestStart' || s.startEchoUntil !== null;
      const canStart = startAllowed(s.progress, s.reviewHash, false) && s.consumed.length < MAX_COMMANDS &&
        !s.consumed.includes(commandKey('requestStart', s.reviewHash));
      const seen = canStart && !startPending ? s.reviewHash : null;
      if (s.reviewSeen !== seen) {
        s.reviewSeen = seen;
        set(s);
      }
      return json({paired: true, pendingApproval: false, progress: {...s.progress, canRequestStart: canStart}, startPending});
    }
    if (s.command || s.consumed.length >= MAX_COMMANDS) return reply(409);
    const stop = action === 'stop';
    const kind = stop ? 'stop' : 'requestStart';
    const scope = stop ? body.execution : s.reviewHash;
    if (stop ? !stopAllowed(s.progress, scope) :
        !startAllowed(s.progress, scope, s.startPending) || !sameDigest(s.reviewSeen, scope)) return reply(409);
    const key = commandKey(kind, scope);
    if (s.consumed.includes(key)) return reply(409);
    s.consumed.push(key);
    s.command = {kind, scope, until: now + COMMAND_MS};
    if (!stop) s.reviewSeen = null;
    set(s);
    return reply(204);
  }
}
