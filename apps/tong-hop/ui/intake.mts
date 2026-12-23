import type { IntakeCatalogs, IntakePreview, ManualIntakeRow, PickedFile, Result, TrialSaveReport } from './contracts.mjs';
import { isLicenseError, reportLicenseGuard } from './license.mjs';
import { MANUAL_FIELD_ORDER, toIsoDate, validateManualRow, type ManualErrors, type ManualField } from './manual-schema.mjs';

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
const trialResult = find('intake-trial-result');
const trialDialog = find<HTMLDialogElement>('intake-trial-dialog');
const trialText = find('intake-trial-text');
const trialConfirm = find<HTMLButtonElement>('intake-trial-confirm');
const trialCancel = find<HTMLButtonElement>('intake-trial-cancel');
const manualForm = find<HTMLFormElement>('intake-manual-form');
const manualDialog = find<HTMLDialogElement>('intake-manual-dialog');
const manualOpen = find<HTMLButtonElement>('intake-manual-open');
const manualResult = find('manual-result');
const manualButton = find<HTMLButtonElement>('manual-save');
const manualProvince = find<HTMLSelectElement>('manual-province');
const manualWard = find<HTMLSelectElement>('manual-ward');
const manualWardStatus = find('manual-ward-status');
const manualWardRetryArea = find('manual-ward-retry-area');
const number = new Intl.NumberFormat('vi-VN');
const generic = 'Không xử lý được tệp. Hãy kiểm tra định dạng và thử lại.';
const manualFieldIds: Record<ManualField, string> = {
  cccd: 'manual-cccd', fullName: 'manual-full-name', birthDate: 'manual-birth-date', gender: 'manual-gender',
  phone: 'manual-phone', address: 'manual-address', province: 'manual-province', ward: 'manual-ward',
  examDate: 'manual-exam-date', subject: 'manual-subject', location: 'manual-location',
  payment: 'manual-payment', examMethod: 'manual-method', labStatus: 'manual-lab',
};
const manualDateKeys = ['birth-date', 'exam-date'] as const;
let account: string | undefined;
let remoteAllowed = false;
let catalogs: IntakeCatalogs | undefined;
let catalogsKey = '';
let manualErrors: ManualErrors = {};
type ManualWardState = { province: string; phase: 'idle' | 'loading' | 'ready' | 'failed'; entries: {id: number; name: string}[] };
let manualWards: ManualWardState = { province: '', phase: 'idle', entries: [] };
let manualWardRequest = 0;
const DEFAULT_LAB = '5350';
export function setIntakeLicense(allowed: boolean) {
  remoteAllowed = allowed;
  render();
}
export function setIntakeCatalogs(value?: IntakeCatalogs) {
  const key = JSON.stringify(value ?? null);
  if (key === catalogsKey) return;
  catalogsKey = key;
  catalogs = value;
  renderManualCatalogs();
  render();
}
let revision = 0;
let busy = false;
let picked: PickedFile | undefined;
let preview: IntakePreview | undefined;
let statusMessage = '';
const trialReports = new Map<number, TrialSaveReport>();
let pendingLine: number | undefined;
let manualBusy = false;
let manualResultMessage = '';
let manualResultError = false;

function feedback(message = '') {
  error.textContent = message;
  error.hidden = !message;
}
function trialLocked(line: number) {
  return trialReports.has(line);
}
function renderTrialResult() {
  const report = pendingLine === undefined ? undefined : trialReports.get(pendingLine);
  trialResult.hidden = !report;
  if (!report) { trialResult.textContent = ''; return; }
  trialResult.textContent = report.message;
  trialResult.dataset.intent = report.status === 'created' ? 'info' : 'error';
}
function manualField(id: string) {
  return find<HTMLInputElement | HTMLSelectElement>(id).value.trim();
}
function readManualRow(): ManualIntakeRow {
  return {
    cccd: manualField('manual-cccd'),
    fullName: manualField('manual-full-name'),
    birthDate: manualField('manual-birth-date'),
    gender: manualField('manual-gender'),
    phone: manualField('manual-phone'),
    address: manualField('manual-address'),
    province: manualField('manual-province'),
    ward: manualField('manual-ward'),
    examDate: manualField('manual-exam-date'),
    subject: manualField('manual-subject'),
    location: manualField('manual-location'),
    payment: manualField('manual-payment'),
    examMethod: manualField('manual-method'),
    labStatus: manualField('manual-lab'),
  };
}
function fillManualSelects() {
  if (!catalogs) return;
  const entries: Array<[string, {id: number; name: string}[]]> = [
    ['manual-gender', catalogs.genders],
    ['manual-subject', catalogs.subjects],
    ['manual-location', catalogs.locations],
    ['manual-payment', catalogs.payments],
    ['manual-method', catalogs.methods],
    ['manual-lab', catalogs.labs],
    ['manual-province', catalogs.provinces],
  ];
  for (const [id, items] of entries) {
    const select = find<HTMLSelectElement>(id);
    const current = select.value;
    select.replaceChildren(new Option('Chọn…', ''), ...items.map(({id: value, name}) => new Option(name, String(value))));
    if (items.some(item => String(item.id) === current)) select.value = current;
  }
  if (catalogs.labs.some(({id}) => String(id) === DEFAULT_LAB)) {
    const lab = find<HTMLSelectElement>('manual-lab');
    if (!lab.value || !catalogs.labs.some(({id}) => String(id) === lab.value)) lab.value = DEFAULT_LAB;
  }
}
function renderManualWards() {
  const state = manualWards;
  const options = state.entries;
  const placeholder = state.phase === 'loading' ? 'Đang tải xã/phường…'
    : state.phase === 'failed' ? 'Chưa tải được xã/phường'
    : state.phase === 'ready' && options.length ? 'Chọn xã/phường'
    : 'Chọn tỉnh/thành trước';
  const current = manualWard.value;
  manualWard.replaceChildren(new Option(placeholder, ''), ...options.map(({id, name}) => new Option(name, String(id))));
  if (options.some(({id}) => String(id) === current)) manualWard.value = current;
  manualWard.disabled = state.phase !== 'ready' || !options.length;
  manualWard.setAttribute('aria-busy', String(state.phase === 'loading'));
  manualWardStatus.hidden = state.phase !== 'failed' && state.phase !== 'loading';
  manualWardStatus.textContent = state.phase === 'failed' ? 'Không tải được danh mục xã/phường. Kiểm tra mạng và phiên Medinet rồi thử lại.'
    : state.phase === 'loading' ? 'Đang tải danh mục xã/phường…' : '';
  manualWardRetryArea.hidden = state.phase !== 'failed';
}
async function loadManualWards(province: string) {
  const request = ++manualWardRequest;
  manualWards = { province, phase: province ? 'loading' : 'idle', entries: [] };
  manualWard.value = '';
  delete manualErrors.ward;
  renderManualWards();
  if (!province) return;
  try {
    const result = await window.medinet.adminWards({provinceId: Number(province)});
    if (request !== manualWardRequest) return;
    manualWards = result.ok && result.value.length
      ? { province, phase: 'ready', entries: result.value }
      : { province, phase: 'failed', entries: [] };
  } catch {
    if (request !== manualWardRequest) return;
    manualWards = { province, phase: 'failed', entries: [] };
  }
  renderManualWards();
}
function renderManualFieldErrors() {
  for (const field of MANUAL_FIELD_ORDER) {
    const input = find<HTMLInputElement | HTMLSelectElement>(manualFieldIds[field]);
    const message = manualErrors[field] ?? '';
    const target = find(`${manualFieldIds[field]}-error`);
    target.hidden = !message;
    target.textContent = message;
    if (message) input.setAttribute('aria-invalid', 'true');
    else input.removeAttribute('aria-invalid');
  }
}
function clearManualErrors() {
  if (!Object.keys(manualErrors).length) return;
  manualErrors = {};
  renderManualFieldErrors();
}
function renderManualCatalogs() {
  fillManualSelects();
  const missing = !catalogs;
  manualOpen.disabled = missing;
  manualOpen.title = missing ? 'Đang tải danh mục.' : '';
  manualForm.hidden = missing;
  if (missing && manualDialog.open) manualDialog.close('cancel');
  renderManualWards();
}
renderManualCatalogs();
function renderManualResult() {
  manualResult.hidden = !manualResultMessage;
  manualResult.textContent = manualResultMessage;
  manualResult.dataset.intent = manualResultError ? 'error' : 'info';
  manualResult.setAttribute('role', manualResultError ? 'alert' : 'status');
}
function render() {
  currentFile.textContent = picked?.name ?? 'Chưa chọn tệp.';
  find('intake-body').setAttribute('aria-busy', String(busy || manualBusy));
  const exportable = Boolean(preview && picked && (preview.totalRows || preview.errorCount));
  find<HTMLButtonElement>('intake-pick').disabled = busy || manualBusy;
  find<HTMLButtonElement>('intake-template').disabled = busy || manualBusy;
  find<HTMLButtonElement>('intake-clear').hidden = !picked;
  find<HTMLButtonElement>('intake-clear').disabled = busy || manualBusy;
  find<HTMLButtonElement>('intake-verify').disabled = busy || manualBusy || !preview?.validRows || !remoteAllowed;
  find('license-intake-hint').hidden = remoteAllowed || !preview?.validRows;
  find<HTMLButtonElement>('intake-xlsx').disabled = busy || manualBusy || !exportable;
  find<HTMLButtonElement>('intake-csv').disabled = busy || manualBusy || !exportable;
  for (const button of tbody.querySelectorAll<HTMLButtonElement>('button[data-trial-line]')) {
    const line = Number(button.dataset.trialLine);
    button.disabled = busy || manualBusy || !remoteAllowed || trialLocked(line);
    button.textContent = trialLocked(line) ? 'Đã gửi' : 'Gửi thử';
  }
  manualButton.disabled = busy || manualBusy || !remoteAllowed || !catalogs;
  manualButton.title = !remoteAllowed ? 'Cần giấy phép còn hiệu lực để gửi tạo phiếu.' : !catalogs ? 'Đang tải danh mục.' : '';
  manualOpen.disabled = busy || manualBusy || !catalogs;
  for (const key of manualDateKeys) find<HTMLButtonElement>(`manual-${key}-picker`).disabled = busy || manualBusy || !catalogs;
  results.hidden = !preview;
  status.textContent = busy ? 'Đang xử lý…' : statusMessage || (preview ?
    `${number.format(preview.validRows)}/${number.format(preview.totalRows)} dòng hợp lệ tại chỗ · ${number.format(preview.errorCount)} lỗi` : 'Chưa có dữ liệu để kiểm tra.');
  renderTrialResult();
  renderManualResult();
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
    const action = row.insertCell();
    const button = document.createElement('button');
    button.type = 'button';
    button.className = 'btn btn--outline';
    button.dataset.trialLine = String(item.line);
    button.textContent = trialLocked(item.line) ? 'Đã gửi' : 'Gửi thử';
    button.addEventListener('click', () => {
      if (busy || !picked || !remoteAllowed || trialLocked(item.line)) return;
      pendingLine = item.line;
      trialText.textContent = `Dòng ${item.line}: ${item.name} · ${item.identity} · khám ${item.examDate} · ${item.province} / ${item.ward}. Medinet sẽ được yêu cầu tạo một phiếu mauphieudk cho đúng dòng này nếu chưa có trùng; app sẽ đọc lại để xác nhận và không tự gửi lại.`;
      trialDialog.showModal();
      trialCancel.focus();
    });
    action.append(button);
  }
  render();
}
function reset() {
  revision++;
  busy = false;
  manualBusy = false;
  picked = undefined;
  statusMessage = '';
  manualResultMessage = '';
  manualResultError = false;
  trialReports.clear();
  pendingLine = undefined;
  if (trialDialog.open) trialDialog.close('cancel');
  if (manualDialog.open) manualDialog.close('cancel');
  feedback();
  setPreview();
}
export function setIntakeAccount(next?: string) {
  if (next === account) return;
  account = next;
  reset();
}
async function runManual<T>(action: () => Promise<Result<T>>, accept: (value: T) => void) {
  if (busy || manualBusy || !account) return;
  const stamp = revision;
  manualBusy = true;
  manualResultMessage = '';
  feedback();
  render();
  try {
    const response = await action();
    if (stamp !== revision) return;
    if (response.ok) accept(response.value);
    else if (isLicenseError(response.error.code)) {
      reportLicenseGuard();
      manualResultMessage = 'Cần giấy phép còn hiệu lực để gửi tạo phiếu. Hãy mở Giấy phép trên thanh công cụ.';
      manualResultError = true;
    } else {
      manualResultMessage = ['invalid-input', 'read-rejected', 'write-rejected', 'file'].includes(response.error.code)
        ? response.error.message : generic;
      manualResultError = true;
    }
  } catch {
    if (stamp === revision) {
      manualResultMessage = generic;
      manualResultError = true;
    }
  } finally {
    if (stamp === revision) { manualBusy = false; render(); }
  }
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
      feedback('Cần giấy phép còn hiệu lực để đối chiếu địa chỉ hoặc gửi thử phiếu. Hãy mở Giấy phép trên thanh công cụ.');
    } else feedback(['file', 'invalid-input', 'read-rejected', 'write-rejected'].includes(response.error.code) ? response.error.message : generic);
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
    trialReports.clear();
    pendingLine = undefined;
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
function closeTrialDialog(confirm: boolean) {
  if (trialDialog.open) trialDialog.close(confirm ? 'confirm' : 'cancel');
}
trialCancel.addEventListener('click', () => closeTrialDialog(false));
trialConfirm.addEventListener('click', () => closeTrialDialog(true));
trialDialog.addEventListener('close', () => {
  const line = pendingLine;
  pendingLine = undefined;
  if (trialDialog.returnValue !== 'confirm' || line === undefined || !picked) return;
  const fileId = picked.id;
  void run(() => window.medinet.intakeTrialSave({fileId, line}), report => {
    trialReports.set(line, report);
    pendingLine = line;
    statusMessage = report.status === 'created'
      ? `Đã tạo phiếu mã ${report.formId} cho dòng ${line}.`
      : report.status === 'duplicate'
        ? `Dòng ${line} đã có phiếu trên Medinet; không gửi lại.`
        : `Dòng ${line}: chưa xác nhận được kết quả gửi thử.`;
  });
});
manualOpen.addEventListener('click', () => {
  if (busy || manualBusy || !catalogs) return;
  if (!manualDialog.open) manualDialog.showModal();
  find<HTMLInputElement>('manual-cccd').focus();
});
find('intake-manual-close').addEventListener('click', () => { if (manualDialog.open) manualDialog.close('cancel'); });
manualDialog.addEventListener('cancel', event => { event.preventDefault(); manualDialog.close('cancel'); });
manualDialog.addEventListener('close', () => { if (!page.hidden) manualOpen.focus(); });
function resetManualForm() {
  manualForm.reset();
  manualErrors = {};
  manualResultMessage = '';
  manualResultError = false;
  manualWardRequest++;
  manualWards = { province: '', phase: 'idle', entries: [] };
  renderManualWards();
  renderManualFieldErrors();
  if (catalogs?.labs.some(({id}) => String(id) === DEFAULT_LAB)) find<HTMLSelectElement>('manual-lab').value = DEFAULT_LAB;
  render();
}
manualForm.addEventListener('input', event => {
  const target = event.target as HTMLElement | null;
  if (!target?.id) return;
  const field = (Object.entries(manualFieldIds) as [ManualField, string][]).find(([, id]) => id === target.id)?.[0];
  if (field && manualErrors[field]) {
    delete manualErrors[field];
    renderManualFieldErrors();
  }
});
manualForm.addEventListener('change', event => {
  const target = event.target as HTMLElement | null;
  if (target?.id === 'manual-province') {
    const province = manualProvince.value;
    delete manualErrors.province;
    delete manualErrors.ward;
    renderManualFieldErrors();
    void loadManualWards(province);
  }
});
for (const key of manualDateKeys) {
  const field = find<HTMLInputElement>(`manual-${key}`);
  const picker = find<HTMLButtonElement>(`manual-${key}-picker`);
  const calendar = find<HTMLInputElement>(`manual-${key}-calendar`);
  picker.addEventListener('click', () => {
    if (busy || manualBusy) return;
    calendar.value = toIsoDate(field.value) ?? '';
    try { calendar.showPicker(); } catch { field.focus(); }
  });
  calendar.addEventListener('change', () => {
    if (!calendar.value) return;
    const [year, month, day] = calendar.value.split('-');
    if (!day || !month || !year) return;
    field.value = `${day}/${month}/${year}`;
    field.dispatchEvent(new Event('input', { bubbles: true }));
    field.focus();
  });
}
find('manual-ward-retry').addEventListener('click', () => {
  if (busy || manualBusy || !manualProvince.value) return;
  void loadManualWards(manualProvince.value);
});
manualForm.addEventListener('submit', event => {
  event.preventDefault();
  if (busy || manualBusy || !remoteAllowed || !catalogs) return;
  const input = readManualRow();
  const wards = manualWards.phase === 'ready' ? manualWards.entries : [];
  const checked = validateManualRow(input, catalogs, wards);
  if (!checked.ok) {
    manualErrors = checked.errors;
    renderManualFieldErrors();
    manualResultMessage = 'Kiểm tra lại các trường được đánh dấu trước khi gửi.';
    manualResultError = true;
    renderManualResult();
    const first = MANUAL_FIELD_ORDER.find(field => checked.errors[field]);
    if (first) find<HTMLInputElement | HTMLSelectElement>(manualFieldIds[first]).focus();
    return;
  }
  manualErrors = {};
  renderManualFieldErrors();
  const row: ManualIntakeRow = {
    ...checked.value,
    birthDate: toIsoDate(checked.value.birthDate) ?? checked.value.birthDate,
    examDate: toIsoDate(checked.value.examDate) ?? checked.value.examDate,
  };
  void runManual(() => window.medinet.intakeTrialSaveManual(row), report => {
    manualResultMessage = report.message;
    manualResultError = report.status !== 'created';
  });
});
find('manual-reset').addEventListener('click', () => {
  if (busy || manualBusy) return;
  resetManualForm();
});
renderManualCatalogs();
