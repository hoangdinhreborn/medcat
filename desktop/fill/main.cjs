"use strict";

const { createHash } = require("node:crypto");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const { app, BrowserWindow, dialog, Menu, session, webFrameMain } = require("electron");

const TITLE = "Điền nhanh · Medinet";
const ORIGIN = "https://quanlyskcd.medinet.org.vn";
const HOME = `${ORIGIN}/`;
const PARTITION = "persist:medinet-dien-nhanh";
const SCRIPT_NAME = "medinet-dien-nhanh.user.js";
// Hash of the reviewed userscript, normalized to LF and without a UTF-8 BOM.
const SCRIPT_SHA256 = "37783e4c4203e57e2c28239c37880e71dd56c47e53b2aff543e49f22c2fe5687";

function isMedinetURL(value) {
  try {
    const url = new URL(value);
    return url.protocol === "https:" && url.origin === ORIGIN && !url.username && !url.password;
  } catch {
    return false;
  }
}

function readPageScript() {
  const source = readFileSync(join(__dirname, SCRIPT_NAME), "utf8")
    .replace(/^\uFEFF/, "").replace(/\r\n/g, "\n");
  if (createHash("sha256").update(source).digest("hex") !== SCRIPT_SHA256) {
    throw new Error("Unexpected Điền nhanh userscript digest");
  }
  // The browser-side check is repeated using the live Window/Location so a
  // navigation between frame validation and execution cannot run the userscript elsewhere.
  return `if (this === this.top && this.location.protocol === "https:" &&
    this.location.origin === ${JSON.stringify(ORIGIN)} && this.document.readyState === "complete" && this.document.body) {\n${source}\n}`;
}

function restrictSession(profile) {
  profile.setPermissionCheckHandler(() => false);
  profile.setPermissionRequestHandler((_contents, _permission, callback) => callback(false));
  profile.setDevicePermissionHandler(() => false);
  profile.setDisplayMediaRequestHandler((_request, callback) => callback({}));
  profile.on("will-download", (event) => event.preventDefault());
  // Restrict document loads, not API calls or other subresources needed by Medinet.
  profile.webRequest.onBeforeRequest(({ resourceType, url }, callback) => {
    const isDocument = resourceType === "mainFrame" || resourceType === "subFrame";
    callback({ cancel: isDocument && !isMedinetURL(url) });
  });
}

function openWindow(pageScript, profile) {
  const window = new BrowserWindow({
    title: TITLE,
    width: 1360,
    height: 900,
    minWidth: 800,
    minHeight: 600,
    webPreferences: {
      session: profile,
      sandbox: true,
      contextIsolation: true,
      nodeIntegration: false,
      nodeIntegrationInSubFrames: false,
      nodeIntegrationInWorker: false,
      webSecurity: true,
      allowRunningInsecureContent: false,
      webviewTag: false,
      devTools: false,
      navigateOnDragDrop: false,
      safeDialogs: true
    }
  });
  const contents = window.webContents;
  contents.setWindowOpenHandler(() => ({ action: "deny" }));
  contents.on("will-attach-webview", (event) => event.preventDefault());
  contents.on("page-title-updated", (event) => event.preventDefault());

  const blockOtherOrigins = (event) => {
    if (!isMedinetURL(event.url)) event.preventDefault();
  };
  contents.on("will-frame-navigate", blockOtherOrigins);
  contents.on("will-redirect", blockOtherOrigins);

  contents.on("did-frame-finish-load", (_event, isMainFrame, processId, routingId) => {
    if (!isMainFrame || contents.isDestroyed()) return;
    const frame = webFrameMain.fromId(processId, routingId);
    if (!frame || frame.isDestroyed() || frame.detached || frame !== contents.mainFrame ||
        frame.origin !== ORIGIN || !isMedinetURL(frame.url)) return;
    // The real Medinet widgets are page-world globals. No preload, IPC, or host API is exposed.
    void frame.executeJavaScript(pageScript).catch(() => {
      // A redirect or window close can invalidate the target while execution is queued.
      if (!contents.isDestroyed() && !frame.isDestroyed() && !frame.detached && frame === contents.mainFrame) {
        console.warn("Điền nhanh: không thể khởi chạy công cụ trên trang hiện tại.");
      }
    });
  });

  let failedURL = null;
  let showingLoadError = false;
  const load = (url) => {
    if (!window.isDestroyed() && isMedinetURL(url)) void contents.loadURL(url).catch(() => {});
  };
  contents.on("did-navigate", () => { failedURL = null; });
  contents.on("did-fail-load", async (_event, code, _description, url, isMainFrame) => {
    if (!isMainFrame || code === -3 /* ERR_ABORTED */ || !isMedinetURL(url) || window.isDestroyed()) return;
    failedURL = url;
    if (showingLoadError) return;
    showingLoadError = true;
    try {
      const { response } = await dialog.showMessageBox(window, {
        type: "warning",
        title: TITLE,
        message: "Không thể tải trang Medinet.",
        detail: "Kiểm tra kết nối mạng, rồi chọn Thử lại hoặc dùng Điều hướng → Tải lại.",
        buttons: ["Thử lại", "Đóng thông báo"],
        defaultId: 0,
        cancelId: 1,
        noLink: true
      });
      showingLoadError = false;
      if (response === 0 && failedURL) load(failedURL);
    } catch {
      showingLoadError = false;
    }
  });

  function stepHistory(offset) {
    if (window.isDestroyed()) return;
    const history = contents.navigationHistory;
    if (!history.canGoToOffset(offset)) return;
    const index = history.getActiveIndex() + offset;
    const entry = history.getEntryAtIndex(index);
    if (entry && isMedinetURL(entry.url)) history.goToIndex(index);
  }
  const menu = Menu.buildFromTemplate([
    { label: "Điều hướng", submenu: [
      { label: "Quay lại", accelerator: "Alt+Left", click: () => stepHistory(-1) },
      { label: "Tiến tới", accelerator: "Alt+Right", click: () => stepHistory(1) },
      { label: "Tải lại", accelerator: "Ctrl+R", click: () => {
        if (window.isDestroyed()) return;
        if (failedURL) load(failedURL);
        else if (isMedinetURL(contents.getURL())) contents.reload();
        else load(HOME);
      } },
      { type: "separator" },
      { role: "quit", label: "Thoát" }
    ] },
    { label: "Chỉnh sửa", submenu: [
      { role: "cut", label: "Cắt" },
      { role: "copy", label: "Sao chép" },
      { role: "paste", label: "Dán" },
      { role: "selectAll", label: "Chọn tất cả" }
    ] }
  ]);
  Menu.setApplicationMenu(menu);
  load(HOME);
  return window;
}

app.enableSandbox();
if (!app.requestSingleInstanceLock()) {
  app.quit();
} else {
  let window;
  app.on("second-instance", () => {
    if (!window || window.isDestroyed()) return;
    if (window.isMinimized()) window.restore();
    window.focus();
  });
  app.on("window-all-closed", () => app.quit());
  app.whenReady().then(() => {
    let pageScript;
    try {
      pageScript = readPageScript();
    } catch {
      dialog.showErrorBox(TITLE, "Tệp Điền nhanh bị thiếu hoặc không đúng phiên bản. Hãy cài lại ứng dụng.");
      app.exit(1);
      return;
    }
    const profile = session.fromPartition(PARTITION);
    restrictSession(profile);
    window = openWindow(pageScript, profile);
  });
}
