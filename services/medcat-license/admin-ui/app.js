'use strict';

const ui = Object.fromEntries([
  'signout', 'create', 'create-shared', 'mode-flag', 'mode-copy', 'toggle-mode', 'count', 'search', 'filter', 'reload', 'feedback', 'results', 'rows', 'empty', 'paging', 'prev', 'page', 'next',
  'dialog', 'dialog-title', 'dialog-copy', 'dialog-license', 'dialog-details', 'editor', 'day-label', 'days-text', 'days',
  'custom-label', 'custom-code', 'date-label', 'expiry-date', 'invite-label', 'manage', 'extend', 'unbind', 'reveal', 'setExpiry', 'revoke',
  'invite-field', 'invite-code', 'dialog-feedback', 'commit', 'dismiss', 'main-title',
].map(id => [id, document.getElementById(id)]));
const labels = ['Mã giấy phép', 'Trạng thái', 'Loại giấy phép', 'Hết hạn', 'Thao tác'];
const names = Object.freeze({unactivated: 'Chưa kích hoạt', active: 'Đang hoạt động', expired: 'Hết hạn', unbound: 'Chờ đổi máy', revoked: 'Đã thu hồi'});
const operations = Object.freeze({
  create: {title: 'Cấp mã dùng thử', text: 'Thời hạn bắt đầu khi người dùng kích hoạt lần đầu. Mã chỉ dùng cho một máy.', confirm: 'Tạo mã', done: 'Đã tạo giấy phép.'},
  createShared: {title: 'Tạo mã dùng chung', text: 'Cùng một mã có thể dùng trên nhiều máy, không giới hạn số máy.', confirm: 'Tạo mã dùng chung', done: 'Đã tạo mã dùng chung.'},
  reveal: {title: 'Hiện mã dùng chung?', text: 'Mã sẽ hiện trong hộp thoại này. Chỉ gửi riêng cho những người được phép sử dụng.', confirm: 'Hiện mã', done: ''},
  setExpiry: {title: 'Đổi ngày hết hạn', text: 'Thay thế ngày hết hạn của tất cả máy dùng mã này; không cộng dồn và không cần cấp mã mới.', confirm: 'Lưu ngày hết hạn', done: 'Đã cập nhật ngày hết hạn.'},
  extend: {title: 'Gia hạn giấy phép', text: 'Cộng thêm ngày từ hạn hiện tại, hoặc từ hôm nay nếu giấy phép đã hết hạn. Người dùng chỉ cần bấm Kiểm tra lại trong MedCat.', confirm: 'Xác nhận gia hạn', done: 'Đã gia hạn giấy phép.'},
  unbind: {title: 'Đổi máy sử dụng', text: 'Hủy quyền trên máy cũ và tạo mã mời mới. Ngày hết hạn không đổi; nếu đã hết hạn, hãy gia hạn trước khi kích hoạt máy mới.', confirm: 'Xác nhận đổi máy', done: 'Đã cấp mã cho máy mới.'},
  revoke: {title: 'Thu hồi giấy phép', text: 'Người dùng sẽ mất quyền sử dụng theo giấy phép này. Không thể hoàn tác. Nếu cần cấp lại, hãy tạo giấy phép mới.', confirm: 'Thu hồi giấy phép', done: 'Đã thu hồi giấy phép.'},
  enableMode: {title: 'Bật yêu cầu kích hoạt?', text: 'Các máy chạy bản MedCat có nối kiểm tra từ trang này sẽ yêu cầu mã mời còn hạn trong vòng tối đa 5 phút. Có hiệu lực từ bản phát hành tiếp theo sau v3.0.15.', confirm: 'Bật kích hoạt', done: 'Đã bật yêu cầu kích hoạt.'},
  disableMode: {title: 'Tắt yêu cầu kích hoạt?', text: 'Người dùng bản MedCat có nối kiểm tra từ trang này sẽ dùng miễn phí mà không cần mã kích hoạt trong vòng tối đa 5 phút.', confirm: 'Tắt kích hoạt', done: 'Đã tắt kích hoạt — đang ở chế độ miễn phí.'},
  signout: {title: 'Đăng xuất quản trị?', text: 'Bạn sẽ cần xác thực lại để quản lý giấy phép.', confirm: 'Đăng xuất'},
});
const dayLimit = 3650;
const dayMs = 86_400_000;
const vietnamOffset = 7 * 60 * 60_000;
const pageSize = 15;
const formatter = new Intl.DateTimeFormat('vi-VN', {dateStyle: 'short', timeStyle: 'short', timeZone: 'Asia/Ho_Chi_Minh'});
const dateFormatter = new Intl.DateTimeFormat('vi-VN', {dateStyle: 'short', timeZone: 'Asia/Ho_Chi_Minh'});
const idPattern = /^mcl_[A-Za-z0-9_-]{22}$/u;
const codePattern = /^mci_[A-Za-z0-9_-]{43}$/u;
const sharedPattern = /^(?!mci_[A-Za-z0-9_-]{43}$)[A-Za-z0-9_-]{12,64}(?![\s\S])/u;
let licenses = [];
let activationRequired = null;
let loaded = false;
let loading = false;
let page = 1;
let view = null;
let busy = false;
let opener = null;
let expiryTimer;

function node(tag, text, className) {
  const element = document.createElement(tag);
  if (text !== undefined) element.textContent = text;
  if (className) element.className = className;
  return element;
}
function text(element, value) { element.textContent = value; }
function notice(element, message, tone = '') {
  if (tone) element.dataset.tone = tone;
  else delete element.dataset.tone;
  text(element, message || '');
  element.hidden = !message;
}
function instant(ms) { return Number.isSafeInteger(ms) && ms > 0 && ms <= 8640000000000000; }
function stamp(ms) { return instant(ms) ? formatter.format(ms) : '—'; }
function vietnamDate(ms) { return new Date(ms + vietnamOffset).toISOString().slice(0, 10); }
function expiryAfterDate(date) {
  if (!/^\d{4}-\d{2}-\d{2}$/u.test(date)) return NaN;
  const midnight = Date.parse(`${date}T00:00:00+07:00`);
  return instant(midnight) && vietnamDate(midnight) === date ? midnight + dayMs : NaN;
}
function expiryStamp(row) {
  if (!instant(row.expiresAt)) return '—';
  if (row.mode === 'shared' && (row.expiresAt + vietnamOffset) % dayMs === 0) return `Hết ngày ${dateFormatter.format(row.expiresAt - 1)}`;
  return stamp(row.expiresAt);
}
function validLicense(row) {
  if (!row || typeof row.licenseId !== 'string' || !idPattern.test(row.licenseId)
    || !Object.hasOwn(names, row.status) || !instant(row.createdAt)
    || (row.activatedAt !== null && !instant(row.activatedAt))) return false;
  if (row.mode === 'shared') {
    return instant(row.expiresAt) && Number.isSafeInteger(row.deviceCount) && row.deviceCount >= 0
      && typeof row.revealable === 'boolean';
  }
  return [undefined, 'trial', 'legacy', 'single'].includes(row.mode)
    && Number.isInteger(row.days) && row.days >= 1 && row.days <= dayLimit
    && (row.expiresAt === null || instant(row.expiresAt)) && typeof row.bound === 'boolean';
}
function summaryOnly(row) {
  const {licenseId, status, mode, days, createdAt, activatedAt, expiresAt, bound, deviceCount, revealable} = row;
  return {licenseId, status, mode, days, createdAt, activatedAt, expiresAt, bound, deviceCount, revealable};
}

function requestError(kind) { return new Error(kind); }
async function request(payload) {
  const mutate = payload !== undefined;
  const headers = {accept: 'application/json'};
  if (mutate) Object.assign(headers, {'content-type': 'application/json', 'x-medcat-admin': '1'});
  const response = await fetch('/admin/api/licenses', {
    method: mutate ? 'POST' : 'GET', headers, body: mutate ? JSON.stringify(payload) : undefined,
    cache: 'no-store', credentials: 'same-origin', mode: 'same-origin', redirect: 'manual', signal: AbortSignal.timeout(15000),
  });
  if (response.type === 'opaqueredirect' || response.status === 401 || response.status === 403 || response.status === 302) throw requestError('auth');
  if (response.status === 409 && payload?.action === 'createShared') {
    const problem = await response.json().catch(() => ({}));
    if (problem?.error === 'code_in_use') throw requestError('code_in_use');
  }
  if (response.status === 409 || response.status === 404 || response.status === 422) throw requestError('stale');
  if (!response.ok) throw requestError(response.status < 500 ? 'rejected' : 'service');
  if (!(response.headers.get('content-type') || '').toLowerCase().startsWith('application/json')) throw requestError('service');
  return response.json();
}
function explain(error, mutate = false) {
  switch (error?.message) {
    case 'auth': return 'Phiên quản trị đã hết hoặc không đủ quyền. Tải lại trang để đăng nhập lại.';
    case 'stale': return 'Giấy phép không còn đáp ứng điều kiện. Tải lại danh sách trước khi thao tác tiếp.';
    case 'rejected': return 'Không thực hiện được yêu cầu. Kiểm tra thông tin rồi thử lại.';
    default: return mutate
      ? 'Không xác nhận được kết quả. Đóng hộp thoại và tải lại danh sách để đối chiếu trước khi thực hiện lại.'
      : 'Chưa tải được danh sách. Hãy thử tải lại.';
  }
}
function cell(value, index, className = '') {
  const td = node('td', undefined, className);
  td.setAttribute('role', 'cell');
  td.dataset.label = labels[index];
  td.append(typeof value === 'string' ? node('span', value) : value);
  return td;
}
function drawRow(row) {
  const tr = node('tr');
  tr.setAttribute('role', 'row');
  const status = node('span', names[row.status], 'flag');
  status.dataset.state = row.status;
  const manage = node('button', 'Quản lý', 'btn ghost');
  manage.type = 'button';
  manage.setAttribute('aria-label', `Quản lý ${row.licenseId}`);
  manage.dataset.licenseId = row.licenseId;
  manage.addEventListener('click', () => setDialog('manage', row, manage));
  const type = row.mode === 'shared' ? 'Dùng chung' : `Dùng thử · ${row.days} ngày`;
  tr.append(cell(row.licenseId, 0, 'code'), cell(status, 1), cell(type, 2), cell(expiryStamp(row), 3, 'stamp'), cell(manage, 4));
  return tr;
}
function skeleton() {
  return Array.from({length: 3}, () => {
    const tr = node('tr', undefined, 'skeleton-row');
    tr.setAttribute('aria-hidden', 'true');
    labels.forEach((_, index) => tr.append(cell(node('span', undefined, 'skeleton'), index)));
    return tr;
  });
}
function filterRows() {
  const term = ui.search.value.trim().toLowerCase();
  const status = ui.filter.value;
  return licenses.filter(row => (!status || row.status === status) && (!term || row.licenseId.toLowerCase().includes(term)));
}
function drawMode() {
  if (!loaded || typeof activationRequired !== 'boolean') {
    ui['mode-flag'].dataset.state = 'loading';
    text(ui['mode-flag'], 'Đang kiểm tra…');
    text(ui['mode-copy'], 'Chưa tải được trạng thái chế độ kích hoạt.');
    ui['toggle-mode'].disabled = true;
    text(ui['toggle-mode'], 'Chỉnh chế độ');
    return;
  }
  if (activationRequired) {
    ui['mode-flag'].dataset.state = 'mode-required';
    text(ui['mode-flag'], 'Đang bật · Yêu cầu mã');
    text(ui['mode-copy'], 'Người dùng bản có nối kiểm tra chế độ phải có mã mời còn hạn để đối chiếu và ghi hồ sơ trên Medinet.');
    text(ui['toggle-mode'], 'Tắt kích hoạt (Miễn phí)');
  } else {
    ui['mode-flag'].dataset.state = 'mode-free';
    text(ui['mode-flag'], 'Đang tắt · Miễn phí');
    text(ui['mode-copy'], 'Người dùng bản có nối kiểm tra chế độ được dùng thẳng, không cần mã kích hoạt.');
    text(ui['toggle-mode'], 'Bật yêu cầu kích hoạt');
  }
  ui['toggle-mode'].disabled = false;
}
function draw() {
  if (!loaded) return;
  const filtered = filterRows();
  const total = Math.max(1, Math.ceil(filtered.length / pageSize));
  page = Math.max(1, Math.min(page, total));
  const shown = filtered.slice((page - 1) * pageSize, page * pageSize);
  ui.rows.replaceChildren(...shown.map(drawRow));
  text(ui.count, filtered.length === licenses.length ? `${licenses.length} giấy phép` : `${filtered.length} / ${licenses.length} giấy phép`);
  ui.empty.hidden = filtered.length > 0;
  text(ui.empty, licenses.length ? 'Không có giấy phép khớp bộ lọc.' : 'Chưa có giấy phép. Cấp mã dùng thử hoặc tạo mã dùng chung để bắt đầu.');
  ui.paging.hidden = total === 1;
  text(ui.page, `${page} / ${total}`);
  ui.prev.disabled = page <= 1;
  ui.next.disabled = page >= total;
}
async function refresh(announce = false) {
  if (loading) return;
  loading = true;
  ui.reload.disabled = true;
  ui.results.setAttribute('aria-busy', 'true');
  const timer = setTimeout(() => { if (!loaded) ui.rows.replaceChildren(...skeleton()); }, 200);
  try {
    const data = await request();
    if (typeof data?.activationRequired !== 'boolean' || !Array.isArray(data?.licenses) || !data.licenses.every(validLicense)) throw requestError('service');
    activationRequired = data.activationRequired;
    licenses = data.licenses.map(summaryOnly);
    loaded = true;
    ui.create.disabled = ui['create-shared'].disabled = false;
    notice(ui.feedback, announce ? 'Đã làm mới danh sách.' : '');
    drawMode();
    draw();
  } catch (error) {
    activationRequired = null;
    licenses = [];
    loaded = false;
    ui.create.disabled = ui['create-shared'].disabled = true;
    ui.rows.replaceChildren();
    ui.empty.hidden = true;
    ui.paging.hidden = true;
    text(ui.count, '');
    drawMode();
    notice(ui.feedback, explain(error), 'error');
  } finally {
    clearTimeout(timer);
    loading = false;
    ui.reload.disabled = false;
    ui.results.setAttribute('aria-busy', 'false');
  }
}

function setDialog(mode, row = null, from = null, code = '') {
  if (busy) return;
  const opening = !ui.dialog.open;
  if (opening) opener = from || document.activeElement;
  view = {mode, row, blocked: false};
  clearTimeout(expiryTimer);
  ui['invite-code'].value = '';
  ui['custom-code'].value = '';
  ui['custom-code'].setCustomValidity('');
  ui['expiry-date'].setCustomValidity('');
  notice(ui['dialog-feedback'], '');
  ui.manage.hidden = mode !== 'manage';
  const dayMode = mode === 'create' || mode === 'extend';
  const dateMode = mode === 'createShared' || mode === 'setExpiry';
  ui.editor.hidden = !dayMode && !dateMode;
  ui['day-label'].hidden = ui.days.disabled = !dayMode;
  ui['date-label'].hidden = ui['expiry-date'].disabled = !dateMode;
  ui['custom-label'].hidden = ui['custom-code'].disabled = mode !== 'createShared';
  if (dateMode) {
    const now = Date.now();
    ui['expiry-date'].min = vietnamDate(now);
    // The backend caps expiry at 3650 days from now, including the selected day.
    ui['expiry-date'].max = vietnamDate(now + dayLimit * dayMs - dayMs);
    ui['expiry-date'].value = row?.expiresAt > now ? vietnamDate(row.expiresAt - 1) : '';
  }
  ui['invite-field'].hidden = mode !== 'invite';
  ui['dialog-license'].hidden = !row;
  ui['dialog-details'].hidden = mode !== 'manage';
  text(ui['dialog-license'], row?.licenseId || '');
  ui.commit.hidden = mode === 'manage';
  ui.commit.disabled = false;
  ui.commit.className = 'btn ghost';
  ui.dismiss.className = 'btn primary';
  text(ui.dismiss, mode === 'manage' || mode === 'invite' ? 'Đóng' : mode === 'signout' ? 'Ở lại' : 'Hủy');
  if (mode === 'manage') {
    text(ui['dialog-title'], 'Quản lý giấy phép');
    const shared = row.mode === 'shared';
    const revoked = row.status === 'revoked';
    const usage = shared ? `Mã dùng chung · ${row.deviceCount} máy đã kích hoạt, không giới hạn số máy.`
      : row.bound ? 'Đang gắn với một máy.' : 'Chưa gắn máy.';
    text(ui['dialog-copy'], `${names[row.status]}. ${usage}`);
    text(ui['dialog-details'], `Cấp: ${stamp(row.createdAt)} · Kích hoạt: ${stamp(row.activatedAt)} · Hạn: ${expiryStamp(row)} (giờ Việt Nam)`);
    ui.extend.hidden = shared || revoked || !row.activatedAt;
    ui.unbind.hidden = shared || revoked;
    ui.reveal.hidden = !shared || revoked || row.status === 'expired' || !row.revealable;
    ui.setExpiry.hidden = !shared || revoked;
    ui.revoke.hidden = revoked;
  } else if (mode === 'invite') {
    const shared = row.mode === 'shared';
    text(ui['dialog-title'], shared ? 'Mã dùng chung' : 'Mã mời đã sẵn sàng');
    text(ui['invite-label'], shared ? 'Mã dùng chung' : 'Mã mời');
    text(ui['dialog-copy'], shared
      ? `Hiệu lực: ${expiryStamp(row).toLocaleLowerCase('vi-VN')} theo giờ Việt Nam. Bạn có thể mở lại mã khi còn hiệu lực. Chỉ gửi riêng cho người được phép sử dụng.`
      : 'Mã chỉ hiện lần này. Sao chép để gửi riêng cho người nhận. Không gửi mã cùng hồ sơ bệnh nhân hoặc thông tin đăng nhập.');
    ui['invite-code'].value = code;
    text(ui.commit, 'Sao chép mã');
    ui.commit.className = 'btn primary';
    ui.dismiss.className = 'btn ghost';
  } else {
    const action = operations[mode];
    text(ui['dialog-title'], action.title);
    text(ui['dialog-copy'], action.text);
    text(ui.commit, action.confirm);
    if (mode === 'revoke') ui.commit.classList.add('danger');
    if (dayMode) {
      text(ui['days-text'], mode === 'create' ? 'Số ngày dùng thử' : 'Số ngày gia hạn');
      ui.days.value = mode === 'create' ? '14' : '30';
    }
    if (mode === 'create' || mode === 'createShared' || mode === 'enableMode' || mode === 'disableMode') {
      ui.commit.className = 'btn primary';
      ui.dismiss.className = 'btn ghost';
    }
  }
  if (opening) ui.dialog.showModal();
  (mode === 'create' ? ui.days : mode === 'createShared' ? ui['custom-code'] : mode === 'invite' ? ui.commit : ui.dismiss).focus();
  if (mode === 'invite' && row.mode === 'shared') watchInviteExpiry();
}
function watchInviteExpiry() {
  clearTimeout(expiryTimer);
  if (view?.mode !== 'invite' || view.row.mode !== 'shared' || !ui['invite-code'].value) return;
  const remaining = view.row.expiresAt - Date.now();
  if (remaining > 0) {
    expiryTimer = setTimeout(watchInviteExpiry, Math.min(remaining, 0x7fffffff));
    return;
  }
  ui['invite-code'].value = '';
  ui['invite-field'].hidden = true;
  ui.commit.hidden = true;
  ui.dismiss.className = 'btn primary';
  ui.dismiss.focus();
  notice(ui['dialog-feedback'], 'Mã đã hết hạn và không còn hiển thị.', 'error');
}
function closeDialog() {
  if (busy) return;
  clearTimeout(expiryTimer);
  // Clear both code fields. Code never belongs in list state or storage.
  ui['invite-code'].value = '';
  ui['custom-code'].value = '';
  view = null;
  ui.dialog.close();
  if (opener?.isConnected) opener.focus();
  else ui['main-title'].focus();
  opener = null;
}
async function copyCode() {
  const field = ui['invite-code'];
  const shared = view?.row?.mode === 'shared';
  if (shared) watchInviteExpiry();
  const code = field.value;
  if (!(shared ? sharedPattern : codePattern).test(code)) return;
  try {
    await navigator.clipboard.writeText(code);
    if (view?.mode === 'invite' && field.value === code) notice(ui['dialog-feedback'], 'Đã sao chép mã.');
  } catch {
    if (view?.mode !== 'invite' || field.value !== code) return;
    field.focus();
    field.select();
    notice(ui['dialog-feedback'], 'Không sao chép tự động được. Nhấn Ctrl+C (hoặc dùng menu Sao chép) để lấy mã.');
  }
}
async function mutate() {
  if (busy || !view || view.blocked) return;
  const {mode, row} = view;
  if (mode === 'invite') return copyCode();
  if (mode === 'signout') return location.assign('/cdn-cgi/access/logout');
  if (mode === 'manage') return;
  const modeSwitch = mode === 'enableMode' || mode === 'disableMode';
  const sharedCode = mode === 'createShared' || mode === 'reveal';
  const expectsCode = sharedCode || mode === 'create' || mode === 'unbind';
  const payload = modeSwitch
    ? {action: 'setActivationMode', activationRequired: mode === 'enableMode'}
    : {action: mode};
  if (!modeSwitch && mode !== 'create' && mode !== 'createShared') payload.licenseId = row.licenseId;
  if (mode === 'createShared') {
    const custom = ui['custom-code'];
    const code = custom.value;
    if (code && !sharedPattern.test(code)) {
      custom.setCustomValidity('Mã không đúng định dạng hoặc trùng định dạng dành riêng cho mã dùng thử.');
      custom.reportValidity();
      return;
    }
    if (code) payload.code = code;
  }
  if (mode === 'createShared' || mode === 'setExpiry') {
    const date = ui['expiry-date'];
    if (!ui.editor.reportValidity()) return;
    const expiresAt = expiryAfterDate(date.value);
    const now = Date.now();
    if (!instant(expiresAt) || expiresAt <= now || expiresAt - now > dayLimit * dayMs) {
      date.setCustomValidity('Chọn ngày chưa qua và không quá 3650 ngày từ hôm nay.');
      date.reportValidity();
      return;
    }
    payload.expiresAt = expiresAt;
  }
  if (mode === 'create' || mode === 'extend') {
    if (!ui.editor.reportValidity()) return;
    const days = ui.days.valueAsNumber;
    if (!Number.isInteger(days) || days < 1 || days > dayLimit) return;
    payload.days = days;
  }
  busy = true;
  ui.commit.disabled = true;
  ui.dismiss.disabled = true;
  const fields = [...ui.editor.elements].filter(field => !field.disabled);
  fields.forEach(field => { field.disabled = true; });
  ui['custom-code'].value = '';
  ui.dialog.setAttribute('aria-busy', 'true');
  notice(ui['dialog-feedback'], 'Đang xử lý…');
  let response;
  try {
    response = await request(payload);
    if (modeSwitch) {
      if (typeof response?.activationRequired !== 'boolean' || response.activationRequired !== payload.activationRequired) throw requestError('service');
    } else if (typeof response?.licenseId !== 'string' || !idPattern.test(response.licenseId) || (row && row.licenseId !== response.licenseId)
      || (expectsCode && (typeof response.code !== 'string' || !(sharedCode ? sharedPattern : codePattern).test(response.code)))
      || (sharedCode && !instant(response.expiresAt))
      || ((mode === 'createShared' || mode === 'setExpiry') && response.expiresAt !== payload.expiresAt)) throw requestError('service');
  } catch (error) {
    // Only a definitive duplicate permits retry. An unknown POST may have succeeded.
    view.blocked = error?.message !== 'code_in_use';
    notice(ui['dialog-feedback'], view.blocked ? explain(error, mode !== 'reveal') : 'Mã đã được sử dụng. Nhập mã khác hoặc để trống để tạo ngẫu nhiên.', 'error');
    return;
  } finally {
    busy = false;
    fields.forEach(field => { field.disabled = false; });
    ui.dismiss.disabled = false;
    ui.commit.disabled = view?.blocked ?? true;
    ui.dialog.removeAttribute('aria-busy');
    if (view?.blocked) ui.dismiss.focus();
    else if (!response && mode === 'createShared') ui['custom-code'].focus();
  }
  if (expectsCode) setDialog('invite', {licenseId: response.licenseId, mode: sharedCode ? 'shared' : 'trial', expiresAt: sharedCode ? response.expiresAt : null}, null, response.code);
  else closeDialog();
  if (mode === 'reveal') return;
  await refresh();
  if (loaded) notice(ui.feedback, operations[mode].done);
}

ui.create.addEventListener('click', () => setDialog('create', null, ui.create));
ui['create-shared'].addEventListener('click', () => setDialog('createShared', null, ui['create-shared']));
ui['toggle-mode'].addEventListener('click', () => {
  if (typeof activationRequired !== 'boolean') return;
  setDialog(activationRequired ? 'disableMode' : 'enableMode', null, ui['toggle-mode']);
});
ui.signout.addEventListener('click', () => setDialog('signout', null, ui.signout));
ui.reload.addEventListener('click', () => refresh(true));
ui.search.addEventListener('input', () => { page = 1; draw(); });
ui.filter.addEventListener('change', () => { page = 1; draw(); });
ui.prev.addEventListener('click', () => { page--; draw(); });
ui.next.addEventListener('click', () => { page++; draw(); });
for (const action of ['extend', 'unbind', 'reveal', 'setExpiry', 'revoke']) {
  ui[action].addEventListener('click', () => { if (view?.mode === 'manage') setDialog(action, view.row); });
}
for (const field of [ui['custom-code'], ui['expiry-date']]) {
  field.addEventListener('input', () => field.setCustomValidity(''));
}
ui.editor.addEventListener('submit', event => { event.preventDefault(); void mutate(); });
ui.commit.addEventListener('click', () => { void mutate(); });
ui.dismiss.addEventListener('click', closeDialog);
ui.dialog.addEventListener('cancel', event => { event.preventDefault(); closeDialog(); });
window.addEventListener('focus', watchInviteExpiry);
window.addEventListener('pagehide', () => {
  ui['custom-code'].value = '';
  if (view?.mode === 'invite') closeDialog();
});
void refresh();
