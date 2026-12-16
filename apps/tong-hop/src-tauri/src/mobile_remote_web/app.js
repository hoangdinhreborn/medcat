"use strict";

// This parser-blocking, same-origin script precedes all other subresources.
// Remove the one-use credential before parsing it or initiating any API request.
let pairCode = (() => {
  const hash = window.location.hash;
  if (!hash) return null;
  window.history.replaceState(null, "", window.location.href.split("#", 1)[0]);
  if (!hash.startsWith("#pair=")) return null;
  return new URLSearchParams(hash.slice(1)).get("pair") ?? "";
})();

document.addEventListener("DOMContentLoaded", () => {
  const POLL_MS = 2000;
  const BACKOFF_MAX_MS = 12000;
  const TIMEOUT_MS = 7000;
  const FRESH_MS = 9000;
  const SKELETON_DELAY_MS = 200;
  const SKELETON_MIN_MS = 350;
  const number = new Intl.NumberFormat("vi-VN");
  const phases = new Map([
    ["preparing", ["Đang chuẩn bị", "MedCat đang chuẩn bị dữ liệu để xử lý."]],
    ["review", ["Chờ kiểm tra", "Kiểm tra và xác nhận thao tác trên máy Windows."]],
    ["running", ["Đang xử lý", "Các số liệu được cập nhật tự động."]],
    ["stopping", ["Đang dừng", "MedCat đã nhận yêu cầu và đang dừng tại điểm an toàn."]],
    ["stopped", ["Đã dừng", "MedCat báo phiên xử lý đã dừng."]],
    ["paused", ["Đang tạm dừng", "Kiểm tra phiên này trên máy Windows."]],
    ["finished", ["Đã hoàn tất", "Xem kết quả chi tiết trên máy Windows."]],
    ["failed", ["Xử lý không thành công", "Kiểm tra lỗi trên máy Windows."]],
  ]);
  const get = (id) => document.getElementById(id);
  const ui = {
    shell: get("shell"),
    connection: get("connection"),
    connectionIcon: get("connection-icon"),
    connectionLabel: get("connection-label"),
    connectionDetail: get("connection-detail"),
    pairComparison: get("pair-comparison"),
    pairCheck: get("pair-check"),
    pairForm: get("pair-form"),
    manualCode: get("manual-code"),
    pairSubmit: get("pair-submit"),
    pairFeedback: get("pair-feedback"),
    refresh: get("refresh"),
    accessReload: get("access-reload"),
    progress: get("progress-panel"),
    phase: get("phase"),
    phaseDetail: get("phase-detail"),
    meter: get("meter"),
    meterPlaceholder: get("meter-placeholder"),
    processed: get("processed"),
    failed: get("failed"),
    filePosition: get("file-position"),
    actions: get("actions"),
    start: get("request-start"),
    stop: get("request-stop"),
    outcome: get("outcome"),
    dialog: get("stop-dialog"),
    confirm: get("confirm-stop"),
    cancel: get("cancel-stop"),
    loading: get("loading-announcement"),
  };
  let connection = "checking";
  let pairContext = "none";
  let manualAvailable = false;
  let pairing = false;
  let pairFeedback = "";
  let invalidCode = false;
  let everPaired = false;
  let snapshot = null;
  let freshAt = 0;
  let statusGeneration = 0;
  let failures = 0;
  let timer;
  let pollOperation = null;
  let queuedRefresh = false;
  let bootstrapping = true;
  let showData = false;
  let currentAction = null;
  let capturedExecution = null;
  let startRequest = null;
  let stopRequest = null;
  let notice = "";
  let skeletonSince = null;

  const setText = (element, value) => {
    if (element.textContent !== value) element.textContent = value;
  };
  const online = () => navigator.onLine !== false;
  const foreground = () => document.visibilityState !== "hidden";
  const natural = (value) => Number.isSafeInteger(value) && value >= 0;
  const nullableNatural = (value) => value === null || natural(value);

  function readStatus(data) {
    if (!data || typeof data.paired !== "boolean" || typeof data.pendingApproval !== "boolean" ||
        typeof data.startPending !== "boolean" || (data.paired && data.pendingApproval)) throw new Error();
    const p = data.progress;
    if (p !== null && (!p || typeof p.phase !== "string" || !natural(p.total) ||
        !natural(p.processed) || !natural(p.failed) || !nullableNatural(p.fileIndex) ||
        !nullableNatural(p.fileCount) || typeof p.canRequestStart !== "boolean" ||
        !(p.execution === null || (typeof p.execution === "string" && p.execution.length > 0)))) throw new Error();
    return {
      paired: data.paired,
      pendingApproval: data.pendingApproval,
      pairCheck: typeof data.pairCheck === "string" && /^[0-9A-F]{6}$/.test(data.pairCheck) ? data.pairCheck : "",
      startPending: data.startPending,
      progress: p && {
        phase: p.phase, total: p.total, processed: p.processed, failed: p.failed,
        fileIndex: p.fileIndex, fileCount: p.fileCount, execution: p.execution, canRequestStart: p.canRequestStart,
      },
    };
  }

  async function request(path, body, readJson = false) {
    const controller = new AbortController();
    const timeout = window.setTimeout(() => controller.abort(), TIMEOUT_MS);
    try {
      const options = {
        credentials: "same-origin", mode: "same-origin", cache: "no-store", redirect: "manual",
        // Suppress Referer without allowing Fetch to serialize the POST Origin as null.
        referrer: "", referrerPolicy: "strict-origin", signal: controller.signal,
        headers: { Accept: "application/json" },
      };
      if (body !== undefined) {
        options.method = "POST";
        options.headers["Content-Type"] = "application/json";
        options.body = JSON.stringify(body);
      }
      const response = await fetch(path, options);
      const { status } = response;
      // A Fetch redirect must never forward a credential. Access login only
      // runs as a user-initiated top-level navigation, on the configured host.
      if (response.type === "opaqueredirect" || response.redirected || (status >= 300 && status < 400)) {
        return { status, ok: false, issue: "access" };
      }
      if (status === 429) return { status, ok: false, issue: "limited" };
      if (status === 503) return { status, ok: false, issue: "unavailable" };
      // The local API does not return HTML; a proxy may show an Access page
      // directly rather than redirecting to it.
      if (/^text\/html\b/i.test(response.headers.get("content-type") ?? "")) {
        return { status, ok: false, issue: "access" };
      }
      return { status, ok: response.ok, data: readJson && response.ok ? await response.json() : null };
    } finally {
      window.clearTimeout(timeout);
    }
  }

  function validSession() {
    return showData && foreground() && online() && connection === "paired" && snapshot?.paired &&
      performance.now() - freshAt < FRESH_MS;
  }

  function canStart() {
    const p = snapshot?.progress;
    return validSession() && p?.phase === "review" && p.canRequestStart && !snapshot.startPending && !startRequest;
  }

  function canStop(execution) {
    const p = snapshot?.progress;
    return validSession() && (p?.phase === "preparing" || p?.phase === "running") && p.execution !== null &&
      (execution === undefined || p.execution === execution) && stopRequest?.execution !== p.execution;
  }

  function closeStop() {
    capturedExecution = null;
    if (ui.dialog.open) ui.dialog.close();
  }

  const terminal = () => ["unpaired", "expired", "revoked", "pairUnknown"].includes(connection);
  function canPair() {
    return showData && manualAvailable && terminal() && foreground() && online() && !pairing && !pollOperation;
  }

  function render() {
    const connectionCopy = {
      checking: ["Đang kiểm tra kết nối", "Đang tìm MedCat trên máy Windows.", "·", "neutral"],
      paired: ["Đã kết nối", "Trang này không hiển thị tên tệp hay thông tin người bệnh.", "✓", "neutral"],
      pending: ["Chờ duyệt ghép cặp", "Chỉ duyệt trên Windows nếu mã đối chiếu ở hai thiết bị trùng nhau.", "…", "warning"],
      pendingNoCheck: ["Chờ mã đối chiếu", "Chưa có mã trên điện thoại. Đừng duyệt ghép cặp trên Windows lúc này.", "…", "warning"],
      unpaired: ["Chưa ghép cặp", "Quét mã QR hoặc nhập mã ghép cặp từ MedCat trên máy Windows.", "i", "neutral"],
      expired: ["Không ghép cặp được", "Mã ghép cặp hết hiệu lực hoặc yêu cầu đã bị từ chối. Hãy lấy mã mới trên Windows.", "!", "warning"],
      revoked: ["Phiên kết nối đã kết thúc", "Quyền truy cập không còn hiệu lực. Hãy lấy mã mới trên Windows để ghép cặp lại.", "!", "warning"],
      pairUnknown: ["Chưa xác nhận ghép cặp", "Kiểm tra trên Windows. Nếu cần ghép cặp lại, hãy lấy mã mới.", "!", "warning"],
      access: ["Kiểm tra đăng nhập", "Nếu địa chỉ HTTPS được bảo vệ bằng Access, hãy tải lại trang và đăng nhập bằng tài khoản được cấp quyền.", "!", "warning"],
      limited: ["Tạm giới hạn kết nối", "Vui lòng đợi một lát rồi kiểm tra lại kết nối.", "!", "warning"],
      unavailable: ["MedCat tạm thời chưa sẵn sàng", "Kiểm tra MedCat trên Windows rồi thử kiểm tra kết nối lại.", "!", "warning"],
      offline: ["Mất kết nối với MedCat", "Kiểm tra mạng và MedCat trên Windows. Nếu dùng VPN, hãy kiểm tra VPN; nếu dùng HTTPS có bảo vệ, hãy mở đúng địa chỉ được cấp.", "!", "destroy"],
    };
    const pairCheck = connection === "pending" ? snapshot?.pairCheck ?? "" : "";
    const [label, detail, mark, tone] = connectionCopy[connection === "pending" && !pairCheck ? "pendingNoCheck" : connection];
    setText(ui.connectionLabel, label);
    setText(ui.connectionDetail, detail);
    setText(ui.connectionIcon, mark);
    ui.connection.dataset.tone = tone;
    setText(ui.pairCheck, pairCheck);
    ui.pairComparison.hidden = !pairCheck;
    ui.pairForm.hidden = !showData || !manualAvailable;
    ui.manualCode.disabled = ui.pairSubmit.disabled = !canPair();
    if (invalidCode) ui.manualCode.setAttribute("aria-invalid", "true");
    else ui.manualCode.removeAttribute("aria-invalid");
    setText(ui.pairFeedback, showData ? pairing ? "Đang gửi mã ghép cặp…" : pairFeedback : "");
    ui.refresh.disabled = !showData || !foreground() || !online() || Boolean(currentAction) || pairing || Boolean(pollOperation);
    ui.accessReload.hidden = !showData || connection !== "access";
    ui.accessReload.disabled = !foreground() || !online() || pairing || Boolean(pollOperation);

    const p = connection === "paired" ? snapshot?.progress : null;
    const recognized = p ? phases.get(p.phase) : null;
    const [phase, phaseDetail] = recognized ?? (p
      ? ["Trạng thái chưa rõ", "Xem trạng thái phiên trực tiếp trên máy Windows."]
      : connection === "paired"
        ? ["Chưa có phiên xử lý", "Tiến độ sẽ xuất hiện khi MedCat có tác vụ."]
        : ["Chưa có tiến độ", "Cần kết nối với MedCat để xem tiến độ."]);
    setText(ui.phase, phase);
    setText(ui.phaseDetail, phaseDetail);
    ui.meter.hidden = !p || p.total === 0;
    ui.meterPlaceholder.hidden = !ui.meter.hidden;
    if (!ui.meter.hidden) {
      ui.meter.max = p.total;
      ui.meter.value = Math.min(p.processed, p.total);
    }
    setText(ui.processed, p ? `${number.format(p.processed)} / ${number.format(p.total)}` : "—");
    setText(ui.failed, p ? number.format(p.failed) : "—");
    ui.failed.toggleAttribute("data-problem", p?.failed > 0);
    setText(ui.filePosition, p?.fileIndex > 0 && p.fileCount >= p.fileIndex
      ? `${number.format(p.fileIndex)} / ${number.format(p.fileCount)}` : "—");

    ui.start.disabled = Boolean(currentAction) || !canStart();
    ui.stop.disabled = Boolean(currentAction) || !canStop();
    if (ui.dialog.open && !canStop(capturedExecution)) {
      closeStop();
      notice = "Không gửi yêu cầu dừng vì trạng thái phiên đã thay đổi hoặc chưa rõ.";
    }
    let outcome = notice;
    if (currentAction) {
      outcome = currentAction === "start" ? "Đang gửi yêu cầu bắt đầu…" : "Đang gửi yêu cầu dừng…";
    } else if (p && stopRequest?.execution === p.execution && ["preparing", "running"].includes(p.phase)) {
      outcome = stopRequest.uncertain
        ? "Chưa xác nhận được MedCat đã nhận yêu cầu dừng. Hãy kiểm tra trên Windows."
        : "Đã gửi yêu cầu dừng. Chưa có xác nhận phiên đã dừng.";
    } else if (p?.phase === "stopping") {
      outcome = "MedCat đang dừng. Hãy chờ xác nhận phiên đã dừng.";
    } else if (snapshot?.startPending && connection === "paired") {
      outcome = "Đã gửi yêu cầu bắt đầu. Người vận hành vẫn phải xác nhận trên máy Windows.";
    } else if (!outcome && !validSession()) {
      outcome = "Chưa thể gửi yêu cầu khi chưa có kết nối và trạng thái mới.";
    } else if (!outcome && !p?.canRequestStart && !canStop()) {
      outcome = "Hiện không có thao tác từ xa khả dụng.";
    }
    setText(ui.outcome, outcome);
  }

  function invalidate(nextConnection) {
    statusGeneration += 1;
    snapshot = null;
    freshAt = 0;
    connection = nextConnection;
    render();
  }

  function losePair() {
    manualAvailable = true;
    if (pairContext === "submitted" || pairContext === "pending") pairFeedback = "";
    startRequest = null;
    stopRequest = null;
    notice = "";
    invalidate(pairContext === "uncertain" ? "pairUnknown" : pairContext !== "none" ? "expired" :
      everPaired ? "revoked" : "unpaired");
  }

  function acceptStatus(data) {
    if (!data.paired && !data.pendingApproval) {
      losePair();
      return;
    }
    manualAvailable = false;
    ui.manualCode.value = "";
    invalidCode = false;
    pairFeedback = "";
    snapshot = data;
    freshAt = performance.now();
    if (data.pendingApproval) {
      connection = "pending";
      pairContext = "pending";
      render();
      return;
    }
    everPaired = true;
    pairContext = "none";
    connection = "paired";
    const p = data.progress;
    if (startRequest) {
      if (data.startPending) {
        startRequest.sawPending = true;
      } else if (startRequest.sawPending || !p?.canRequestStart || p.execution !== startRequest.execution) {
        startRequest = null;
        notice = "Yêu cầu bắt đầu không còn chờ xác nhận. Xem trạng thái phiên trên Windows.";
      }
    }
    if (stopRequest) {
      if (p?.phase === "stopped") {
        // The terminal projection has no execution ID. Show the reported
        // terminal state, not a claim that this particular POST caused it.
        stopRequest = null;
        notice = "MedCat báo phiên xử lý đã dừng.";
      } else if (p?.execution !== stopRequest.execution || !["preparing", "running", "stopping"].includes(p.phase)) {
        stopRequest = null;
        notice = "Phiên đã đổi trạng thái. Chưa có xác nhận dừng cho yêu cầu vừa gửi.";
      }
    }
    render();
  }

  const clearTimer = () => window.clearTimeout(timer);
  function schedulePoll(delay = POLL_MS, force = false) {
    clearTimer();
    if (!bootstrapping && !currentAction && !pairing && (force || (!terminal() && connection !== "access")) &&
        foreground() && online()) {
      timer = window.setTimeout(poll, delay);
    }
  }

  async function poll() {
    clearTimer();
    if (!foreground() || !online() || currentAction || pairing) return;
    if (pollOperation) return pollOperation;
    const generation = statusGeneration;
    pollOperation = (async () => {
      try {
        const result = await request("/api/status", undefined, true);
        if (generation !== statusGeneration) return;
        if (result.issue) {
          failures += 1;
          invalidate(result.issue);
          return;
        }
        if (result.status === 401) losePair();
        else if (result.ok) acceptStatus(readStatus(result.data));
        else throw new Error();
        failures = 0;
      } catch {
        if (generation === statusGeneration) {
          failures += 1;
          invalidate("offline");
        }
      }
    })();
    render();
    try {
      await pollOperation;
    } finally {
      pollOperation = null;
      const force = queuedRefresh;
      queuedRefresh = false;
      render();
      schedulePoll(force ? 0 : Math.min(BACKOFF_MAX_MS, POLL_MS * 2 ** Math.min(failures, 3)), force);
    }
  }

  function refreshNow() {
    if (pollOperation) {
      queuedRefresh = true;
      return;
    }
    void poll();
  }

  async function pairOnce(code) {
    pairing = true;
    pairFeedback = "";
    clearTimer();
    invalidate("checking");
    let issue;
    try {
      const result = await request("/api/pair", { code });
      issue = result.issue;
      if (result.ok && result.status === 204) {
        pairContext = "submitted";
        pairFeedback = "Đã gửi mã. Đang kiểm tra trạng thái ghép cặp…";
      } else if (issue === "limited") {
        pairContext = "none";
        pairFeedback = "Đã gửi quá nhiều lần. Hãy đợi một lát; mã không được tự gửi lại.";
      } else if (issue === "access") {
        pairContext = "uncertain";
        pairFeedback = "Mã không được tự gửi lại sau khi đăng nhập.";
      } else if (!issue && (result.status === 400 || result.status === 401)) {
        pairContext = "rejected";
        pairFeedback = "MedCat không chấp nhận mã này. Hãy lấy mã mới trên Windows.";
      } else {
        issue ??= "offline";
        pairContext = "uncertain";
        pairFeedback = "Chưa xác nhận MedCat đã nhận mã. Hãy kiểm tra trên Windows; mã không được tự gửi lại.";
      }
    } catch {
      issue = "offline";
      pairContext = "uncertain";
      pairFeedback = "Chưa xác nhận MedCat đã nhận mã. Hãy kiểm tra trên Windows; mã không được tự gửi lại.";
    } finally {
      pairing = false;
      if (issue) invalidate(issue);
      else render();
    }
    return issue;
  }

  async function sendAction(kind, execution) {
    if (currentAction || !(kind === "start" ? canStart() : canStop(execution))) return;
    currentAction = kind;
    notice = "";
    clearTimer();
    render();
    try {
      // Serialize with any status request already in flight and recheck the
      // exact captured attempt, including after backgrounding or revocation.
      await pollOperation;
      if (!(kind === "start" ? canStart() : canStop(execution))) {
        notice = "Không gửi yêu cầu vì trạng thái phiên đã thay đổi hoặc chưa rõ.";
        return;
      }
      const attempt = kind === "start" ? snapshot.progress.execution : execution;
      try {
        const result = await request(kind === "start" ? "/api/request-start" : "/api/stop",
          kind === "start" ? {} : { execution });
        if (result.issue) {
          if (result.issue === "limited") {
            notice = "MedCat chưa tiếp nhận yêu cầu. Hãy đợi một lát rồi kiểm tra lại.";
          } else {
            notice = "Chưa xác nhận được MedCat đã nhận yêu cầu. Hãy kiểm tra trên Windows; yêu cầu không được tự gửi lại.";
            if (kind === "start") startRequest = { execution: attempt, sawPending: false };
            else stopRequest = { execution: attempt, uncertain: true };
          }
          invalidate(result.issue);
        } else if (result.status === 401) {
          losePair();
        } else if (result.ok) {
          if (kind === "start") {
            startRequest = { execution: attempt, sawPending: true };
            notice = "Đã gửi yêu cầu bắt đầu. Người vận hành vẫn phải xác nhận trên máy Windows.";
          } else {
            stopRequest = { execution: attempt, uncertain: false };
            notice = "Đã gửi yêu cầu dừng. Chưa có xác nhận phiên đã dừng.";
          }
          invalidate("checking");
        } else if (result.status >= 500) {
          throw new Error();
        } else {
          notice = "MedCat không tiếp nhận yêu cầu. Hãy kiểm tra trạng thái trên Windows trước khi thử lại.";
          invalidate("checking");
        }
      } catch {
        notice = "Chưa xác nhận được MedCat đã nhận yêu cầu. Hãy kiểm tra trên Windows; yêu cầu không được tự gửi lại.";
        if (kind === "start") startRequest = { execution: attempt, sawPending: false };
        else stopRequest = { execution: attempt, uncertain: true };
        invalidate("offline");
      }
    } finally {
      currentAction = null;
      render();
      schedulePoll(0);
    }
  }

  ui.refresh.addEventListener("click", refreshNow);
  ui.accessReload.addEventListener("click", () => window.location.reload());
  ui.manualCode.addEventListener("input", () => {
    if (!invalidCode) return;
    invalidCode = false;
    pairFeedback = "";
    render();
  });
  ui.pairForm.addEventListener("submit", (event) => {
    event.preventDefault();
    const code = ui.manualCode.value.replace(/[ -]/g, "");
    ui.manualCode.value = "";
    if (!canPair()) return;
    if (code.length !== 12 || /[^0-9A-Fa-f]/.test(code)) {
      invalidCode = true;
      pairFeedback = "Mã phải có đúng 12 ký tự từ 0–9 hoặc A–F. Hãy nhập lại mã từ Windows.";
      render();
      ui.manualCode.focus();
      return;
    }
    invalidCode = false;
    void pairOnce(code.toUpperCase()).then((issue) => {
      if (issue !== "access") refreshNow();
    });
  });
  ui.start.addEventListener("click", () => void sendAction("start"));
  ui.stop.addEventListener("click", () => {
    if (!currentAction && canStop()) {
      capturedExecution = snapshot.progress.execution;
      ui.dialog.showModal();
      ui.cancel.focus();
    }
  });
  ui.dialog.addEventListener("cancel", (event) => { event.preventDefault(); closeStop(); });
  ui.cancel.addEventListener("click", closeStop);
  ui.confirm.addEventListener("click", () => {
    const execution = capturedExecution;
    closeStop();
    if (execution !== null) void sendAction("stop", execution);
  });

  function suspend() {
    clearTimer();
    queuedRefresh = false;
    invalidate(!online() ? "offline" : connection === "paired" || connection === "pending" ? "checking" : connection);
  }
  function resume() {
    if (!bootstrapping && foreground() && online()) refreshNow();
  }
  document.addEventListener("visibilitychange", () => { if (foreground()) resume(); else suspend(); });
  window.addEventListener("offline", suspend);
  window.addEventListener("online", resume);
  window.addEventListener("pagehide", () => {
    ui.manualCode.value = "";
    suspend();
  });
  window.addEventListener("pageshow", (event) => { if (event.persisted) resume(); });

  const skeletonTimer = window.setTimeout(() => {
    skeletonSince = performance.now();
    ui.shell.setAttribute("data-skeleton", "");
  }, SKELETON_DELAY_MS);
  async function bootstrap() {
    if (pairCode !== null) {
      const code = pairCode;
      pairCode = null;
      if (code && online() && foreground()) {
        await pairOnce(code);
      } else {
        pairContext = "rejected";
        pairFeedback = "Chưa gửi mã QR. Hãy lấy mã mới trên Windows rồi ghép cặp lại.";
      }
    }
    if (foreground() && online() && connection !== "access") await poll();
    else if (!online()) invalidate("offline");
    window.clearTimeout(skeletonTimer);
    if (skeletonSince !== null) {
      const dwell = Math.max(0, SKELETON_MIN_MS - (performance.now() - skeletonSince));
      if (dwell) await new Promise((done) => window.setTimeout(done, dwell));
    }
    showData = true;
    bootstrapping = false;
    ui.shell.removeAttribute("data-loading");
    ui.shell.removeAttribute("data-skeleton");
    ui.loading.hidden = true;
    for (const region of [ui.connection, ui.progress, ui.actions]) region.setAttribute("aria-busy", "false");
    render();
    schedulePoll(connection === "checking" ? 0 : failures ? POLL_MS * 2 : POLL_MS);
  }

  void bootstrap();
}, { once: true });
