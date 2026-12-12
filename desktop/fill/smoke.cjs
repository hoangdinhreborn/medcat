"use strict";

// Run with Electron from the repository: electron desktop/fill/smoke.cjs
const assert = require("node:assert/strict");
const { spawn } = require("node:child_process");
const { once } = require("node:events");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { setTimeout: delay } = require("node:timers/promises");
const { app, BrowserWindow, dialog, Menu, session } = require("electron");

const ORIGIN = "https://quanlyskcd.medinet.org.vn";
const EXTERNAL = "https://offline-blocked.invalid/";
const SCRIPT = "medinet-dien-nhanh.user.js";
const PARTITION = "persist:medinet-dien-nhanh";
const FIXTURE_ARG = "--offline-fixture";
const argIndex = process.argv.indexOf(FIXTURE_ARG);

function createAppDirectory(scratch) {
  const stage = path.join(scratch, "stage");
  fs.mkdirSync(stage);
  fs.copyFileSync(path.join(__dirname, "main.cjs"), path.join(stage, "main.cjs"));
  fs.copyFileSync(path.join(__dirname, "../..", SCRIPT), path.join(stage, SCRIPT));
}

async function runSmoke() {
  const scratch = fs.mkdtempSync(path.join(os.tmpdir(), "medinet-fill-smoke-"));
  try {
    createAppDirectory(scratch);
    const child = spawn(process.execPath, [__filename, FIXTURE_ARG, scratch], { stdio: "inherit" });
    const watchdog = setTimeout(() => child.kill(), 30_000);
    try {
      const [code, signal] = await once(child, "close");
      assert.equal(code, 0, `Offline fixture process failed (code ${code}, signal ${signal})`);
    } finally {
      clearTimeout(watchdog);
    }
  } finally {
    fs.rmSync(scratch, { recursive: true, force: true, maxRetries: 8 });
  }
}

function fixtureHTML() {
  return `<!doctype html><meta charset="utf-8"><title>Synthetic Medinet</title>
    <div class="DoiTuong_M13"><dx-tag-box></dx-tag-box></div>
    <div class="NgayKham"><dx-date-box></dx-date-box></div>
    <iframe src="/frame" id="child"></iframe>
    <script>
      localStorage.setItem("medinet-fill-hanhchinh-v1", JSON.stringify({ ngayKham: "2025-01-02" }));
      const box = document.querySelector("dx-date-box");
      let current;
      const instance = { option(name, value) {
        if (arguments.length > 1) {
          current = value;
          box.dataset.updated = "yes";
        }
        return current;
      } };
      if (location.pathname === "/fixture") {
        window.DevExpress = { ui: { dxDateBox: { getInstance: el => el === box && instance } } };
      } else {
        window.jQuery = el => ({ dxDateBox: action => el === box && action === "instance" && instance });
      }
    </script>`;
}

async function waitFor(check, message, timeout = 5_000) {
  const deadline = Date.now() + timeout;
  while (Date.now() < deadline) {
    if (await check()) return;
    await delay(50);
  }
  assert.fail(message);
}

async function runFixture(scratch) {
  const profileDir = path.join(scratch, "profile");
  fs.mkdirSync(profileDir);
  app.setPath("userData", profileDir);
  app.commandLine.appendSwitch("disable-background-networking");
  // HTTP(S) stays in fixture handlers. A loopback-only proxy is a backstop.
  app.commandLine.appendSwitch("proxy-server", "http://127.0.0.1:1");
  app.commandLine.appendSwitch("proxy-bypass-list", "<-loopback>");

  let profile;
  const requested = [];
  const unexpected = [];
  let offline = true;
  const intercept = ({ url }) => {
    requested.push(url);
    const target = new URL(url);
    if (target.origin === ORIGIN) {
      if (target.pathname === "/") return Response.redirect(`${ORIGIN}/fixture`);
      if (target.pathname === "/redirect-out") return Response.redirect(EXTERNAL);
      if (target.pathname === "/offline" && offline) return Response.error();
      if (["/fixture", "/form2", "/offline"].includes(target.pathname)) {
        return new Response(fixtureHTML(), { headers: { "Content-Type": "text/html; charset=utf-8" } });
      }
      if (target.pathname === "/frame") {
        return new Response("<title>Synthetic child</title>", { headers: { "Content-Type": "text/html" } });
      }
      if (target.pathname === "/favicon.ico") return new Response(null, { status: 204 });
    }
    unexpected.push(url);
    return Response.error();
  };
  app.once("ready", () => {
    profile = session.fromPartition(PARTITION);
    profile.protocol.handle("https", intercept);
    profile.protocol.handle("http", intercept);
  });

  const notices = [];
  dialog.showMessageBox = async (_window, options) => {
    notices.push(options.message);
    return { response: 1 };
  };
  dialog.showErrorBox = (_title, content) => console.error(content);

  const didCreate = once(app, "browser-window-created");
  require(path.join(scratch, "stage", "main.cjs"));
  const [, window] = await didCreate;
  const contents = window.webContents;
  assert(profile.isPersistent());
  assert.notEqual(profile.storagePath, session.defaultSession.storagePath);
  assert.equal(contents.session, profile);
  const script = (source) => contents.executeJavaScript(source);
  const mount = (url) => waitFor(async () => contents.getURL() === url &&
    await script('document.querySelectorAll("#mt-fill-root").length === 1 && !!document.getElementById("mt-fill-root").shadowRoot.querySelector("#mtfHanhChinhBtn")'),
  `Expected one Điền nhanh panel at ${url}`);
  const exerciseDateWidget = async () => {
    await script('document.getElementById("mt-fill-root").shadowRoot.getElementById("mtfHanhChinhBtn").click()');
    await waitFor(() => script('document.querySelector("dx-date-box").dataset.updated === "yes"'),
      "Synthetic page-world date widget was not updated");
  };
  const menuItems = Menu.getApplicationMenu().items[0].submenu.items;
  const clickMenu = (index) => menuItems[index].click(null, window, {});
  const go = (url) => script(`void (location.href = ${JSON.stringify(url)})`);

  await mount(`${ORIGIN}/fixture`);
  assert.equal(await script('document.getElementById("child").contentDocument.title'), "Synthetic child");
  assert.equal(await script('document.getElementById("child").contentDocument.querySelector("#mt-fill-root")'), null);
  assert.deepEqual(await script('[typeof require, typeof process, typeof ipcRenderer]'), Array(3).fill("undefined"));
  assert.equal(await script('window.open("/form2") === null && window.open("https://offline-blocked.invalid/") === null'), true);
  assert.equal(BrowserWindow.getAllWindows().length, 1);
  assert.equal(await script('navigator.permissions.query({ name: "geolocation" }).then(p => p.state)'), "denied");
  await exerciseDateWidget(); // DevExpress page global.
  await profile.cookies.set({ url: ORIGIN, name: "offline_fixture", value: "yes", expirationDate: Date.now() / 1000 + 120 });

  await go("/form2");
  await mount(`${ORIGIN}/form2`);
  await exerciseDateWidget(); // jQuery instance fallback in the same page world.
  assert.equal((await profile.cookies.get({ name: "offline_fixture" })).length, 1);
  assert.equal((await session.defaultSession.cookies.get({ name: "offline_fixture" })).length, 0);
  clickMenu(0); // Back
  await mount(`${ORIGIN}/fixture`);
  clickMenu(1); // Forward
  await mount(`${ORIGIN}/form2`);
  clickMenu(2); // Reload
  await mount(`${ORIGIN}/form2`);
  assert.equal(await script('document.querySelector("dx-date-box").dataset.updated ?? null'), null);

  for (const url of [EXTERNAL, `http://${new URL(ORIGIN).host}/`, `${ORIGIN}:444/`, `${ORIGIN}.invalid/`]) {
    const next = once(contents, "will-frame-navigate");
    await go(url);
    const [event] = await next;
    assert.equal(event.url, url);
    assert(event.defaultPrevented, `Should block document navigation to ${url}`);
  }
  const redirect = once(contents, "will-redirect");
  await go("/redirect-out");
  const [event] = await redirect;
  assert.equal(event.url, EXTERNAL);
  assert(event.defaultPrevented, "Should block cross-origin HTTP redirect");
  assert.equal(contents.getURL(), `${ORIGIN}/form2`);
  assert(requested.includes(`${ORIGIN}/redirect-out`));
  assert.deepEqual(unexpected, []);

  await go("/offline");
  await waitFor(() => notices.length === 1, "Expected friendly offline notice");
  assert.equal(notices[0], "Không thể tải trang Medinet.");
  offline = false;
  clickMenu(2);
  await mount(`${ORIGIN}/offline`);
  assert.deepEqual(unexpected, []);
  console.log("Điền nhanh offline smoke passed: page-world mount and widgets, isolated profile, navigation and permission guards, reload/history, offline retry.");
}

const run = argIndex === -1 ? runSmoke() : runFixture(process.argv[argIndex + 1]);
run.then(() => app.exit(0)).catch((error) => {
  console.error(error);
  app.exit(1);
});
