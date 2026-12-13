'use strict';

const ui = Object.fromEntries([
  'signout', 'create', 'count', 'search', 'filter', 'reload', 'feedback', 'results', 'rows', 'empty', 'paging', 'prev', 'page', 'next',
  'dialog', 'dialog-title', 'dialog-copy', 'dialog-license', 'dialog-details', 'editor', 'days-text', 'days',
  'manage', 'extend', 'unbind', 'revoke', 'invite-field', 'invite-code', 'dialog-feedback', 'commit', 'dismiss', 'main-title',
].map(id => [id, document.getElementById(id)]));
const labels = ['Mã giấy phép', 'Trạng thái', 'Dùng thử', 'Hết hạn', 'Thao tác'];
const names = Object.freeze({unactivated: 'Chưa kích hoạt', active: 'Đang hoạt động', expired: 'Hết hạn', unbound: 'Chờ đổi máy', revoked: 'Đã thu hồi'});
const operations = Object.freeze({
  create: {title: 'Cấp mã dùng thử', text: 'Thời hạn bắt đầu khi người dùng kích hoạt lần đầu. Mã chỉ dùng cho một máy.', confirm: 'Tạo mã', done: 'Đã tạo giấy phép.'},
  extend: {title: 'Gia hạn giấy phép', text: 'Cộng thêm ngày từ hạn hiện tại, hoặc từ hôm nay nếu giấy phép đã hết hạn. Người dùng chỉ cần bấm Kiểm tra lại trong MedCat.', confirm: 'Xác nhận gia hạn', done: 'Đã gia hạn giấy phép.'},
  unbind: {title: 'Đổi máy sử dụng', text: 'Hủy quyền trên máy cũ và tạo mã mời mới. Ngày hết hạn không đổi; nếu đã hết hạn, hãy gia hạn trước khi kích hoạt máy mới.', confirm: 'Xác nhận đổi máy', done: 'Đã cấp mã cho máy mới.'},
  revoke: {title: 'Thu hồi giấy phép', text: 'Người dùng sẽ mất quyền sử dụng theo giấy phép này. Không thể hoàn tác. Nếu cần cấp lại, hãy tạo giấy phép mới.', confirm: 'Thu hồi giấy phép', done: 'Đã thu hồi giấy phép.'},
  signout: {title: 'Đăng xuất quản trị?', text: 'Bạn sẽ cần xác thực lại để quản lý giấy phép.', confirm: 'Đăng xuất'},
});
const dayLimit = 3650;
const pageSize = 15;
const formatter = new Intl.DateTimeFormat('vi-VN', {dateStyle: 'short', timeStyle: 'short', timeZone: 'Asia/Ho_Chi_Minh'});
const idPattern = /^mcl_[A-Za-z0-9_-]{22}$/u;
const codePattern = /^mci_[A-Za-z0-9_-]{43}$/u;
let licenses = [];
let loaded = false;
let loading = false;
let page = 1;
let view = null;
let busy = false;
let opener = null;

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
function validLicense(row) {
  return row && typeof row.licenseId === 'string' && idPattern.test(row.licenseId)
    && Object.hasOwn(names, row.status) && Number.isInteger(row.days) && row.days >= 1 && row.days <= dayLimit
    && instant(row.createdAt) && (row.activatedAt === null || instant(row.activatedAt))
    && (row.expiresAt === null || instant(row.expiresAt)) && typeof row.bound === 'boolean';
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
  tr.append(cell(row.licenseId, 0, 'code'), cell(status, 1), cell(`${row.days} ngày`, 2, 'stamp'), cell(stamp(row.expiresAt), 3, 'stamp'), cell(manage, 4));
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
function draw() {
  if (!loaded) return;
  const filtered = filterRows();
  const total = Math.max(1, Math.ceil(filtered.length / pageSize));
  page = Math.max(1, Math.min(page, total));
  const shown = filtered.slice((page - 1) * pageSize, page * pageSize);
  ui.rows.replaceChildren(...shown.map(drawRow));
  text(ui.count, filtered.length === licenses.length ? `${licenses.length} giấy phép` : `${filtered.length} / ${licenses.length} giấy phép`);
  ui.empty.hidden = filtered.length > 0;
  text(ui.empty, licenses.length ? 'Không có giấy phép khớp bộ lọc.' : 'Chưa có giấy phép. Cấp mã dùng thử để bắt đầu.');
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
    if (!Array.isArray(data?.licenses) || !data.licenses.every(validLicense)) throw requestError('service');
    licenses = data.licenses;
    loaded = true;
    ui.create.disabled = false;
    notice(ui.feedback, announce ? 'Đã làm mới danh sách.' : '');
    draw();
  } catch (error) {
    licenses = [];
    loaded = false;
    ui.create.disabled = true;
    ui.rows.replaceChildren();
    ui.empty.hidden = true;
    ui.paging.hidden = true;
    text(ui.count, '');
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
  ui['invite-code'].value = '';
  notice(ui['dialog-feedback'], '');
  ui.manage.hidden = mode !== 'manage';
  ui.editor.hidden = mode !== 'create' && mode !== 'extend';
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
    text(ui['dialog-copy'], `${names[row.status]}. ${row.bound ? 'Đang gắn với một máy.' : 'Chưa gắn máy.'}`);
    text(ui['dialog-details'], `Cấp: ${stamp(row.createdAt)} · Kích hoạt: ${stamp(row.activatedAt)} · Hết hạn: ${stamp(row.expiresAt)} (giờ Việt Nam)`);
    ui.extend.hidden = row.status === 'revoked' || !row.activatedAt;
    ui.unbind.hidden = row.status === 'revoked';
    ui.revoke.hidden = row.status === 'revoked';
  } else if (mode === 'invite') {
    text(ui['dialog-title'], 'Mã mời đã sẵn sàng');
    text(ui['dialog-copy'], 'Mã chỉ hiện lần này. Sao chép để gửi riêng cho người nhận. Không gửi mã cùng hồ sơ bệnh nhân hoặc thông tin đăng nhập.');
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
    if (mode === 'create' || mode === 'extend') {
      const creating = mode === 'create';
      text(ui['days-text'], creating ? 'Số ngày dùng thử' : 'Số ngày gia hạn');
      ui.days.value = creating ? '14' : '30';
      if (creating) {
        ui.commit.className = 'btn primary';
        ui.dismiss.className = 'btn ghost';
      }
    }
  }
  if (opening) ui.dialog.showModal();
  (mode === 'create' ? ui.days : mode === 'invite' ? ui.commit : ui.dismiss).focus();
}
function closeDialog() {
  if (busy) return;
  // Clear the only displayed value before closing; it is never put in list state or storage.
  ui['invite-code'].value = '';
  view = null;
  ui.dialog.close();
  if (opener?.isConnected) opener.focus();
  else ui['main-title'].focus();
  opener = null;
}
async function copyCode() {
  const field = ui['invite-code'];
  const code = field.value;
  if (!codePattern.test(code)) return;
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
  const expectsCode = mode === 'create' || mode === 'unbind';
  const payload = {action: mode};
  if (mode !== 'create') payload.licenseId = row.licenseId;
  if (mode === 'create' || mode === 'extend') {
    if (!ui.editor.reportValidity()) return;
    const days = ui.days.valueAsNumber;
    if (!Number.isInteger(days) || days < 1 || days > dayLimit) return;
    payload.days = days;
  }
  busy = true;
  ui.commit.disabled = true;
  ui.dismiss.disabled = true;
  ui.days.disabled = true;
  ui.dialog.setAttribute('aria-busy', 'true');
  notice(ui['dialog-feedback'], 'Đang xử lý…');
  let response;
  try {
    response = await request(payload);
    if (!idPattern.test(response?.licenseId) || (row && row.licenseId !== response.licenseId)
      || (expectsCode && !codePattern.test(response.code))) throw requestError('service');
  } catch (error) {
    // POST is not retried: a code may have been issued but the response lost.
    view.blocked = true;
    notice(ui['dialog-feedback'], explain(error, true), 'error');
    return;
  } finally {
    busy = false;
    ui.days.disabled = false;
    ui.dismiss.disabled = false;
    ui.commit.disabled = view?.blocked ?? true;
    ui.dialog.removeAttribute('aria-busy');
    if (view?.blocked) ui.dismiss.focus();
  }
  if (expectsCode) setDialog('invite', {licenseId: response.licenseId}, null, response.code);
  else closeDialog();
  await refresh();
  if (loaded) notice(ui.feedback, operations[mode].done);
}

ui.create.addEventListener('click', () => setDialog('create', null, ui.create));
ui.signout.addEventListener('click', () => setDialog('signout', null, ui.signout));
ui.reload.addEventListener('click', () => refresh(true));
ui.search.addEventListener('input', () => { page = 1; draw(); });
ui.filter.addEventListener('change', () => { page = 1; draw(); });
ui.prev.addEventListener('click', () => { page--; draw(); });
ui.next.addEventListener('click', () => { page++; draw(); });
for (const action of ['extend', 'unbind', 'revoke']) {
  ui[action].addEventListener('click', () => { if (view?.mode === 'manage') setDialog(action, view.row); });
}
ui.editor.addEventListener('submit', event => { event.preventDefault(); void mutate(); });
ui.commit.addEventListener('click', () => { void mutate(); });
ui.dismiss.addEventListener('click', closeDialog);
ui.dialog.addEventListener('cancel', event => { event.preventDefault(); closeDialog(); });
window.addEventListener('pagehide', () => {
  if (view?.mode === 'invite') closeDialog();
});
void refresh();
