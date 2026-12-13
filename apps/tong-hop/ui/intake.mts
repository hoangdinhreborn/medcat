import type { IntakePreview, PickedFile, Result } from './contracts.mjs';
import { isLicenseError, reportLicenseGuard } from './license.mjs';

const find = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const page = find('intake-view');
const currentFile = find('intake-file');
const error = find('intake-error');
const status = find('intake-status');
const results = find('intake-results');
const tbody = find<HTMLTableSectionElement>('intake-rows');
const rowsTable = find('intake-table');
const issues = find('intake-issues');
const truncated = find('intake-truncated');
const number = new Intl.NumberFormat('vi-VN');
const generic = 'Không xử lý được tệp. Hãy kiểm tra định dạng và thử lại.';
let account: string | undefined;
let remoteAllowed = false;
export function setIntakeLicense(allowed: boolean) {
  remoteAllowed = allowed;
  render();
}
let revision = 0;
let busy = false;
let picked: PickedFile | undefined;
let preview: IntakePreview | undefined;
let statusMessage = '';

function feedback(message = '') {
  error.textContent = message;
  error.hidden = !message;
}
function render() {
  currentFile.textContent = picked?.name ?? 'Chưa chọn tệp.';
  find('intake-body').setAttribute('aria-busy', String(busy));
  const exportable = Boolean(preview && picked && (preview.totalRows || preview.errorCount));
  find<HTMLButtonElement>('intake-pick').disabled = busy;
  find<HTMLButtonElement>('intake-template').disabled = busy;
  find<HTMLButtonElement>('intake-clear').hidden = !picked;
  find<HTMLButtonElement>('intake-clear').disabled = busy;
  find<HTMLButtonElement>('intake-verify').disabled = busy || !preview?.validRows || !remoteAllowed;
  find('license-intake-hint').hidden = remoteAllowed || !preview?.validRows;
  find<HTMLButtonElement>('intake-xlsx').disabled = busy || !exportable;
  find<HTMLButtonElement>('intake-csv').disabled = busy || !exportable;
  results.hidden = !preview;
  status.textContent = busy ? 'Đang xử lý…' : statusMessage || (preview ?
    `${number.format(preview.validRows)}/${number.format(preview.totalRows)} dòng hợp lệ tại chỗ · ${number.format(preview.errorCount)} lỗi` : 'Chưa có dữ liệu để kiểm tra.');
}
function setPreview(value?: IntakePreview) {
  preview = value;
  tbody.replaceChildren();
  issues.replaceChildren();
  rowsTable.hidden = !value?.rows.length;
  issues.hidden = !value?.issues.length;
  truncated.hidden = !value?.truncated;
  for (const item of value?.rows ?? []) {
    const row = tbody.insertRow();
    for (const cell of [String(item.line), `${item.name} · ${item.identity}`, item.examDate, `${item.province} / ${item.ward}`]) row.insertCell().textContent = cell;
  }
  for (const issue of value?.issues ?? []) {
    const li = document.createElement('li');
    li.textContent = `Dòng ${issue.line}: ${issue.message}`;
    issues.append(li);
  }
  render();
}
function reset() {
  revision++;
  busy = false;
  picked = undefined;
  statusMessage = '';
  feedback();
  setPreview();
}
export function setIntakeAccount(next?: string) {
  if (next === account) return;
  account = next;
  reset();
}
async function run<T>(action: () => Promise<Result<T>>, accept: (value: T) => void) {
  if (busy || !account || page.hidden) return;
  const stamp = revision;
  busy = true;
  statusMessage = '';
  feedback();
  render();
  try {
    const response = await action();
    if (stamp !== revision) return;
    if (response.ok) accept(response.value);
    else if (isLicenseError(response.error.code)) {
      reportLicenseGuard();
      feedback('Cần giấy phép còn hiệu lực để đối chiếu địa chỉ. Hãy mở Giấy phép trên thanh công cụ.');
    } else feedback(['file', 'invalid-input'].includes(response.error.code) ? response.error.message : generic);
  } catch {
    if (stamp === revision) feedback(generic);
  } finally {
    if (stamp === revision) { busy = false; render(); }
  }
}
find('intake-clear').addEventListener('click', () => {
  if (busy) return;
  reset();
  find('intake-pick').focus();
});
find('intake-template').addEventListener('click', () => {
  void run(() => window.medinet.intakeTemplate(), saved => { if (saved) statusMessage = 'Đã lưu mẫu Excel.'; });
});
find('intake-pick').addEventListener('click', () => {
  const stamp = revision;
  void run<IntakePreview | undefined>(async () => {
    const selected = await window.medinet.pickFile();
    if (!selected.ok || !selected.value || stamp !== revision) return selected.ok ? {ok: true, value: undefined} : selected;
    picked = selected.value;
    setPreview();
    return window.medinet.intakeInspect({fileId: selected.value.id});
  }, report => { if (report) setPreview(report); });
});
find('intake-verify').addEventListener('click', () => {
  if (!picked || !preview?.validRows || !remoteAllowed) return;
  const fileId = picked.id;
  void run(() => window.medinet.intakeAddresses({fileId}), checked => {
    setPreview(preview);
    for (const issue of checked.issues) {
      const li = document.createElement('li');
      li.textContent = `Địa chỉ · dòng ${issue.line}: ${issue.message}`;
      issues.append(li);
    }
    issues.hidden = issues.children.length === 0;
    if (checked.rejectedRows > checked.issues.length) truncated.hidden = false;
    statusMessage = `Đã xác minh địa chỉ ${number.format(checked.verifiedRows)} dòng · ${number.format(checked.rejectedRows)} dòng chưa khớp. Báo cáo xuất phản ánh kiểm tra cục bộ.`;
  });
});
for (const format of ['xlsx', 'csv'] as const) find(`intake-${format}`).addEventListener('click', () => {
  if (!picked || !preview) return;
  const fileId = picked.id;
  void run(() => window.medinet.intakeExport({fileId, format}), saved => { if (saved) statusMessage = `Đã lưu báo cáo ${format.toUpperCase()}.`; });
});
