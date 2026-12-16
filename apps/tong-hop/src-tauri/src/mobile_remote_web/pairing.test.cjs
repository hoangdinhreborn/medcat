"use strict";

const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const test = require("node:test");
const vm = require("node:vm");

const app = fs.readFileSync(path.join(__dirname, "app.js"), "utf8");
const html = fs.readFileSync(path.join(__dirname, "index.html"), "utf8");
const origin = "https://companion.example.test/";
const qrGrant = "0123456789abcdef".repeat(4);
const qrHash = `#pair=${qrGrant}`;
const pending = { paired: false, pendingApproval: true, pairCheck: "A1B2C3", startPending: false, progress: null };
const paired = { paired: true, pendingApproval: false, startPending: false, progress: null };
const inReview = { ...paired, progress: {
  phase: "review", total: 2, processed: 0, failed: 0, fileIndex: null, fileCount: null,
  execution: "attempt", canRequestStart: true,
} };
const flush = () => new Promise(setImmediate);
const reply = (status, data, type = "basic", contentType = null) => ({
  status, ok: status >= 200 && status < 300, type,
  headers: { get: (name) => ({ "content-type": contentType, location: "https://access.example.test/login" })[name] ?? null },
  json: async () => data,
});

function eventTarget() {
  const listeners = new Map();
  return {
    addEventListener: (event, cb) => listeners.set(event, cb),
    dispatch: (name, event = {}) => listeners.get(name)?.(event),
  };
}

function browser({ hash = "", query = "", pathname = "/", online = true } = {}) {
  const elements = new Map();
  const calls = [];
  const responses = [];
  const unexpected = [];
  const navigations = [];
  const timers = new Map();
  let timerId = 0;
  let time = 0;
  const window = {
    ...eventTarget(),
    location: { href: new URL(pathname + query + hash, origin).href, pathname, hash, replace: (url) => {
      navigations.push(new URL(url, window.location.href).href);
    } },
    history: { replaceState: (_state, _title, href) => {
      window.location.href = href;
      window.location.hash = new URL(href).hash;
    } },
    setTimeout: (fn, delay) => { timers.set(++timerId, { fn, due: time + delay }); return timerId; },
    clearTimeout: (id) => timers.delete(id),
  };
  const document = {
    ...eventTarget(),
    visibilityState: "visible",
    getElementById(id) {
      if (!elements.has(id)) {
        assert.match(html, new RegExp(`id="${id}"`));
        const attrs = new Map();
        elements.set(id, {
          ...eventTarget(), textContent: "", dataset: {},
          setAttribute: (key, val) => attrs.set(key, val),
          removeAttribute: (key) => attrs.delete(key),
          toggleAttribute: (key, enable) => enable ? attrs.set(key, "") : attrs.delete(key),
        });
      }
      return elements.get(id);
    },
  };
  const navigator = { onLine: online };
  vm.runInNewContext(app, {
    window, document, navigator, AbortController,
    performance: { now: () => time },
    fetch: async (url, options) => {
      calls.push({ url, options, href: window.location.href });
      if (responses.length === 0) { unexpected.push(url); throw new Error("unexpected fetch"); }
      return responses.shift()();
    },
    // Deliberately no local/session storage or logging APIs in this runtime.
  });
  const el = (id) => document.getElementById(id);
  const queue = (...items) => responses.push(...items.map((item) => typeof item === "function" ? item : () => item));
  return {
    el, calls, queue, window, unexpected, navigations,
    posts: () => calls.filter(({ options }) => options.method === "POST"),
    async load(...items) { queue(...items); document.dispatch("DOMContentLoaded"); await flush(); },
    async tick(ms) {
      const until = time + ms;
      while (true) {
        const next = [...timers].sort((a, b) => a[1].due - b[1].due)[0];
        if (!next || next[1].due > until) break;
        const [id, timer] = next;
        timers.delete(id);
        time = timer.due;
        timer.fn();
        await flush();
      }
      time = until;
    },
    async refresh(...items) { queue(...items); el("refresh").dispatch("click"); await flush(); },
    async online(value, ...items) {
      queue(...items);
      navigator.onLine = value;
      window.dispatch(value ? "online" : "offline");
      await flush();
    },
  };
}

function assertPairRequest(call, href = origin, path = "/api/pair") {
  assert.equal(call.url, path);
  assert.equal(call.href, href);
  assert.equal(call.options.redirect, "manual");
  assert.equal(call.options.mode, "same-origin");
  assert.equal(call.options.credentials, "same-origin");
  assert.equal(call.options.cache, "no-store");
  assert.equal(call.options.referrer, "");
  assert.deepEqual(JSON.parse(call.options.body), { code: qrGrant });
}

test("relay QR scopes every request and starts paired without Windows comparison", async () => {
  const share = "/s/" + "0011223344556677".repeat(2) + "/";
  const b = browser({ hash: qrHash, pathname: share });
  await b.load(reply(204), reply(200, inReview));
  await b.tick(550);
  assertPairRequest(b.posts()[0], new URL(share, origin).href, `${share}api/pair`);
  assert.equal(b.calls[1].url, `${share}api/status`);
  assert.equal(b.el("connection-label").textContent, "Đã kết nối");
  assert.equal(b.el("pair-comparison").hidden, true);
  assert.equal(b.el("access-login").hidden, true);
  b.queue(reply(204), reply(200, { ...inReview, startPending: true }));
  b.el("request-start").dispatch("click");
  await flush();
  assert.equal(b.posts()[1].url, `${share}api/request-start`);
  assert.deepEqual(b.unexpected, []);
});

test("a relay redirect is never followed and must not offer Cloudflare login", async () => {
  const share = "/s/" + "aaaa1111".repeat(4) + "/";
  const b = browser({ pathname: share, hash: qrHash });
  await b.load(reply(0, null, "opaqueredirect"), reply(503, null));
  await b.tick(550);
  assert.equal(b.posts().length, 1);
  assert.equal(b.posts()[0].url, `${share}api/pair`);
  assert.equal(b.posts()[0].options.redirect, "manual");
  assert.deepEqual(b.navigations, []);
  assert.equal(b.el("access-login").hidden, true);
});

test("QR-only markup has no entry form and unauthenticated status offers QR instructions", async () => {
  assert.doesNotMatch(html, /<(?:form|input|textarea)\b|type="submit"/i);
  assert.match(html, /<script src="\/app\.js"><\/script>\s*<link rel="stylesheet"/);
  const b = browser();
  await b.load(reply(401));
  assert.match(b.el("connection-detail").textContent, /Quét mã QR/);
  assert.equal(b.el("request-start").disabled, true);
  assert.equal(b.el("request-stop").disabled, true);
  assert.deepEqual(b.calls.map(({ url }) => url), ["/api/status"]);
});

test("QR strips the fragment before exchange, posts once, and requires Windows approval", async () => {
  const b = browser({ hash: qrHash });
  assert.equal(b.window.location.href, origin);
  assert.deepEqual(b.calls, []);
  await b.load(reply(204), reply(200, { ...pending, pairCheck: null }));
  assert.deepEqual(b.calls.map(({ url }) => url), ["/api/pair", "/api/status"]);
  assertPairRequest(b.posts()[0]);
  assert.match(b.el("connection-detail").textContent, /Đừng duyệt ghép cặp trên Windows/);
  assert.equal(b.el("pair-comparison").hidden, true);
  await b.refresh(reply(200, pending));
  assert.equal(b.el("pair-comparison").hidden, false);
  assert.equal(b.el("pair-check").textContent, "A1B2C3");
  assert.match(b.el("connection-detail").textContent, /Chỉ duyệt trên Windows.*trùng nhau/);
  assert.equal(b.el("request-start").disabled, true);
  assert.equal(b.el("request-stop").disabled, true);
  await b.refresh(reply(200, inReview));
  assert.equal(b.el("connection-label").textContent, "Đã kết nối");
  assert.equal(b.el("request-start").disabled, false);
  await b.refresh(reply(401));
  assert.equal(b.el("connection-label").textContent, "Phiên kết nối đã kết thúc");
  assert.equal(b.el("request-start").disabled, true);
  await b.tick(12000);
  assert.equal(b.posts().length, 1);
  assert.deepEqual(b.unexpected, []);
});

test("malformed or foreign fragments are stripped, and a query token is never used to pair", async () => {
  for (const hash of ["#other", "#pair=", "#pair=ABCD0123DEF4", `${qrHash}f`, `#pair=${qrGrant.toUpperCase()}`,
    `${qrHash}&pair=${qrGrant}`, `${qrHash.slice(0, -1)}%66`, `${qrHash.slice(0, -1)}\n`]) {
    const b = browser({ hash });
    await b.load(reply(401));
    assert.equal(b.window.location.href, origin);
    assert.deepEqual(b.calls.map(({ url }) => url), ["/api/status"]);
  }
  const queryOnly = browser({ query: `?pair=${qrGrant}` });
  await queryOnly.load(reply(401));
  assert.deepEqual(queryOnly.calls.map(({ url }) => url), ["/api/status"]);
});

test("429, 503 and offline status invalidate data and controls without a credential retry", async () => {
  const b = browser({ hash: qrHash });
  await b.load(reply(204), reply(200, inReview));
  assert.equal(b.el("request-start").disabled, false);
  await b.refresh(reply(429));
  assert.match(b.el("connection-label").textContent, /Tạm giới hạn/);
  assert.equal(b.el("request-start").disabled, true);
  await b.refresh(reply(503));
  assert.match(b.el("connection-label").textContent, /tạm thời/);
  assert.equal(b.el("request-start").disabled, true);
  await b.online(false);
  assert.match(b.el("connection-label").textContent, /Mất kết nối/);
  assert.equal(b.el("refresh").disabled, true);
  await b.online(true, reply(200, inReview));
  assert.equal(b.el("request-start").disabled, false);
  assert.equal(b.posts().length, 1);
  assert.deepEqual(b.unexpected, []);
});

test("expired snapshots and status replies from before going offline cannot authorize a control", async () => {
  const b = browser();
  await b.load(reply(200, inReview));
  assert.equal(b.el("request-start").disabled, false);
  let completeStatus;
  b.queue(() => new Promise((resolve) => { completeStatus = resolve; }));
  await b.tick(9000);
  b.el("request-start").dispatch("click");
  await flush();
  assert.equal(b.posts().length, 0);
  await b.online(false);
  completeStatus(reply(200, inReview));
  await flush();
  assert.equal(b.el("request-start").disabled, true);
  await b.online(true, reply(401));
  assert.equal(b.el("request-start").disabled, true);
  assert.deepEqual(b.unexpected, []);
});

test("QR failures reconcile with status without reposting on refresh or timers", async () => {
  for (const failure of [reply(401), reply(429), reply(503), () => { throw new TypeError("network"); }]) {
    const b = browser({ hash: qrHash });
    await b.load(failure, reply(401));
    assert.match(b.el("pair-feedback").textContent, /không chấp nhận mã QR|không được tự gửi lại/);
    await b.refresh(reply(401));
    await b.tick(12000);
    assert.equal(b.posts().length, 1);
    assert.deepEqual(b.unexpected, []);
  }
});

test("Access redirect before app load can lose the fragment; login alone does not pair, rescanning does", async () => {
  // Access interrupted the top-level QR navigation. After login only the bare URL loads.
  const afterLogin = browser();
  await afterLogin.load(reply(401));
  assert.match(afterLogin.el("pair-feedback").textContent, /trên điện thoại.*mở địa chỉ HTTPS.*đăng nhập.*quét lại cùng mã QR.*trình duyệt/);
  assert.deepEqual(afterLogin.calls.map(({ url }) => url), ["/api/status"]);
  const rescanned = browser({ hash: qrHash });
  await rescanned.load(reply(204), reply(200, pending));
  assert.equal(rescanned.posts().length, 1);
  assertPairRequest(rescanned.posts()[0]);
});

test("Access interception of a QR POST requires top-level reauth without forwarding or replay", async () => {
  for (const intercepted of [reply(0, null, "opaqueredirect"), reply(307), reply(308),
    reply(401, null, "basic", "text/html; charset=utf-8")]) {
    const b = browser({ query: "?ignored=1", hash: qrHash });
    await b.load(intercepted);
    assert.equal(b.el("access-login").hidden, false);
    assert.match(b.el("pair-feedback").textContent, /Mã không được tự gửi lại.*quét lại cùng mã QR/);
    assert.deepEqual(b.navigations, []);
    b.el("access-login").dispatch("click");
    assert.deepEqual(b.navigations, [origin]);
    await b.tick(12000);
    assert.deepEqual(b.calls.map(({ url }) => url), ["/api/pair"]);
    assertPairRequest(b.posts()[0], `${origin}?ignored=1`);
    assert.deepEqual(b.unexpected, []);
    const afterLogin = browser();
    await afterLogin.load(reply(401));
    assert.deepEqual(afterLogin.calls.map(({ url }) => url), ["/api/status"]);
  }
});

test("Access interception of initial status or status after QR is not a pairing failure", async () => {
  for (const hash of ["", qrHash]) {
    const b = browser({ hash });
    await b.load(...(hash ? [reply(204)] : []), reply(0, null, "opaqueredirect"));
    assert.equal(b.el("connection-label").textContent, "Kiểm tra đăng nhập");
    assert.equal(b.el("access-login").hidden, false);
    const status = b.calls.at(-1);
    assert.equal(status.options.redirect, "manual");
    assert.equal(status.options.body, undefined);
    b.el("access-login").dispatch("click");
    assert.deepEqual(b.navigations, [origin]);
    const afterLogin = browser();
    await afterLogin.load(hash ? reply(200, pending) : reply(401));
    assert.deepEqual(afterLogin.calls.map(({ url }) => url), ["/api/status"]);
    assert.equal(afterLogin.el("access-login").hidden, true);
    assert.equal(afterLogin.el("pair-comparison").hidden, !hash);
    assert.equal(b.posts().length, hash ? 1 : 0);
  }
});

test("offline QR boot and bfcache restore never submit unsent credentials", async () => {
  const b = browser({ hash: qrHash, online: false });
  await b.load();
  assert.equal(b.window.location.href, origin);
  assert.deepEqual(b.calls, []);
  await b.online(true, reply(401));
  b.window.dispatch("pagehide");
  b.queue(reply(401));
  b.window.dispatch("pageshow", { persisted: true });
  await flush();
  assert.equal(b.posts().length, 0);
  assert.deepEqual(b.unexpected, []);
});
