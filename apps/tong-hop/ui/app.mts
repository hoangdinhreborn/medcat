import './bridge.mjs';
import { adminSavedTime, clearAdminFields, initAdminSnapshots, renderAdminFields } from './admin-snapshots.mjs';
import { icon, installIconSprite, type IconName } from './icons.mjs';
import { setIntakeAccount, setIntakeCatalogs, setIntakeLicense } from './intake.mjs';
import { bootLicense, currentLicense, isLicenseError, licenseAllowsRemote, reportLicenseGuard } from './license.mjs';
import { initMobileRemote, type ShareCandidate } from './mobile-remote.mjs';
import type { AdminDetailsInput, DataStats, DesktopApi, ExportLog, HistoryInfo, HistoryQuery, JobView, PickedFile, Preflight, PreviewInput, Result, RowView, Snapshot, Tool } from './contracts.mjs';

declare global { interface Window { medinet: DesktopApi } }

installIconSprite();

function dom<T extends HTMLElement = HTMLElement>(id: string): T {
  const element = document.getElementById(id);
  if (!element) throw new Error(`Missing renderer element: ${id}`);
  return element as T;
}
function text(element: HTMLElement, value: string) {
  if (element.textContent !== value) element.textContent = value;
}
function setLabel(button: HTMLElement, value: string) {
  const caption = button.querySelector<HTMLElement>(':scope > .btn-label');
  if (caption) text(caption, value);
  else text(button, value);
}
function makeButton(className: string, iconName: IconName, label: string, size = 16): HTMLButtonElement {
  const button = document.createElement('button');
  button.type = 'button';
  button.className = className;
  const caption = document.createElement('span');
  caption.className = 'btn-label';
  caption.textContent = label;
  button.append(icon(iconName, size), caption);
  return button;
}
function setButtonIcon(button: HTMLButtonElement, iconName: IconName) {
  button.querySelector(':scope > svg.icon')?.replaceWith(icon(iconName));
}
const toolIds: readonly Tool[] = ['lookup', 'conclusion', 'cls', 'workplace'];
const tools = {
  lookup: { title: 'Tra cứu hồ sơ', description: 'Tìm phiếu khám và xem trạng thái hồ sơ theo số định danh.', mode: 'Chỉ đọc', source: 'Nhập CCCD/CMND, chọn tệp hoặc kết hợp cả hai. Có thể bỏ trống ngày.', options: 'Chọn mẫu phiếu cần tra cứu. Công cụ này chỉ đọc.', samples: ['m3', 'all', 'm2', 'm4'] },
  conclusion: { title: 'Cập nhật kết luận', description: 'Đối chiếu đề nghị trong tệp với đúng phiếu khám trước khi ghi.', mode: 'Có ghi dữ liệu', source: 'Tệp cần cột CCCD, Đề nghị (1–4) và Tuổi hoặc Ngày sinh.', options: 'Chọn mẫu phiếu hoặc để app tự xác định theo tuổi.', samples: ['auto', 'm2', 'm3', 'm4'] },
  cls: { title: 'Cập nhật cận lâm sàng', description: 'Đối chiếu kết quả xét nghiệm trong tệp với phiếu M3 hoặc M4.', mode: 'Có ghi dữ liệu', source: 'Tệp cần họ tên, tuổi hoặc ngày sinh và các cột kết quả. Thêm CCCD để đối chiếu chính xác hơn.', options: 'Chọn mẫu phiếu và cách xử lý dòng không có kết quả.', samples: ['auto', 'm3', 'm4'] },
  workplace: { title: 'Cập nhật hành chính', description: 'Đổi nơi công tác, hình thức khám hoặc chi trả sau khi đối chiếu phiếu.', mode: 'Có ghi dữ liệu', source: 'Dán CCCD/CMND hoặc chọn tệp Excel/CSV có cột định danh. Để trống Hình thức khám/chi trả nếu muốn giữ nguyên.', options: 'Mặc định chỉ áp dụng cho phiếu mới nhất của mỗi người.', samples: [] },
} as const satisfies Record<Tool, { title: string; description: string; mode: string; source: string; options: string; samples: readonly string[] }>;
const toolIcons: Record<Tool, IconName> = { lookup: 'search', conclusion: 'clipboard-check', cls: 'flask-conical', workplace: 'building-2' };
const sampleLabels: Readonly<Record<string, string>> = { auto: 'Tự xác định theo độ tuổi', all: 'Tất cả mẫu (M2, M3, M4)', m2: 'Mẫu M2', m3: 'Mẫu M3', m4: 'Mẫu M4' };
const phaseLabels: Record<JobView['phase'], string> = { preparing: 'Đang đối chiếu', review: 'Chờ xác nhận', running: 'Đang ghi', paused: 'Đã tạm dừng', finished: 'Đã xử lý xong', failed: 'Chưa hoàn tất' };
const rowLabels: Record<RowView['state'], string> = { ready: 'Sẵn sàng', choose: 'Cần chọn phiếu', skipped: 'Đã bỏ qua', failed: 'Không xử lý được', done: 'Đã xử lý', working: 'Đang ghi', unknown: 'Cần kiểm tra' };
const errors: Readonly<Record<string, string>> = {
  'invalid-input': 'Dữ liệu chưa hợp lệ. Kiểm tra ngày, tệp và các lựa chọn rồi thử lại.',
  'signed-out': 'Hãy đăng nhập để tiếp tục.', expired: 'Phiên làm việc đã hết hạn. Hãy đăng nhập lại.',
  'policy-required': 'Hãy đọc và xác nhận chính sách trước khi đăng nhập.',
  'login-rejected': 'Medinet không chấp nhận thông tin đăng nhập. Hãy kiểm tra lại tên đăng nhập và mật khẩu.',
  'auth-unavailable': 'Không thể xác minh phiên Medinet. Hãy thử lại sau.',
  permission: 'Tài khoản này không có quyền thực hiện thao tác.', busy: 'Đang có thao tác xử lý. Vui lòng chờ hoặc dừng công việc hiện tại.',
  network: 'Không thể kết nối Medinet. Hãy kiểm tra kết nối rồi thử lại.', timeout: 'Medinet phản hồi chậm. Hãy thử lại sau.',
  size: 'Dữ liệu vượt giới hạn cho phép. Hãy dùng danh sách nhỏ hơn.',
  'write-unknown': 'Chưa xác nhận được kết quả ghi. Hãy kiểm tra trực tiếp hồ sơ trên Medinet trước khi tiếp tục.',
  'read-rejected': 'Không thể đối chiếu báo cáo. Hãy kiểm tra phiên đăng nhập và thu hẹp khoảng ngày.',
  'write-rejected': 'Medinet không xác nhận đã lưu thay đổi.',
  'missing-file': 'Hãy chọn lại đúng tệp đã dùng để tạo bản lưu.',
  'file-mismatch': 'Tệp này không khớp với tệp của bản lưu. Hãy chọn tệp ban đầu.',
  'file-too-large': 'Tệp vượt giới hạn dung lượng. Hãy chọn tệp nhỏ hơn.',
  cancelled: 'Thao tác đã dừng. Hãy kiểm tra phiên hiện tại trước khi tiếp tục.',
};
const defaultError = 'Không thể thực hiện thao tác. Hãy thử lại hoặc kiểm tra phiên đăng nhập.';
const number = new Intl.NumberFormat('vi-VN');
const time = new Intl.DateTimeFormat('vi-VN', { day: '2-digit', month: '2-digit', year: 'numeric', hour: '2-digit', minute: '2-digit', hour12: false });
const main = dom('main');
const finish = dom<HTMLButtonElement>('next');
const dates = { from: dom<HTMLInputElement>('from'), to: dom<HTMLInputElement>('to') };
const dateKeys = ['from', 'to'] as const;
const identityList = dom<HTMLTextAreaElement>('identity-list');
const sample = dom<HTMLSelectElement>('sample');
const workplace = dom<HTMLSelectElement>('workplace');
const examMethod = dom<HTMLSelectElement>('exam-method');
const payment = dom<HTMLSelectElement>('payment');
const all = dom<HTMLInputElement>('all');
const refusal = dom<HTMLInputElement>('refuse-blanks');
const filter = dom<HTMLInputElement>('filter');
const resultBody = dom<HTMLTableSectionElement>('result-body');
const progress = dom<HTMLProgressElement>('progress');
const dialog = dom<HTMLDialogElement>('safety-dialog');
const exportDialog = dom<HTMLDialogElement>('export-dialog');
const preflightDialog = dom<HTMLDialogElement>('preflight-dialog');
const compareDialog = dom<HTMLDialogElement>('compare-dialog');
let continueAfterCheck: (() => void) | undefined;
const confirmButton = dom<HTMLButtonElement>('safety-confirm');
const cancelButton = dom<HTMLButtonElement>('safety-cancel');
const signIn = dom<HTMLButtonElement>('signin');
const passwordField = dom<HTMLInputElement>('password');
const alerts = { login: dom('login-alert'), work: dom('work-alert') };
const api = window.medinet;
const syncAdminSnapshots = initAdminSnapshots(api);
const syncMobile = initMobileRemote(api, action => {
  ask('Ngắt kết nối điện thoại?', 'Điện thoại sẽ mất quyền xem và gửi yêu cầu. Việc này không dừng lô đang chạy.',
    'Ngắt kết nối', 'Giữ kết nối', action, true);
});

const adminFields = {
  province: dom<HTMLSelectElement>('admin-extra-province'),
  ward: dom<HTMLSelectElement>('admin-extra-ward'),
  date: dom<HTMLInputElement>('admin-extra-date'),
  subject: dom<HTMLSelectElement>('admin-extra-subject'),
  location: dom<HTMLSelectElement>('admin-extra-location'),
};
const adminKeys = Object.keys(adminFields) as (keyof typeof adminFields)[];
type AdminValues = Partial<Record<keyof typeof adminFields, string>>;
let shownAdminCatalog = '';

type FormState = { admin?: AdminValues; step: 1 | 2; from: string; to: string; list: string; sample: string; workplace: string; examMethod: string; payment: string; all: boolean; refuseBlanks: boolean; file?: PickedFile; queueFiles?: PickedFile[]; filter: string; page: number };
function createForms() {
  return Object.fromEntries(toolIds.map(key => [key, {step: 1, from: '', to: '', list: '', sample: tools[key].samples[0] ?? '', workplace: '', examMethod: '', payment: '', all: false, refuseBlanks: false, filter: '', page: 0}])) as Record<Tool, FormState>;
}
let forms = createForms();
let tool: Tool = 'lookup';
let snapshot: Snapshot | undefined;
let updates = 0;
let busy = '';
let restoringSession = true;
let owner: string | undefined;
let confirmAction: (() => void) | undefined;
let dialogOpener: HTMLElement | null = null;
let loadingTimer: number | undefined;
let loadingVisible = false;
let renderedJobId = '';
let renderedWorkplaces = '';
let visibleView: 'login' | 'work' | undefined;
let pendingChoice: string | undefined;
const stoppedJobs = new Set<string>();
const pageSize = 40;
const historyPageSize = 12;
let historyOpen = false;
let historySection: 'runs' | 'snapshots' = 'runs';
let intakeOpen = false;
const tabs = [...toolIds, 'intake'] as const;
let historyItems: HistoryInfo[] = [];
let historySelected = '';
const historyChecked = new Set<string>();
let historyJob: JobView | undefined;
let historyPage = 0;
let historyListPage = 0;
let historyTotal = 0;
let historyFetching = false;
let historyDetailFetching = false;
let historyLoadError = false;
let historyDetailError = false;
let historyVersion = 0;
let historyDetailVersion = 0;
let historyMarker = '';
let historyTimer: number | undefined;
let historySkeleton = false;
let historySkeletonTimer: number | undefined;
let historyListSkeleton = false;
let historyListSkeletonTimer: number | undefined;
const historySearch = dom<HTMLInputElement>('history-search');
const historyTool = dom<HTMLSelectElement>('history-tool');
const historyPhaseFilter = dom<HTMLSelectElement>('history-phase');
const historyState = dom<HTMLSelectElement>('history-state');
const historyList = dom('history-list');
const historyRows = dom<HTMLTableSectionElement>('history-row-body');
const historyDayFormat = new Intl.DateTimeFormat('vi-VN', { day: '2-digit', month: '2-digit', year: 'numeric' });

function alertTarget(where: keyof typeof alerts) {
  return where === 'work' && historyOpen ? dom('history-alert') : alerts[where];
}
function alertAt(where: keyof typeof alerts, value = '', isError = true) {
  const target = alertTarget(where);
  target.hidden = !value;
  target.dataset.intent = isError ? 'error' : 'info';
  target.setAttribute('role', isError ? 'alert' : 'status');
  text(target, value);
}
function revealAlert(where: keyof typeof alerts) {
  const target = alertTarget(where);
  if (target.hidden) return;
  if (!target.hasAttribute('tabindex')) target.tabIndex = -1;
  target.scrollIntoView({block: 'nearest'});
  target.focus({preventScroll: true});
}
function focusIfDisabled(button: HTMLButtonElement, fallback: HTMLButtonElement) {
  if (button.disabled) fallback.focus({preventScroll: true});
}
function duplicateQueueTarget(message: string): {id: string; index: number} | undefined {
  if (!message.startsWith('Trùng phiếu')) return undefined;
  const queue = snapshot?.fileQueue?.tool === tool ? snapshot.fileQueue : undefined;
  if (!queue) return undefined;
  const match = /Tệp\s+(\d+)/u.exec(message);
  if (!match) return undefined;
  const index = Number(match[1]) - 1;
  const entry = queue.entries[index];
  return entry && entry.id !== snapshot?.jobs[tool]?.id ? {id: entry.id, index} : undefined;
}
function withButton(id: string, hidden: boolean, disabled = false, title?: string) {
  const button = dom<HTMLButtonElement>(id);
  button.hidden = hidden;
  button.disabled = disabled;
  if (title !== undefined) setLabel(button, title);
}
function outcome(error: string): string { return Object.hasOwn(errors, error) ? errors[error] : defaultError; }
async function perform<T>(task: string, call: () => Promise<Result<T>>, success?: (value: T) => void) {
  if (busy) return;
  const origin = tool;
  const where = task === 'login' ? 'login' : 'work';
  alertAt(where);
  busy = task;
  render();
  try {
    const result = await call();
    if (result.ok) success?.(result.value);
    else if (task === 'logout' && result.error.code === 'storage') {
      alertAt(visibleView === 'work' ? 'work' : 'login', 'Đã đóng phiên này nhưng không xóa được phiên lưu trên Windows. Không dùng chung tài khoản Windows này; hãy báo quản trị viên.');
    } else if (where === 'login' || (tool === origin && visibleView === 'work')) {
      // These codes carry only curated application copy from the main process.
      const {code, message} = result.error;
      if (isLicenseError(code)) {
        reportLicenseGuard();
        alertAt(where, 'Cần giấy phép còn hiệu lực. Hãy mở Giấy phép trên thanh công cụ để kiểm tra.');
      } else {
        if (task === 'start' && where === 'work') {
          const target = duplicateQueueTarget(message);
          if (target) {
            try {
              const selected = await api.selectFileQueue({jobId: target.id});
              if (selected.ok) {
                if (tool === origin) {
                  forms[tool].page = 0;
                  main.scrollTop = 0;
                }
              }
            } catch { /* The duplicate warning below remains actionable. */ }
          }
        }
        const detail = where === 'work' && (code === 'invalid-input' || code === 'checkpoint' || ((code === 'file' || code === 'retry-unavailable') && task === 'export')) ? message : undefined;
        alertAt(where, detail || outcome(code));
      }
      if (where === 'work') revealAlert(where);
    }
  } catch {
    if (where === 'login' || (tool === origin && visibleView === 'work')) {
      alertAt(where, defaultError);
      if (where === 'work') revealAlert(where);
    }
  } finally {
    busy = '';
    pendingChoice = undefined;
    render();
  }
}
function ask(title: string, message: string, affirmative: string, cancel: string, action: () => void, risk = false) {
  if (dialog.open || busy) return;
  text(dom('safety-title'), title);
  text(dom('safety-text'), message);
  setButtonIcon(confirmButton, risk ? 'trash-2' : 'check');
  setLabel(confirmButton, affirmative);
  cancelButton.setAttribute('aria-label', cancel);
  cancelButton.title = cancel;
  confirmButton.classList.toggle('btn--risk', risk);
  dialogOpener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  confirmAction = action;
  dialog.returnValue = '';
  dialog.showModal();
  cancelButton.focus();
}
confirmButton.addEventListener('click', () => dialog.close('confirm'));
cancelButton.addEventListener('click', () => dialog.close('cancel'));
dialog.addEventListener('close', () => {
  const action = dialog.returnValue === 'confirm' ? confirmAction : undefined;
  const opener = dialogOpener;
  confirmAction = undefined;
  dialogOpener = null;
  if (opener?.isConnected && !opener.closest('[hidden]')) opener.focus();
  action?.();
});

function setOptions(target: HTMLSelectElement, options: ReadonlyArray<readonly [string, string]>) {
  target.replaceChildren(...options.map(([value, label]) => {
    const option = document.createElement('option');
    option.value = value;
    text(option, label);
    return option;
  }));
}
function bindForm() {
  const f = forms[tool];
  const meta = tools[tool];
  text(dom('tool-title'), meta.title);
  text(dom('tool-description'), meta.description);
  text(dom('tool-mode'), meta.mode);
  text(dom('source-hint'), meta.source);
  text(dom('options-hint'), meta.options);
  dom('workbench-panel').setAttribute('aria-labelledby', `tab-${tool}`);
  for (const key of toolIds) {
    const tab = dom(`tab-${key}`);
    tab.tabIndex = key === tool ? 0 : -1;
    tab.setAttribute('aria-selected', String(key === tool));
  }
  const useList = tool === 'lookup' || tool === 'workplace';
  dom('list-field').hidden = !useList;
  dom('sample-field').hidden = tool === 'workplace';
  dom('workplace-field').hidden = tool !== 'workplace';
  dom('all-field').hidden = tool !== 'workplace';
  dom('refusal-field').hidden = tool !== 'cls';
  dates.from.required = dates.to.required = tool !== 'lookup';
  dates.from.value = f.from;
  dates.to.value = f.to;
  identityList.value = f.list;
  setOptions(sample, meta.samples.map(key => [key, sampleLabels[key]]));
  sample.value = f.sample;
  workplace.value = f.workplace;
  examMethod.value = f.examMethod;
  payment.value = f.payment;
  all.checked = f.all;
  refusal.checked = f.refuseBlanks;
  filter.value = f.filter;
}
function updateDraft() {
  const draft = snapshot?.drafts[tool];
  dom('draft-panel').hidden = !draft;
  if (!draft) return;
  text(dom('draft-source'), draft.sourceName || 'Danh sách định danh');
  const date = Number.isFinite(draft.updatedAt) ? ` · ${time.format(draft.updatedAt)}` : '';
  text(dom('draft-detail'), `Còn ${number.format(draft.remaining)} / ${number.format(draft.total)} dòng${date}${draft.requiresFile ? ' · Cần chọn lại tệp gốc' : ''}`);
  const job = snapshot?.jobs[tool];
  const disabled = Boolean(busy || job?.phase === 'preparing' || job?.phase === 'running' || (snapshot?.fileQueue?.tool === tool));
  withButton('restore', false, disabled, draft.requiresFile ? 'Chọn tệp và khôi phục' : 'Tiếp tục');
  withButton('discard', false, disabled);
}
type WardLookup = { form: FormState; province: string; phase: 'loading' | 'ready' | 'failed'; entries: {id: number; name: string}[] };
let wardLookup: WardLookup | undefined;
let renderedWardLookup: WardLookup | undefined;

async function loadWards() {
  const form = forms.workplace;
  const province = form.admin?.province ?? '';
  if (!province || !form.admin) { wardLookup = undefined; updateForm(); return; }
  form.admin.ward = '';
  const lookup: WardLookup = {form, province, phase: 'loading', entries: []};
  wardLookup = lookup;
  updateForm();
  try {
    const result = await api.adminWards({provinceId: Number(province)});
    if (wardLookup !== lookup || forms.workplace !== form || form.admin?.province !== province) return;
    wardLookup = result.ok && result.value.length
      ? {...lookup, phase: 'ready', entries: result.value}
      : {...lookup, phase: 'failed'};
  } catch {
    if (wardLookup !== lookup || forms.workplace !== form || form.admin?.province !== province) return;
    wardLookup = {...lookup, phase: 'failed'};
  }
  updateForm();
}

function updateAdminFields(visible: boolean, disabled: boolean) {
  const section = dom('admin-extra');
  const items = snapshot?.adminExtraCatalogs;
  section.hidden = !visible;
  if (!visible) return;
  dom('admin-extra-unavailable').hidden = Boolean(items);
  const key = JSON.stringify(items);
  if (items && key !== shownAdminCatalog) {
    shownAdminCatalog = key;
    for (const [element, values] of [[adminFields.province, items.provinces], [adminFields.subject, items.subjects], [adminFields.location, items.locations]] as const) {
      element.replaceChildren(element.options[0], ...values.map(({id, name}) => new Option(name, String(id))));
    }
  }
  const form = forms.workplace;
  const lookup = wardLookup?.form === form && wardLookup.province === form.admin?.province ? wardLookup : undefined;
  if (lookup !== renderedWardLookup) {
    renderedWardLookup = lookup;
    const options = lookup?.entries ?? [];
    adminFields.ward.replaceChildren(new Option(lookup?.phase === 'loading' ? 'Đang tải…' : lookup?.phase === 'failed' ? 'Chưa tải được' : options.length ? 'Chọn phường/xã' : 'Chọn tỉnh/thành trước', ''), ...options.map(({id, name}) => new Option(name, String(id))));
  }
  adminFields.ward.setAttribute('aria-busy', String(lookup?.phase === 'loading'));
  const status = dom('admin-ward-status');
  status.hidden = lookup?.phase !== 'failed';
  text(status, lookup?.phase === 'failed' ? 'Không tải được danh mục phường/xã. Kiểm tra mạng và phiên Medinet rồi thử lại.' : '');
  dom('admin-ward-retry-area').hidden = status.hidden;
  dom<HTMLButtonElement>('admin-ward-retry').disabled = disabled || !items;
  for (const name of adminKeys) {
    adminFields[name].disabled = disabled || !items || (name === 'ward' && lookup?.phase !== 'ready');
    adminFields[name].value = forms.workplace.admin?.[name] ?? '';
  }
}
for (const name of adminKeys) adminFields[name].addEventListener('input', () => {
  const values = forms.workplace.admin ??= {};
  values[name] = adminFields[name].value;
  if (name === 'province') {
    values.ward = '';
    void loadWards();
  }
});
dom('admin-ward-retry').addEventListener('click', () => { void loadWards(); });
function updateForm() {
  const f = forms[tool];
  const setupBusy = Boolean(busy);
  const job = snapshot?.jobs[tool];
  const jobActive = job?.phase === 'running' || job?.phase === 'preparing';
  const stepOne = f.step === 1;
  dom('step-source').hidden = !stepOne;
  dom('step-options').hidden = stepOne;
  dates.from.disabled = dates.to.disabled = !stepOne;
  for (const key of dateKeys) dom<HTMLButtonElement>(`${key}-picker`).disabled = !stepOne || setupBusy;
  text(dom('step-label'), `Bước ${f.step}/2`);
  const queue = snapshot?.fileQueue?.tool === tool ? snapshot.fileQueue : undefined;
  const hasQueueFiles = Boolean(f.queueFiles?.length);
  text(dom('file-name'), f.queueFiles?.map(file => file.name).join(' · ') ?? f.file?.name ?? 'Chưa chọn tệp');
  text(dom('file-hint'), hasQueueFiles ? 'Dùng thứ tự hiển thị để chạy lần lượt. Không nhập kèm danh sách dán.' : f.file ? `${number.format(Math.max(1, Math.ceil(f.file.size / 1024)))} KB · Chỉ dùng cho yêu cầu này` : 'Định dạng .xlsx, .xlsm, .xls hoặc .csv');
  withButton('pick-file', false, setupBusy || Boolean(queue), f.file ? 'Đổi tệp' : 'Chọn tệp');
  withButton('pick-batch-files', false, setupBusy || Boolean(snapshot?.fileQueue) || jobActive || Boolean(snapshot?.drafts[tool]));
  withButton('remove-file', !f.file && !hasQueueFiles, setupBusy || Boolean(queue));
  withButton('download-template', false, setupBusy);
  withButton('check-source', false, setupBusy || hasQueueFiles || Boolean(queue) || (!f.file && !((tool === 'lookup' || tool === 'workplace') && f.list.trim())), busy === 'preflight' ? 'Đang kiểm tra…' : 'Kiểm tra dữ liệu');
  withButton('previous', stepOne, setupBusy);
  const draftExists = Boolean(snapshot?.drafts[tool]);
  const licenseBlocked = !stepOne && !licenseAllowsRemote();
  dom('license-preview-hint').hidden = !licenseBlocked;
  finish.disabled = setupBusy || Boolean(queue) || (!stepOne && (jobActive || draftExists || licenseBlocked));
  text(dom('options-hint'), draftExists ? 'Khôi phục hoặc bỏ bản lưu trước khi tạo yêu cầu mới.' : tools[tool].options);
  const administrative = tool === 'workplace';
  const hasPastedIdentities = administrative && Boolean(f.list.trim());
  dom('admin-rules').hidden = !administrative;
  dom('admin-paste-options').hidden = !hasPastedIdentities;
  workplace.disabled = !administrative || setupBusy;
  updateAdminFields(administrative && !stepOne, setupBusy || Boolean(queue) || jobActive);
  examMethod.disabled = payment.disabled = !hasPastedIdentities || setupBusy;
  if (administrative) {
    const fileOnly = Boolean(f.file || hasQueueFiles);
    const sourceRule = fileOnly
      ? hasPastedIdentities
        ? 'Hình thức khám và chi trả chọn ở đây chỉ áp dụng cho CCCD/CMND đã dán. Với tệp, dùng giá trị từng dòng; ô trống không ghi đè dữ liệu.'
        : 'Hình thức khám và chi trả lấy từ từng dòng trong tệp. Ô trống không ghi đè dữ liệu.'
      : 'Các lựa chọn áp dụng cho danh sách CCCD/CMND đã dán. Chọn “Giữ nguyên” để không sửa trường đó.';
    text(dom('admin-input-hint'), fileOnly ? `${sourceRule} Nơi công tác chọn ở đây áp dụng chung.` : sourceRule);
    dom('admin-payment-hint').hidden = !fileOnly && f.payment !== '4042';
  }
  setLabel(finish, stepOne ? 'Tiếp theo' : busy === 'preview' ? 'Đang gửi yêu cầu…' : hasQueueFiles && tool === 'lookup' ? 'Tra cứu cả hàng đợi' : 'Xem trước');
}
function updateWorkplaces() {
  const values = snapshot?.workplaces ?? [];
  const list = JSON.stringify(values);
  if (list === renderedWorkplaces) return;
  renderedWorkplaces = list;
  setOptions(workplace, [['', 'Giữ nguyên'], ...values.map(point => [String(point.id), point.name] as const)]);
  workplace.value = forms[tool].workplace;
}
function changeTool(next: Tool, focus = false) {
  const wasHistory = historyOpen;
  const wasIntake = intakeOpen;
  intakeOpen = false;
  if (wasHistory) clearHistory();
  if (wasHistory || wasIntake) main.scrollTop = 0;
  if (next !== tool || wasHistory || wasIntake) {
    tool = next;
    renderedJobId = '';
    loadingVisible = false;
    window.clearTimeout(loadingTimer);
    loadingTimer = undefined;
    alertAt('work');
    bindForm();
    render();
  }
  if (focus) dom(`tab-${tool}`).focus();
}
for (const id of toolIds) dom(`tab-${id}`).addEventListener('click', () => changeTool(id));
function changeTab(next: Tool | 'intake', focus = false) {
  if (next !== 'intake') { changeTool(next, focus); return; }
  if (historyOpen) clearHistory();
  intakeOpen = true;
  main.scrollTop = 0;
  render();
  if (focus) dom('tab-intake').focus();
}
dom('tab-intake').addEventListener('click', () => changeTab('intake'));
dom('tabs').addEventListener('keydown', event => {
  const position = tabs.indexOf(intakeOpen ? 'intake' : tool);
  const next = event.key === 'ArrowLeft' ? (position + tabs.length - 1) % tabs.length : event.key === 'ArrowRight' ? (position + 1) % tabs.length : event.key === 'Home' ? 0 : event.key === 'End' ? tabs.length - 1 : -1;
  if (next >= 0) { event.preventDefault(); changeTab(tabs[next], true); }
});

function isoDate(value: string): string | null {
  if (!value.trim()) return '';
  const parts = /^(\d{2})\/(\d{2})\/(\d{4})$/.exec(value.trim());
  if (!parts) return null;
  const [, dd, mm, yyyy] = parts;
  const iso = `${yyyy}-${mm}-${dd}`;
  const parsed = new Date(`${iso}T00:00:00Z`);
  return yyyy !== '0000' && Number.isFinite(parsed.getTime()) && parsed.toISOString().slice(0, 10) === iso ? iso : null;
}
function validateSource(): string {
  const f = forms[tool];
  const from = isoDate(f.from), to = isoDate(f.to);
  if (from === null || to === null) return 'Hãy nhập ngày hợp lệ theo định dạng dd/mm/yyyy.';
  if (Boolean(from) !== Boolean(to) || (tool !== 'lookup' && !from)) return 'Hãy nhập đủ ngày bắt đầu và ngày kết thúc.';
  if (from && to < from) return 'Ngày kết thúc không được trước ngày bắt đầu.';
  if (tool === 'lookup' || tool === 'workplace') {
    if (f.queueFiles?.length && f.list.trim()) return 'Khi chọn nhiều tệp, hãy xóa danh sách CCCD/CMND đã dán.';
    if (!f.file && !f.queueFiles?.length && !f.list.trim()) return 'Hãy nhập định danh hoặc chọn tệp danh sách.';
  } else if (!f.file && !f.queueFiles?.length) return 'Hãy chọn tệp dữ liệu để đối chiếu.';
  return '';
}
function stepTo(value: 1 | 2) {
  forms[tool].step = value;
  updateForm();
  (value === 1 ? dates.from : tool === 'workplace' ? workplace : sample).focus();
}
function previewInput(): PreviewInput {
  const f = forms[tool];
  const input: PreviewInput = {tool, from: isoDate(f.from) ?? '', to: isoDate(f.to) ?? ''};
  if (f.file) input.fileId = f.file.id;
  if ((tool === 'lookup' || tool === 'workplace') && f.list.trim()) input.list = f.list;
  if (tool !== 'workplace') input.sample = f.sample;
  else {
    if (f.workplace) input.workplace = Number(f.workplace);
    if (input.list && f.examMethod) input.examMethod = Number(f.examMethod);
    if (input.list && f.payment) input.payment = Number(f.payment);
    input.all = f.all;
    const a = f.admin;
    if (a && Object.values(a).some(Boolean)) input.adminExtra = {
      ...(a.ward && a.province ? {ward: {provinceId: Number(a.province), wardId: Number(a.ward)}} : {}),
      ...(a.date ? {examDate: a.date} : {}),
      ...(a.subject ? {subject: Number(a.subject)} : {}),
      ...(a.location ? {location: Number(a.location)} : {}),
    };
  }
  if (tool === 'cls') input.refuseBlanks = f.refuseBlanks;
  return input;
}
const preflightPageSize = 6;
let preflightReport: Preflight | undefined;
let preflightPage = 0;
function preflightBadge(severity: 'error' | 'warning', label: string, active = true) {
  const badge = document.createElement('span');
  badge.className = 'preflight-badge';
  if (active) badge.dataset.severity = severity;
  text(badge, label);
  return badge;
}
function drawPreflightPage() {
  if (!preflightReport) return;
  const sampled = preflightReport.issues;
  const from = preflightPage * preflightPageSize;
  const to = Math.min(from + preflightPageSize, sampled.length);
  const region = dom('preflight-issue-region');
  region.hidden = !sampled.length;
  dom('preflight-issues').replaceChildren(...sampled.slice(from, to).map(issue => {
    const row = document.createElement('li');
    const where = issue.source === 'file' ? 'Tệp' : 'Danh sách dán';
    row.append(preflightBadge(issue.severity, issue.severity === 'error' ? 'Lỗi' : 'Lưu ý'), ` ${where}${issue.line != null ? `, dòng ${issue.line}` : ''}: ${issue.message}`);
    return row;
  }));
  region.scrollTop = 0;
  const pages = dom('preflight-pages');
  pages.hidden = sampled.length <= preflightPageSize;
  text(dom('preflight-page-count'), `${number.format(from + 1)}–${number.format(to)} / ${number.format(sampled.length)} thông báo`);
  withButton('preflight-prev', false, from === 0);
  withButton('preflight-next', false, to === sampled.length);
}
function showPreflight(report: Preflight, next?: () => void) {
  preflightReport = report;
  preflightPage = 0;
  drawPreflightPage();
  const more = dom('preflight-more');
  more.hidden = !report.issuesTruncated;
  text(more, `Chỉ có chi tiết cho ${number.format(report.issues.length)} thông báo. Tổng số ở trên vẫn tính cả các thông báo không hiển thị.`);
  const counts = `${number.format(report.validRows)}/${number.format(report.totalRows)} dòng hợp lệ`;
  dom('preflight-summary').replaceChildren(
    counts, ' · ', preflightBadge('error', `${number.format(report.errorCount)} lỗi`, report.errorCount > 0),
    ' · ', preflightBadge('warning', `${number.format(report.warningCount)} lưu ý`, report.warningCount > 0),
    report.skippedRows ? ` · ${number.format(report.skippedRows)} dòng ${tool === 'workplace' ? 'được bỏ qua' : 'trùng được bỏ qua'}` : '',
  );
  continueAfterCheck = report.valid ? next : undefined;
  withButton('preflight-continue', !continueAfterCheck);
  if (!preflightDialog.open) preflightDialog.showModal();
}
function changePreflightPage(delta: number) {
  if (!preflightReport) return;
  const max = Math.max(0, Math.ceil(preflightReport.issues.length / preflightPageSize) - 1);
  const next = Math.min(max, Math.max(0, preflightPage + delta));
  if (next === preflightPage) return;
  preflightPage = next;
  drawPreflightPage();
  if (next === 0) dom('preflight-next').focus();
  else if (next === max) dom('preflight-prev').focus();
}
dom('preflight-prev').addEventListener('click', () => changePreflightPage(-1));
dom('preflight-next').addEventListener('click', () => changePreflightPage(1));
dom('preflight-close').addEventListener('click', () => preflightDialog.close());
preflightDialog.addEventListener('close', () => {
  if (!preflightDialog.open) { continueAfterCheck = undefined; preflightReport = undefined; }
});
dom('preflight-continue').addEventListener('click', () => {
  const next = continueAfterCheck;
  continueAfterCheck = undefined;
  preflightDialog.close();
  next?.();
});
dom('check-source').addEventListener('click', () => {
  const input = previewInput();
  if (!input.fileId && !input.list) return;
  void perform('preflight', () => api.checkSource(input), report => {
    if (tool === input.tool && visibleView === 'work' && !historyOpen) showPreflight(report);
  });
});
function checkWorkLicense() {
  if (licenseAllowsRemote()) return true;
  alertAt('work', 'Cần giấy phép còn hiệu lực. Hãy mở Giấy phép trên thanh công cụ để kiểm tra.');
  return false;
}
function submitPreview(input: PreviewInput) {
  if (!checkWorkLicense()) return;
  const sourceTool = input.tool;
  void perform('preview', () => api.preview(input), () => {
    forms[sourceTool].page = 0;
    forms[sourceTool].filter = '';
    if (tool === sourceTool) filter.value = '';
  });
}
dom<HTMLFormElement>('request-form').addEventListener('submit', event => {
  event.preventDefault();
  if (busy) return;
  const f = forms[tool];
  const problem = validateSource();
  if (problem) { alertAt('work', problem); if (f.step !== 1) stepTo(1); return; }
  alertAt('work');
  if (f.step === 1) { stepTo(2); return; }
  if (!checkWorkLicense()) return;
  if (tool === 'workplace' && f.admin) {
    const {ward, province} = f.admin;
    if ((ward || province) && (!province || !ward || wardLookup?.form !== f || wardLookup.province !== province || !wardLookup.entries.some(item => String(item.id) === ward))) {
      alertAt('work', 'Chọn phường/xã trong danh mục của tỉnh/thành hiện tại, hoặc bỏ lựa chọn tỉnh/thành nếu không đổi phường/xã.');
      (adminFields.ward.disabled ? adminFields.province : adminFields.ward).focus();
      return;
    }
  }
  if (snapshot?.fileQueue?.tool === tool) return;
  if (f.queueFiles?.length) {
    if (snapshot?.fileQueue) { alertAt('work', 'Hãy đóng hàng đợi ở công cụ đang sử dụng trước.'); return; }
    const input = previewInput();
    const fileIds = f.queueFiles.map(file => file.id);
    const go = () => {
      if (tool === input.tool && !historyOpen && !intakeOpen && checkWorkLicense()) {
        void perform('preview', () => api.previewFileQueue({input, fileIds}));
      }
    };
    if (snapshot?.jobs[tool]?.phase === 'review') {
      ask('Thay bản xem trước?', 'Hàng đợi sẽ thay thế bản xem trước hiện tại và các lựa chọn phiếu chưa ghi.', 'Tạo hàng đợi', 'Giữ bản xem trước', go, true);
    } else go();
    return;
  }
  if (tool === 'workplace' && !f.file && !f.workplace && !f.examMethod && !f.payment && !Object.values(f.admin ?? {}).some(Boolean)) {
    alertAt('work', 'Hãy chọn ít nhất một trường cần cập nhật cho danh sách CCCD/CMND đã dán.');
    workplace.focus();
    return;
  }
  const input = previewInput();
  const next = () => {
    if (tool !== input.tool || visibleView !== 'work' || historyOpen) return;
    const current = snapshot?.jobs[tool];
    if (snapshot?.drafts[tool] || current?.phase === 'preparing' || current?.phase === 'running') return;
    if (current?.phase === 'review') {
      ask('Thay bản xem trước?', 'Yêu cầu mới sẽ thay thế bản xem trước hiện tại và các lựa chọn phiếu chưa ghi.', 'Tạo yêu cầu mới', 'Giữ bản xem trước', () => submitPreview(input), true);
    } else submitPreview(input);
  };
  void perform('preflight', () => api.checkSource(input), report => {
    if (tool !== input.tool || visibleView !== 'work' || historyOpen) return;
    if (report.valid && !report.warningCount) queueMicrotask(next);
    else showPreflight(report, next);
  });
});
dom('previous').addEventListener('click', () => { alertAt('work'); stepTo(1); });
for (const key of dateKeys) {
  const field = dates[key];
  const picker = dom<HTMLButtonElement>(`${key}-picker`);
  const calendar = dom<HTMLInputElement>(`${key}-calendar`);
  field.addEventListener('input', () => { forms[tool][key] = field.value; });
  picker.addEventListener('click', () => {
    calendar.value = isoDate(field.value) ?? '';
    calendar.min = key === 'to' ? isoDate(dates.from.value) || '0001-01-01' : '0001-01-01';
    calendar.max = key === 'from' ? isoDate(dates.to.value) || '9999-12-31' : '9999-12-31';
    try { calendar.showPicker(); } catch { field.focus(); }
  });
  calendar.addEventListener('change', () => {
    const [year, month, day] = calendar.value.split('-');
    const formatted = day && month && year ? `${day}/${month}/${year}` : '';
    forms[tool][key] = field.value = formatted;
    field.focus();
  });
}
identityList.addEventListener('input', () => { forms[tool].list = identityList.value; updateForm(); });
sample.addEventListener('change', () => { forms[tool].sample = sample.value; });
workplace.addEventListener('change', () => { forms[tool].workplace = workplace.value; });
examMethod.addEventListener('change', () => { forms[tool].examMethod = examMethod.value; });
payment.addEventListener('change', () => { forms[tool].payment = payment.value; updateForm(); });
all.addEventListener('change', () => { forms[tool].all = all.checked; });
refusal.addEventListener('change', () => { forms[tool].refuseBlanks = refusal.checked; });
dom('pick-file').addEventListener('click', () => {
  const selected = forms[tool];
  void perform('pick', () => api.pickFile(), file => { if (file) { selected.file = file; delete selected.queueFiles; } });
});
dom('pick-batch-files').addEventListener('click', () => {
  if (snapshot?.fileQueue) return;
  const selected = forms[tool];
  void perform('pick', () => api.pickBatchFiles(), files => { if (files?.length) { selected.queueFiles = files; delete selected.file; } });
});
dom('remove-file').addEventListener('click', () => { delete forms[tool].file; delete forms[tool].queueFiles; updateForm(); dom('pick-file').focus(); });
dom('download-template').addEventListener('click', () => {
  const target = tool;
  void perform('template', () => api.downloadTemplate({tool: target}), saved => {
    if (saved && tool === target) alertAt('work', 'Đã lưu tệp mẫu Excel.', false);
  });
});
function restoreDraft(key: Tool, jobId?: string) {
  const draft = snapshot?.drafts[key];
  if (!draft) { alertAt('work', 'Lô này không còn phần việc để tiếp tục.'); return; }
  const target = {tool: key, ...(jobId ? {jobId} : {})};
  void perform('restore', async () => {
    if (!draft.requiresFile) return api.restore(target);
    const picked = await api.pickFile();
    if (!picked.ok) return picked;
    if (picked.value) return api.restore({...target, fileId: picked.value.id});
    return {ok: true, value: undefined};
  });
}
dom('restore').addEventListener('click', () => restoreDraft(tool));
dom('discard').addEventListener('click', () => {
  const target = tool;
  ask('Bỏ bản lưu?', 'Bạn sẽ không thể tiếp tục công việc từ bản lưu này. Những thay đổi đã ghi vào Medinet không bị hoàn tác.', 'Bỏ bản lưu', 'Giữ bản lưu', () => { void perform('discard', () => api.discard({tool: target})); }, true);
});

dom('author-link').addEventListener('click', async () => {
  const result = await api.openAuthor();
  if (!result.ok) alertAt(visibleView === 'work' ? 'work' : 'login', 'Không mở được trang GitHub của tác giả.');
});

const updateDialog = dom<HTMLDialogElement>('update-dialog');
const updateOpen = dom<HTMLButtonElement>('update-open');
const updateStatus = dom('update-status');
let updateInfo: Awaited<ReturnType<typeof api.checkUpdate>> | undefined;
let checkingUpdate = false;
let installingUpdate = false;
let updatePhase: 'downloading' | 'installing' | null = null;
let updateFailure = '';
const updateProgress = dom<HTMLProgressElement>('update-progress');
const unsubscribeUpdate = api.onUpdateProgress?.(value => {
  if (!installingUpdate) return;
  updatePhase = value.phase;
  if (value.phase === 'downloading' && Number.isFinite(value.total) && Number.isFinite(value.received)
    && (value.total ?? 0) > 0 && (value.received ?? -1) >= 0 && value.received! <= value.total!) {
    updateProgress.max = value.total!;
    updateProgress.value = value.received!;
  } else updateProgress.removeAttribute('value');
  drawUpdate();
});
if (unsubscribeUpdate) window.addEventListener('pagehide', unsubscribeUpdate, {once: true});
function drawUpdate() {
  const data = updateInfo?.ok ? updateInfo.value : undefined;
  const newest = data?.update;
  dom('update-badge').hidden = !newest;
  dom('update-body').setAttribute('aria-busy', String(checkingUpdate || installingUpdate));
  dom('update-installed').hidden = !data;
  text(dom('update-installed'), data ? `Phiên bản đang dùng: ${data.currentVersion}` : '');
  dom('update-notes').hidden = !newest;
  dom('update-manual').hidden = !newest || Boolean(data?.installable);
  dom('update-install-hint').hidden = !newest || !data?.installable;
  text(dom('update-notes'), newest?.notes.replace(/^#{1,6}\s+/gm, '').replace(/^[-*]\s+/gm, '• ') || (newest ? 'Không có ghi chú cho bản này.' : ''));
  withButton('update-retry', Boolean(data?.manualOnly), checkingUpdate || installingUpdate);
  withButton('update-release', !newest || Boolean(data?.installable), checkingUpdate || installingUpdate);
  withButton('update-install', !newest || !data?.installable, checkingUpdate || installingUpdate);
  withButton('update-close', false, installingUpdate);
  updateProgress.hidden = !installingUpdate || updatePhase !== 'downloading';
  text(updateStatus, data?.manualOnly ? 'Bản thử nghiệm riêng. Hãy nhận bộ cài mới trực tiếp từ người quản lý thử nghiệm.' : installingUpdate ? (updatePhase === 'installing' ? 'Phiên bản đã xác minh. Đang chuyển sang bộ cài…' : 'Đang tải và xác minh bản cập nhật…') : updateFailure || (checkingUpdate ? 'Đang kiểm tra…' : newest ? `Có bản mới: MedCat ${newest.version}` : data ? 'Bạn đang dùng phiên bản mới nhất.' : updateInfo ? 'Không kiểm tra được bản mới. Bạn có thể thử lại.' : 'Chưa kiểm tra bản cập nhật.'));
}
async function checkForUpdate() {
  if (checkingUpdate || installingUpdate || (updateInfo?.ok && updateInfo.value.manualOnly) || typeof api?.checkUpdate !== 'function') return;
  checkingUpdate = true;
  updateFailure = '';
  drawUpdate();
  try {
    const result = await api.checkUpdate();
    if (result.ok || !updateInfo?.ok || !updateInfo.value.update) updateInfo = result;
  } catch {
    updateInfo ??= {ok: false, error: {code: 'app-error', message: ''}};
  } finally { checkingUpdate = false; drawUpdate(); }
}
updateOpen.addEventListener('click', () => {
  if (!updateDialog.open) updateDialog.showModal();
  if (!updateInfo) void checkForUpdate();
});
dom('update-retry').addEventListener('click', () => { void checkForUpdate(); });
dom('update-close').addEventListener('click', () => updateDialog.close());
updateDialog.addEventListener('cancel', event => { if (installingUpdate) event.preventDefault(); });
updateDialog.addEventListener('close', () => updateOpen.focus());
dom('update-install').addEventListener('click', async () => {
  const data = updateInfo?.ok ? updateInfo.value : undefined;
  if (checkingUpdate || installingUpdate || !data?.installable || !data.update) return;
  installingUpdate = true;
  updateFailure = '';
  updatePhase = 'downloading';
  updateProgress.removeAttribute('value');
  drawUpdate();
  try {
    const result = await api.installUpdate({version: data.update.version});
    if (result.ok && result.value) {
      updatePhase = 'installing';
      drawUpdate();
      return;
    }
    if (!result.ok && result.error.code === 'busy') updateFailure = 'Còn lô đang chạy. Hãy đợi hoàn tất hoặc dừng và lưu tiến độ rồi thử lại.';
    else if (!result.ok && result.error.code === 'update-changed') {
      updateInfo = undefined;
      updateFailure = 'Thông tin bản phát hành đã thay đổi. Hãy bấm Kiểm tra cập nhật rồi thử lại.';
    } else updateFailure = 'Không thể tải, xác minh hoặc mở bộ cài. Hãy thử lại sau.';
  } catch {
    updateFailure = 'Không thể cập nhật. Hãy thử kiểm tra lại sau.';
  }
  installingUpdate = false;
  updatePhase = null;
  drawUpdate();
});
dom('update-release').addEventListener('click', async () => {
  const release = updateInfo?.ok && updateInfo.value.update;
  if (!release) return;
  const result = await api.openUpdate({version: release.version});
  if (!result.ok) text(updateStatus, 'Không mở được trình duyệt. Hãy thử kiểm tra cập nhật lại.');
});
const firstUpdateCheck = window.setTimeout(checkForUpdate, 1_500);
const updateTimer = window.setInterval(checkForUpdate, 30 * 60_000);
window.addEventListener('pagehide', () => { window.clearTimeout(firstUpdateCheck); window.clearInterval(updateTimer); }, { once: true });

const coffeeDialog = dom<HTMLDialogElement>('coffee-dialog');
const coffeeOpen = dom<HTMLButtonElement>('coffee-open');
coffeeOpen.addEventListener('click', () => { if (!coffeeDialog.open) coffeeDialog.showModal(); });
dom('coffee-close').addEventListener('click', () => coffeeDialog.close());
coffeeDialog.addEventListener('close', () => coffeeOpen.focus());

const policyDialog = dom<HTMLDialogElement>('policy-dialog');
const policyOpen = dom<HTMLButtonElement>('policy-open');
policyOpen.addEventListener('click', () => { if (!policyDialog.open) policyDialog.showModal(); });
dom('policy-close').addEventListener('click', () => policyDialog.close());
policyDialog.addEventListener('close', () => { if (!dom('login-view').hidden) policyOpen.focus(); });
const policyAccepted = dom<HTMLInputElement>('policy-accepted');
const rememberLogin = dom<HTMLInputElement>('remember-login');
rememberLogin.checked = false;
policyAccepted.addEventListener('change', render);
dom<HTMLFormElement>('login-form').addEventListener('submit', event => {
  event.preventDefault();
  if (busy || restoringSession || !snapshot) return;
  const username = dom<HTMLInputElement>('username').value.trim();
  const password = passwordField.value;
  if (!username || !password) { alertAt('login', 'Nhập tên đăng nhập và mật khẩu để tiếp tục.'); return; }
  if (!policyAccepted.checked) { alertAt('login', 'Hãy đọc và xác nhận chính sách trước khi đăng nhập.'); policyAccepted.focus(); return; }
  const remember = rememberLogin.checked;
  void perform('login', () => api.login({username, password, policyAccepted: true, remember}));
  passwordField.value = '';
});
dom('signout').addEventListener('click', () => {
  const active = Object.values(snapshot?.jobs ?? {}).find(job => job?.phase === 'running' || job?.phase === 'preparing');
  if (active) {
    alertAt('work', `Hãy dừng công việc trong mục ${tools[active.tool].title} và đợi xử lý xong trước khi đăng xuất.`);
    return;
  }
  ask('Đăng xuất khỏi Medinet?', 'Phiên hiện tại sẽ kết thúc. Hãy đăng nhập lại để tiếp tục xử lý hồ sơ.', 'Đăng xuất', 'Ở lại', () => {
    void perform('logout', () => api.logout(), () => { dom<HTMLInputElement>('username').value = ''; });
  });
});

function reconcileRow(jobId: string, rowId: string, choice: 'done' | 'skipped') {
  const done = choice === 'done';
  ask(done ? 'Xác nhận dòng đã ghi?' : 'Bỏ qua dòng này?', done ? 'Chỉ xác nhận nếu bạn đã mở đúng hồ sơ trên Medinet và kiểm tra rằng thay đổi đã được ghi.' : 'Chỉ bỏ qua sau khi đã kiểm tra trực tiếp hồ sơ. Thao tác này không ghi lại hoặc hoàn tác thay đổi trên Medinet.', done ? 'Đã kiểm tra và đã ghi' : 'Bỏ qua dòng', 'Quay lại kiểm tra', () => { void perform('reconcile', () => api.reconcile({jobId, rowId, outcome: choice})); }, !done);
}
function emptyResults(title: string, detail: string, tone = '') {
  const empty = dom('empty-results');
  empty.dataset.tone = tone;
  text(dom('empty-title'), title);
  text(dom('empty-detail'), detail);
  empty.hidden = false;
  dom('result-table').hidden = true;
  dom('pagination').hidden = true;
  resultBody.replaceChildren();
}
function skeletalResults() {
  dom('empty-results').hidden = true;
  dom('result-table').hidden = false;
  dom('pagination').hidden = true;
  if (resultBody.firstElementChild?.classList.contains('skeleton-row')) return;
  const fragment = document.createDocumentFragment();
  for (let i = 0; i < 4; i++) {
    const row = document.createElement('tr');
    row.className = 'skeleton-row';
    row.setAttribute('aria-hidden', 'true');
    for (let col = 0; col < 4; col++) {
      const cell = row.insertCell();
      const bar = document.createElement('span');
      bar.className = 'skeleton';
      cell.append(bar);
    }
    fragment.append(row);
  }
  resultBody.replaceChildren(fragment);
}
function selectedComparison(row: RowView) {
  const choice = row.choice ?? (row.state !== 'choose' && row.candidates.length === 1 ? row.candidates[0].id : undefined);
  if (!choice) return undefined;
  const comparison = row.comparisons?.find(item => item.candidateId === choice);
  return comparison?.changes.length ? comparison : undefined;
}
function showComparison(id: string, rowId: string) {
  const job = snapshot?.jobs[tool];
  const row = job?.id === id ? job.rows.find(candidate => candidate.id === rowId) : undefined;
  if (!row || busy || compareDialog.open) return;
  const comparison = selectedComparison(row);
  if (!comparison) return;
  text(dom('compare-target'), row.candidates.find(candidate => candidate.id === comparison.candidateId)?.label ?? 'Phiếu đã chọn');
  const table = dom<HTMLTableSectionElement>('compare-rows');
  table.replaceChildren();
  for (const change of comparison.changes) {
    const tr = table.insertRow();
    const label = document.createElement('th');
    label.scope = 'row'; text(label, change.field); tr.append(label);
    text(tr.insertCell(), change.before == null ? 'Chưa xác minh' : change.before || 'Đang trống');
    text(tr.insertCell(), change.after == null ? 'Xóa giá trị' : change.after || 'Để trống');
  }
  compareDialog.showModal();
}
dom('compare-close').addEventListener('click', () => compareDialog.close());
compareDialog.addEventListener('close', () => { if (!compareDialog.open) dom('compare-rows').replaceChildren(); });
const lookupDialog = dom<HTMLDialogElement>('lookup-details-dialog');
const lookupRows = dom<HTMLTableSectionElement>('lookup-details-rows');
let lookupRequest = 0;
let lookupSkeleton: number | undefined;
let lookupOpener: HTMLButtonElement | null = null;
function resetLookupDetails() {
  lookupRequest++;
  window.clearTimeout(lookupSkeleton);
  lookupSkeleton = undefined;
  dom('lookup-details-content').setAttribute('aria-busy', 'false');
  lookupRows.replaceChildren();
  text(dom('lookup-details-record'), '');
  for (const id of ['lookup-details-status', 'lookup-details-notice']) {
    const element = dom(id);
    element.hidden = true;
    text(element, '');
  }
  dom('lookup-details-table').hidden = true;
}
function closeLookupDetails(restoreFocus = true) {
  const opener = lookupOpener;
  lookupOpener = null;
  resetLookupDetails();
  if (!lookupDialog.open) return;
  lookupDialog.close();
  if (restoreFocus) {
    if (opener?.isConnected && !opener.hidden) opener.focus();
    else dom(historyOpen ? 'history-refresh' : 'tab-lookup').focus();
  }
}
dom('lookup-details-close').addEventListener('click', () => closeLookupDetails());
lookupDialog.addEventListener('cancel', event => { event.preventDefault(); closeLookupDetails(); });
lookupDialog.addEventListener('close', () => { if (!lookupDialog.open && lookupOpener) closeLookupDetails(false); });
function lookupStatus(message: string) {
  const status = dom('lookup-details-status');
  text(status, message);
  status.hidden = !message;
}
async function showLookupDetails(jobId: string, row: RowView, opener: HTMLButtonElement) {
  if (!row.hasLookupDetails || lookupDialog.open) return;
  resetLookupDetails();
  const request = lookupRequest;
  lookupOpener = opener;
  text(dom('lookup-details-record'), [row.label, row.detail].filter(Boolean).join(' · '));
  const content = dom('lookup-details-content');
  const table = dom('lookup-details-table');
  content.setAttribute('aria-busy', 'true');
  lookupStatus('Đang tải chi tiết…');
  lookupDialog.showModal();
  lookupSkeleton = window.setTimeout(() => {
    if (request !== lookupRequest || !lookupDialog.open) return;
    for (let index = 0; index < 3; index++) {
      const line = lookupRows.insertRow();
      line.className = 'skeleton-row';
      line.setAttribute('aria-hidden', 'true');
      for (let column = 0; column < 2; column++) {
        const bar = document.createElement('span');
        bar.className = 'skeleton';
        line.insertCell().append(bar);
      }
    }
    table.hidden = false;
  }, 200);
  const current = () => request === lookupRequest && lookupDialog.open;
  try {
    const result = await api.lookupDetails({jobId, rowId: row.id});
    if (!current()) return;
    lookupRows.replaceChildren();
    table.hidden = true;
    if (!result.ok) {
      lookupStatus('Không tải được chi tiết. Hãy đóng cửa sổ và thử lại.');
      return;
    }
    const entries = Object.entries(result.value.fields);
    for (const [key, value] of entries) {
      const line = lookupRows.insertRow();
      const label = document.createElement('th');
      label.scope = 'row';
      text(label, key);
      line.append(label);
      // Native returns an empty string for a null field. Leave that value cell empty.
      text(line.insertCell(), value);
    }
    table.hidden = !entries.length;
    lookupStatus(entries.length ? `${number.format(entries.length)} trường dữ liệu` : 'Không có trường dữ liệu để hiển thị.');
    if (result.value.omittedFields > 0) {
      const notice = dom('lookup-details-notice');
      text(notice, `Không hiển thị ${number.format(result.value.omittedFields)} trường vượt giới hạn dữ liệu.`);
      notice.hidden = false;
    }
  } catch {
    if (!current()) return;
    lookupRows.replaceChildren();
    table.hidden = true;
    lookupStatus('Không tải được chi tiết. Hãy đóng cửa sổ và thử lại.');
  } finally {
    if (current()) {
      window.clearTimeout(lookupSkeleton);
      lookupSkeleton = undefined;
      content.setAttribute('aria-busy', 'false');
    }
  }
}
function makeLookupButton(getRow: () => RowView | undefined, jobId: string): HTMLButtonElement {
  const button = makeButton('btn btn--ghost row-lookup-details', 'info', 'Chi tiết');
  button.setAttribute('aria-haspopup', 'dialog');
  button.setAttribute('aria-controls', 'lookup-details-dialog');
  button.addEventListener('click', () => {
    const item = getRow();
    if (item) void showLookupDetails(jobId, item, button);
  });
  return button;
}
const adminDialog = dom<HTMLDialogElement>('admin-details-dialog');
const adminTable = dom<HTMLTableElement>('admin-details-table');
const adminContent = dom('admin-details-content');
let adminRequest = 0;
let adminSkeleton: number | undefined;
let activeAdmin: { request: AdminDetailsInput; account: string; opener: HTMLButtonElement } | undefined;

function administrativeCandidate(job: JobView, row: RowView) {
  if (job.tool !== 'workplace' || job.phase !== 'review' || row.state !== 'ready') return undefined;
  if (row.choice) return row.candidates.find(candidate => candidate.id === row.choice);
  return row.candidates.length === 1 ? row.candidates[0] : undefined;
}
function administrativeAccount() {
  if (tool !== 'workplace' || historyOpen || intakeOpen || busy || !licenseAllowsRemote() || typeof api?.adminDetails !== 'function') return undefined;
  const session = snapshot?.session;
  if (!session?.account || (session.state !== 'active' && session.state !== 'refreshing')) return undefined;
  if (Object.values(snapshot?.jobs ?? {}).some(job => job?.phase === 'preparing' || job?.phase === 'running')) return undefined;
  return session.account;
}
function currentAdminTarget(jobId: string, rowId: string) {
  const account = administrativeAccount();
  if (!account) return undefined;
  const job = snapshot?.jobs.workplace;
  if (!job || job.id !== jobId) return undefined;
  const row = job.rows.find(item => item.id === rowId);
  const candidate = row && administrativeCandidate(job, row);
  if (candidate) return {candidate, account};
}
function syncAdminDetails() {
  if (!activeAdmin) return;
  const {request, account} = activeAdmin;
  const target = currentAdminTarget(request.jobId, request.rowId);
  if (target?.account !== account || target.candidate.id !== request.candidateId) closeAdminDetails(false);
}
function adminStatus(message: string) {
  const status = dom('admin-details-status');
  text(status, message);
  status.hidden = !message;
}
function clearAdminRows() {
  clearAdminFields(adminTable);
}
function closeAdminDetails(restoreFocus = true) {
  const opener = activeAdmin?.opener;
  activeAdmin = undefined;
  adminRequest++;
  window.clearTimeout(adminSkeleton);
  adminSkeleton = undefined;
  adminContent.setAttribute('aria-busy', 'false');
  text(dom('admin-details-record'), '');
  adminStatus('');
  clearAdminRows();
  if (!adminDialog.open) return;
  adminDialog.close();
  if (restoreFocus) {
    if (opener?.isConnected && !opener.hidden && !opener.disabled) opener.focus();
    else if (!historyOpen && !intakeOpen && tool === 'workplace') dom('tab-workplace').focus();
  }
}

dom('admin-details-close').addEventListener('click', () => closeAdminDetails());
adminDialog.addEventListener('cancel', event => { event.preventDefault(); closeAdminDetails(); });
adminDialog.addEventListener('close', () => { if (!adminDialog.open && activeAdmin) closeAdminDetails(false); });
window.addEventListener('pagehide', () => closeAdminDetails(false), {once: true});

async function showAdminDetails(jobId: string, rowId: string, opener: HTMLButtonElement) {
  if (adminDialog.open || lookupDialog.open || compareDialog.open) return;
  const target = currentAdminTarget(jobId, rowId);
  if (!target) return;
  closeAdminDetails(false);
  const request = {jobId, rowId, candidateId: target.candidate.id};
  const requestId = adminRequest;
  activeAdmin = {request, account: target.account, opener};
  text(dom('admin-details-record'), target.candidate.label);
  adminContent.setAttribute('aria-busy', 'true');
  adminStatus('Đang đọc thông tin hành chính…');
  adminDialog.showModal();
  const current = () => {
    syncAdminDetails();
    return requestId === adminRequest && adminDialog.open;
  };
  adminSkeleton = window.setTimeout(() => {
    if (!current()) return;
    const placeholder = adminTable.createTBody();
    for (let index = 0; index < 4; index++) {
      const line = placeholder.insertRow();
      line.className = 'skeleton-row';
      line.setAttribute('aria-hidden', 'true');
      for (let column = 0; column < 2; column++) {
        const bar = document.createElement('span');
        bar.className = 'skeleton';
        line.insertCell().append(bar);
      }
    }
    adminTable.hidden = false;
  }, 200);
  try {
    const result = await api.adminDetails(request);
    if (!current()) return;
    clearAdminRows();
    if (!result.ok) {
      adminStatus(result.error.code === 'snapshot-limit'
        ? 'Đã đủ 5.000 bản lưu trên máy. Vào Lịch sử chạy → Đối chiếu hành chính và xóa bản không còn cần trước khi xem lại phiếu.'
        : 'Không đọc được thông tin hành chính. Hãy đóng cửa sổ và thử lại.');
      return;
    }
    const hasFields = renderAdminFields(adminTable, result.value.groups);
    const saved = result.value.savedAt ? `Đã lưu lúc ${adminSavedTime(result.value.savedAt)} · Lịch sử chạy → Đối chiếu hành chính.` : '';
    adminStatus([saved, hasFields ? '' : 'Không có trường thông tin hành chính để hiển thị.'].filter(Boolean).join(' '));
  } catch {
    if (!current()) return;
    clearAdminRows();
    adminStatus('Không đọc được thông tin hành chính. Hãy đóng cửa sổ và thử lại.');
  } finally {
    if (current()) {
      window.clearTimeout(adminSkeleton);
      adminSkeleton = undefined;
      adminContent.setAttribute('aria-busy', 'false');
    }
  }
}

function makeRow(job: JobView, row: RowView): HTMLTableRowElement {
  const item = document.createElement('tr');
  item.dataset.rowId = row.id;
  for (let i = 0; i < 4; i++) item.insertCell();
  item.cells[1].append(document.createElement('span'), document.createElement('small'));
  const status = document.createElement('span');
  status.className = 'row-status';
  const explain = document.createElement('small');
  const duplicate = document.createElement('small');
  duplicate.className = 'row-duplicate';
  item.cells[2].append(status, explain, duplicate);
  const select = document.createElement('select');
  select.className = 'input row-choice';
  select.addEventListener('change', () => {
    if (busy || !select.value) return;
    const candidateId = select.value;
    pendingChoice = row.id;
    void perform('choose', () => api.choose({jobId: job.id, rowId: row.id, candidateId}));
  });
  const edit = document.createElement('div');
  edit.className = 'actions row-actions row-edit-actions';
  const skip = makeButton('btn btn--ghost btn--risk row-skip', 'skip-forward', 'Bỏ qua');
  skip.addEventListener('click', () => {
    if (busy) return;
    void perform('skip-row', () => api.skipRow({jobId: job.id, rowId: row.id}));
  });
  const restore = makeButton('btn btn--ghost row-restore', 'rotate-ccw', 'Khôi phục');
  restore.addEventListener('click', () => {
    if (busy) return;
    void perform('restore-row', () => api.restoreRow({jobId: job.id, rowId: row.id}));
  });
  edit.append(skip, restore);
  const decisions = document.createElement('div');
  decisions.className = 'actions row-actions';
  for (const [outcome, iconName, label] of [['done', 'check', 'Đã ghi'], ['skipped', 'skip-forward', 'Bỏ qua']] as const) {
    const button = makeButton('btn btn--outline', iconName, label);
    button.addEventListener('click', () => reconcileRow(job.id, row.id, outcome));
    decisions.append(button);
  }
  const compare = makeButton('btn btn--ghost row-compare', 'git-compare', 'So sánh');
  compare.setAttribute('aria-haspopup', 'dialog');
  compare.addEventListener('click', () => showComparison(job.id, row.id));
  item.cells[3].append(select, compare);
  if (job.tool === 'lookup') item.cells[3].append(makeLookupButton(() => {
    const active = snapshot?.jobs.lookup;
    return active?.id === job.id ? active.rows.find(candidate => candidate.id === row.id) : undefined;
  }, job.id));
  if (job.tool === 'workplace') {
    const admin = makeButton('btn btn--ghost row-admin-details', 'building-2', 'Hành chính');
    admin.setAttribute('aria-haspopup', 'dialog');
    admin.setAttribute('aria-controls', 'admin-details-dialog');
    admin.addEventListener('click', () => void showAdminDetails(job.id, row.id, admin));
    item.cells[3].append(admin);
  }
  item.cells[3].append(edit, decisions);
  return item;
}
function updateRow(item: HTMLTableRowElement, job: JobView, row: RowView) {
  const [label, detail, status, action] = item.cells;
  text(label, row.label || '—');
  text(detail.firstElementChild as HTMLElement, row.detail || '—');
  const target = row.candidates.find(candidate => candidate.id === row.choice) ?? (row.state !== 'choose' && row.candidates.length === 1 ? row.candidates[0] : undefined);
  const targetDetail = detail.lastElementChild as HTMLElement;
  text(targetDetail, target ? `Phiếu đối chiếu: ${target.label}` : '');
  targetDetail.hidden = !target;
  const kind = status.firstElementChild as HTMLElement;
  kind.dataset.state = row.state;
  text(kind, row.state === 'ready' && row.choice ? 'Đã chọn phiếu' : job.tool === 'lookup' && row.state === 'done' ? row.message || 'Đã tra cứu' : rowLabels[row.state]);
  const explanation = status.querySelector<HTMLElement>('small:not(.row-duplicate)')!;
  text(explanation, (job.tool === 'lookup' && row.state === 'done') || (row.state === 'ready' && target) ? '' : row.message);
  explanation.hidden = !explanation.textContent || explanation.textContent === kind.textContent;
  const duplicate = status.querySelector<HTMLElement>('.row-duplicate')!;
  const duplicateText = row.duplicateWith?.length ? `Cùng phiếu với ${row.duplicateWith.join('; ')}` : '';
  text(duplicate, duplicateText);
  duplicate.hidden = !duplicateText;
  action.closest('tr')?.toggleAttribute('data-duplicate', Boolean(duplicateText));
  const select = action.firstElementChild as HTMLSelectElement;
  const choicesCurrent = row.candidates.length && (row.state === 'choose' || Boolean(row.choice));
  select.hidden = !choicesCurrent;
  select.disabled = Boolean(busy && pendingChoice !== row.id) || !['review', 'paused'].includes(job.phase) || !['choose', 'ready'].includes(row.state);
  select.setAttribute('aria-busy', String(pendingChoice === row.id));
  if (choicesCurrent) {
    select.setAttribute('aria-label', `Chọn phiếu cho ${row.label}`);
    const options = JSON.stringify(row.candidates);
    if (select.dataset.choices !== options) {
      setOptions(select, [['', 'Chọn đúng phiếu…'], ...row.candidates.map(choice => [choice.id, choice.label] as const)]);
      select.options[0].disabled = true;
      select.dataset.choices = options;
    }
    if (pendingChoice !== row.id) select.value = row.choice ?? '';
  }
  const compare = action.querySelector<HTMLButtonElement>('.row-compare')!;
  compare.hidden = !['review', 'paused'].includes(job.phase) || !['choose', 'ready'].includes(row.state) || !selectedComparison(row);
  compare.disabled = Boolean(busy);
  compare.setAttribute('aria-label', `So sánh trước và sau: ${row.label}`);
  const lookupButton = action.querySelector<HTMLButtonElement>('.row-lookup-details');
  if (lookupButton) {
    lookupButton.hidden = !row.hasLookupDetails;
    lookupButton.setAttribute('aria-label', `Chi tiết tra cứu: ${row.label}`);
  }
  const adminButton = action.querySelector<HTMLButtonElement>('.row-admin-details');
  if (adminButton) {
    adminButton.hidden = !administrativeCandidate(job, row);
    adminButton.disabled = !administrativeAccount();
    adminButton.setAttribute('aria-label', `Thông tin hành chính: ${row.label}`);
  }
  const queue = snapshot?.fileQueue?.tool === job.tool ? snapshot.fileQueue : undefined;
  const canSkip = job.tool !== 'lookup' && (queue ? queue.phase === 'review' : ['review', 'paused'].includes(job.phase));
  const canRestore = job.tool !== 'lookup' && (queue ? queue.phase === 'review' : ['review', 'paused', 'finished'].includes(job.phase));
  const skipButton = action.querySelector<HTMLButtonElement>('.row-skip')!;
  skipButton.hidden = !canSkip || !['ready', 'choose'].includes(row.state);
  skipButton.disabled = Boolean(busy);
  skipButton.setAttribute('aria-label', `Bỏ qua dòng này: ${row.label}`);
  const restoreButton = action.querySelector<HTMLButtonElement>('.row-restore')!;
  restoreButton.hidden = !canRestore || row.state !== 'skipped' || !row.candidates.length;
  restoreButton.disabled = Boolean(busy);
  restoreButton.setAttribute('aria-label', `Khôi phục dòng: ${row.label}`);
  const editActions = action.querySelector<HTMLElement>('.row-edit-actions')!;
  editActions.hidden = skipButton.hidden && restoreButton.hidden;
  const decisions = action.lastElementChild as HTMLElement;
  decisions.hidden = row.state !== 'unknown';
  if (!decisions.hidden) for (const button of decisions.querySelectorAll('button')) {
    button.disabled = Boolean(busy);
    button.setAttribute('aria-label', `${button.textContent}: ${row.label}`);
  }
}
function normalize(value: string) {
  return value.toLocaleLowerCase('vi').normalize('NFD').replace(/\p{M}/gu, '').replace(/đ/g, 'd');
}
function showRows(job: JobView) {
  const f = forms[tool];
  const needle = normalize(f.filter.trim());
  const rows = !needle ? job.rows : job.rows.filter(row => normalize([row.label, row.detail, row.message, rowLabels[row.state], ...(row.duplicateWith ?? []), ...row.candidates.map(candidate => candidate.label)].join(' ')).includes(needle));
  if (!rows.length) {
    if (job.phase === 'preparing') {
      if (loadingVisible) skeletalResults();
      else emptyResults('Đang đối chiếu hồ sơ', 'Bạn có thể chờ tại đây hoặc chuyển sang công cụ khác.');
    } else if (needle) emptyResults('Không có dòng phù hợp', 'Thử nhập từ khóa khác hoặc xóa bộ lọc.');
    else if (job.phase === 'failed') emptyResults('Chưa thể đối chiếu hồ sơ', 'Kiểm tra kết nối hoặc phiên đăng nhập để tiếp tục.', 'error');
    else emptyResults('Không có dòng kết quả', 'Kiểm tra lại nguồn dữ liệu và điều kiện đã chọn.');
    return;
  }
  dom('empty-results').hidden = true;
  dom('result-table').hidden = false;
  const pages = Math.ceil(rows.length / pageSize);
  f.page = Math.max(0, Math.min(pages - 1, f.page));
  const first = f.page * pageSize;
  const page = rows.slice(first, first + pageSize);
  const existing = new Map(Array.from(resultBody.rows).map(item => [item.dataset.rowId, item]));
  const retained = new Set<string>();
  for (const [index, row] of page.entries()) {
    retained.add(row.id);
    const item = existing.get(row.id) ?? makeRow(job, row);
    updateRow(item, job, row);
    if (resultBody.rows[index] !== item) resultBody.insertBefore(item, resultBody.rows[index] ?? null);
  }
  for (const [key, stale] of existing) if (!key || !retained.has(key)) stale.remove();
  dom('pagination').hidden = pages <= 1;
  text(dom('page-count'), `${number.format(first + 1)}–${number.format(first + page.length)} / ${number.format(rows.length)} dòng`);
  withButton('page-prev', false, f.page === 0);
  withButton('page-next', false, f.page >= pages - 1);
}
let queueRenderKey = '';
function drawFileQueue() {
  const queue = snapshot?.fileQueue?.tool === tool ? snapshot.fileQueue : undefined;
  const activeId = snapshot?.jobs[tool]?.id;
  const panel = dom('file-queue');
  panel.hidden = !queue;
  const list = dom('file-queue-files');
  if (!queue) { list.replaceChildren(); queueRenderKey = ''; return; }
  text(dom('file-queue-status'), queue.message);
  const active = queue.phase === 'running' || queue.phase === 'preparing';
  withButton('clear-file-queue', active, Boolean(busy));
  const key = JSON.stringify([queue.entries, queue.phase, activeId]);
  if (key !== queueRenderKey) {
    queueRenderKey = key;
    const focusId = (document.activeElement as HTMLElement | null)?.dataset.queueId;
    const entries = queue.entries.map(entry => {
      const item = document.createElement('li');
      const status = entry.phase === 'discarded' || (entry.phase === 'review' && queue.phase === 'stopped') ? 'Chưa chạy'
        : entry.phase === 'review' && queue.phase === 'running' ? 'Chờ ghi' : phaseLabels[entry.phase];
      const content = `${entry.name} · ${status}`;
      if (entry.phase !== 'discarded' && (queue.phase === 'review' || queue.phase === 'stopped' || (queue.tool === 'lookup' && !active))) {
        const button = makeButton('btn btn--outline', 'file-text', entry.id === activeId ? `${content} · Đang xem` : content);
        button.dataset.queueId = entry.id;
        button.setAttribute('aria-pressed', String(entry.id === activeId));
        item.append(button);
      } else text(item, content);
      return item;
    });
    list.replaceChildren(...entries);
    if (focusId) Array.from(list.querySelectorAll<HTMLButtonElement>('button')).find(b => b.dataset.queueId === focusId)?.focus({preventScroll: true});
  }
  return queue;
}
dom('file-queue-files').addEventListener('click', event => {
  const id = (event.target as HTMLElement).closest<HTMLButtonElement>('button')?.dataset.queueId;
  const queue = snapshot?.fileQueue;
  if (id && queue?.tool === tool && id !== snapshot?.jobs[tool]?.id &&
    (queue.phase === 'review' || queue.phase === 'stopped' || (tool === 'lookup' && queue.phase === 'finished'))) {
    const selected = forms[tool];
    void perform('select-queue', () => api.selectFileQueue({jobId: id}), () => { selected.page = 0; main.scrollTop = 0; });
  }
});
dom('clear-file-queue').addEventListener('click', () => {
  const queue = snapshot?.fileQueue;
  if (!queue || tool !== queue.tool || busy || queue.phase === 'running' || queue.phase === 'preparing') return;
  const close = () => {
    if (snapshot?.fileQueue?.entries[0]?.id !== queue.entries[0]?.id) return;
    void perform('clear-queue', () => api.clearFileQueue(), () => {
      delete forms[queue.tool].queueFiles;
      if (tool === queue.tool) stepTo(1);
    });
  };
  if (queue.phase === 'finished') close();
  else ask('Đóng hàng đợi?', 'Các tệp chưa bắt đầu sẽ không được chạy. Tệp đã bắt đầu vẫn còn trong lịch sử.', 'Đóng hàng đợi', 'Giữ hàng đợi', close, true);
});
function updateResults() {
  const queue = drawFileQueue();
  const job = snapshot?.jobs[tool];
  const loading = job?.phase === 'preparing' && job.rows.length === 0;
  if (job?.id !== renderedJobId) {
    renderedJobId = job?.id ?? '';
    resultBody.replaceChildren();
    window.clearTimeout(loadingTimer);
    loadingTimer = undefined;
    loadingVisible = false;
  }
  if (loading && !loadingVisible && loadingTimer === undefined) {
    loadingTimer = window.setTimeout(() => { loadingTimer = undefined; loadingVisible = true; updateResults(); }, 200);
  } else if (!loading) {
    window.clearTimeout(loadingTimer);
    loadingTimer = undefined;
    loadingVisible = false;
  }
  dom('results').setAttribute('aria-busy', String(job?.phase === 'preparing'));
  for (const id of ['job-phase', 'progress-block']) dom(id).hidden = !job;
  dom('filter-field').hidden = !job?.rows.length && !filter.value;
  dom('lookup-hint').hidden = job?.tool !== 'lookup' || !job.rows.some(row => row.hasLookupDetails);
  if (job) {
    const unknown = job.rows.some(row => row.state === 'unknown');
    const waiting = job.rows.some(row => row.state === 'choose' && !row.choice);
    const runnable = job.rows.some(row => row.state === 'ready' || (row.state === 'choose' && Boolean(row.choice)));
    const queueReview = queue?.phase === 'review';
    const queueResume = queue?.phase === 'stopped' && tool !== 'lookup';
    const firstPendingId = queueResume
      ? queue.entries.find(entry => entry.phase !== 'finished' && entry.phase !== 'discarded')?.id
      : undefined;
    const queueResumeReady = queueResume && job.id === firstPendingId;
    const canStart = queue
      ? queueReview || (queueResumeReady && (job.phase === 'review' || job.phase === 'paused') && runnable && !waiting && !unknown)
      : tool !== 'lookup' && (job.phase === 'review' || job.phase === 'paused') && (runnable || waiting || unknown);
    const canStop = job.phase === 'preparing' || job.phase === 'running';
    const canExport = canExportReport(job);
    const phase = dom('job-phase');
    phase.dataset.phase = job.phase;
    text(phase, phaseLabels[job.phase]);
    text(dom('job-message'), unknown ? 'Kiểm tra trực tiếp hồ sơ có kết quả ghi chưa xác định.' : waiting && canStart ? 'Chọn đúng phiếu ở các dòng cần đối chiếu.' : queueResume && !queueResumeReady ? 'Đang xem tệp khác trong hàng đợi. Chọn tệp còn việc đầu tiên để tiếp tục.' : job.message || phaseLabels[job.phase]);
    text(dom('progress-count'), job.phase === 'preparing' ? `${number.format(job.total)} dòng` : `${number.format(job.completed)} / ${number.format(job.total)}`);
    progress.max = Math.max(1, job.total);
    if (job.phase === 'preparing') progress.removeAttribute('value');
    else progress.value = job.completed;
    dom('result-actions').hidden = !canStart && !canStop && !canExport;
    const licenseBlocked = !licenseAllowsRemote();
    dom('license-write-hint').hidden = !canStart || !licenseBlocked;
    withButton('start', !canStart, Boolean(busy || licenseBlocked || (queue ? (queueReview ? queue.entries.some(entry => entry.phase !== 'review') : waiting || unknown || !runnable || !queueResumeReady || !(job.phase === 'review' || job.phase === 'paused')) : waiting || unknown || !runnable)), queueResume ? 'Tiếp tục hàng đợi' : queue ? 'Ghi cả hàng đợi' : job.phase === 'paused' ? 'Tiếp tục ghi' : 'Ghi vào Medinet');
    withButton('stop', !canStop, Boolean(busy || stoppedJobs.has(job.id)), busy === 'stop' || stoppedJobs.has(job.id) ? 'Đang dừng…' : job.phase === 'preparing' ? 'Dừng đối chiếu' : 'Dừng sau dòng hiện tại');
    withButton('export', !canExport, Boolean(busy));
    showRows(job);
  } else {
    dom('result-actions').hidden = true;
    dom('license-write-hint').hidden = true;
    emptyResults('Chưa có kết quả', 'Hoàn thành phần yêu cầu và chọn Xem trước để đối chiếu hồ sơ.');
  }
}
dom('start').addEventListener('click', () => {
  const job = snapshot?.jobs[tool];
  if (!job || !checkWorkLicense()) return;
  const queue = snapshot?.fileQueue?.tool === tool ? snapshot.fileQueue : undefined;
  if (queue) {
    const jobId = queue.entries[0]?.id;
    if (queue.tool === 'lookup' || !jobId || busy) return;
    const confirmRefusal = queue.requiresRefusalConfirmation;
    if (queue.phase === 'stopped') {
      const firstPending = queue.entries.find(entry => entry.phase !== 'finished' && entry.phase !== 'discarded');
      if (job.id !== firstPending?.id || (job.phase !== 'review' && job.phase !== 'paused')) return;
      ask(confirmRefusal ? 'Tiếp tục hàng đợi và từ chối xét nghiệm?' : 'Tiếp tục hàng đợi?',
        confirmRefusal ? 'Tệp đã xong sẽ không được ghi lại. Hàng đợi còn dòng từ chối xét nghiệm; thao tác này có thể xóa kết quả cận lâm sàng đã có và không thể hoàn tác.' : job.phase === 'review' ? 'Tệp đã xong sẽ không được ghi lại. Hàng đợi sẽ ghi các tệp còn chờ theo thứ tự; app không thể hoàn tác thay đổi đã ghi.' : 'Tệp đã xong sẽ không được ghi lại. Các dòng còn chờ của tệp hiện tại sẽ được ghi tiếp; app không thể hoàn tác thay đổi đã ghi.',
        confirmRefusal ? 'Tiếp tục và từ chối' : 'Tiếp tục hàng đợi', 'Quay lại kiểm tra', () => {
          if (tool === queue.tool && !historyOpen && !intakeOpen && snapshot?.fileQueue?.phase === 'stopped' && snapshot.jobs[tool]?.id === job.id && checkWorkLicense()) {
            void perform('start', () => api.resumeFileQueue({confirmRefusal}));
          }
        }, confirmRefusal);
      return;
    }
    if (queue.phase !== 'review') return;
    const summary = `MedCat sẽ ghi ${queue.entries.length} tệp theo thứ tự đang hiển thị. Hãy kiểm tra từng tệp trước khi ghi.`;
    ask(confirmRefusal ? 'Xác nhận ghi và từ chối xét nghiệm?' : 'Xác nhận ghi cả hàng đợi?',
      confirmRefusal ? `${summary} Hàng đợi có dòng từ chối xét nghiệm. Thao tác này có thể xóa kết quả cận lâm sàng đã có và không thể hoàn tác.` : `${summary} App không thể hoàn tác thay đổi đã ghi.`,
      confirmRefusal ? 'Xác nhận ghi và từ chối' : 'Xác nhận ghi lần lượt', 'Quay lại kiểm tra', () => {
        if (tool === queue.tool && !historyOpen && !intakeOpen && snapshot?.fileQueue?.entries[0]?.id === jobId && checkWorkLicense()) {
          void perform('start', () => api.startFileQueue({jobId, confirmRefusal}));
        }
      }, true);
    return;
  }
  const refusalRequired = job.requiresRefusalConfirmation;
  const count = job.rows.filter(row => row.state === 'ready' || (row.state === 'choose' && Boolean(row.choice))).length;
  ask(refusalRequired ? 'Xác nhận ghi và từ chối xét nghiệm?' : 'Xác nhận ghi vào Medinet?', refusalRequired
    ? `Yêu cầu có dòng đánh dấu từ chối xét nghiệm. Việc ghi có thể xóa kết quả cận lâm sàng đã có của những dòng đó. Hãy kiểm tra đúng phiếu trước khi xác nhận.`
    : `${number.format(count)} dòng đã sẵn sàng. Hãy kiểm tra đúng hồ sơ và nội dung thay đổi. Sau khi ghi, ứng dụng không thể hoàn tác.`,
    refusalRequired ? 'Xác nhận ghi và từ chối' : 'Xác nhận ghi', 'Quay lại kiểm tra',
    () => { if (checkWorkLicense()) void perform('start', () => api.start({jobId: job.id, confirmRefusal: refusalRequired})); }, refusalRequired);
});
dom('stop').addEventListener('click', () => {
  const job = snapshot?.jobs[tool];
  if (job) void perform('stop', () => api.stop({jobId: job.id}), () => {
    const current = snapshot?.jobs[job.tool];
    if (current?.id === job.id && (current.phase === 'preparing' || current.phase === 'running')) stoppedJobs.add(job.id);
  });
});
function canExportReport(job?: JobView) {
  return Boolean(job?.rows.length && job.phase !== 'preparing' && job.phase !== 'running');
}
function currentExport() {
  if (historyOpen) return historySection === 'runs' && !historyDetailFetching && !historyDetailError && historyJob?.id === historySelected ? historyJob : undefined;
  return snapshot?.jobs[tool];
}
for (const id of ['export', 'history-export']) dom(id).addEventListener('click', () => {
  const job = currentExport();
  if (!busy && !exportDialog.open && canExportReport(job)) {
    dom('retry-options').hidden = !job?.rows.some(row => row.state === 'failed');
    exportDialog.showModal();
  }
});
dom('export-close').addEventListener('click', () => exportDialog.close());
dom('export-retry').addEventListener('click', () => {
  const job = currentExport();
  const fromHistory = historyOpen;
  exportDialog.close();
  if (!job || !canExportReport(job) || !job.rows.some(row => row.state === 'failed')) return;
  void perform('export', () => api.exportRetry({jobId: job.id}), saved => {
    if (saved && historyOpen === fromHistory && currentExport()?.id === job.id) alertAt('work', 'Đã lưu tệp dòng lỗi. Đối chiếu và sửa trước khi mở lô mới.', false);
  });
});
for (const format of ['xlsx', 'pdf', 'csv'] as const) dom(`export-${format}`).addEventListener('click', () => {
  const job = currentExport();
  const fromHistory = historyOpen;
  exportDialog.close();
  if (!job || !canExportReport(job)) return;
  void perform('export', () => api.exportReport({jobId: job.id, format}), saved => {
    if (saved && historyOpen === fromHistory && currentExport()?.id === job.id) alertAt('work', `Đã lưu tệp ${format.toUpperCase()}.`, false);
  });
});
filter.addEventListener('input', () => {
  forms[tool].filter = filter.value;
  forms[tool].page = 0;
  updateResults();
  main.scrollTop = 0;
});
dom('page-prev').addEventListener('click', () => {
  forms[tool].page--;
  updateResults();
  main.scrollTop = 0;
  focusIfDisabled(dom<HTMLButtonElement>('page-prev'), dom<HTMLButtonElement>('page-next'));
});
dom('page-next').addEventListener('click', () => {
  forms[tool].page++;
  updateResults();
  main.scrollTop = 0;
  focusIfDisabled(dom<HTMLButtonElement>('page-next'), dom<HTMLButtonElement>('page-prev'));
});

function clearHistory() {
  historyOpen = false;
  historySection = 'runs';
  syncAdminSnapshots();
  historyItems = [];
  historySelected = '';
  historyChecked.clear();
  historyJob = undefined;
  historyPage = historyListPage = 0;
  historyTotal = 0;
  historyVersion++;
  historyDetailVersion++;
  historyFetching = historyDetailFetching = historyLoadError = historyDetailError = historySkeleton = historyListSkeleton = false;
  window.clearTimeout(historyTimer);
  window.clearTimeout(historySkeletonTimer);
  window.clearTimeout(historyListSkeletonTimer);
  historyTimer = historySkeletonTimer = historyListSkeletonTimer = undefined;
  historyMarker = '';
  historySearch.value = '';
  historyTool.value = '';
  historyPhaseFilter.value = '';
  historyState.value = 'all';
  historyList.replaceChildren();
  historyRows.replaceChildren();
  const alert = dom('history-alert');
  text(alert, '');
  alert.hidden = true;
  for (const id of ['history-source', 'history-summary', 'history-page-count', 'history-list-count']) text(dom(id), '');
}
function historySignal(value: Snapshot | undefined): string {
  if (!value) return '';
  return JSON.stringify(toolIds.map(id => {
    const job = value.jobs[id];
    const draft = value.drafts[id];
    return [job?.id, job?.phase, job?.total, job?.completed, job?.message, draft?.updatedAt, draft?.remaining, draft?.requiresFile];
  }));
}
function syncHistory() {
  if (!historyOpen || historySection !== 'runs' || historySignal(snapshot) === historyMarker || historyTimer !== undefined) return;
  historyTimer = window.setTimeout(() => {
    historyTimer = undefined;
    if (!historyFetching && historySignal(snapshot) !== historyMarker) void loadHistory();
  }, 600);
}
function historyError(value: string) {
  const alert = dom('history-alert');
  if (!value && alert.dataset.intent === 'info' && !alert.hidden) return;
  text(alert, value);
  alert.hidden = !value || historySection !== 'runs';
}
function historyDate(entry: HistoryInfo): string {
  return Number.isFinite(entry.updatedAt) ? time.format(entry.updatedAt) : '';
}
function historyPhase(entry: HistoryInfo): string {
  if (entry.phase === 'discarded') return 'Đã bỏ bản lưu';
  if (entry.resumable && (entry.phase === 'paused' || entry.phase === 'review')) return entry.unknown ? 'Cần đối chiếu' : 'Có thể tiếp tục';
  return phaseLabels[entry.phase];
}
function historySource(entry: HistoryInfo): string { return entry.sourceName || 'Danh sách định danh'; }
function updateHistoryBulk() {
  const deletable = historyItems.filter(entry => historyChecked.has(entry.id));
  const button = dom<HTMLButtonElement>('history-bulk-delete');
  dom('history-bulk-actions').hidden = !historyChecked.size;
  withButton('history-bulk-delete', !historyChecked.size, Boolean(busy) || historyFetching || !deletable.length,
    historyChecked.size ? `Xóa ${number.format(historyChecked.size)} mục đã chọn` : 'Xóa mục đã chọn');
  button.title = historyChecked.size && !deletable.length ? 'Không thể xóa lô đang chạy.' : '';
}
function renderHistoryList() {
  dom('history-runs').setAttribute('aria-busy', String(historyFetching));
  const active = document.activeElement;
  const focused = active instanceof HTMLButtonElement && historyList.contains(active) ? active.dataset.jobId : '';
  const filters = Boolean(historySearch.value.trim() || historyTool.value || historyPhaseFilter.value);
  const message = historyFetching && !historyItems.length ? 'Đang tải lịch sử…' : historyLoadError ? 'Chưa tải được lịch sử.' : filters && !historyItems.length ? 'Không có lô nào khớp bộ lọc.' : !historyItems.length ? 'Chưa có lô nào được lưu.' : '';
  const state = dom('history-list-state');
  text(state, message);
  state.hidden = !message;
  const pages = Math.max(1, Math.ceil(historyTotal / historyPageSize));
  const list = document.createDocumentFragment();
  let focusAfter: HTMLButtonElement | undefined;
  if (historyFetching && historyListSkeleton && !historyItems.length) {
    for (let i = 0; i < 3; i++) {
      const item = document.createElement('li');
      item.className = 'history-skeleton';
      item.setAttribute('aria-hidden', 'true');
      for (let line = 0; line < 3; line++) {
        const bar = document.createElement('span');
        bar.className = 'skeleton';
        item.append(bar);
      }
      list.append(item);
    }
  }
  let lastDay = '';
  for (const entry of historyItems) {
    const day = Number.isFinite(entry.updatedAt) && entry.updatedAt > 0 && entry.updatedAt <= 8.64e15
      ? historyDayFormat.format(entry.updatedAt) : '';
    if (day && day !== lastDay) {
      lastDay = day;
      const heading = document.createElement('li');
      heading.className = 'history-day-heading';
      heading.setAttribute('role', 'presentation');
      const label = document.createElement('span');
      text(label, day);
      heading.append(label);
      list.append(heading);
    }
    const li = document.createElement('li');
    li.className = 'history-entry-row';
    const running = entry.phase === 'preparing' || entry.phase === 'running';
    const check = document.createElement('input');
    check.type = 'checkbox';
    check.className = 'history-check';
    check.checked = historyChecked.has(entry.id);
    check.disabled = running || Boolean(busy) || historyFetching;
    check.setAttribute('aria-label', `Chọn ${historySource(entry)} để xóa`);
    check.addEventListener('change', () => {
      if (check.checked) historyChecked.add(entry.id); else historyChecked.delete(entry.id);
      updateHistoryBulk();
    });
    const button = document.createElement('button');
    button.type = 'button';
    button.className = 'history-entry';
    button.dataset.jobId = entry.id;
    button.setAttribute('aria-pressed', String(entry.id === historySelected));
    const title = document.createElement('strong');
    text(title, historySource(entry));
    const meta = document.createElement('small');
    meta.className = 'history-entry-meta';
    const metaText = document.createElement('span');
    text(metaText, [tools[entry.tool].title, historyDate(entry)].filter(Boolean).join(' · '));
    meta.append(icon(toolIcons[entry.tool], 14), metaText);
    const status = document.createElement('small');
    status.className = 'history-entry-status';
    text(status, `${historyPhase(entry)} · ${number.format(entry.done)}/${number.format(entry.total)} dòng đã xử lý`);
    button.append(title, meta, status);
    button.addEventListener('click', () => { void openHistoryDetails(entry.id); });
    li.append(check, button);
    list.append(li);
    if (entry.id === focused) focusAfter = button;
  }
  historyList.replaceChildren(list);
  focusAfter?.focus({preventScroll: true});
  dom('history-list-pagination').hidden = pages <= 1;
  const first = historyItems.length ? historyListPage * historyPageSize + 1 : 0;
  text(dom('history-list-count'), `${number.format(first)}–${number.format(first ? first + historyItems.length - 1 : 0)} / ${number.format(historyTotal)} lô`);
  withButton('history-list-prev', false, historyListPage === 0 || historyFetching);
  withButton('history-list-next', false, historyListPage >= pages - 1 || historyFetching);
  withButton('history-refresh', false, historyFetching);
  updateHistoryBulk();
}
function historyEmpty(title: string, copy: string) {
  text(dom('history-empty-title'), title);
  text(dom('history-empty-copy'), copy);
  dom('history-detail-empty').hidden = false;
  dom('history-row-table').hidden = true;
  historyRows.replaceChildren();
}
function showHistorySkeleton() {
  if (historyRows.firstElementChild?.classList.contains('skeleton-row')) return;
  const rows = document.createDocumentFragment();
  for (let i = 0; i < 4; i++) {
    const tr = document.createElement('tr');
    tr.className = 'skeleton-row';
    tr.setAttribute('aria-hidden', 'true');
    for (let col = 0; col < 4; col++) {
      const bar = document.createElement('span');
      bar.className = 'skeleton';
      tr.insertCell().append(bar);
    }
    rows.append(tr);
  }
  historyRows.replaceChildren(rows);
  dom('history-detail-empty').hidden = true;
  dom('history-row-table').hidden = false;
}
function renderHistoryDetails() {
  const entry = historyItems.find(item => item.id === historySelected);
  const source = dom('history-source');
  const summary = dom('history-summary');
  source.hidden = summary.hidden = !entry;
  text(source, entry ? [historySource(entry), tools[entry.tool].title, historyDate(entry)].filter(Boolean).join(' · ') : '');
  text(summary, entry ? `${historyPhase(entry)} · Đã xử lý ${number.format(entry.done)} / ${number.format(entry.total)} · Còn ${number.format(entry.remaining)} · Lỗi ${number.format(entry.failed)}${entry.unknown ? ` · Cần đối chiếu ${number.format(entry.unknown)}` : ''}` : '');
  const active = Object.values(snapshot?.jobs ?? {}).some(job => job?.phase === 'running' || job?.phase === 'preparing');
  const canResume = Boolean(entry?.resumable);
  const resumeButton = dom<HTMLButtonElement>('history-resume');
  resumeButton.title = canResume && active ? 'Dừng lô đang hoạt động trước khi tiếp tục lô khác.' : '';
  withButton('history-resume', !canResume, active || Boolean(busy) || !historyJob || historyDetailFetching || historyDetailError);
  withButton('history-export', !canExportReport(currentExport()), Boolean(busy));
  const running = entry ? entry.phase === 'preparing' || entry.phase === 'running' : false;
  withButton('history-delete', !entry || historySection !== 'runs', Boolean(busy || active || running || historyFetching || historyDetailFetching || historyDetailError));
  dom('history-details').setAttribute('aria-busy', String(historyDetailFetching));
  dom('history-state-field').hidden = !historyJob?.rows.length;
  dom('history-lookup-hint').hidden = historyJob?.tool !== 'lookup' || !historyJob.rows.some(row => row.hasLookupDetails);
  dom('history-pagination').hidden = true;
  if (!entry) {
    historyEmpty('Chưa chọn lô', 'Chọn một lô ở danh sách để xem tiến độ theo từng dòng.');
    return;
  }
  if (!historyJob) {
    if (historyDetailFetching && historySkeleton) showHistorySkeleton();
    else if (historyDetailFetching) historyEmpty('Đang tải các dòng', 'Đợi một chút để xem chi tiết tiến độ.');
    else historyEmpty('Chưa tải được chi tiết', 'Chọn lại lô hoặc bấm Làm mới để thử lại.');
    return;
  }
  const filterValue = historyState.value;
  const pending = new Set<RowView['state']>(['ready', 'choose', 'working']);
  const rows = historyJob.rows.map((row, index) => ({row, index})).filter(({row}) => filterValue === 'all' || (filterValue === 'pending' ? pending.has(row.state) : filterValue === row.state));
  if (!rows.length) {
    historyEmpty('Không có dòng phù hợp', filterValue === 'all' ? 'Lô này chưa có dòng dữ liệu.' : 'Chọn trạng thái khác để xem các dòng còn lại.');
    return;
  }
  const pages = Math.ceil(rows.length / pageSize);
  historyPage = Math.max(0, Math.min(pages - 1, historyPage));
  const first = historyPage * pageSize;
  const view = rows.slice(first, first + pageSize);
  const fragment = document.createDocumentFragment();
  for (const {row, index} of view) {
    const tr = document.createElement('tr');
    tr.dataset.rowId = row.id;
    const originalLine = /^Dòng\s+(\d+)(?:\s+·|$)/u.exec(row.detail)?.[1];
    text(tr.insertCell(), number.format(originalLine ? Number(originalLine) : index + 1));
    const record = tr.insertCell();
    const label = document.createElement('span');
    text(label, row.label || '—');
    const detail = document.createElement('small');
    const selected = row.candidates.find(candidate => candidate.id === row.choice) ?? (row.candidates.length === 1 ? row.candidates[0] : undefined);
    const detailText = [row.detail, selected?.label].filter(Boolean).join(' · ');
    text(detail, detailText);
    detail.hidden = !detailText;
    record.append(label, detail);
    const status = document.createElement('span');
    status.className = 'row-status';
    status.dataset.state = row.state;
    text(status, row.state === 'unknown' ? 'Cần đối chiếu' : row.state === 'done' && historyJob.tool === 'lookup' ? 'Đã tra cứu' : rowLabels[row.state]);
    tr.insertCell().append(status);
    const note = tr.insertCell();
    text(note, row.message || '—');
    if (row.duplicateWith?.length) {
      const duplicate = document.createElement('small');
      duplicate.className = 'row-duplicate';
      text(duplicate, `Cùng phiếu với ${row.duplicateWith.join('; ')}`);
      note.append(duplicate);
    }
    if (historyJob.tool === 'lookup' && row.hasLookupDetails) {
      const jobId = historyJob.id;
      const lookupButton = makeLookupButton(() => historyJob?.id === jobId ? row : undefined, jobId);
      lookupButton.setAttribute('aria-label', `Chi tiết tra cứu: ${row.label}`);
      note.append(lookupButton);
    }
    fragment.append(tr);
  }
  historyRows.replaceChildren(fragment);
  dom('history-detail-empty').hidden = true;
  dom('history-row-table').hidden = false;
  dom('history-pagination').hidden = pages <= 1;
  text(dom('history-page-count'), `${number.format(first + 1)}–${number.format(first + view.length)} / ${number.format(rows.length)} dòng`);
  withButton('history-prev', false, historyPage === 0);
  withButton('history-next', false, historyPage >= pages - 1);
}
async function openHistoryDetails(jobId: string, refresh = false) {
  const version = ++historyDetailVersion;
  if (!refresh || historySelected !== jobId) {
    historyJob = undefined;
    historyPage = 0;
    historyState.value = 'all';
    main.scrollTop = 0;
  }
  historySelected = jobId;
  historyDetailFetching = true;
  historyDetailError = historySkeleton = false;
  window.clearTimeout(historySkeletonTimer);
  historySkeletonTimer = window.setTimeout(() => {
    if (historyOpen && version === historyDetailVersion && historyDetailFetching && !historyJob) { historySkeleton = true; renderHistoryDetails(); }
  }, 200);
  if (!historyLoadError) historyError('');
  renderHistoryList();
  renderHistoryDetails();
  try {
    const result = await api.historyDetails({jobId});
    if (!historyOpen || version !== historyDetailVersion) return;
    if (result.ok && result.value.id === jobId) historyJob = result.value;
    else historyDetailError = true;
  } catch {
    if (!historyOpen || version !== historyDetailVersion) return;
    historyDetailError = true;
  } finally {
    if (historyOpen && version === historyDetailVersion) {
      historyDetailFetching = historySkeleton = false;
      window.clearTimeout(historySkeletonTimer);
      historySkeletonTimer = undefined;
      if (historyDetailError) historyError('Không đọc được tiến độ của lô. Hãy thử lại.');
      renderHistoryDetails();
    }
  }
}
async function loadHistory(force = false) {
  if (!historyOpen || historySection !== 'runs' || historyFetching) return;
  const version = ++historyVersion;
  let retryPage = false;
  historyMarker = historySignal(snapshot);
  historyFetching = true;
  historyLoadError = historyListSkeleton = false;
  historyError('');
  renderHistoryList();
  historyListSkeletonTimer = window.setTimeout(() => {
    if (historyOpen && version === historyVersion && historyFetching && !historyItems.length) { historyListSkeleton = true; renderHistoryList(); }
  }, 200);
  try {
    const toolFilter = historyTool.value as HistoryQuery['tool'];
    const phaseFilter = historyPhaseFilter.value as HistoryQuery['phase'];
    const result = await api.historyPage({
      offset: historyListPage * historyPageSize,
      limit: historyPageSize,
      needle: historySearch.value.trim(),
      tool: toolFilter || null,
      phase: phaseFilter || null,
    });
    if (!historyOpen || version !== historyVersion) return;
    if (!result.ok) { historyLoadError = true; return; }
    historyTotal = Math.max(0, Number(result.value.total) || 0);
    const pages = Math.max(1, Math.ceil(historyTotal / historyPageSize));
    if (historyListPage >= pages) {
      historyListPage = pages - 1;
      retryPage = true;
      return;
    }
    const oldEntry = historyItems.find(entry => entry.id === historySelected);
    historyItems = result.value.entries;
    for (const id of [...historyChecked]) if (!historyItems.some(entry => entry.id === id)) historyChecked.delete(id);
    const entry = historyItems.find(item => item.id === historySelected);
    if (entry) {
      if (force || !historyJob && !historyDetailFetching || JSON.stringify(entry) !== JSON.stringify(oldEntry)) void openHistoryDetails(entry.id, true);
    } else if (historyItems.length) void openHistoryDetails(historyItems[0].id);
    else {
      historyDetailVersion++;
      historySelected = '';
      historyJob = undefined;
      historyDetailFetching = historyDetailError = false;
    }
  } catch {
    if (historyOpen && version === historyVersion) historyLoadError = true;
  } finally {
    if (historyOpen && version === historyVersion) {
      historyFetching = historyListSkeleton = false;
      window.clearTimeout(historyListSkeletonTimer);
      historyListSkeletonTimer = undefined;
      if (historyLoadError) historyError('Không đọc được danh sách lô đã lưu. Hãy bấm Làm mới để thử lại.');
      renderHistoryList();
      renderHistoryDetails();
      syncHistory();
      if (retryPage) void loadHistory(true);
    }
  }
}
dom('history-toggle').addEventListener('click', () => {
  if (historyOpen) { changeTab(intakeOpen ? 'intake' : tool); dom('history-toggle').focus(); return; }
  historyOpen = true;
  main.scrollTop = 0;
  render();
  dom('history-title').focus();
  void loadHistory();
});
function showHistorySection(section: typeof historySection) {
  if (!historyOpen || historySection === section) return;
  historySection = section;
  main.scrollTop = 0;
  render();
}
dom('history-show-runs').addEventListener('click', () => showHistorySection('runs'));
dom('history-show-snapshots').addEventListener('click', () => showHistorySection('snapshots'));
dom('history-back').addEventListener('click', () => changeTab(intakeOpen ? 'intake' : tool, true));
dom('history-refresh').addEventListener('click', () => { void loadHistory(true); });
dom('history-resume').addEventListener('click', () => {
  if (!historyOpen || historySection !== 'runs') return;
  const item = historyItems.find(entry => entry.id === historySelected);
  if (!item?.resumable) return;
  changeTool(item.tool, true);
  restoreDraft(item.tool, item.id);
});
dom('history-delete').addEventListener('click', () => {
  if (!historyOpen || historySection !== 'runs' || busy) return;
  const item = historyItems.find(entry => entry.id === historySelected);
  if (!item || item.phase === 'preparing' || item.phase === 'running') return;
  ask('Xóa lô khỏi lịch sử?',
    `${historySource(item)} · Chỉ xóa lô này khỏi lịch sử lưu trên máy này. Không thể hoàn tác. Dữ liệu trên Medinet không bị ảnh hưởng; bản đối chiếu hành chính đã lưu là mục riêng và vẫn còn.`,
    'Xóa lô', 'Hủy', () => {
      if (!historyOpen || historySection !== 'runs' || busy) return;
      void perform('delete-history', () => api.deleteHistory({jobId: item.id}), () => {
        historyItems = historyItems.filter(entry => entry.id !== item.id);
        historyChecked.delete(item.id);
        if (historySelected === item.id) {
          historySelected = '';
          historyJob = undefined;
          historyDetailVersion++;
          historyDetailFetching = historyDetailError = false;
        }
        void loadHistory(true);
        alertAt('work', 'Đã xóa lô khỏi lịch sử.', false);
      });
    }, true);
});
dom('history-bulk-delete').addEventListener('click', () => {
  if (!historyOpen || historySection !== 'runs' || busy) return;
  const items = historyItems.filter(entry => historyChecked.has(entry.id));
  if (!items.length) return;
  if (items.some(entry => entry.phase === 'preparing' || entry.phase === 'running')) {
    historyError('Không thể xóa lô đang chạy. Hãy dừng lô trước.');
    return;
  }
  ask(`Xóa ${number.format(items.length)} lô khỏi lịch sử?`,
    'Chỉ xóa các lô đã chọn khỏi lịch sử lưu trên máy này. Không thể hoàn tác. Dữ liệu trên Medinet và bản đối chiếu hành chính không bị ảnh hưởng.',
    'Xóa các lô', 'Hủy', () => {
      if (!historyOpen || historySection !== 'runs' || busy) return;
      const ids = items.map(entry => entry.id);
      void perform('delete-history', () => api.deleteHistories({ids}), () => {
        for (const id of ids) historyChecked.delete(id);
        if (ids.includes(historySelected)) {
          historySelected = '';
          historyJob = undefined;
          historyDetailVersion++;
          historyDetailFetching = historyDetailError = false;
        }
        void loadHistory(true);
        alertAt('work', `Đã xóa ${number.format(ids.length)} lô khỏi lịch sử.`, false);
      });
    }, true);
});
function resetHistoryFilters() {
  historyListPage = 0;
  historyChecked.clear();
  if (historyTimer) window.clearTimeout(historyTimer);
  historyTimer = window.setTimeout(() => { historyTimer = undefined; void loadHistory(true); }, 180);
  main.scrollTop = 0;
}
historySearch.addEventListener('input', resetHistoryFilters);
historyTool.addEventListener('change', resetHistoryFilters);
historyPhaseFilter.addEventListener('change', resetHistoryFilters);
historyState.addEventListener('change', () => { historyPage = 0; renderHistoryDetails(); main.scrollTop = 0; });
dom('history-list-prev').addEventListener('click', () => {
  historyListPage--;
  historyChecked.clear();
  void loadHistory(true);
  renderHistoryList();
  main.scrollTop = 0;
  focusIfDisabled(dom<HTMLButtonElement>('history-list-prev'), dom<HTMLButtonElement>('history-list-next'));
});
dom('history-list-next').addEventListener('click', () => {
  historyListPage++;
  historyChecked.clear();
  void loadHistory(true);
  renderHistoryList();
  main.scrollTop = 0;
  focusIfDisabled(dom<HTMLButtonElement>('history-list-next'), dom<HTMLButtonElement>('history-list-prev'));
});
dom('history-prev').addEventListener('click', () => {
  historyPage--;
  renderHistoryDetails();
  main.scrollTop = 0;
  focusIfDisabled(dom<HTMLButtonElement>('history-prev'), dom<HTMLButtonElement>('history-next'));
});
dom('history-next').addEventListener('click', () => {
  historyPage++;
  renderHistoryDetails();
  main.scrollTop = 0;
  focusIfDisabled(dom<HTMLButtonElement>('history-next'), dom<HTMLButtonElement>('history-prev'));
});

function renderSessionClock() {
  const status = snapshot?.session;
  const clock = dom('session-clock');
  if (!status || (status.state !== 'active' && status.state !== 'refreshing')) { text(clock, ''); return; }
  if (status.state === 'refreshing') { text(clock, 'Đang làm mới phiên…'); return; }
  if (typeof status.expiresAt !== 'number' || !Number.isFinite(status.expiresAt)) { text(clock, 'Phiên: chưa rõ thời hạn'); return; }
  const remaining = Math.max(0, Math.ceil((status.expiresAt - Date.now()) / 1000));
  if (remaining === 0) { text(clock, 'Token hết hạn · đang chờ làm mới'); return; }
  const pad = (n: number) => String(n).padStart(2, '0');
  text(clock, `Token còn ${pad(Math.floor(remaining / 3600))}:${pad(Math.floor(remaining / 60) % 60)}:${pad(remaining % 60)}`);
}
const sessionTimer = window.setInterval(renderSessionClock, 1000);
window.addEventListener('pagehide', () => window.clearInterval(sessionTimer), { once: true });

function shareCandidate(): ShareCandidate | undefined {
  if (intakeOpen || historyOpen || busy === 'logout') return undefined;
  const queue = snapshot?.fileQueue?.tool === tool ? snapshot.fileQueue : undefined;
  if (queue) {
    const id = queue.entries[0]?.id;
    if (id && ['preparing', 'review', 'running'].includes(queue.phase))
      return { id, label: `Lô chia sẻ: ${tools[tool].title} · Hàng đợi ${queue.entries.length} tệp.` };
    return undefined;
  }
  const job = snapshot?.jobs[tool];
  if (job && ['preparing', 'review', 'running'].includes(job.phase))
    return { id: job.id, label: `Lô chia sẻ: ${tools[tool].title} · Một lô.` };
  return undefined;
}
function renderOfflineBanner() {
  const banner = dom('offline-banner');
  const status = currentLicense();
  const until = status?.offlineUntil;
  if (status?.state === 'active' && typeof until === 'number' && until > Date.now() && until <= 8.64e15) {
    const minutes = Math.max(1, Math.ceil((until - Date.now()) / 60000));
    const hours = Math.floor(minutes / 60);
    const rest = minutes % 60;
    const left = hours ? `${hours} giờ${rest ? ` ${rest} phút` : ''}` : `${rest} phút`;
    text(banner, `Đang ngoại tuyến – giấy phép còn ân hạn ${left}. Kết nối lại để xác minh giấy phép.`);
    banner.hidden = false;
  } else {
    text(banner, '');
    banner.hidden = true;
  }
}
const offlineTimer = window.setInterval(renderOfflineBanner, 30_000);
window.addEventListener('pagehide', () => window.clearInterval(offlineTimer), { once: true });

function render() {
  syncAdminDetails();
  renderSessionClock();
  renderOfflineBanner();
  const session = snapshot?.session;
  const showWork = session?.state === 'active' || session?.state === 'refreshing';
  const nextView = showWork ? 'work' : 'login';
  syncMobile(showWork && busy !== 'logout', shareCandidate());
  setIntakeAccount(showWork ? session.account : undefined);
  setIntakeCatalogs(snapshot?.intakeCatalogs);
  if (!showWork && historyOpen) clearHistory();
  if (!showWork && lookupDialog.open) closeLookupDetails(false);
  main.setAttribute('aria-busy', String(!snapshot));
  dom('login-panel').setAttribute('aria-busy', String(session?.state === 'signing-in' || busy === 'login'));
  dom('login-view').hidden = showWork;
  dom('workbench-view').hidden = !showWork || historyOpen || intakeOpen;
  dom('intake-view').hidden = !showWork || historyOpen || !intakeOpen;
  dom('history-view').hidden = !showWork || !historyOpen;
  const showSnapshots = historySection === 'snapshots';
  dom('history-run-panels').hidden = showSnapshots;
  dom('history-snapshots').hidden = !showSnapshots;
  dom('history-show-runs').setAttribute('aria-pressed', String(!showSnapshots));
  dom('history-show-snapshots').setAttribute('aria-pressed', String(showSnapshots));
  const historyAlert = dom('history-alert');
  historyAlert.hidden = showSnapshots || !historyAlert.textContent;
  syncAdminSnapshots(showWork && historyOpen && showSnapshots && busy !== 'logout' ? session.account : undefined);
  dom('history-toggle').setAttribute('aria-expanded', String(historyOpen));
  dom('account').hidden = !showWork;
  dom('tabs').hidden = !showWork;
  if (visibleView !== nextView) {
    const wasWork = visibleView === 'work';
    visibleView = nextView;
    main.scrollTop = 0;
    if (showWork) { if (policyDialog.open) policyDialog.close(); bindForm(); dom(`tab-${tool}`).focus(); }
    else if (wasWork) {
      if (dialog.open) dialog.close('cancel');
      if (exportDialog.open) exportDialog.close();
      if (preflightDialog.open) preflightDialog.close();
      if (compareDialog.open) compareDialog.close();
      policyAccepted.checked = false;
      rememberLogin.checked = false;
      dom<HTMLInputElement>('username').focus();
    }
  }
  if (!showWork) {
    text(dom('login-description'), session?.state === 'expired' ? 'Phiên đã hết hạn. Đăng nhập lại để tiếp tục công việc.' : 'Sử dụng tài khoản Medinet của bạn để tiếp tục.');
    policyAccepted.disabled = rememberLogin.disabled = restoringSession || session?.state === 'signing-in' || busy === 'login';
    signIn.disabled = !session || !policyAccepted.checked || policyAccepted.disabled || Boolean(busy);
    setLabel(signIn, restoringSession ? 'Đang kiểm tra phiên…' : session?.state === 'signing-in' || busy === 'login' ? 'Đang đăng nhập…' : 'Đăng nhập');
    return;
  }
  const accountName = dom('account-name');
  text(accountName, session.account ?? 'Tài khoản Medinet');
  accountName.title = session.account ?? '';
  withButton('signout', false, Boolean(busy));
  for (const key of toolIds) {
    const tab = dom(`tab-${key}`);
    const phase = snapshot?.jobs[key]?.phase;
    const active = phase === 'preparing' || phase === 'running';
    tab.toggleAttribute('data-active-job', active);
    tab.setAttribute('aria-selected', String(!historyOpen && !intakeOpen && key === tool));
    tab.tabIndex = !intakeOpen && key === tool ? 0 : -1;
    if (active) tab.setAttribute('aria-description', phaseLabels[phase]);
    else tab.removeAttribute('aria-description');
  }
  const intakeTab = dom('tab-intake');
  intakeTab.setAttribute('aria-selected', String(intakeOpen && !historyOpen));
  intakeTab.tabIndex = intakeOpen ? 0 : -1;
  if (historyOpen) {
    renderHistoryDetails();
    updateHistoryBulk();
    syncHistory();
  } else if (!intakeOpen) {
    updateWorkplaces();
    updateForm();
    updateDraft();
    updateResults();
  }
}
function accept(value: Snapshot) {
  if ((owner && value.session.account && owner !== value.session.account) || value.session.state === 'signed-out') {
    if (lookupDialog.open) closeLookupDetails(false);
    if (adminDialog.open) closeAdminDetails(false);
    clearHistory();
    forms = createForms();
    intakeOpen = false;
    tool = 'lookup';
    renderedJobId = '';
    stoppedJobs.clear();
    dialogOpener = null;
    if (dialog.open) dialog.close('cancel');
    resultBody.replaceChildren();
    for (const id of ['file-name', 'draft-source', 'draft-detail', 'job-message', 'account-name']) text(dom(id), '');
    bindForm();
    alertAt('work');
    owner = undefined;
  }
  if (value.session.account) owner = value.session.account;
  snapshot = value;
  for (const id of stoppedJobs) if (!Object.values(value.jobs).some(job => job?.id === id && (job.phase === 'preparing' || job.phase === 'running'))) stoppedJobs.delete(id);
  render();
}
let dataLoading = false;
function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes < 1024) return `${number.format(bytes || 0)} B`;
  const units = ['KB', 'MB', 'GB'];
  let value = bytes / 1024;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) { value /= 1024; unit++; }
  return `${value.toFixed(value >= 10 ? 0 : 1)} ${units[unit]}`;
}
function dataAlert(value = '', error = true) {
  const alert = dom('data-alert');
  text(alert, value);
  alert.hidden = !value;
  alert.dataset.intent = error ? 'error' : 'info';
  alert.setAttribute('role', error ? 'alert' : 'status');
}
function renderExportLogs(logs: ExportLog[]) {
  const list = dom('export-log-list');
  const shown = logs.slice(0, 20);
  list.replaceChildren(...shown.map(entry => {
    const item = document.createElement('li');
    item.className = 'export-log-entry';
    const title = document.createElement('strong');
    text(title, entry.sourceName || 'Tệp xuất');
    const meta = document.createElement('small');
    const date = Number.isFinite(entry.exportedAt) && entry.exportedAt > 0 && entry.exportedAt <= 8.64e15 ? time.format(entry.exportedAt) : '';
    text(meta, [String(entry.format || '').toUpperCase(), entry.rowCount ? `${number.format(entry.rowCount)} dòng` : 'Tệp mẫu', date].filter(Boolean).join(' · '));
    item.append(title, meta);
    return item;
  }));
  dom('export-log-empty').hidden = shown.length > 0;
}
async function refreshDataCenter() {
  if (dataLoading) return;
  dataLoading = true;
  const [stats, telemetry, preferences, logs] = await Promise.all([
    api.dataStats(), api.telemetrySettings(), api.dataPreferences(), api.listExportLogs(),
  ]);
  dataLoading = false;
  if (stats.ok) {
    const s: DataStats = stats.value;
    const rows = [
      ['Chạy/lịch sử', `${number.format(s.runs)} lô · ${number.format(s.rows)} dòng`],
      ['Bản lưu hành chính', number.format(s.snapshots)],
      ['Tệp nguồn', number.format(s.sources)],
      ['Dữ liệu tài khoản', formatBytes(s.ownerBytes)],
      ['Cơ sở dữ liệu', formatBytes(s.databaseBytes)],
      ['Tệp đang dùng trên đĩa', formatBytes(s.diskBytes)],
      ['Giữ lịch sử', s.retentionDays ? `${number.format(s.retentionDays)} ngày` : 'Không tự xóa'],
    ];
    dom('data-stats').replaceChildren(...rows.map(([label, value]) => {
      const row = document.createElement('div');
      const dt = document.createElement('dt'); const dd = document.createElement('dd');
      text(dt, label); text(dd, value); row.append(dt, dd); return row;
    }) as Node[]);
    const retention = dom<HTMLInputElement>('retention-days');
    if (document.activeElement !== retention) retention.value = String(s.retentionDays);
  }
  if (telemetry.ok) dom<HTMLInputElement>('telemetry-enabled').checked = telemetry.value.enabled;
  if (preferences.ok) {
    const grace = dom<HTMLSelectElement>('offline-grace');
    const hours = String(preferences.value.offlineGraceHours);
    if ([...grace.options].some(option => option.value === hours)) grace.value = hours;
    dom<HTMLInputElement>('purge-on-logout').checked = preferences.value.purgeOnLogout;
  }
  if (logs.ok) renderExportLogs(logs.value);
  if (!stats.ok) dataAlert(stats.error.message);
}
const dataDialog = dom<HTMLDialogElement>('data-dialog');
dom('data-close').addEventListener('click', () => dataDialog.close());
dom('data-open').addEventListener('click', () => {
  dataAlert();
  if (!dataDialog.open) dataDialog.showModal();
  void refreshDataCenter();
});
dom<HTMLInputElement>('telemetry-enabled').addEventListener('change', event => {
  void api.setTelemetryEnabled({enabled: (event.target as HTMLInputElement).checked}).then(result => {
    dataAlert(result.ok ? 'Đã lưu tùy chọn telemetry.' : result.error.message, !result.ok);
    if (!result.ok) void refreshDataCenter();
  });
});
dom<HTMLSelectElement>('offline-grace').addEventListener('change', event => {
  const hours = Number((event.target as HTMLSelectElement).value);
  void api.setOfflineGraceHours({hours}).then(result => {
    dataAlert(result.ok ? (hours === 0 ? 'Đã tắt ân hạn ngoại tuyến.' : `Đã đặt ân hạn ngoại tuyến ${number.format(hours)} giờ.`) : result.error.message, !result.ok);
    if (result.ok) { reportLicenseGuard(); void refreshDataCenter(); }
  });
});
dom<HTMLInputElement>('purge-on-logout').addEventListener('change', event => {
  const enabled = (event.target as HTMLInputElement).checked;
  void api.setPurgeOnLogout({enabled}).then(result => {
    dataAlert(result.ok ? (enabled ? 'Đã bật xóa lịch sử khi đăng xuất.' : 'Đã tắt xóa lịch sử khi đăng xuất.') : result.error.message, !result.ok);
    if (!result.ok) void refreshDataCenter();
  });
});
dom('data-save-retention').addEventListener('click', () => {
  const value = Number(dom<HTMLInputElement>('retention-days').value);
  if (!Number.isInteger(value) || value < 0 || value > 3650) {
    dataAlert('Nhập số ngày từ 0 đến 3650.');
    return;
  }
  void api.setRetentionDays({days: value}).then(result => {
    dataAlert(result.ok ? 'Đã áp dụng chính sách lưu trữ.' : result.error.message, !result.ok);
    if (result.ok) void refreshDataCenter();
  });
});
dom('data-backup').addEventListener('click', () => {
  void api.backupData().then(result => {
    dataAlert(result.ok ? (result.value ? 'Đã tạo bản sao lưu dữ liệu.' : 'Đã hủy sao lưu.') : result.error.message, !result.ok);
    if (result.ok && result.value) void refreshDataCenter();
  });
});
dom('data-restore').addEventListener('click', () => {
  ask('Khôi phục dữ liệu', 'Chọn tệp sao lưu .medcatbackup (hoặc .sqlite3 của bản cũ) để thay dữ liệu tài khoản hiện tại. Tùy chọn telemetry thiết bị và ân hạn ngoại tuyến được giữ nguyên; lịch sử, bản lưu, hàng đợi, cài đặt tài khoản và nhật ký xuất được thay bằng bản sao lưu.', 'Khôi phục', 'Hủy', () => {
    void api.restoreData().then(result => {
      dataAlert(result.ok ? (result.value ? 'Đã khôi phục dữ liệu tài khoản.' : 'Đã hủy khôi phục.') : result.error.message, !result.ok);
      if (result.ok && result.value) void refreshDataCenter();
    }, () => dataAlert('Không thể khôi phục dữ liệu. Hãy kiểm tra tệp sao lưu và thử lại.'));
  }, true);
});
for (const [id, kind, title] of [
  ['data-purge-history', 'history', 'Xóa lịch sử'],
  ['data-purge-snapshots', 'snapshots', 'Xóa bản lưu hành chính'],
  ['data-purge-all', 'all', 'Xóa toàn bộ dữ liệu tài khoản'],
] as const) dom(id).addEventListener('click', () => {
  ask(title, `Thao tác này xóa dữ liệu cục bộ của tài khoản. ${kind === 'all' ? 'Tùy chọn telemetry thiết bị và ân hạn ngoại tuyến không bị xóa.' : 'Dữ liệu không thể hoàn tác.'}`, 'Xóa', 'Hủy', () => {
    void api.purgeData({kind}).then(result => {
      dataAlert(result.ok ? 'Đã xóa dữ liệu theo yêu cầu.' : result.error.message, !result.ok);
      if (result.ok) void refreshDataCenter();
    }, () => dataAlert('Không thể xóa dữ liệu. Hãy thử lại.'));
  }, true);
});

function setDropOverlay(visible: boolean) {
  dom('drop-overlay').hidden = !visible;
}
const tauriGlobal = window as Window & {
  __TAURI__?: {
    event?: {
      listen?: (event: string, callback: (payload: {payload: unknown}) => void) => Promise<() => void>;
    };
  };
};
// Tauri v2 emits drag/drop paths after the native drop is accepted. Files are accepted only
// while signed in; the queue preview is still required before any write.
if (tauriGlobal.__TAURI__?.event?.listen) {
  void tauriGlobal.__TAURI__.event.listen('tauri://drag-enter', event => {
    const paths = (event.payload as {paths?: unknown})?.paths;
    if (Array.isArray(paths) && paths.length >= 2 && snapshot?.session.state === 'active') setDropOverlay(true);
  });
  void tauriGlobal.__TAURI__.event.listen('tauri://drag-leave', () => setDropOverlay(false));
  void tauriGlobal.__TAURI__.event.listen('tauri://drag-drop', event => {
    setDropOverlay(false);
    const payload = event.payload as { paths?: unknown };
    if (!Array.isArray(payload?.paths) || payload.paths.length < 2) return;
    if (snapshot?.fileQueue || busy) { alertAt('work', 'Hãy đóng hàng đợi hiện có trước khi thả tệp mới.'); return; }
    const paths = payload.paths.filter((path): path is string => typeof path === 'string');
    if (!paths.length) return;
    void api.acceptDroppedFiles({paths}).then(result => {
      if (!result.ok) { alertAt('work', result.error.message); return; }
      const selected = forms[tool];
      selected.queueFiles = result.value;
      delete selected.file;
      if (tool === 'lookup' || tool === 'conclusion' || tool === 'cls' || tool === 'workplace') updateForm();
    }, () => alertAt('work', defaultError));
  });
}

async function init() {
  bindForm();
  if (!api) { main.setAttribute('aria-busy', 'false'); alertAt('login', 'Không thể mở phiên làm việc. Hãy khởi động lại ứng dụng MedCat.'); return; }
  bootLicense(api, () => {
    renderOfflineBanner();
    syncAdminDetails();
    setIntakeLicense(licenseAllowsRemote());
    if (visibleView === 'work' && !historyOpen && !intakeOpen) { updateForm(); updateResults(); }
  });
  try {
    const unsubscribe = api.onChange(value => { updates++; accept(value); });
    window.addEventListener('pagehide', unsubscribe, {once: true});
    const restored = typeof api.restoreSession === 'function' ? await api.restoreSession() : undefined;
    restoringSession = false;
    if (restored && !restored.ok) {
      if (restored.error.code === 'storage') alertAt('login', 'Không đọc được thông tin đăng nhập đã lưu. Hãy đăng nhập lại.');
      else if (restored.error.code === 'login-rejected') alertAt('login', 'Medinet không chấp nhận thông tin đã lưu. Hãy nhập lại tài khoản và mật khẩu hiện tại.');
      else if (restored.error.code !== 'expired') alertAt('login', 'Chưa khôi phục được phiên. Hãy kiểm tra kết nối hoặc đăng nhập lại.');
    }
    const sent = updates;
    const initial = await api.state();
    if (updates !== sent) return;
    if (initial.ok) accept(initial.value);
    else { main.setAttribute('aria-busy', 'false'); alertAt('login', outcome(initial.error.code)); }
  } catch {
    restoringSession = false;
    if (snapshot) render();
    main.setAttribute('aria-busy', 'false');
    alertAt('login', 'Không thể mở phiên làm việc. Hãy khởi động lại ứng dụng MedCat.');
  }
}
void init();
