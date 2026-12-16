"use strict";

const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const test = require("node:test");
const vm = require("node:vm");

const app = fs.readFileSync(path.join(__dirname, "app.js"), "utf8");
const html = fs.readFileSync(path.join(__dirname, "index.html"), "utf8");
const origin = "https://companion.example.test/";
const pending = { paired: false, pendingApproval: true, pairCheck: "A1B2C3", startPending: false, progress: null };
const paired = { paired: true, pendingApproval: false, startPending: false, progress: null };
const flush = () => new Promise(setImmediate);
const reply = (status, data, type = "basic", contentType = null) => ({
  status, ok: status >= 200 && status < 300, type,
  headers: { get: (name) => name === "content-type" ? contentType : null },
  json: async () => data,
});

function eventTarget() {
  const listeners = new Map();
  return {
    addEventListener: (event, cb) => listeners.set(event, cb),
    dispatch: (name, event = {}) => listeners.get(name)?.(event),
  };
}

function browser({ hash = "", online = true } = {}) {
  const elements = new Map();
  const calls = [];
  const responses = [];
  const unexpected = [];
  const timers = new Map();
  let timerId = 0;
  let time = 0;
  let reloadCount = 0;
  const window = {
    ...eventTarget(),
    location: { href: origin + hash, hash, reload: () => { reloadCount += 1; } },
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
          ...eventTarget(), value: "", textContent: "", dataset: {}, attrs,
          setAttribute: (key, val) => attrs.set(key, val),
          removeAttribute: (key) => attrs.delete(key),
          toggleAttribute: (key, enable) => enable ? attrs.set(key, "") : attrs.delete(key),
          focus() { this.focused = true; },
        });
      }
      return elements.get(id);
    },
  };
  const navigator = { onLine: online };
  vm.runInNewContext(app, {
    window, document, navigator, URLSearchParams, AbortController,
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
    el, calls, queue, window, unexpected,
    posts: () => calls.filter(({ options }) => options.method === "POST"),
    reloads: () => reloadCount,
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
    async submit(value) {
      el("manual-code").value = value;
      let prevented = false;
      el("pair-form").dispatch("submit", { preventDefault: () => { prevented = true; } });
      assert.equal(prevented, true);
      assert.equal(el("manual-code").value, "");
      await flush();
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

function assertPairRequest(call, code) {
  assert.equal(call.url, "/api/pair");
  assert.equal(call.href, origin);
  assert.equal(call.options.redirect, "manual");
  assert.equal(call.options.cache, "no-store");
  assert.deepEqual(JSON.parse(call.options.body), { code });
}

test("401 reveals manual form; only explicit submit sends canonical hex and requires Windows approval", async () => {
  const b = browser();
  await b.load(reply(401));
  assert.equal(b.el("pair-form").hidden, false);
  assert.equal(b.el("pair-submit").disabled, false);
  b.el("manual-code").value = "ABCD-0123-DEF4";
  b.el("manual-code").dispatch("input");
  assert.equal(b.posts().length, 0);
  b.queue(reply(204), reply(200, pending));
  await b.submit(" AbCd-0123 deF4 ");
  assert.equal(b.posts().length, 1);
  assertPairRequest(b.posts()[0], "ABCD0123DEF4");
  assert.equal(b.el("pair-form").hidden, true);
  assert.equal(b.el("pair-comparison").hidden, false);
  assert.equal(b.el("pair-check").textContent, "A1B2C3");
  assert.equal(b.el("request-start").disabled, true);
  await b.refresh(reply(200, paired));
  assert.equal(b.el("connection-label").textContent, "Đã kết nối");
  await b.refresh(reply(401));
  assert.equal(b.el("connection-label").textContent, "Phiên kết nối đã kết thúc");
  assert.equal(b.el("pair-form").hidden, false);
  assert.equal(b.el("pair-submit").disabled, false);
  assert.deepEqual(b.unexpected, []);
});

test("invalid length, non-ASCII separators, and non-hex input are cleared and never sent", async () => {
  const b = browser();
  await b.load(reply(401));
  for (const value of ["ABCD-0123-DEF", "ABCD-0123-DEF45", "ABCD–0123-DEF4", "ABCD\u00a00123-DEF4", "ABCD-0123-GEF4", "ABCD0123DEF4\n"]) {
    await b.submit(value);
    assert.equal(b.el("manual-code").attrs.get("aria-invalid"), "true");
    assert.equal(b.el("manual-code").focused, true);
  }
  assert.equal(b.calls.length, 1);
});

test("QR clears the fragment before requesting anything; fallback never replays a QR grant", async () => {
  const b = browser({ hash: "#pair=opaque_QR-grant" });
  await b.load(reply(204), reply(200, pending));
  assert.deepEqual(b.calls.map(({ url }) => url), ["/api/pair", "/api/status"]);
  assertPairRequest(b.posts()[0], "opaque_QR-grant");
  await b.refresh(reply(401));
  await b.tick(12000);
  assert.equal(b.posts().length, 1);
  assert.equal(b.el("pair-form").hidden, false);
  assert.deepEqual(b.unexpected, []);
});

test("429, 503, and offline status disable submit without forgetting the confirmed manual form", async () => {
  const b = browser();
  await b.load(reply(401));
  await b.refresh(reply(429));
  assert.match(b.el("connection-label").textContent, /Tạm giới hạn/);
  assert.equal(b.el("pair-submit").disabled, true);
  await b.refresh(reply(503));
  assert.match(b.el("connection-label").textContent, /tạm thời/);
  assert.equal(b.el("pair-form").hidden, false);
  assert.equal(b.el("pair-submit").disabled, true);
  await b.online(false);
  assert.match(b.el("connection-label").textContent, /Mất kết nối/);
  assert.equal(b.el("refresh").disabled, true);
  await b.submit("ABCD-0123-DEF4");
  await b.online(true, reply(401));
  assert.equal(b.el("pair-submit").disabled, false);
  assert.equal(b.posts().length, 0);
  assert.deepEqual(b.unexpected, []);
});

test("pair failures reconcile with status, without reposting on recheck, wake or timers", async () => {
  for (const failure of [reply(401), reply(429), reply(503), () => { throw new TypeError("network"); }]) {
    const b = browser();
    await b.load(reply(401));
    b.queue(failure, reply(401));
    await b.submit("ABCD-0123-DEF4");
    assert.equal(b.el("pair-submit").disabled, false);
    assert.match(b.el("pair-feedback").textContent, /mã mới|không được tự gửi lại/);
    await b.refresh(reply(401));
    await b.tick(12000);
    assert.equal(b.posts().length, 1);
    assert.deepEqual(b.unexpected, []);
  }
});

test("Access interception never follows API redirects; login reload bootstraps from status only", async () => {
  const b = browser();
  await b.load(reply(401));
  b.queue(reply(0, null, "opaqueredirect"));
  await b.submit("ABCD-0123-DEF4");
  assert.equal(b.el("access-reload").hidden, false);
  assert.equal(b.el("pair-submit").disabled, true);
  assert.match(b.el("connection-detail").textContent, /đăng nhập bằng tài khoản được cấp quyền/);
  b.el("access-reload").dispatch("click");
  assert.equal(b.reloads(), 1);
  assert.equal(b.window.location.href, origin);
  await b.tick(12000);
  assert.equal(b.posts().length, 1);
  assert.deepEqual(b.unexpected, []);
  const afterLogin = browser();
  await afterLogin.load(reply(401));
  assert.equal(afterLogin.el("pair-submit").disabled, false);
  assert.equal(afterLogin.el("manual-code").value, "");
  assert.deepEqual(afterLogin.calls.map(({ url }) => url), ["/api/status"]);
});

test("initial Access redirect or HTML login does not masquerade as unpaired status", async () => {
  for (const response of [reply(0, null, "opaqueredirect"), reply(401, null, "basic", "text/html; charset=utf-8")]) {
    const b = browser();
    await b.load(response);
    assert.equal(b.el("pair-form").hidden, true);
    assert.equal(b.el("access-reload").hidden, false);
    await b.refresh(reply(401));
    assert.equal(b.el("pair-submit").disabled, false);
    assert.equal(b.el("access-reload").hidden, true);
    assert.equal(b.posts().length, 0);
  }
});

test("offline QR boot and restoring a page never submit unsent credentials", async () => {
  const b = browser({ hash: "#pair=unused", online: false });
  await b.load();
  assert.equal(b.window.location.href, origin);
  await b.online(true, reply(401));
  b.el("manual-code").value = "ABCD-0123-DEF4";
  b.window.dispatch("pagehide");
  assert.equal(b.el("manual-code").value, "");
  b.queue(reply(401));
  b.window.dispatch("pageshow", { persisted: true });
  await flush();
  assert.equal(b.posts().length, 0);
  assert.deepEqual(b.unexpected, []);
});
