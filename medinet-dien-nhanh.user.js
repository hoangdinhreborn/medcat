// ==UserScript==
// @name         Medinet · Điền nhanh
// @namespace    https://github.com/hoangdinhreborn
// @version      1.8.7
// @description  Điền nhanh form Tiền sử, Hỏi bệnh, Lâm sàng, Cận lâm sàng, Hành chính
// @author       hoangdinhreborn
// @homepageURL  https://gist.github.com/hoangdinhreborn/32dc3479d83b93af88bafe23f5c91363
// @match        https://quanlyskcd.medinet.org.vn/*
// @run-at       document-idle
// ==/UserScript==

(function () {
  "use strict";

  const ROOT_ID = "mt-fill-root";
  if (document.getElementById(ROOT_ID)) return;

  /* ============================================================
1. CONFIG — TIỀN SỬ / HỎI BỆNH / LÂM SÀNG
       ============================================================ */

  const TIEN_SU_DEFAULT = "Không";
  const TIEN_SU_OVERRIDES = {};
  const KET_LUAN_OVERRIDES = {
    TuanHoan: "Đủ điều kiện sức khỏe",
    HoHap: "Đủ điều kiện sức khỏe",
    TieuHoa: "Đủ điều kiện sức khỏe",
    ThanTietNieu: "Đủ điều kiện sức khỏe",
    NoiTiet: "Đủ điều kiện sức khỏe",
    CoXuongKhop: "Đủ điều kiện sức khỏe",
    ThanKinh: "Đủ điều kiện sức khỏe",
    TamThan: "Đủ điều kiện sức khỏe",
    NgoaiKhoa: "Đủ điều kiện sức khỏe",
    DaLieu: "Đủ điều kiện sức khỏe",
    SanKhoa: "Đủ điều kiện sức khỏe",
    PhuKhoa: "Đủ điều kiện sức khỏe",
    TMH: "Đủ điều kiện sức khỏe",
    RHM: "Đủ điều kiện sức khỏe",

    // NoiKhoa  → dùng NoiKhoa_PhanLoai (Loại I)
    // Mat      → dùng Mat_PhanLoai     (Loại I)
  };
  const TIEN_SU_OTHER_TEXT = "";

  const MAU4_RULES = [
    { match: /^D[67]\.\d+$/, value: "Hầu như không" },
    { match: /^D8\.[12]\.\d+$/, value: "Có" }
  ];
  const MAU4_OVERRIDES = { "D8.3.1": "Không/Một số lần" };

  const KHOA = [
    "NoiKhoa", "HoHap", "TieuHoa", "ThanTietNieu", "NoiTiet",
    "CoXuongKhop", "ThanKinh", "TamThan", "NgoaiKhoa", "DaLieu",
    "SanKhoa", "PhuKhoa", "Mat", "TMH", "RHM"
  ];
  const KHONG_TICK = [];
  const PHAN_LOAI_DEFAULT = "Loại I";
  const KET_LUAN_DEFAULT = "Đủ điều kiện sức khỏe";
  const RADIO_DEFAULTS = {
    ThiTruong_Ngang: "Bình thường",
    ThiTruong_Dung: "Bình thường",
    SG_GiaTri: "Bình thường"
  };
  const PHAN_LOAI_OVERRIDES = {};
  const SO_LIEU = {
    TMH_TaiTrai_NoiThuong: "5", TMH_TaiPhai_NoiThuong: "5",
    TMH_TaiTrai_NoiTham: "0,5", TMH_TaiPhai_NoiTham: "0,5"
  };

  const NUOC_TIEU_NEG = ["BC", "HC", "Protein", "Duong", "Cetonic", "Bilirubin", "Urobilinogen"];
  const NUOC_TIEU_NITRIT = "Âm Tính";

  /* --- Xét nghiệm ma túy (thuộc Cận lâm sàng) --- */
  const MA_TUY_LIST = ["Amphetamin", "Marijuana", "Morphin", "Codein", "Heroin"];
  const MA_TUY_DEFAULT = "Âm Tính";

  /* ============================================================
2. CONFIG — HÀNH CHÍNH (persist localStorage)
       ============================================================ */

  const CONFIG_KEY = "medinet-fill-hanhchinh-v1";

  const DEFAULT_HANH_CHINH = {
    doiTuong: [],
    diaDiemKham: "",
    noiOHienTai: "",
    tinhThanh: "",
    xaPhuong: "",
    hinhThucChiTra: "",
    nguonKhacGhiRo: "",
    hinhThucKham: "",
    ngayKham: "",
    ngayKhamHomNay: false
  };

  function loadHanhChinh() {
    try {
      const raw = localStorage.getItem(CONFIG_KEY);
      if (raw) return { ...DEFAULT_HANH_CHINH, ...JSON.parse(raw) };
    } catch (_) { }
    return { ...DEFAULT_HANH_CHINH };
  }
  function saveHanhChinh(cfg) {
    try { localStorage.setItem(CONFIG_KEY, JSON.stringify(cfg)); return true; }
    catch (_) { return false; }
  }

  let HANH_CHINH = loadHanhChinh();

  const MAP_DOI_TUONG = {
    "Người cao tuổi": 5,
    "Người khuyết tật": 6,
    "Người thuộc hộ nghèo, cận nghèo": 7,
    "Người có công": 8,
    "Người mắc bệnh mạn tính": 9,
    "Người sống tại vùng đồng bào dân tộc thiểu số và miền núi": 10,
    "Người sống tại vùng có điều kiện kinh tế - xã hội khó khăn, đặc biệt khó khăn": 11,
    "Người sống tại xã đảo": 12,
    "Người sống tại đặc khu": 13,
    "Sinh Viên, học viên": 1,
    "Người lao động chính thức (theo pháp luật về an toàn, vệ sinh lao động)": 2,
    "Người lao động phi chính thức": 3,
    "Nhân khẩu đặc biệt": 19
  };
  const MAU_KHAM_RULES = {
    mauphieunct: {
      defaultDoiTuong: ["Người cao tuổi"]
    }
  };
  const MAP_DIA_DIEM_KHAM = {
    "Cơ Sở Khám Chữa Bệnh": 4052,
    "Khám Lưu Động": 4053,
    "Trạm Y Tế": 5057,
    "KSK Tại Nhà": 5060,
    "Trường Học": 5131
  };
  const HT_CHI_TRA_LIST = [
    "Ngân sách thành phố hỗ trợ",
    "Người sử dụng lao động chi trả",
    "Người dân tự chi trả",
    "Nguồn khác"
  ];
  const HT_KHAM_LIST = ["Khám Theo Hợp Đồng", "Khám Phi Địa Giới", "Tự Thực hiện"];

  /* ============================================================
3. HELPERS CƠ BẢN
       ============================================================ */

  const sleep = ms => new Promise(r => setTimeout(r, ms));
  const nextFrame = () => new Promise(r => setTimeout(r, 0));

  function normalizeText(s) {
    return String(s ?? "")
      .replace(/[\r\n\t]+/g, " ")
      .replace(/\s+/g, " ")
      .trim()
      .toLowerCase();
  }

  async function waitUntil(fn, maxMs = 15000, stepMs = 60) {
    const start = Date.now();
    while (Date.now() - start < maxMs) {
      if (fn()) return true;
      await sleep(stepMs);
    }
    return false;
  }

  const isSel = el => !!el && (
    el.getAttribute("aria-selected") === "true" ||
    el.classList.contains("dx-item-selected") ||
    el.classList.contains("dx-list-item-selected") ||
    el.querySelector(".dx-radiobutton")?.getAttribute("aria-checked") === "true"
  );

  function setText(input, val) {
    input.focus();
    input.value = val;
    input.dispatchEvent(new Event("input", { bubbles: true }));
    input.dispatchEvent(new Event("change", { bubbles: true }));
    input.blur();
  }

  function setDx(input, val) {
    input.focus();
    input.value = val;
    input.dispatchEvent(new Event("input", { bubbles: true }));
    input.dispatchEvent(new Event("change", { bubbles: true }));
    input.dispatchEvent(new FocusEvent("focusout", { bubbles: true }));
    input.blur();
  }

  function fire(el) {
    if (!el) return;
    const view = (el.ownerDocument && el.ownerDocument.defaultView) || window;
    for (const type of ["pointerdown", "mousedown", "pointerup", "mouseup", "click"]) {
      const Ctor = type.startsWith("pointer")
        ? (view.PointerEvent || view.MouseEvent) : view.MouseEvent;
      if (!Ctor) continue;
      try { el.dispatchEvent(new Ctor(type, { bubbles: true, cancelable: true, view })); }
      catch (_) {
        try { el.dispatchEvent(new Ctor(type, { bubbles: true, cancelable: true })); }
        catch (__) { }
      }
    }
  }

  /* ============================================================
4. DX HELPERS — instance + overlay chính xác
       ============================================================ */

  function getDxInstance(el, widgetName) {
    if (!el) return null;
    try {
      const W = window.DevExpress?.ui?.[widgetName];
      if (W?.getInstance) {
        const inst = W.getInstance(el);
        if (inst) return inst;
      }
    } catch (_) { }
    try {
      const $ = window.jQuery;
      if ($ && typeof $(el)[widgetName] === "function") {
        const inst = $(el)[widgetName]("instance");
        if (inst) return inst;
      }
    } catch (_) { }
    for (const p of ["__dxInstance", "_dxInstance", "__dxWidget", "dxInstance"]) {
      if (el[p]) return el[p];
    }
    return null;
  }

  function isHiddenDeep(el) {
    if (!el) return true;
    for (let e = el; e; e = e.parentElement) {
      if (e.classList?.contains("dx-state-invisible")) return true;
      if (e.getAttribute?.("aria-hidden") === "true") return true;
    }
    return false;
  }

  function getDoiTuongTheoMau() {
    const mau = normalizeText(
      new URLSearchParams(location.search).get("MauKham")
    );
    const rule = MAU_KHAM_RULES[mau];
    return rule?.defaultDoiTuong ?? [];
  }

  function visibleOverlays() {
    return [...document.querySelectorAll(
      ".dx-overlay.dx-popup, .dx-dropdowneditor-overlay, .dx-selectbox-popup"
    )].filter(ov => !isHiddenDeep(ov));
  }

  function findOverlayForContainer(container) {
    if (!container) return null;
    const input = container.querySelector('input[role="combobox"], input[aria-haspopup]');
    if (input) {
      const ids = [
        input.getAttribute("aria-owns"),
        input.getAttribute("aria-controls")
      ].filter(Boolean);
      for (const id of ids) {
        const target = document.getElementById(id);
        if (!target) continue;
        const ov = target.closest(".dx-overlay") || target;
        if (!isHiddenDeep(ov)) return ov;
      }
    }
    const ovs = visibleOverlays();
    return ovs.length ? ovs[ovs.length - 1] : null;
  }

  async function openDropdown(container) {
    const btn = container.querySelector(".dx-dropdowneditor-button");
    if (btn && !isHiddenDeep(btn)) {
      btn.click();
      return "button";
    }
    const inp = container.querySelector("input.dx-texteditor-input");
    if (inp) {
      inp.focus();
      inp.click();
      fire(inp);
      return "input";
    }
    const nc = container.querySelector(".dx-native-click");
    if (nc) { nc.click(); return "native"; }
    return null;
  }

  async function waitFormReady(onProgress, maxMs = 30000) {
    onProgress?.("Chờ form ready...");
    return waitUntil(() => {
      const dd = document.querySelector(".DoiTuongKham dx-select-box");
      const diaChi = document.querySelector(".DiaChiHienTai input.dx-texteditor-input");
      const doiTuong = document.querySelector(".DoiTuong_M13 dx-tag-box");
      return !!(dd || diaChi || doiTuong);
    }, maxMs, 200);
  }

  function findItemByText(items, text) {
    const target = normalizeText(text);
    if (!target) return null;
    let it = items.find(i => {
      const c = i.querySelector(".dx-list-item-content") || i;
      return normalizeText(c.textContent) === target;
    });
    if (it) return it;
    return items.find(i => {
      const c = i.querySelector(".dx-list-item-content") || i;
      return normalizeText(c.textContent).includes(target);
    }) || null;
  }

  /* ============================================================
5. PICK FUNCTIONS
       ============================================================ */

  function listItemSelected(it) {
    return !!it && (
      it.getAttribute("aria-selected") === "true" ||
      it.classList.contains("dx-item-selected") ||
      it.classList.contains("dx-list-item-selected")
    );
  }

  async function trySelectListItem(it) {
    if (!it) return false;
    if (listItemSelected(it)) return true;

    const radio = it.querySelector(".dx-list-select-radiobutton");
    const content = it.querySelector(".dx-list-item-content") || it;

    // 1) thử radio con (list selection-mode=radio)
    if (radio) {
      radio.click();
      if (listItemSelected(it)) return true;
      fire(radio);
      if (listItemSelected(it)) return true;
    }

    // 2) click thường trên content
    content.click();
    if (listItemSelected(it)) return true;

    // 3) fire full event chain trên content (DVX cần pointerdown/mousedown)
    fire(content);
    if (listItemSelected(it)) return true;

    // 4) fire trên chính item
    fire(it);
    if (listItemSelected(it)) return true;

    // 5) last resort: gọi thẳng event trên document (một số version DVX
    //    bind handler trên body chứ không phải item)
    try {
      const rect = content.getBoundingClientRect();
      const x = rect.left + rect.width / 2;
      const y = rect.top + rect.height / 2;
      for (const type of ["pointerdown", "mousedown", "pointerup", "mouseup", "click"]) {
        const Ctor = type.startsWith("pointer") ? (window.PointerEvent || window.MouseEvent)
          : window.MouseEvent;
        content.dispatchEvent(new Ctor(type, {
          bubbles: true, cancelable: true, view: window,
          clientX: x, clientY: y, button: 0
        }));
      }
    } catch (_) { }

    return listItemSelected(it);
  }

  async function pickSelectBox(containerSel, text, expectedId, opts = {}) {
    const { maxWait = 20000, label = containerSel } = opts;
    const container = document.querySelector(containerSel);
    if (!container) return { ok: false, reason: "no-container" };

    const hidden = container.querySelector('input[type="hidden"]');
    if (hidden && expectedId != null && String(hidden.value) === String(expectedId))
      return { ok: true, skipped: true };

    const boxEl = container.querySelector("dx-select-box") || container;

    const inst = getDxInstance(boxEl, "dxSelectBox");
    if (inst) {
      try {
        let items = inst.option("items");
        if (!Array.isArray(items)) {
          const ds = inst.getDataSource?.();
          if (ds?.load) items = await ds.load();
        }
        if (Array.isArray(items) && items.length) {
          const disp = inst.option("displayExpr") || "Name";
          const valExpr = inst.option("valueExpr") || "Id";
          const target = normalizeText(text);
          const item = items.find(i => {
            const v = typeof i === "object" ? (i[disp] ?? "") : i;
            return normalizeText(v) === target;
          }) || items.find(i => {
            const v = typeof i === "object" ? (i[disp] ?? "") : i;
            return normalizeText(v).includes(target);
          });
          if (item) {
            const val = typeof item === "object" ? (item[valExpr] ?? item) : item;
            inst.option("value", val);
            await sleep(50);
            return { ok: true, method: "instance" };
          }
        }
      } catch (e) {
        console.warn(`[fill] ${label} instance err:`, e?.message);
      }
    }

    const opened = await openDropdown(container);
    if (!opened) return { ok: false, reason: "no-trigger" };

    let overlay = null;
    const gotList = await waitUntil(() => {
      overlay = findOverlayForContainer(container);
      if (!overlay) return false;
      return overlay.querySelectorAll(".dx-list-item").length > 0;
    }, maxWait, 80);

    if (!gotList) {
      container.querySelector(".dx-dropdowneditor-button")?.click();
      return { ok: false, reason: "no-overlay" };
    }

    const searchInput = container.querySelector(
      'input.dx-texteditor-input:not([readonly]):not([disabled])');
    if (searchInput && normalizeText(searchInput.value) !== normalizeText(text)) {
      searchInput.focus();
      searchInput.value = text;
      searchInput.dispatchEvent(new Event("input", { bubbles: true }));
      await sleep(400);
    }

    let found = false;
    let lastScroll = -1;
    for (let attempt = 0; attempt < 100; attempt++) {
      overlay = findOverlayForContainer(container) || overlay;
      if (!overlay) break;
      const items = [...overlay.querySelectorAll(".dx-list-item")];
      const it = findItemByText(items, text);
      if (it) {
        await trySelectListItem(it);           // ← FIX: click + fire + verify
        found = true;
        break;
      }
      const sc = overlay.querySelector(".dx-scrollable-container");
      if (sc && sc.scrollTop !== lastScroll) {
        lastScroll = sc.scrollTop;
        sc.scrollTop = Math.min(
          sc.scrollTop + sc.clientHeight * 0.8, sc.scrollHeight);
      }
      await sleep(120);
    }

    if (!found) {
      container.querySelector(".dx-dropdowneditor-button")?.click();
      return { ok: false, reason: "not-found" };
    }

    await sleep(120);
    if (expectedId != null) {
      const ok = hidden && String(hidden.value) === String(expectedId);
      return { ok, method: "dom", reason: ok ? null : `id-mismatch (got ${hidden?.value ?? ""})` };
    }
    const visibleInput = container.querySelector("input.dx-texteditor-input:not([type=hidden])");
    const hidVal = (hidden?.value || "").trim();
    const visVal = (visibleInput?.value || "").trim();
    if (hidVal || visVal) return { ok: true, method: "dom" };
    return { ok: false, method: "dom", reason: "empty-after-click" };
  }

  async function pickTagBox(containerSel, texts, expectedIds = [], opts = {}) {
    const { maxWait = 20000, label = containerSel } = opts;
    const container = document.querySelector(containerSel);
    if (!container) return { ok: [], fail: texts, reason: "no-container" };

    const hidden = container.querySelector('input[type="hidden"]');
    const curIds = (hidden?.value || "").split(",").filter(Boolean).map(String);
    if (expectedIds.length && expectedIds.every(id => curIds.includes(String(id))))
      return { ok: texts.slice(), fail: [] };

    const boxEl = container.querySelector("dx-tag-box") || container;

    const inst = getDxInstance(boxEl, "dxTagBox");
    if (inst) {
      try {
        let items = inst.option("items");
        if (!Array.isArray(items)) {
          const ds = inst.getDataSource?.();
          if (ds?.load) items = await ds.load();
        }
        if (Array.isArray(items) && items.length) {
          const disp = inst.option("displayExpr") || "Name";
          const valExpr = inst.option("valueExpr") || "Id";
          const newVals = [];
          const ok = [], fail = [];
          let changed = false;
          for (const t of texts.slice(0, 1)) {
            const target = normalizeText(t);
            const item = items.find(i => {
              const v = typeof i === "object" ? (i[disp] ?? "") : i;
              return normalizeText(v) === target;
            }) || items.find(i => {
              const v = typeof i === "object" ? (i[disp] ?? "") : i;
              return normalizeText(v).includes(target);
            });
            if (!item) { fail.push(t); continue; }
            const val = typeof item === "object" ? (item[valExpr] ?? item) : item;
            if (!newVals.includes(val)) { newVals.push(val); changed = true; }
            ok.push(t);
          }
          if (changed) inst.option("value", newVals);
          await sleep(80);
          if (!fail.length) return { ok, fail: [], method: "instance" };
        }
      } catch (e) {
        console.warn(`[fill] ${label} tagbox instance err:`, e?.message);
      }
    }

    const opened = await openDropdown(container);
    if (!opened) return { ok: [], fail: texts, reason: "no-trigger" };

    let overlay = null;
    const gotList = await waitUntil(() => {
      overlay = findOverlayForContainer(container);
      if (!overlay) return false;
      return overlay.querySelectorAll(".dx-list-item").length > 0;
    }, maxWait, 80);
    if (!gotList) {
      const closer = container.querySelector(".dx-dropdowneditor-button")
        || container.querySelector("input.dx-texteditor-input");
      closer?.click();
      return { ok: [], fail: texts, reason: "no-overlay" };
    }

    const searchInp = container.querySelector(
      'input.dx-texteditor-input:not([readonly]):not([disabled])');

    const ok = [], fail = [];
    for (const t of texts.slice(0, 1)) {
      if (searchInp) {
        searchInp.focus();
        searchInp.value = t;
        searchInp.dispatchEvent(new Event("input", { bubbles: true }));
        await sleep(200);
      }

      let clicked = false;
      let lastScroll = -1;
      await waitUntil(() => {
        overlay = findOverlayForContainer(container) || overlay;
        if (!overlay) return false;
        const items = [...overlay.querySelectorAll(".dx-list-item")];
        const it = findItemByText(items, t);
        if (it) {
          if (it.getAttribute("aria-selected") !== "true" &&
            !it.classList.contains("dx-list-item-selected")) {
            (it.querySelector(".dx-list-select-radiobutton") || it).click();
          }
          clicked = true;
          return true;
        }
        const sc = overlay.querySelector(".dx-scrollable-container");
        if (sc && sc.scrollTop !== lastScroll) {
          lastScroll = sc.scrollTop;
          sc.scrollTop = Math.min(
            sc.scrollTop + sc.clientHeight * 0.8, sc.scrollHeight);
        }
        return false;
      }, 10000, 100);

      if (clicked) ok.push(t); else fail.push(t);

      if (searchInp) {
        searchInp.value = "";
        searchInp.dispatchEvent(new Event("input", { bubbles: true }));
        await sleep(80);
      }
    }

    const closer = container.querySelector(".dx-dropdowneditor-button")
      || container.querySelector("input.dx-texteditor-input");
    closer?.click();
    await sleep(100);

    return { ok, fail, method: "dom" };
  }

  async function pickRadio(containerSel, text) {
    const c = document.querySelector(containerSel);
    if (!c) return false;
    const target = normalizeText(text);
    const rs = [...c.querySelectorAll(".dx-radiobutton")];
    const r = rs.find(x => normalizeText(x.querySelector(".dx-item-content")?.textContent) === target)
      || rs.find(x => normalizeText(x.querySelector(".dx-item-content")?.textContent).includes(target));
    if (!r) return false;
    if (r.getAttribute("aria-checked") === "true") return true;
    r.click();
    if (r.getAttribute("aria-checked") !== "true")
      fire(r.querySelector(".dx-radiobutton-icon") || r);
    return r.getAttribute("aria-checked") === "true";
  }

  async function pickListItem(containerSel, text) {
    const c = document.querySelector(containerSel);
    if (!c) return false;
    const items = [...c.querySelectorAll(".dx-list-item")];
    const it = findItemByText(items, text);
    if (!it) return false;
    if (it.getAttribute("aria-selected") === "true" ||
      it.classList.contains("dx-list-item-selected")) return true;
    (it.querySelector(".dx-list-select-radiobutton") || it).click();
    if (it.getAttribute("aria-selected") !== "true") fire(it);
    return it.getAttribute("aria-selected") === "true";
  }

  /* ============================================================
6. FILL LOGIC — TIỀN SỬ / HỎI BỆNH / LÂM SÀNG / NƯỚC TIỂU
       ============================================================ */

  const getTienSuValue = code => TIEN_SU_OVERRIDES[code] ?? TIEN_SU_DEFAULT;
  function getMau4Value(code) {
    if (code in MAU4_OVERRIDES) return MAU4_OVERRIDES[code];
    const rule = MAU4_RULES.find(r => r.match.test(code));
    return rule ? rule.value : null;
  }

  async function runRows(pickValue, onProgress) {
    const rows = [...document.querySelectorAll("tr.dx-data-row[aria-rowindex]")];
    if (!rows.length) return "Không thấy bảng tiền sử";
    let n = 0;
    const loi = [];
    for (let i = 0; i < rows.length; i++) {
      const tr = rows[i];
      const code = tr.cells[0].textContent.trim();
      const items = [...tr.querySelectorAll(".dx-list-item")];
      if (items.length) {
        const want = pickValue(code);
        const it = items.find(x => x.textContent.trim() === want);
        if (!it) loi.push(code);
        else if (!isSel(it)) { it.click(); n++; }
      } else if (code === "D1.15" && TIEN_SU_OTHER_TEXT) {
        const inp = tr.querySelector("input.dx-texteditor-input:not([readonly])");
        if (inp && inp.value !== TIEN_SU_OTHER_TEXT) { setText(inp, TIEN_SU_OTHER_TEXT); n++; }
      }
      if (i % 5 === 4) { onProgress?.(`Đang điền ${i + 1}/${rows.length}`); await nextFrame(); }
    }
    return loi.length ? `Không tìm thấy: ${loi.join(", ")}` : `đã điền ${n} dòng`;
  }

  const visibleMau2Rows = () => [...document.querySelectorAll(".row.form1000103")].filter(isVisible);

  function getTienSuMau2Form(rows) {
    const forms = rows.length === 1 ? [...rows[0].querySelectorAll(":scope > .formData > form")].filter(isVisible) : [];
    return forms.length === 1 ? forms[0] : null;
  }

  function fillTienSuMau2(form) {
    const fields = [
      { field: "TS_BanThan_SanKhoa", value: "Bình thường",
        details: ".TS_BanThan_SanKhoa_ChiTiet, .TS_BanThan_GhiChu" },
      { field: "TS_BanThan_MacBenh", value: "Không",
        details: ".TS_BanThan_MacBenh_DanhSachBenh, .TS_BanThan_MacBenh_Khac_ICD" },
      { field: "TS_BanThan_DangDieuTriBenh", value: "Không", text: true }
    ];
    const writable = el => isVisible(el) && !el.closest(LOCKED_EDITOR);
    let count = 0;
    for (const { field, value, details, text } of fields) {
      if (details && [...form.querySelectorAll(details)].some(el =>
        el.querySelector('[aria-selected="true"], [aria-checked="true"], option:checked, .dx-tag') ||
        [...el.querySelectorAll('input[type="text"], textarea')].some(input => input.value.trim()))) continue;
      if (text) {
        const inputs = [...form.querySelectorAll(`.${field} input.dx-texteditor-input`)].filter(isVisible);
        if (inputs.length !== 1) continue;
        const [input] = inputs;
        if (!writable(input) || input.matches(":disabled") || input.readOnly || input.value.trim()) continue;
        setDx(input, value);
        if (input.value === value) count++;
      } else {
        count += pickEmptyRadio(form.querySelectorAll(`.${field} .dx-radiobutton`), value).count;
      }
    }
    return `Tiền sử Mẫu 2: đã điền ${count} ô`;
  }

  function fillTiemChungMau2(form) {
    // Chỉ dùng bảng đang hiển thị/chỉnh sửa, không chạm bảng phụ #dx-grid.
    const grids = [...form.querySelectorAll(".KSKD18_TiemChung_Json .report-editor dx-data-grid")].filter(isVisible);
    if (grids.length !== 1) return "Tiêm chủng Mẫu 2: không thấy đúng một bảng đang mở";
    let count = 0;
    for (const group of grids[0].querySelectorAll('.dx-datagrid-rowsview tr.dx-data-row .editorRadio[role="radiogroup"]')) {
      if (!group.isConnected || !isVisible(group) || group.closest(".dx-datagrid-readonly")) continue;
      count += pickEmptyRadio(group.querySelectorAll('[role="radio"]'), "Đã tiêm").count;
    }
    return `Tiêm chủng Mẫu 2: đã điền ${count} dòng`;
  }
  const TAM_THAN_FORMS = ".row.form1000278, .row.form1000283";
  const ADHD_QUESTION_COUNT = 18;

  function readTamThanScreen() {
    const rows = [...document.querySelectorAll(TAM_THAN_FORMS)].filter(isVisible);
    if (!rows.length) return null;
    if (rows.length !== 1 || !rows[0].closest('.dx-multiview-item.dx-item-selected[role="tabpanel"]')) return {};
    const [row] = rows;
    // Nhận diện cả tab Phổ tự kỷ để Alt+1 không chạy nhầm tác vụ tiền sử cũ tại đó.
    if (!row.matches(".form1000278")) return {};
    const grids = [...row.querySelectorAll(":scope > .formData .DanhGiaTamThan_ChiTiet .report-editor dx-data-grid")].filter(isVisible);
    return { row, grid: grids.length === 1 ? grids[0] : null };
  }

  function fillAdhdNoSymptoms(expected) {
    const screen = readTamThanScreen();
    if (screen?.row !== expected.row || screen.grid !== expected.grid) throw new Error("Tab sàng lọc đã thay đổi; chưa điền.");
    const questions = [...screen.grid.querySelectorAll('.dx-datagrid-rowsview tr.dx-data-row[aria-rowindex]')].filter(isVisible);
    const byNumber = new Map(questions.map(row => [Number(row.cells[0]?.textContent.trim()), row]));
    if (questions.length !== ADHD_QUESTION_COUNT || byNumber.size !== ADHD_QUESTION_COUNT)
      throw new Error("Bảng sàng lọc chưa tải đủ hoặc số thứ tự không khớp; chưa điền.");

    const plan = [];
    const locked = el => el.closest(LOCKED_EDITOR + ", .dx-datagrid-readonly");
    for (let i = 1; i <= ADHD_QUESTION_COUNT; i++) {
      const row = byNumber.get(i);
      if (!row) throw new Error(`Bảng sàng lọc thiếu câu ${i}; chưa điền.`);
      const lists = [...row.querySelectorAll('.dx-editor-cell [role="listbox"]')].filter(isVisible);
      if (lists.length !== 1 || locked(lists[0])) continue;
      const options = [...lists[0].querySelectorAll('[role="option"]')];
      if (options.some(isSel)) continue;
      const targets = options.filter(x => isVisible(x) && !locked(x) && x.querySelector(".dx-list-item-content")?.textContent.trim() === "Không có");
      if (targets.length !== 1) throw new Error(`Câu ${i}: không tìm thấy lựa chọn Không có; chưa điền.`);
      plan.push({ option: targets[0], options });
    }
    let count = 0;
    for (const { option, options } of plan) {
      if (!option.isConnected || !isVisible(option) || locked(option) || options.some(isSel)) continue;
      option.click();
      if (isSel(option)) count++;
    }
    return `Giảm chú ý - tăng động: đã điền ${count} câu`;
  }

  const fillMau4 = p => runRows(c => getMau4Value(c) ?? getTienSuValue(c), p).then(t => "Hỏi bệnh: " + t);

  const findPhanLoai = k => {
    const want = PHAN_LOAI_OVERRIDES[k] ?? PHAN_LOAI_DEFAULT;
    return [...document.querySelectorAll(`.${k}_PhanLoai .dx-list-item`)]
      .find(i => i.textContent.trim() === want);
  };


  async function chonPhanLoai(k) {
    if (!document.querySelector(`.${k}_PhanLoai`)) return null;

    for (let attempt = 0; attempt < 4; attempt++) {
      const it = findPhanLoai(k);
      if (!it) continue;
      if (isSel(it)) return true;
      const radio = it.querySelector(".dx-list-select-radiobutton");
      if (attempt === 0) radio?.click();
      else if (attempt === 1) it.click();
      else if (attempt === 2) fire(radio || it);
      else fire(it.querySelector(".dx-list-item-content") || it);
      if (isSel(findPhanLoai(k))) return true;
    }
    console.warn("[Điền nhanh] Không chọn được Phân loại:", k);
    return false;
  }

  async function chonKetLuan(k) {
    const sel = `.${k}_KetLuan`;
    if (!document.querySelector(sel)) return null;   // field không tồn tại

    const want = KET_LUAN_OVERRIDES[k] ?? KET_LUAN_DEFAULT;
    const r = await pickSelectBox(sel, want, null, {
      label: `${k}_KetLuan`,
      maxWait: 8000
    });
    return r.ok;
  }

  function fillVision() {
    const find = field => document.querySelector(`.${field} input.dx-texteditor-input`);
    const combinedUncorrected = find("ThiLuc_KhongKinh");
    const combinedCorrected = find("ThiLuc_CoKinh");
    // The paired, combined fields are the Mẫu 5 layout. Do not fill per-eye alternatives there.
    const inputs = combinedUncorrected && combinedCorrected
      ? [combinedUncorrected, combinedCorrected]
      : [find("Mat_KhongKinh_MP"), find("Mat_KhongKinh_MT")];
    if (!inputs.some(Boolean) && combinedUncorrected) inputs.push(combinedUncorrected);
    let filled = 0;
    for (const input of inputs) {
      if (!input || input.disabled || input.readOnly || input.value.trim()) continue;
      setText(input, "10");
      filled++;
    }
    return filled;
  }

  async function fillLamSang(onProgress) {
    const hasClinical = document.querySelector(
      ".NoiKhoa_ChuaPhatHienBatThuong, .Mat_ChuaPhatHienBatThuong, " +
      ".ThanKinh_ChuaPhatHienBatThuong, " +
      ".NoiKhoa_PhanLoai, .Mat_PhanLoai, " +
      ".NoiKhoa_KetLuan, .Mat_KetLuan, .ThanKinh_KetLuan, .TuanHoan_KetLuan"
    );
    if (!hasClinical) return "Không thấy form lâm sàng";

    let n = 0;
    const thieu = [];

    // (2) Tick "Chưa phát hiện bất thường"
    for (const k of KHOA) {
      if (KHONG_TICK.includes(k)) continue;
      const cb = document.querySelector(`.${k}_ChuaPhatHienBatThuong dx-check-box`);
      if (cb && cb.getAttribute("aria-checked") !== "true") { cb.click(); n++; }
    }

    // (3) Phân loại — Mẫu 1-4
    onProgress?.("Đang chọn phân loại...");
    for (const k of KHOA) {
      const r = await chonPhanLoai(k);
      if (r === null) continue;
      if (r) n++; else thieu.push(k);
    }

    // (4) Kết luận — Mẫu 5 (TuanHoan + NoiKhoa + ThanKinh + Mat ...)
    onProgress?.("Đang chọn kết luận...");
    const KET_LUAN_PREFIXES = [...new Set([...KHOA, "TuanHoan"])];
    for (const k of KET_LUAN_PREFIXES) {
      const r = await chonKetLuan(k);   // chonKetLuan() tự trả null nếu field không tồn tại
      if (r === null) continue;
      if (r) n++; else thieu.push(`${k}_KetLuan`);
    }

    // (5) Radio "bình thường" — Mẫu 5
    onProgress?.("Đang chọn radio bình thường...");
    for (const [field, val] of Object.entries(RADIO_DEFAULTS)) {
      if (!document.querySelector(`.${field}`)) continue;
      if (await pickRadio(`.${field}`, val)) n++;
      else thieu.push(field);
    }
    // MuMau_GiaTri: cố ý để trống = không mù màu (không select gì)

    // (6) Thị lực theo bố cục mẫu; không sửa số đo đã có.
    n += fillVision();
    for (const [field, val] of Object.entries(SO_LIEU)) {
      const inp = document.querySelector(`.${field} input.dx-texteditor-input`);
      if (inp && inp.value !== String(val)) { setText(inp, String(val)); n++; }
    }

    return thieu.length
      ? `Lâm sàng: ${n} thao tác; thiếu: ${thieu.join(", ")}`
      : `Lâm sàng: xong ${n} thao tác`;
  }

  const CLS_RECRUITMENT = ".DHDL_NuocTieu_BC, .DHDL_NuocTieu_NiTrit";
  const CLS_PERIODIC = ".NuocTieu_BC, .NuocTieu_NiTrit";
  const CLS_DRUGS = MA_TUY_LIST.map(key => `.XN_${key}`).join(", ");
  const LOCKED_EDITOR = '.dx-state-disabled, .dx-state-readonly, [aria-disabled="true"], [aria-readonly="true"], [inert]';

  function isVisible(el) {
    return el.getClientRects().length > 0 && getComputedStyle(el).visibility === "visible" &&
      !el.closest('[hidden], [aria-hidden="true"]');
  }

  function readClsScope() {
    const forms = new Set([...document.querySelectorAll(`${CLS_RECRUITMENT}, ${CLS_PERIODIC}, ${CLS_DRUGS}`)]
      .filter(isVisible).map(el => el.closest("form")).filter(Boolean));
    if (forms.size !== 1) return { error: "Hãy mở đúng một phiếu cận lâm sàng trước khi điền." };
    const [form] = forms;
    const fields = [...form.querySelectorAll(".LoaiKham")];
    let recruitment = false;
    let periodic = true;
    if (fields.length || form.querySelector(CLS_RECRUITMENT)) {
      // ID dx-… là ID sinh động để điều hướng bàn phím, không phải mã loại khám.
      const lists = fields.length === 1 ? [...fields[0].querySelectorAll('[role="listbox"]')].filter(isVisible) : [];
      const options = lists.length === 1 ? [...lists[0].querySelectorAll('[role="option"]')] : [];
      const checked = label => {
        const matches = options.filter(el => el.querySelector(".dx-list-item-content")?.textContent.trim().toLocaleLowerCase("vi") === label);
        if (matches.length !== 1) return null;
        const [option] = matches;
        const state = option.getAttribute("aria-selected");
        const box = option.querySelector('[role="checkbox"]')?.getAttribute("aria-checked");
        if (state === "true" || box === "true") return true;
        return state === "false" || box === "false" ? false : null;
      };
      recruitment = checked("khám tuyển");
      periodic = checked("khám định kỳ");
      if (recruitment === null || periodic === null) return { error: "Không đọc được đủ hai lựa chọn trong mục Loại khám của Medinet." };
    }
    const label = recruitment === periodic ? "CLS cả hai" : recruitment ? "CLS khám tuyển" : "CLS định kỳ";
    return { form, recruitment, periodic, label };
  }

  function fillEmptyRadio(form, field, label) {
    return pickEmptyRadio(form.querySelectorAll(`.${field} .dx-radiobutton`), label);
  }

  function pickEmptyRadio(options, label) {
    const radios = [...options];
    const targets = radios.filter(el => isVisible(el) && el.textContent.trim() === label);
    if (targets.length !== 1) return { missing: true, count: 0 };
    const [radio] = targets;
    if (!radio.isConnected || radios.some(el => el.getAttribute("aria-checked") !== "false") || radio.closest(LOCKED_EDITOR))
      return { count: 0 };
    radio.click();
    if (radio.getAttribute("aria-checked") !== "true" && radio.isConnected && !radio.closest(LOCKED_EDITOR))
      fire(radio.querySelector(".dx-radiobutton-icon") || radio);
    return { count: Number(radio.getAttribute("aria-checked") === "true") };
  }

  function fillNuocTieu(form, prefix, label) {
    let n = 0;
    const missing = [];
    for (const key of NUOC_TIEU_NEG) {
      const inputs = [...form.querySelectorAll(`.${prefix}NuocTieu_${key} input.dx-texteditor-input`)].filter(isVisible);
      if (inputs.length !== 1) { missing.push(key); continue; }
      const [input] = inputs;
      if (!input.matches(":disabled") && !input.readOnly && !input.closest(LOCKED_EDITOR) && !input.value.trim()) {
        setDx(input, "Negative");
        if (input.value === "Negative") n++;
      }
    }
    const nitrit = fillEmptyRadio(form, `${prefix}NuocTieu_NiTrit`, NUOC_TIEU_NITRIT);
    if (nitrit.missing) missing.push("NiTrit");
    return `${label}: điền ${n + nitrit.count} ô${missing.length ? `; thiếu ${missing.join(", ")}` : ""}`;
  }

  function fillCanLamSang(onProgress, requested) {
    const { form, recruitment, periodic } = readClsScope();
    if (form !== requested.form || recruitment !== requested.recruitment || periodic !== requested.periodic)
      throw new Error("Phiếu hoặc Loại khám đã thay đổi. Hãy kiểm tra rồi bấm điền lại.");
    const parts = [];
    const addUrine = (selector, prefix, label) => {
      onProgress?.(`Đang xử lý ${label.toLowerCase()}...`);
      parts.push([...form.querySelectorAll(selector)].some(isVisible)
        ? fillNuocTieu(form, prefix, label) : `${label}: không thấy nhóm nước tiểu`);
    };
    if (recruitment || !periodic) addUrine(CLS_RECRUITMENT, "DHDL_", "Nước tiểu khám tuyển");
    if (periodic || !recruitment) {
      addUrine(CLS_PERIODIC, "", "Nước tiểu định kỳ");
      if ([...form.querySelectorAll(CLS_DRUGS)].some(isVisible)) {
        let count = 0;
        for (const key of MA_TUY_LIST) count += fillEmptyRadio(form, `XN_${key}`, MA_TUY_DEFAULT).count;
        parts.push(`Ma túy: điền ${count} ô`);
      }
    }
    return parts.join(" | ");
  }

  /* ============================================================
7. FILL LOGIC — NGÀY KHÁM + HÀNH CHÍNH
       ============================================================ */

  async function fillNgayKham(onProgress) {
    let dateStr = "";
    if (HANH_CHINH.ngayKhamHomNay) {
      const now = new Date();
      dateStr = `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, "0")}-${String(now.getDate()).padStart(2, "0")}`;
    } else if (HANH_CHINH.ngayKham) {
      dateStr = HANH_CHINH.ngayKham;
    }
    if (!dateStr) return "giữ nguyên (chưa cấu hình)";

    const container = document.querySelector(".NgayKham");
    if (!container) return "không thấy field Ngày khám";

    onProgress?.("Điền Ngày khám...");

    const [y, m, d] = dateStr.split("-").map(Number);
    const dateObj = new Date(y, m - 1, d, 0, 0, 0);
    const display = `${String(d).padStart(2, "0")}/${String(m).padStart(2, "0")}/${y}`;

    const boxEl = container.querySelector("dx-date-box") || container;
    const input = container.querySelector("input.dx-texteditor-input");
    const hidden = container.querySelector('input[type="hidden"]');

    const sameDate = v => {
      if (!v) return false;
      const dd = v instanceof Date ? v : new Date(v);
      return !isNaN(dd)
        && dd.getFullYear() === y
        && dd.getMonth() === m - 1
        && dd.getDate() === d;
    };

    const verifyOK = () => {
      const inst = getDxInstance(boxEl, "dxDateBox");
      if (inst && sameDate(inst.option("value"))) return true;
      if (hidden && hidden.value && hidden.value.slice(0, 10) === dateStr) return true;
      if (input && input.value === display) return true;
      return false;
    };

    if (verifyOK()) return `đã đúng ${dateStr}`;

    // ===== STEP 1: thử instance nếu có =====
    let inst = getDxInstance(boxEl, "dxDateBox");
    if (!inst && (window.DevExpress?.ui?.dxDateBox || window.jQuery)) {
      await waitUntil(() => {
        inst = getDxInstance(boxEl, "dxDateBox");
        return !!inst;
      }, 1500, 100);
    }

    if (inst) {
      const trySet = async (val) => {
        try {
          inst.option("value", val);
          await sleep(180);
          return verifyOK();
        } catch (e) {
          console.warn("[fill] NgayKham instance err:", e?.message);
          return false;
        }
      };
      if (await trySet(dateObj)) return `đã điền ${dateStr}`;
      if (await trySet(`${dateStr}T00:00:00`)) return `đã điền ${dateStr}`;
    }

    // ===== STEP 2: DOM fallback có retry =====
    if (input) {
      const nativeSetter = Object.getOwnPropertyDescriptor(
        window.HTMLInputElement.prototype, "value"
      )?.set;

      for (let attempt = 1; attempt <= 3; attempt++) {
        input.focus();
        fire(input);
        await sleep(100);

        if (nativeSetter) nativeSetter.call(input, display);
        else input.value = display;

        input.dispatchEvent(new Event("input", { bubbles: true }));
        input.dispatchEvent(new Event("change", { bubbles: true }));
        for (const type of ["keydown", "keypress", "keyup"]) {
          input.dispatchEvent(new KeyboardEvent(type, {
            key: "Enter", code: "Enter", keyCode: 13, which: 13, bubbles: true
          }));
        }
        input.dispatchEvent(new FocusEvent("focusout", { bubbles: true }));
        input.blur();

        await sleep(250);
        if (verifyOK()) return `đã điền (DOM #${attempt}) ${dateStr}`;
        await sleep(150);
      }
    }

    return `không điền được, cần chọn thủ công`;
  }

  async function fillHanhChinh(onProgress) {
    if (!document.querySelector(".DoiTuong_M13, .DoiTuongKham"))
      return "Không thấy form hành chính";

    await waitFormReady(onProgress);

    let n = 0;
    const loi = [];

    // === NGÀY KHÁM ===
    if (HANH_CHINH.ngayKhamHomNay || HANH_CHINH.ngayKham) {
      onProgress?.("Ngày khám...");
      const r = await fillNgayKham(onProgress);
      console.log("[fill] Ngày khám:", r);
      if (r.startsWith("không")) loi.push(`Ngày khám: ${r}`);
      else n++;
    }

    /* --- NHÓM A: field không phải dropdown — chạy song song --- */
    const parallel = [];

    if (HANH_CHINH.noiOHienTai) {
      const val = HANH_CHINH.noiOHienTai;
      parallel.push((async () => {
        const inp = document.querySelector(".DiaChiHienTai input.dx-texteditor-input");
        if (inp) { if (inp.value !== val) { setText(inp, val); n++; } }
        else loi.push("Nơi ở hiện tại");
      })());
    }
    if (HANH_CHINH.hinhThucChiTra) {
      const val = HANH_CHINH.hinhThucChiTra;
      parallel.push((async () => {
        if (await pickListItem(".HinhThucChiTraKhamSK", val)) n++;
        else loi.push("Hình thức chi trả");
      })());
    }
    if (HANH_CHINH.hinhThucKham) {
      const val = HANH_CHINH.hinhThucKham;
      parallel.push((async () => {
        if (await pickRadio(".HinhThucChiTraKhamSK_ChiTiet", val)) n++;
        else loi.push("Hình thức khám");
      })());
    }
    onProgress?.("Điền song song...");
    await Promise.all(parallel);

    if (HANH_CHINH.hinhThucChiTra === "Nguồn khác" && HANH_CHINH.nguonKhacGhiRo) {
      const inp = document.querySelector(".NguonKhac_GhiRo input.dx-texteditor-input");
      if (inp && !inp.disabled && inp.value !== HANH_CHINH.nguonKhacGhiRo) {
        setText(inp, HANH_CHINH.nguonKhacGhiRo);
        n++;
      }
    }

    /* --- NHÓM B: dropdown — tuần tự --- */

    const doiTuongMacDinh = getDoiTuongTheoMau();
    const doiTuongCanChon = [
      ...new Set([
        ...doiTuongMacDinh,
        ...(HANH_CHINH.doiTuong || [])
      ])
    ];

    if (doiTuongCanChon.length) {
      onProgress?.("Đối tượng...");
      const ids = doiTuongCanChon
        .map(t => MAP_DOI_TUONG[t])
        .filter(Boolean);
      const r = await pickTagBox(
        ".DoiTuong_M13",
        doiTuongCanChon,
        ids,
        { label: "Đối tượng" }
      );
      n += r.ok.length;
      if (r.fail.length) {
        loi.push(`Đối tượng: thiếu ${r.fail.join(", ")}`);
      }
    }
    if (HANH_CHINH.diaDiemKham) {
      onProgress?.("Địa điểm khám...");
      const id = MAP_DIA_DIEM_KHAM[HANH_CHINH.diaDiemKham];
      const r = await pickSelectBox(".DoiTuongKham", HANH_CHINH.diaDiemKham, id,
        { label: "Địa điểm khám", maxWait: 12000 });
      if (r.ok) n++; else loi.push(`Địa điểm khám (${r.reason})`);
      console.log("[fill] Địa điểm khám:", r);
    }

    let provinceVerified = false;
    if (HANH_CHINH.tinhThanh) {
      onProgress?.("Tỉnh/Thành phố...");
      const r = await pickSelectBox(".DiaChiHienTai_Tinh", HANH_CHINH.tinhThanh, null,
        { label: "Tỉnh/Thành phố", maxWait: 15000 });
      provinceVerified = r.ok;
      if (provinceVerified) n++; else loi.push("Tỉnh/Thành phố");
      console.log("[fill] Tỉnh:", r);
    }

    if (HANH_CHINH.xaPhuong && !provinceVerified) {
      loi.push("Xã/Phường: chưa xác nhận được tỉnh/thành; giữ nguyên");
    } else if (HANH_CHINH.xaPhuong) {
      onProgress?.("Xã/Phường...");
      const r = await pickSelectBox(".DiaChiHienTai_XaPhuong", HANH_CHINH.xaPhuong, null,
        { label: "Xã/Phường", maxWait: 30000 });
      if (r.ok) n++; else loi.push(`Xã/Phường (${r.reason})`);
      console.log("[fill] Xã/Phường:", r);
    }

    return loi.length
      ? `Hành chính: ${n} OK; lỗi: ${loi.join(" | ")}`
      : `Hành chính: xong ${n} mục`;
  }

  /* ============================================================
8. UI — SHADOW DOM (CÁCH LY CSS 100%) + LUCIDE ICONS
       ============================================================ */

  const FONT = "'Segoe UI', system-ui, -apple-system, Roboto, Arial, sans-serif";

  const ICONS = {
    medical: `<svg viewBox="0 0 24 24" width="24" height="24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M11 2a2 2 0 0 0-2 2v5H4a2 2 0 0 0-2 2v2c0 1.1.9 2 2 2h5v5c0 1.1.9 2 2 2h2a2 2 0 0 0 2-2v-5h5a2 2 0 0 0 2-2v-2a2 2 0 0 0-2-2h-5V4a2 2 0 0 0-2-2h-2z"/></svg>`,
    close: `<svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M18 6 6 18"/><path d="m6 6 12 12"/></svg>`,
    history: `<svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/><path d="M10 9H8"/><path d="M16 13H8"/><path d="M16 17H8"/></svg>`,
    inquiry: `<svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><rect width="8" height="4" x="8" y="2" rx="1" ry="1"/><path d="M16 4h2a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2h2"/><path d="M12 11h4"/><path d="M12 16h4"/><path d="M8 11h.01"/><path d="M8 16h.01"/></svg>`,
    clinical: `<svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M11 2v2"/><path d="M5 2v2"/><path d="M5 3H4a2 2 0 0 0-2 2v4a6 6 0 0 0 12 0V5a2 2 0 0 0-2-2h-1"/><path d="M8 15a6 6 0 0 0 12 0v-3"/><circle cx="20" cy="10" r="2"/></svg>`,
    lab: `<svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M10 2v7.527a2 2 0 0 1-.211.896L4.72 20.55a1 1 0 0 0 .9 1.45h12.76a1 1 0 0 0 .9-1.45l-5.069-10.127A2 2 0 0 1 14 9.527V2"/><path d="M8.5 2h7"/><path d="M7 16h10"/></svg>`,
    admin: `<svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2"/><circle cx="9" cy="7" r="4"/><path d="M22 21v-2a4 4 0 0 0-3-3.87"/><path d="M16 3.13a4 4 0 0 1 0 7.75"/></svg>`,
    settings: `<svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><line x1="21" x2="14" y1="4" y2="4"/><line x1="10" x2="3" y1="4" y2="4"/><line x1="21" x2="12" y1="12" y2="12"/><line x1="8" x2="3" y1="12" y2="12"/><line x1="21" x2="16" y1="20" y2="20"/><line x1="12" x2="3" y1="20" y2="20"/><line x1="14" x2="14" y1="2" y2="6"/><line x1="8" x2="8" y1="10" y2="14"/><line x1="16" x2="16" y1="18" y2="22"/></svg>`,
    save: `<svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M15.2 3a2 2 0 0 1 1.4.6l3.8 3.8a2 2 0 0 1 .6 1.4V19a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z"/><path d="M17 21v-7a1 1 0 0 0-1-1H8a1 1 0 0 0-1 1v7"/><path d="M7 3v4a1 1 0 0 0 1 1h7"/></svg>`,
    reset: `<svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8"/><path d="M3 3v5h5"/></svg>`,
    check: `<svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"/><path d="m9 12 2 2 4-4"/></svg>`,
    error: `<svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"/><line x1="12" x2="12" y1="8" y2="12"/><line x1="12" x2="12.01" y1="16" y2="16"/></svg>`,
    info: `<svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"/><path d="M12 16v-4"/><path d="M12 8h.01"/></svg>`,
    loader: `<svg class="mtf-spin" viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M21 12a9 9 0 1 1-6.219-8.56"/></svg>`
  };

  const host = document.createElement("div");
  host.id = ROOT_ID;
  document.body.appendChild(host);
  const shadow = host.attachShadow({ mode: "open" });

  const css = document.createElement("style");
  css.textContent = `
        :host {
            all: initial;
            font-family: ${FONT};
            font-size: 13px;
            line-height: 1.4;
            color: #0f172a;
            -webkit-font-smoothing: antialiased;
        }
        * { box-sizing: border-box; font-family: inherit; }
        @keyframes mtfSpin { to { transform: rotate(360deg); } }
        .mtf-spin { animation: mtfSpin .85s linear infinite; }
        .mtf-fab {
            position: fixed; right: 20px; bottom: 20px; z-index: 999999;
            width: 52px; height: 52px; border-radius: 14px;
            border: 1px solid #0d9488; background: #0f766e; color: #ffffff;
            cursor: pointer; box-shadow: 0 6px 20px rgba(15, 118, 110, 0.35);
            display: flex; align-items: center; justify-content: center;
            padding: 0; transition: transform .15s, box-shadow .15s, background .15s;
        }
        .mtf-fab:hover { transform: translateY(-2px); background: #115e59; }
        .mtf-panel {
            display: none; position: fixed; right: 20px; bottom: 84px;
            width: 340px; max-height: 85vh; overflow: auto; z-index: 999998;
            background: #ffffff; color: #0f172a; border: 1px solid #e2e8f0;
            border-radius: 12px; box-shadow: 0 12px 36px rgba(15, 23, 42, 0.14);
            font-size: 13px; line-height: 1.4;
        }
        .mtf-header {
            padding: 12px 14px; border-bottom: 1px solid #0d9488;
            display: flex; align-items: center; justify-content: space-between;
            background: #0f766e; color: #ffffff; border-radius: 11px 11px 0 0;
        }
        .mtf-title-wrap { display: flex; align-items: center; gap: 8px; }
        .mtf-title-wrap svg { width: 18px; height: 18px; flex-shrink: 0; }
        .mtf-header h2 { margin: 0; font-size: 13.5px; font-weight: 600; letter-spacing: .01em; line-height: 1.2; }
        .mtf-close {
            background: rgba(255,255,255,.14); border: none; color: #fff;
            width: 28px; height: 28px; border-radius: 6px; cursor: pointer;
            display: inline-flex; align-items: center; justify-content: center;
            padding: 0; transition: background .15s;
        }
        .mtf-close:hover { background: rgba(255,255,255,.26); }
        .mtf-body { padding: 12px 14px; }
        .mtf-status {
            padding: 9px 11px; border-radius: 8px; background: #f8fafc;
            border: 1px solid #e2e8f0; font-size: 12px; color: #334155;
            min-height: 36px; display: flex; align-items: center; gap: 8px;
            word-break: break-word; line-height: 1.4;
        }
        .mtf-status svg { flex-shrink: 0; }
        .mtf-status.is-running { background: #fffbeb; border-color: #fde68a; color: #b45309; }
        .mtf-status.is-success { background: #f0fdf4; border-color: #bbf7d0; color: #15803d; }
        .mtf-status.is-error   { background: #fef2f2; border-color: #fecaca; color: #b91c1c; }
        .mtf-actions { display: flex; flex-direction: column; gap: 6px; margin-top: 10px; }
        .mtf-btn {
            display: flex; align-items: center; gap: 9px; width: 100%;
            padding: 9px 12px; border: 1px solid #cbd5e1; background: #ffffff;
            color: #0f172a; border-radius: 8px; font-size: 13px; font-weight: 500;
            cursor: pointer; text-align: left; line-height: 1.3;
            transition: background .15s, border-color .15s, color .15s;
        }
        .mtf-btn svg { color: #0f766e; flex-shrink: 0; transition: color .15s; }
        .mtf-btn:hover:not(:disabled) {
            background: #f0fdfa; border-color: #0f766e; color: #0f766e;
        }
        .mtf-btn:disabled { opacity: .55; cursor: not-allowed; }
        .mtf-kbd {
            margin-left: auto; font-size: 10.5px; font-weight: 600;
            color: #64748b; background: #f1f5f9; border: 1px solid #e2e8f0;
            border-radius: 4px; padding: 1px 5px; font-family: ui-monospace, Consolas, monospace;
            transition: background .15s, border-color .15s, color .15s;
        }
        .mtf-btn:hover:not(:disabled) .mtf-kbd {
            color: #0f766e; background: #ccfbf1; border-color: #99f6e4;
        }
        #mtfConfigBtn {
            margin-top: 2px; background: #f8fafc; border-color: #cbd5e1; color: #334155;
        }
        #mtfConfigBtn svg { color: #475569; }
        #mtfConfigBtn:hover:not(:disabled) {
            background: #eff6ff; border-color: #0369a1; color: #0369a1;
        }
        #mtfConfigBtn:hover:not(:disabled) svg { color: #0369a1; }
        #mtfConfigSection {
            padding: 11px; margin-top: 10px; border: 1px solid #cbd5e1;
            border-radius: 8px; background: #f8fafc;
        }
        #mtfConfigSection .mtf-cfg-row { margin-top: 8px; }
        #mtfConfigSection .mtf-cfg-row:first-child { margin-top: 0; }
        #mtfConfigSection label.mtf-cfg-label {
            display: block; font-size: 11px; font-weight: 600;
            color: #475569; margin-bottom: 4px;
        }
        #mtfConfigSection input[type=text],
        #mtfConfigSection input[type=date],
        #mtfConfigSection select {
            width: 100%; padding: 6px 8px; border: 1px solid #cbd5e1; border-radius: 6px;
            font-size: 12px; background: #ffffff; color: #0f172a;
            outline: none; transition: border-color .15s;
        }
        #mtfConfigSection input:focus,
        #mtfConfigSection select:focus { border-color: #0f766e; }
        #mtfConfigSection input:disabled { background: #f1f5f9; color: #94a3b8; }
        #mtfConfigSection .mtf-checkbox-list {
            max-height: 140px; overflow-y: auto; border: 1px solid #cbd5e1;
            padding: 6px 8px; border-radius: 6px; background: #ffffff;
        }
        #mtfConfigSection .mtf-checkbox-list label {
            display: flex; gap: 6px; align-items: flex-start; font-size: 11.5px;
            color: #334155; padding: 3px 0; cursor: pointer;
        }
        #mtfConfigSection .mtf-cfg-actions { display: flex; gap: 8px; margin-top: 12px; }
        #mtfConfigSection .mtf-cfg-actions button {
            flex: 1; padding: 8px 10px; font-size: 12px; font-weight: 600;
            border-radius: 6px; cursor: pointer;
            display: inline-flex; align-items: center; justify-content: center; gap: 6px;
            transition: background .15s;
        }
        #cfgSaveBtn { background: #0f766e; color: #ffffff; border: 1px solid #0f766e; }
        #cfgSaveBtn:hover { background: #115e59; }
        #cfgResetBtn { background: #ffffff; color: #475569; border: 1px solid #cbd5e1; }
        #cfgResetBtn:hover { background: #f1f5f9; }
        .mtf-footer {
            margin-top: 12px; padding-top: 10px; border-top: 1px solid #e2e8f0;
            display: flex; align-items: center; justify-content: space-between;
            font-size: 11.5px; color: #64748b;
        }
        .mtf-footer label { display: inline-flex; align-items: center; gap: 6px; cursor: pointer; }
        .mtf-credit {
            font-weight: 600; color: #0f766e; text-decoration: none;
            font-size: 11px; letter-spacing: .01em;
        }
        .mtf-credit:hover { text-decoration: underline; }
        .mtf-toast {
            position: fixed; top: 20px; left: 50%;
            transform: translateX(-50%) translateY(-100px);
            padding: 11px 18px; color: #ffffff; border-radius: 8px;
            box-shadow: 0 8px 24px rgba(15, 23, 42, 0.22);
            font-size: 13px; font-weight: 500; z-index: 1000000;
            display: flex; align-items: center; gap: 9px;
            opacity: 0; transition: transform .25s ease, opacity .25s ease;
            pointer-events: none; max-width: 90vw;
        }
    `;
  shadow.appendChild(css);

  const fab = document.createElement("button");
  fab.className = "mtf-fab";
  fab.innerHTML = ICONS.medical;
  fab.title = "Medinet · Điền nhanh (@hoangdinhreborn)";
  shadow.appendChild(fab);

  const panel = document.createElement("div");
  panel.className = "mtf-panel";
  panel.innerHTML = `
        <div class="mtf-header">
            <div class="mtf-title-wrap">
                ${ICONS.medical}
                <h2>Medinet · Điền nhanh</h2>
            </div>
            <button class="mtf-close" id="mtfCloseBtn" title="Đóng">${ICONS.close}</button>
        </div>
        <div class="mtf-body">
            <div id="mtfStatus" class="mtf-status">${ICONS.info}<span>Sẵn sàng.</span></div>
            <div class="mtf-actions">
                <button id="mtfTienSuBtn" class="mtf-btn" title="Chỉ dùng sau khi đối chiếu hồ sơ: Mẫu 2 ghi Đã tiêm cho các mũi trống; tab Giảm chú ý - tăng động ghi Không có cho các câu trống.">${ICONS.history}<span>Tiền sử</span><kbd class="mtf-kbd">Alt+1</kbd></button>
                <button id="mtfMau4Btn" class="mtf-btn">${ICONS.inquiry}<span>Hỏi bệnh</span><kbd class="mtf-kbd">Alt+2</kbd></button>
                <button id="mtfLamSangBtn" class="mtf-btn">${ICONS.clinical}<span>Lâm sàng</span><kbd class="mtf-kbd">Alt+3</kbd></button>
                <button id="mtfNuocTieuBtn" class="mtf-btn" title="Chỉ dùng khi các kết quả cần điền đã được xác nhận âm tính">${ICONS.lab}<span>Điền cận lâm sàng · Âm tính</span><kbd class="mtf-kbd">Alt+4</kbd></button>
                <button id="mtfHanhChinhBtn" class="mtf-btn">${ICONS.admin}<span>Hành chính</span><kbd class="mtf-kbd">Alt+5</kbd></button>
                <button id="mtfConfigBtn" class="mtf-btn">${ICONS.settings}<span>Cấu hình hành chính</span></button>
            </div>
            <div id="mtfConfigSection" style="display:none">
                <div class="mtf-cfg-row">
                    <label class="mtf-cfg-label">Ngày khám (trống = giữ nguyên)</label>
                    <div style="display:flex;gap:8px;align-items:center">
                        <input type="date" id="cfgNgayKham" style="flex:1">
                        <label style="font-size:11.5px;white-space:nowrap;display:flex;gap:4px;align-items:center;cursor:pointer;color:#334155">
                            <input type="checkbox" id="cfgNgayKhamHomNay"> Hôm nay
                        </label>
                    </div>
                </div>
                <div class="mtf-cfg-row">
                    <label class="mtf-cfg-label">Đối tượng</label>
                    <div id="cfgDoiTuong" class="mtf-checkbox-list"></div>
                </div>
                <div class="mtf-cfg-row">
                    <label class="mtf-cfg-label">Địa điểm khám</label>
                    <select id="cfgDiaDiem"></select>
                </div>
                <div class="mtf-cfg-row">
                    <label class="mtf-cfg-label">Nơi ở hiện tại</label>
                    <input type="text" id="cfgNoiOHienTai" placeholder="VD: 123 Lê Lợi">
                </div>
                <div class="mtf-cfg-row">
                    <label class="mtf-cfg-label">Tỉnh/Thành phố</label>
                    <input type="text" id="cfgTinhThanh" placeholder="Trống = giữ nguyên">
                </div>
                <div class="mtf-cfg-row">
                    <label class="mtf-cfg-label">Xã/Phường</label>
                    <input type="text" id="cfgXaPhuong" placeholder="VD: Phường Bến Thành">
                </div>
                <div class="mtf-cfg-row">
                    <label class="mtf-cfg-label">Hình thức chi trả</label>
                    <select id="cfgHinhThucChiTra"></select>
                </div>
                <div class="mtf-cfg-row">
                    <label class="mtf-cfg-label">Nguồn khác (ghi rõ)</label>
                    <input type="text" id="cfgNguonKhac" disabled>
                </div>
                <div class="mtf-cfg-row">
                    <label class="mtf-cfg-label">Hình thức khám</label>
                    <select id="cfgHinhThucKham"></select>
                </div>
                <div class="mtf-cfg-actions">
                    <button id="cfgSaveBtn">${ICONS.save}<span>Lưu</span></button>
                    <button id="cfgResetBtn">${ICONS.reset}<span>Reset</span></button>
                </div>
            </div>
            <div class="mtf-footer">
                <label>
                    <input type="checkbox" id="mtfAutoHide" checked>
                    <span>Tự ẩn khi điền</span>
                </label>
                <a class="mtf-credit" href="https://github.com/hoangdinhreborn" target="_blank" rel="noopener">@hoangdinhreborn</a>
            </div>
        </div>
    `;
  shadow.appendChild(panel);

  const ui = {
    closeBtn: panel.querySelector("#mtfCloseBtn"),
    status: panel.querySelector("#mtfStatus"),
    tienSuBtn: panel.querySelector("#mtfTienSuBtn"),
    mau4Btn: panel.querySelector("#mtfMau4Btn"),
    lamSangBtn: panel.querySelector("#mtfLamSangBtn"),
    nuocTieuBtn: panel.querySelector("#mtfNuocTieuBtn"),
    hanhChinhBtn: panel.querySelector("#mtfHanhChinhBtn"),
    autoHide: panel.querySelector("#mtfAutoHide")
  };

  function setStatus(text, type = "info") {
    ui.status.className = `mtf-status${type !== "info" ? " is-" + type : ""}`;
    const icon = type === "running" ? ICONS.loader
      : type === "success" ? ICONS.check
        : type === "error" ? ICONS.error
          : ICONS.info;
    ui.status.innerHTML = `${icon}<span>${text}</span>`;
  }

  fab.onclick = () => {
    panel.style.display = panel.style.display === "block" ? "none" : "block";
  };
  ui.closeBtn.onclick = () => { panel.style.display = "none"; };

  function showToast(message, type = "success") {
    shadow.getElementById("mtf-toast")?.remove();

    const toast = document.createElement("div");
    toast.id = "mtf-toast";
    toast.className = "mtf-toast";
    toast.style.background = type === "success" ? "#0f766e"
      : type === "error" ? "#b91c1c"
        : "#0369a1";
    const icon = type === "success" ? ICONS.check
      : type === "error" ? ICONS.error
        : ICONS.info;

    toast.innerHTML = `${icon}<span>${message}</span>`;
    shadow.appendChild(toast);

    requestAnimationFrame(() => {
      toast.style.transform = "translateX(-50%) translateY(0)";
      toast.style.opacity = "1";
    });

    setTimeout(() => {
      toast.style.transform = "translateX(-50%) translateY(-100px)";
      toast.style.opacity = "0";
      setTimeout(() => toast.remove(), 300);
    }, 2500);
  }

  /* ---------- CONFIG UI ---------- */

  function populateConfigUI() {
    panel.querySelector("#cfgDiaDiem").innerHTML =
      '<option value="">-- Không đổi --</option>' +
      Object.keys(MAP_DIA_DIEM_KHAM).map(k => `<option value="${k}">${k}</option>`).join("");
    panel.querySelector("#cfgHinhThucChiTra").innerHTML =
      '<option value="">-- Không đổi --</option>' +
      HT_CHI_TRA_LIST.map(k => `<option value="${k}">${k}</option>`).join("");
    panel.querySelector("#cfgHinhThucKham").innerHTML =
      '<option value="">-- Không đổi --</option>' +
      HT_KHAM_LIST.map(k => `<option value="${k}">${k}</option>`).join("");
    panel.querySelector("#cfgDoiTuong").innerHTML =
      Object.keys(MAP_DOI_TUONG).map(k =>
        `<label><input type="checkbox" value="${k}"><span>${k}</span></label>`
      ).join("");
  }

  function syncConfigToUI() {
    panel.querySelector("#cfgDiaDiem").value = HANH_CHINH.diaDiemKham || "";
    panel.querySelector("#cfgNoiOHienTai").value = HANH_CHINH.noiOHienTai || "";
    panel.querySelector("#cfgTinhThanh").value = HANH_CHINH.tinhThanh || "";
    panel.querySelector("#cfgXaPhuong").value = HANH_CHINH.xaPhuong || "";
    panel.querySelector("#cfgHinhThucChiTra").value = HANH_CHINH.hinhThucChiTra || "";
    panel.querySelector("#cfgHinhThucKham").value = HANH_CHINH.hinhThucKham || "";
    const inpNgay = panel.querySelector("#cfgNgayKham");
    inpNgay.value = HANH_CHINH.ngayKham || "";
    panel.querySelector("#cfgNgayKhamHomNay").checked = !!HANH_CHINH.ngayKhamHomNay;
    inpNgay.disabled = !!HANH_CHINH.ngayKhamHomNay;
    const inpNK = panel.querySelector("#cfgNguonKhac");
    const isNK = HANH_CHINH.hinhThucChiTra === "Nguồn khác";
    inpNK.disabled = !isNK;
    inpNK.value = isNK ? (HANH_CHINH.nguonKhacGhiRo || "") : "";
    panel.querySelectorAll("#cfgDoiTuong input[type=checkbox]").forEach(cb => {
      cb.checked = HANH_CHINH.doiTuong.includes(cb.value);
    });
  }

  function readConfigFromUI() {
    HANH_CHINH = {
      doiTuong: [...panel.querySelectorAll("#cfgDoiTuong input[type=checkbox]:checked")]
        .map(cb => cb.value)
        .slice(0, 1),
      diaDiemKham: panel.querySelector("#cfgDiaDiem").value,
      noiOHienTai: panel.querySelector("#cfgNoiOHienTai").value.trim(),
      tinhThanh: panel.querySelector("#cfgTinhThanh").value.trim(),
      xaPhuong: panel.querySelector("#cfgXaPhuong").value.trim(),
      hinhThucChiTra: panel.querySelector("#cfgHinhThucChiTra").value,
      nguonKhacGhiRo: panel.querySelector("#cfgNguonKhac").value.trim(),
      hinhThucKham: panel.querySelector("#cfgHinhThucKham").value,
      ngayKham: panel.querySelector("#cfgNgayKham").value,
      ngayKhamHomNay: panel.querySelector("#cfgNgayKhamHomNay").checked
    };
    return saveHanhChinh(HANH_CHINH);
  }

  populateConfigUI();

  panel.querySelector("#cfgHinhThucChiTra").addEventListener("change", e => {
    const inp = panel.querySelector("#cfgNguonKhac");
    const isNK = e.target.value === "Nguồn khác";
    inp.disabled = !isNK;
    if (!isNK) inp.value = "";
  });

  panel.querySelector("#cfgNgayKhamHomNay").addEventListener("change", e => {
    panel.querySelector("#cfgNgayKham").disabled = e.target.checked;
  });

  panel.querySelector("#mtfConfigBtn").addEventListener("click", () => {
    const sec = panel.querySelector("#mtfConfigSection");
    const opening = sec.style.display === "none";
    sec.style.display = opening ? "block" : "none";
    if (opening) syncConfigToUI();
  });

  panel.querySelector("#cfgSaveBtn").addEventListener("click", () => {
    const ok = readConfigFromUI();
    setStatus(ok ? "Đã lưu cấu hình." : "Không lưu được cấu hình.", ok ? "success" : "error");
    showToast(
      ok ? "Đã lưu cấu hình hành chính" : "Không lưu được — localStorage có thể bị chặn",
      ok ? "success" : "error"
    );
  });

  panel.querySelector("#cfgResetBtn").addEventListener("click", () => {
    if (!confirm("Xoá toàn bộ cấu hình đã lưu?")) return;
    HANH_CHINH = { ...DEFAULT_HANH_CHINH };
    saveHanhChinh(HANH_CHINH);
    syncConfigToUI();
    setStatus("Đã đặt lại cấu hình mặc định.", "info");
    showToast("Đã reset cấu hình", "info");
  });

  /* ============================================================
9. RUNNER + PHÍM TẮT (Alt+1 .. Alt+5)
       ============================================================ */

  let isRunning = false;

  async function runTask(label, fn, { toast = true, quiet = false } = {}) {
    if (isRunning) {
      if (toast && !quiet) showToast("Đang chạy một tác vụ khác, vui lòng đợi xong.", "info");
      return;
    }
    isRunning = true;
    if (!quiet) setStatus(`${label} đang chạy...`, "running");
    if (ui.autoHide.checked) { panel.style.display = "none"; await sleep(100); }

    let text, isError = false;
    try {
      text = await fn(quiet ? undefined : t => { setStatus(t, "running"); });
      console.log(`[Điền nhanh] ${label}: ${text}`);
    } catch (e) {
      console.error(e);
      text = `Lỗi: ${e.message}`;
      isError = true;
    } finally {
      isRunning = false;
    }

    if (quiet) return;
    setStatus(text, isError ? "error" : "success");

    if (ui.autoHide.checked) {
      fab.style.background = isError ? "#b91c1c" : "#0f766e";
      setTimeout(() => { fab.style.background = "#0f766e"; }, 2500);
    }

    if (toast) showToast(`${isError ? "Lỗi " : "Xong "}${label}: ${text}`,
      isError ? "error" : "success");
  }

  const TASKS = [
    { key: "Digit1", btn: ui.tienSuBtn, run: runTienSu },
    { key: "Digit2", btn: ui.mau4Btn, label: "Hỏi bệnh", fn: fillMau4 },
    { key: "Digit3", btn: ui.lamSangBtn, label: "Lâm sàng", fn: fillLamSang },
    { key: "Digit4", btn: ui.nuocTieuBtn, run: runSelectedCls },
    { key: "Digit5", btn: ui.hanhChinhBtn, label: "Hành chính", fn: fillHanhChinh }
  ];

  function runTienSu() {
    const screen = readTamThanScreen();
    if (screen) {
      if (!screen.grid) return;
      return runTask("Giảm chú ý - tăng động", () => fillAdhdNoSymptoms(screen), { quiet: true });
    }
    const rows = visibleMau2Rows();
    if (!rows.length) return runTask("Tiền sử", async p => "Tiền sử: " + await runRows(getTienSuValue, p));
    const form = getTienSuMau2Form(rows);
    if (!form) return;
    return runTask("Tiền sử Mẫu 2", () => {
      if (getTienSuMau2Form(visibleMau2Rows()) !== form) return "Phiếu đã thay đổi; không điền";
      const history = fillTienSuMau2(form);
      if (getTienSuMau2Form(visibleMau2Rows()) !== form) return history;
      return `${history} | ${fillTiemChungMau2(form)}`;
    }, { quiet: true });
  }

  function runSelectedCls() {
    const scope = readClsScope();
    if (scope.error) {
      setStatus(scope.error, "error");
      return;
    }
    return runTask(scope.label, onProgress => fillCanLamSang(onProgress, scope), { toast: false });
  }

  function startTask(task) {
    if (isRunning) return;
    return task.run ? task.run() : runTask(task.label, task.fn);
  }

  for (const t of TASKS) {
    t.btn.onclick = () => startTask(t);
  }

  window.addEventListener("keydown", e => {
    if (!e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return;
    const task = TASKS.find(t => t.key === e.code);
    if (!task) return;
    e.preventDefault();
    if (e.repeat && (task.run === runTienSu || task.run === runSelectedCls)) return;
    startTask(task);
  }, true);

  console.log("[Medinet · Điền nhanh v1.8.7] Đã load.");
})();
