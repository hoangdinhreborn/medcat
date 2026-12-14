(() => {
  'use strict';
  const core = globalThis.MedinetQuickFillCore;
  if (window.top !== window || !document.body || !core || typeof core.supports !== 'function'
      || typeof core.isCurrent !== 'function' || typeof CSSStyleSheet !== 'function') return;

  // Locally defined aliases of the shared MedCat tokens. A constructable sheet
  // keeps styling inside the closed shadow root without loading any resources.
  const css = `
:host {
  all: initial;
  position: fixed;
  z-index: 2147483646;
  inset-inline-end: var(--q-space-16);
  inset-block-end: var(--q-space-16);
  color-scheme: light;
  font: 400 14px/1.45 system-ui, 'Segoe UI', sans-serif;
  color: var(--q-ink);
  --q-paper: #FFFFFF;
  --q-ink: #1A1A1A;
  --q-muted: #595959;
  --q-rule: #8C8C8C;
  --q-soft: #F5F5F5;
  --q-primary: #4338CA;
  --q-primary-hover: #312E81;
  --q-space-4: 4px;
  --q-space-8: 8px;
  --q-space-12: 12px;
  --q-space-16: 16px;
  --q-radius-sm: 8px;
  --q-radius-md: 10px;
  --q-radius-xl: 16px;
  --q-elevation: 0 4px 8px rgba(0,0,0,0.08), 0 16px 36px rgba(0,0,0,0.12);
}
*, *::before, *::after { box-sizing: border-box; }
[hidden] { display: none !important; }
button, input, select, textarea { font: inherit; color: inherit; }
button { cursor: pointer; }
button:focus-visible, input:focus-visible, select:focus-visible, textarea:focus-visible { outline: 2px solid var(--q-primary); outline-offset: 2px; }
.q-btn { min-height: 36px; min-width: 36px; border-radius: var(--q-radius-md); padding: var(--q-space-4) var(--q-space-12); font-weight: 600; }
.q-primary { border: 0; background: var(--q-primary); color: var(--q-paper); }
.q-primary:hover { background: var(--q-primary-hover); }
.q-ghost { border: 0; background: transparent; }
.q-ghost:hover { background: var(--q-soft); }
.q-outline { border: 1px solid var(--q-rule); background: transparent; }
.q-outline:hover { border-color: var(--q-primary); }
.q-panel {
  width: min(352px, calc(100vw - 32px));
  max-height: calc(100dvh - 32px);
  overflow-y: auto;
  padding: var(--q-space-16);
  border-radius: var(--q-radius-xl);
  background: var(--q-paper);
  box-shadow: var(--q-elevation);
  scrollbar-width: thin;
  scrollbar-color: transparent transparent;
}
.q-panel:hover, .q-panel:focus-within { scrollbar-color: var(--q-rule) transparent; }
.q-panel::-webkit-scrollbar-button { display: none; }
.q-header { display: flex; align-items: center; justify-content: space-between; gap: var(--q-space-8); }
.q-title { font-size: 16px; font-weight: 700; margin: 0; }
.q-stack { display: grid; gap: var(--q-space-12); }
.q-actions { display: flex; justify-content: flex-end; gap: var(--q-space-8); flex-wrap: wrap; }
.q-note { color: var(--q-muted); margin: 0; }
.q-field { display: grid; gap: var(--q-space-4); font-weight: 600; }
.q-control { width: 100%; min-width: 0; min-height: 36px; padding: var(--q-space-4) var(--q-space-8); border: 1px solid var(--q-rule); border-radius: var(--q-radius-md); background: transparent; font-weight: 400; }
textarea.q-control { resize: vertical; }
.q-target { overflow-wrap: anywhere; }
.q-preview { margin: 0; padding: var(--q-space-8); background: var(--q-soft); border-radius: var(--q-radius-sm); }
.q-preview > div { display: grid; grid-template-columns: minmax(0, 92px) minmax(0, 1fr); gap: var(--q-space-8); padding: var(--q-space-4); }
.q-preview dt { font-weight: 600; }
.q-preview dd { margin: 0; white-space: pre-wrap; overflow-wrap: anywhere; }
`;
  const host = document.createElement('div');
  host.hidden = true;
  const root = host.attachShadow({ mode: 'closed' });
  try {
    const sheet = new CSSStyleSheet();
    sheet.replaceSync(css);
    root.adoptedStyleSheets = [sheet];
  } catch { return; }

  function node(tag, className, text) {
    const element = document.createElement(tag);
    if (className) element.className = className;
    if (text !== undefined) element.textContent = text;
    return element;
  }
  function button(label, appearance, action) {
    const control = node('button', `q-btn q-${appearance}`, label);
    control.type = 'button';
    control.addEventListener('click', event => { if (event.isTrusted) action(); });
    return control;
  }
  function note(text) { return node('p', 'q-note', text); }
  function actions(...controls) {
    const row = node('div', 'q-actions');
    row.append(...controls);
    return row;
  }

  const launcher = button('Điền nhanh', 'primary', () => choose());
  launcher.setAttribute('aria-controls', 'q-panel');
  launcher.setAttribute('aria-expanded', 'false');
  const panel = node('section', 'q-panel q-stack');
  panel.id = 'q-panel';
  panel.hidden = true;
  panel.setAttribute('aria-labelledby', 'q-title');
  const header = node('header', 'q-header');
  const title = node('h2', 'q-title', 'Điền nhanh');
  title.id = 'q-title';
  const close = button('Đóng', 'ghost', () => reset(true));
  header.append(title, close);
  const status = note('');
  status.setAttribute('role', 'status');
  status.setAttribute('aria-live', 'polite');
  status.hidden = true;
  const body = node('div', 'q-stack');
  panel.append(header, status, body);
  root.append(launcher, panel);
  // Keep the panel's editing/activation keystrokes away from delegated page
  // handlers. Default behavior is retained for focus, typing and buttons.
  for (const type of ['keydown', 'keypress', 'keyup']) {
    root.addEventListener(type, event => event.stopPropagation());
  }

  let mode = 'closed';
  let target;
  let field;
  let plan;
  let entered = '';
  let route = '';
  let supported = false;

  function message(text = '') {
    status.textContent = text;
    status.hidden = !text;
  }
  function clearField() {
    target = field = plan = undefined;
    entered = '';
    body.replaceChildren();
  }
  function stopChoosing() { window.removeEventListener('click', onFieldClick, true); }
  function reset(restore = false) {
    stopChoosing();
    const selected = field;
    clearField();
    mode = 'closed';
    message();
    launcher.setAttribute('aria-expanded', 'false');
    panel.hidden = true;
    launcher.hidden = false;
    if (restore && supported) focus(selected);
  }
  function focus(selected) {
    if (selected instanceof HTMLElement && selected.isConnected && !selected.matches(':disabled')) {
      selected.focus({ preventScroll: true });
      if (document.activeElement === selected) return;
    }
    if (!launcher.hidden) launcher.focus({ preventScroll: true });
  }
  function report(text, focusResult = true) {
    stopChoosing();
    const selected = field;
    clearField();
    mode = 'result';
    message(text);
    const next = button('Chọn ô khác', 'primary', () => choose());
    body.append(actions(next));
    if (!focusResult) return;
    if (selected?.isConnected && !selected.matches(':disabled')) selected.focus({ preventScroll: true });
    if (!selected || document.activeElement !== selected) next.focus();
  }
  function snapshotValid() {
    return !!target && route === window.location.href && core.isCurrent(target, window.location);
  }
  function choose() {
    refreshRoute();
    if (!supported) return;
    stopChoosing();
    clearField();
    mode = 'choosing';
    launcher.hidden = true;
    launcher.setAttribute('aria-expanded', 'true');
    panel.hidden = false;
    message('Bấm vào đúng ô cần điền trên phiếu. Nhấn Esc để hủy.');
    body.append(note('Chỉ chọn một ô. Tiện ích không tự điền hoặc lưu phiếu.'));
    // While choosing, leave focus in the panel until the user clicks an input.
    close.focus();
    window.addEventListener('click', onFieldClick, true);
  }
  function onFieldClick(event) {
    if (mode !== 'choosing' || !event.isTrusted || event.defaultPrevented || event.button !== 0
        || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey || event.composedPath().includes(host)) return;
    refreshRoute();
    if (!supported || mode !== 'choosing') return;
    const clicked = event.target;
    if (!(clicked instanceof HTMLElement)) return;
    const candidate = core.capture(clicked, window.location);
    if (!candidate) return;
    event.preventDefault();
    event.stopImmediatePropagation();
    stopChoosing();
    target = candidate;
    field = clicked;
    edit();
  }
  function edit() {
    if (!snapshotValid()) { report('Ô hoặc phiếu đã thay đổi. Hãy chọn lại.', false); return; }
    mode = 'edit';
    plan = undefined;
    message();
    const name = node('strong', 'q-target', target.label);
    const label = node('label', 'q-field', 'Giá trị đã đối chiếu');
    const editor = node(target.kind === 'select' ? 'select' : target.kind === 'textarea' ? 'textarea' : 'input', 'q-control');
    if (editor instanceof HTMLInputElement) {
      editor.type = target.kind === 'date' ? 'date' : 'text';
      if (target.kind === 'number') editor.inputMode = 'decimal';
    }
    if (editor instanceof HTMLSelectElement) {
      const blank = node('option', '', '— Chọn giá trị —');
      blank.value = '';
      blank.disabled = true;
      editor.append(blank);
      for (const option of target.options) {
        if (!option.value) continue;
        const choice = node('option', '', option.label);
        choice.value = option.value;
        editor.append(choice);
      }
    } else {
      editor.maxLength = 4096;
      editor.spellcheck = false;
      editor.autocomplete = 'off';
      if (editor instanceof HTMLTextAreaElement) editor.rows = 3;
    }
    editor.value = entered;
    editor.addEventListener('input', event => { if (event.isTrusted) { entered = editor.value; message(); } });
    editor.addEventListener('change', event => { if (event.isTrusted) { entered = editor.value; message(); } });
    label.append(editor);
    body.replaceChildren(name, label);
    const suggestion = globalThis.MedinetQuickFillPresets?.suggest(target);
    if (typeof suggestion === 'string' && suggestion.length && suggestion.length <= 4096 &&
        (!(editor instanceof HTMLSelectElement) || target.options.some(option => option.value === suggestion))) {
      const useSuggestion = button('Dùng gợi ý đã đối chiếu', 'outline', () => {
        if (!snapshotValid()) { report('Ô hoặc phiếu đã thay đổi. Hãy chọn lại.', false); return; }
        editor.value = suggestion;
        entered = editor.value;
        message('Gợi ý đã đưa vào ô nhập của tiện ích. Hãy kiểm tra lại trước khi xác nhận.');
        editor.focus();
      });
      body.append(note('Chỉ dùng gợi ý khi đã đối chiếu với phiếu.'), actions(useSuggestion));
    }
    body.append(actions(button('Đổi ô', 'outline', choose), button('Xem trước', 'primary', () => {
      if (!snapshotValid()) { report('Ô hoặc phiếu đã thay đổi. Hãy chọn lại.', false); return; }
      if (!entered.trim()) { message('Hãy nhập hoặc chọn giá trị đã đối chiếu.'); editor.focus(); return; }
      try { plan = core.prepare(target, entered); } catch {
        message('Giá trị chưa phù hợp với ô đã chọn. Hãy kiểm tra lại.');
        editor.focus();
        return;
      }
      if (plan) preview();
    })));
    editor.focus();
  }
  function preview() {
    mode = 'preview';
    message();
    const rows = node('dl', 'q-preview');
    for (const [label, value] of [['Trường', plan.label], ['Hiện tại', plan.before], ['Sẽ điền', plan.after]]) {
      const row = node('div');
      row.append(node('dt', '', label), node('dd', '', value || '(Trống)'));
      rows.append(row);
    }
    const back = button('Chỉnh lại', 'outline', edit);
    const confirm = button('Xác nhận điền', 'primary', () => {
      if (mode !== 'preview' || !plan || !snapshotValid()) { report('Ô hoặc phiếu đã thay đổi. Hãy chọn lại.', false); return; }
      let applied;
      try { applied = core.apply(plan, window.location); } catch {
        report('Không xác minh được ô cần điền. Hãy kiểm tra lại trên phiếu.');
        return;
      }
      report(applied === true
        ? 'Đã điền một ô. Chưa bấm Lưu; hãy kiểm tra lại trên phiếu.'
        : 'Trang không giữ đúng giá trị vừa điền. Hãy kiểm tra ô trên phiếu trước khi lưu.');
    });
    body.replaceChildren(rows, note('Chỉ thay đổi ô này; tiện ích không bấm Lưu.'), actions(back, confirm));
    back.focus();
  }
  function refreshRoute() {
    const current = window.location.href;
    const next = core.supports(window.location);
    if (current !== route || next !== supported) {
      route = current;
      supported = next;
      reset();
    }
    if (supported && !host.isConnected && document.body) document.body.append(host);
    else if (!supported && host.isConnected) host.remove();
    host.hidden = !supported;
    if (target && !snapshotValid()) report('Ô hoặc phiếu đã thay đổi. Hãy chọn lại.', false);
  }
  window.addEventListener('keydown', event => {
    if (event.isTrusted && event.key === 'Escape' && mode !== 'closed') {
      event.preventDefault();
      event.stopImmediatePropagation();
      reset(true);
    }
  }, true);
  window.addEventListener('pagehide', () => reset());
  window.addEventListener('pageshow', refreshRoute);
  window.addEventListener('popstate', refreshRoute);
  window.addEventListener('hashchange', refreshRoute);
  refreshRoute();
  // Catch pushState/replaceState, disconnected/replaced fields and scope changes without patching the host app.
  window.setInterval(refreshRoute, 500);
})();
