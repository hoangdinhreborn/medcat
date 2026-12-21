import type { AdminDetails, AdminSnapshotInfo, DesktopApi } from './contracts.mjs';
import { icon } from './icons.mjs';

function dom<T extends HTMLElement = HTMLElement>(id: string) {
  const element = document.getElementById(id);
  if (!element) throw new Error(`Missing renderer element: ${id}`);
  return element as T;
}
const normalize = (text: string) => text.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase().replaceAll('đ', 'd');
const count = new Intl.NumberFormat('vi-VN');
const pageSize = 20;
const timestamp = new Intl.DateTimeFormat('vi-VN', {dateStyle: 'short', timeStyle: 'medium'});
export function adminSavedTime(value?: number) {
  return typeof value === 'number' && Number.isFinite(new Date(value).getTime()) && value > 0
    ? timestamp.format(value) : 'Chưa xác định thời điểm lưu';
}

export function clearAdminFields(table: HTMLTableElement) {
  for (const body of Array.from(table.tBodies)) body.remove();
  table.hidden = true;
}

export function renderAdminFields(table: HTMLTableElement, groups: AdminDetails['groups']) {
  clearAdminFields(table);
  let any = false;
  for (const group of groups) {
    if (!group.fields.length) continue;
    any = true;
    const body = table.createTBody();
    const heading = document.createElement('th');
    heading.scope = 'rowgroup';
    heading.colSpan = 2;
    heading.className = 'admin-details-group';
    heading.textContent = group.title;
    body.insertRow().append(heading);
    for (const field of group.fields) {
      const line = body.insertRow();
      const label = document.createElement('th');
      label.scope = 'row';
      label.textContent = field.label;
      line.append(label);
      line.insertCell().textContent = field.value ?? 'Chưa có dữ liệu';
    }
  }
  table.hidden = !any;
  return any;
}

export function initAdminSnapshots(api: DesktopApi | undefined) {
  const panel = dom('history-snapshots');
  const scroller = dom('main');
  const list = dom('history-snapshot-list');
  const retry = dom('history-snapshots-retry');
  const search = dom<HTMLInputElement>('history-snapshot-search');
  const pagination = dom('history-snapshot-pagination');
  const prev = dom<HTMLButtonElement>('history-snapshot-prev');
  const next = dom<HTMLButtonElement>('history-snapshot-next');
  let entries: {row: AdminSnapshotInfo; filter: string}[] = [];
  let page = 0;
  const switchButton = dom('history-show-snapshots');
  const detail = dom<HTMLDialogElement>('snapshot-dialog');
  const table = dom<HTMLTableElement>('snapshot-table');
  const deletion = dom<HTMLDialogElement>('snapshot-delete-dialog');
  const cancel = dom<HTMLButtonElement>('snapshot-delete-cancel');
  const confirm = dom<HTMLButtonElement>('snapshot-delete-confirm');
  let account: string | undefined;
  let version = 0;
  let detailsVersion = 0;
  let deletionVersion = 0;
  let detailOpener: HTMLButtonElement | undefined;
  let deleteOpener: HTMLButtonElement | undefined;
  let target: AdminSnapshotInfo | undefined;
  const detailState = (message: string) => {
    dom('snapshot-status').textContent = message;
    dom('snapshot-status').hidden = !message;
  };
  const deleteError = (message: string) => {
    dom('snapshot-delete-error').textContent = message;
    dom('snapshot-delete-error').hidden = !message;
  };
  function focus(opener?: HTMLButtonElement) {
    if (account) (opener?.isConnected ? opener : switchButton).focus();
  }
  function closeDetail(restore = true) {
    detailsVersion++;
    const opener = detailOpener;
    detailOpener = undefined;
    dom('snapshot-record').textContent = dom('snapshot-meta').textContent = '';
    dom('snapshot-content').setAttribute('aria-busy', 'false');
    clearAdminFields(table);
    detailState('');
    if (detail.open) detail.close();
    if (restore) focus(opener);
  }
  function closeDelete(restore = true) {
    deletionVersion++;
    const opener = deleteOpener;
    deleteOpener = undefined;
    target = undefined;
    confirm.disabled = cancel.disabled = false;
    dom('snapshot-delete-record').textContent = '';
    deleteError('');
    if (deletion.open) deletion.close();
    if (restore) focus(opener);
  }
  function listState(message: string, failed = false) {
    dom('history-snapshots-state').textContent = message;
    retry.hidden = !failed;
  }
  const description = (row: AdminSnapshotInfo) => `Lưu lúc ${adminSavedTime(row.savedAt)} · ${row.sourceName || 'Danh sách định danh'}`;
  async function open(row: AdminSnapshotInfo, button: HTMLButtonElement) {
    if (!account || !api || detail.open || deletion.open) return;
    const current = ++detailsVersion;
    const matches = () => current === detailsVersion && detail.open;
    detailOpener = button;
    dom('snapshot-record').textContent = row.label;
    dom('snapshot-meta').textContent = description(row);
    dom('snapshot-content').setAttribute('aria-busy', 'true');
    detailState('Đang đọc bản lưu trên máy…');
    detail.showModal();
    try {
      const result = await api.getAdminSnapshot({id: row.id});
      if (!matches()) return;
      if (!result.ok || result.value.id !== row.id) throw new Error('snapshot');
      dom('snapshot-record').textContent = result.value.label;
      dom('snapshot-meta').textContent = description(result.value);
      detailState(renderAdminFields(table, result.value.groups) ? '' : 'Không có dữ liệu hành chính trong bản lưu này.');
    } catch {
      if (matches()) { clearAdminFields(table); detailState('Không đọc được bản lưu. Hãy đóng cửa sổ và thử lại.'); }
    } finally {
      if (matches()) dom('snapshot-content').setAttribute('aria-busy', 'false');
    }
  }
  function promptDelete(row: AdminSnapshotInfo, button: HTMLButtonElement) {
    if (!account || !api || detail.open || deletion.open) return;
    target = row;
    deleteOpener = button;
    dom('snapshot-delete-record').textContent = `${row.label} · ${description(row)}`;
    deletion.showModal();
  }
  function renderRow(row: AdminSnapshotInfo) {
    const item = document.createElement('li');
    item.className = 'history-snapshot-entry';
    const content = document.createElement('div');
    const label = document.createElement('strong');
    label.textContent = row.label;
    const meta = document.createElement('small');
    meta.className = 'muted';
    meta.textContent = description(row);
    content.append(label, meta);
    const actions = document.createElement('div');
    actions.className = 'actions';
    const view = document.createElement('button');
    view.type = 'button';
    view.className = 'btn btn--outline';
    const viewLabel = document.createElement('span');
    viewLabel.className = 'btn-label';
    viewLabel.textContent = 'Xem bản lưu';
    view.append(icon('file-search', 16), viewLabel);
    view.setAttribute('aria-haspopup', 'dialog');
    view.setAttribute('aria-label', `Xem bản lưu: ${row.label}`);
    view.addEventListener('click', () => void open(row, view));
    const remove = document.createElement('button');
    remove.type = 'button';
    remove.className = 'btn btn--ghost btn--risk';
    const removeLabel = document.createElement('span');
    removeLabel.className = 'btn-label';
    removeLabel.textContent = 'Xóa bản lưu';
    remove.append(icon('trash-2', 16), removeLabel);
    remove.setAttribute('aria-haspopup', 'dialog');
    remove.setAttribute('aria-label', `Xóa bản lưu: ${row.label}`);
    remove.addEventListener('click', () => promptDelete(row, remove));
    actions.append(view, remove);
    item.append(content, actions);
    return item;
  }
  function renderList(notice = '') {
    const needle = normalize(search.value.trim());
    const matching = needle ? entries.filter(item => item.filter.includes(needle)) : entries;
    const pages = Math.ceil(matching.length / pageSize);
    page = Math.max(0, Math.min(page, pages - 1));
    const from = page * pageSize;
    const selected = matching.slice(from, from + pageSize);
    list.replaceChildren(...selected.map(item => renderRow(item.row)));
    dom('history-snapshot-search-field').hidden = !entries.length;
    pagination.hidden = pages <= 1;
    prev.disabled = page <= 0;
    next.disabled = page >= pages - 1;
    dom('history-snapshot-count').textContent = selected.length ? `${count.format(from + 1)}–${count.format(from + selected.length)} / ${count.format(matching.length)} bản lưu` : '';
    const message = !entries.length ? 'Chưa có bản đối chiếu. Khi xem thành công thông tin một phiếu trong mục Chỉnh hành chính, MedCat sẽ lưu bản đối chiếu tại đây, kể cả khi bạn không chạy lô.'
      : !matching.length ? 'Không có bản đối chiếu khớp từ khóa.' : '';
    listState([notice, message].filter(Boolean).join(' '));
  }
  function clearList() {
    entries = [];
    list.replaceChildren();
    pagination.hidden = true;
    dom('history-snapshot-count').textContent = '';
    dom('history-snapshot-search-field').hidden = true;
  }
  async function load(notice = '') {
    if (!account || !api) return;
    const current = ++version;
    const matches = () => current === version;
    clearList();
    panel.setAttribute('aria-busy', 'true');
    listState('Đang tải các bản đối chiếu trên máy…');
    try {
      const result = await api.listAdminSnapshots();
      if (!matches()) return;
      if (!result.ok) throw new Error('snapshot list');
      entries = result.value.map(row => ({row, filter: normalize(`${row.label} ${row.sourceName || 'Danh sách định danh'}`)}));
      renderList(notice);
    } catch {
      if (matches()) listState('Chưa tải được bản đối chiếu trên máy.', true);
    } finally {
      if (matches()) panel.setAttribute('aria-busy', 'false');
    }
  }

  dom('snapshot-close').addEventListener('click', () => closeDetail());
  detail.addEventListener('cancel', event => { event.preventDefault(); closeDetail(); });
  detail.addEventListener('close', () => { if (!detail.open && detailOpener) closeDetail(false); });
  cancel.addEventListener('click', () => closeDelete());
  deletion.addEventListener('cancel', event => { event.preventDefault(); if (!confirm.disabled) closeDelete(); });
  deletion.addEventListener('close', () => { if (!deletion.open && deleteOpener) closeDelete(false); });
  retry.addEventListener('click', () => { switchButton.focus(); void load(); });
  search.addEventListener('input', () => { page = 0; renderList(); scroller.scrollTop = 0; });
  prev.addEventListener('click', () => { page--; renderList(); scroller.scrollTop = 0; if (prev.disabled) next.focus({preventScroll: true}); });
  next.addEventListener('click', () => { page++; renderList(); scroller.scrollTop = 0; if (next.disabled) prev.focus({preventScroll: true}); });
  confirm.addEventListener('click', async () => {
    if (!target || !account || !api || !deletion.open || confirm.disabled) return;
    const current = ++deletionVersion;
    const id = target.id;
    const matches = () => current === deletionVersion && deletion.open;
    confirm.disabled = cancel.disabled = true;
    deleteError('');
    try {
      const result = await api.deleteAdminSnapshot({id});
      if (!matches()) return;
      if (!result.ok) throw new Error('snapshot delete');
      closeDelete(false);
      focus();
      void load('Đã xóa bản đối chiếu trên máy.');
    } catch {
      if (matches()) {
        deleteError('Không xóa được bản lưu. Hãy thử lại.');
        confirm.disabled = cancel.disabled = false;
        cancel.focus();
      }
    }
  });
  function sync(next?: string) {
    if (account === next) return;
    account = next;
    version++;
    closeDetail(false);
    closeDelete(false);
    clearList();
    page = 0;
    search.value = '';
    listState('');
    panel.setAttribute('aria-busy', 'false');
    if (next) void load();
  }
  window.addEventListener('pagehide', () => sync(undefined), {once: true});
  return sync;
}
