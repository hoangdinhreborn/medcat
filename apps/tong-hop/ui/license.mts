import type { DesktopApi, LicenseStatus, Result } from './contracts.mjs';

const get = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;
const trigger = get<HTMLButtonElement>('license-open');
const dialog = get<HTMLDialogElement>('license-dialog');
const form = get<HTMLFormElement>('license-form');
const code = get<HTMLInputElement>('license-code');
const deadlineFormat = new Intl.DateTimeFormat('vi-VN', {
  dateStyle: 'short', timeStyle: 'short', timeZone: 'Asia/Ho_Chi_Minh',
});
const number = new Intl.NumberFormat('vi-VN');
let current: LicenseStatus | undefined;
let pending: 'status' | 'activate' | 'refresh' | undefined;
let explanation = '';
let api: DesktopApi | undefined;
let changed: () => void = () => {};
let closed = false;
let resync = false;
let closingRevision = 0;
let wasSignature = '';
let startupChecked = false;

// This only guides the UI. The native license guard decides whether work may run.
export const licenseAllowsRemote = () => current?.state === 'active' || current?.state === 'openPreview';
export const currentLicense = () => current;
export const isLicenseError = (code: string) => code.startsWith('license-');

function updateText(el: HTMLElement, value: string) {
  const target = el.querySelector<HTMLElement>(':scope > .btn-label') ?? el;
  if (target.textContent !== value) target.textContent = value;
}

function notifyAllowance() {
  const signature = JSON.stringify([licenseAllowsRemote(), current?.state, current?.offlineUntil, current?.remainingDays]);
  if (signature !== wasSignature) { wasSignature = signature; changed(); }
}

function draw() {
  const state = current?.state;
  trigger.hidden = state === 'openPreview';
  if (state === 'openPreview') {
    form.hidden = true;
    code.value = '';
    if (dialog.open) {
      dialog.close();
      closingRevision += 1;
      explanation = '';
    }
    notifyAllowance();
    return;
  }
  const labels = {
    unconfigured: ['Giấy phép', 'Bản cài này chưa được cấu hình dịch vụ giấy phép.'],
    needsActivation: ['Kích hoạt', 'Thiết bị này chưa được kích hoạt.'],
    active: ['Giấy phép', 'Giấy phép đang có hiệu lực.'],
    expired: ['Giấy phép hết hạn', 'Giấy phép đã hết hạn.'],
    unavailable: ['Giấy phép', 'Chưa xác minh được giấy phép.'],
    revoked: ['Giấy phép bị thu hồi', 'Giấy phép đã bị thu hồi.'],
  } as const;
  const days = current?.remainingDays;
  const dayLabel = state === 'active' && typeof days === 'number' && Number.isSafeInteger(days) && days >= 0
    ? (days === 0 ? 'Còn dưới 1 ngày' : `Còn ${number.format(days)} ngày`) : '';
  updateText(trigger, dayLabel || (state ? labels[state][0] : 'Giấy phép'));
  trigger.classList.toggle('btn--risk', state === 'expired' || state === 'revoked');
  const status = pending === 'activate' ? 'Đang kích hoạt thiết bị…' : pending === 'refresh' ? 'Đang kiểm tra lại giấy phép…'
    : state ? `${labels[state][1]}${dayLabel ? ` ${dayLabel}.` : ''}` : 'Đang kiểm tra giấy phép…';
  const offline = current?.offlineUntil;
  const offlineNote = state === 'active' && typeof offline === 'number' && offline > Date.now() && offline <= 8.64e15
    ? ` Đang ngoại tuyến, ân hạn đến ${deadlineFormat.format(offline)} (giờ Việt Nam).` : '';
  updateText(get('license-state'), `${status}${offlineNote}`);

  const expiry = current?.expiresAt;
  const deadline = (state === 'active' || state === 'expired') && typeof expiry === 'number' && expiry > 0 && expiry <= 8.64e15
    ? `Hạn sử dụng: ${deadlineFormat.format(expiry)} (giờ Việt Nam).` : '';
  const help: Record<Exclude<LicenseStatus['state'], 'openPreview'>, string> = {
    unconfigured: 'Liên hệ tác giả để nhận bản cài phù hợp.',
    needsActivation: 'Bản dùng thử có hiệu lực 14 ngày kể từ lần kích hoạt đầu tiên. Nếu chưa có mã mời, hãy liên hệ tác giả.',
    active: deadline || 'Giấy phép cho phép đối chiếu và xử lý hồ sơ qua Medinet.',
    expired: `${deadline ? `${deadline} ` : ''}Liên hệ tác giả để gia hạn, sau đó chọn Kiểm tra lại. Bạn vẫn có thể xem và xuất lịch sử đã lưu.`,
    unavailable: 'Kiểm tra kết nối và chọn Kiểm tra lại, hoặc liên hệ tác giả. Bạn vẫn có thể xem và xuất lịch sử đã lưu.',
    revoked: 'Liên hệ tác giả nếu bạn cần sử dụng tiếp. Bạn vẫn có thể xem và xuất lịch sử đã lưu.',
  };
  updateText(get('license-help'), state ? help[state] : 'Bản dùng thử có hiệu lực 14 ngày kể từ lần kích hoạt đầu tiên.');
  const id = current?.licenseId;
  const displayId = typeof id === 'string' && /^[a-z0-9._-]{1,96}$/i.test(id) ? id : '';
  get('license-id-row').hidden = !displayId;
  updateText(get('license-id'), displayId);
  const error = get('license-error');
  error.hidden = !explanation;
  updateText(error, explanation);
  get('license-form-area').setAttribute('aria-busy', String(Boolean(pending)));
  form.hidden = state !== 'needsActivation' && state !== 'unavailable';
  if (form.hidden) code.value = '';
  code.disabled = Boolean(pending);
  get<HTMLButtonElement>('license-activate').disabled = Boolean(pending);
  const refresh = get<HTMLButtonElement>('license-refresh');
  refresh.hidden = state === 'unconfigured';
  refresh.disabled = Boolean(pending);
  notifyAllowance();
}

function normalize(value: LicenseStatus | undefined): LicenseStatus {
  switch (value?.state) {
    case 'unconfigured': case 'openPreview': case 'needsActivation': case 'active': case 'expired': case 'unavailable': case 'revoked': return value;
    default: return {state: 'unavailable'};
  }
}

async function run(mode: NonNullable<typeof pending>, invoke: () => Promise<Result<LicenseStatus>>) {
  if (closed || pending) return;
  const revision = closingRevision;
  if (mode !== 'status') explanation = '';
  pending = mode;
  draw();
  try {
    const result = await invoke();
    if (closed) return;
    if (result.ok) current = normalize(result.value);
    else if (mode === 'status') current = {state: 'unavailable'};
    else if (revision === closingRevision) explanation = mode === 'activate'
      ? 'Không kích hoạt được. Hãy kiểm tra mã mời và kết nối, hoặc liên hệ tác giả.'
      : 'Không kiểm tra lại được. Hãy thử lại khi có kết nối.';
  } catch {
    if (closed) return;
    if (mode === 'status') current = {state: 'unavailable'};
    else if (revision === closingRevision) explanation = 'Không thể thực hiện yêu cầu giấy phép. Hãy thử lại.';
  } finally {
    pending = undefined;
    if (!closed) {
      draw();
      if (mode === 'status' && !startupChecked) {
        startupChecked = true;
        if (current?.state === 'unavailable' && typeof api?.licenseRefresh === 'function') {
          resync = false;
          void run('refresh', () => api!.licenseRefresh());
          return;
        }
      }
      // Read native state again after an event received during a manual operation. Do not
      // paint an older event payload over a newer activation/refresh response.
      if (resync) { resync = false; sync(); }
    }
  }
}

function sync() {
  const bridge = api;
  if (!bridge || closed) return;
  if (pending) { resync = true; return; }
  if (typeof bridge.licenseStatus === 'function') void run('status', () => bridge.licenseStatus());
  else { current = {state: 'unavailable'}; draw(); }
}

export function reportLicenseGuard() { sync(); }

export function bootLicense(bridge: DesktopApi, onChange: () => void) {
  api = bridge;
  changed = onChange;
  const stop = bridge.onLicenseChange?.(sync);
  window.addEventListener('focus', sync);
  window.addEventListener('pagehide', () => {
    closed = true;
    code.value = '';
    stop?.();
    window.removeEventListener('focus', sync);
  }, {once: true});
  sync();
}

trigger.addEventListener('click', () => {
  if (current?.state === 'openPreview') return;
  if (!dialog.open) dialog.showModal();
  if (!current) sync();
});
function closeDialog() {
  if (!dialog.open) return;
  dialog.close();
  closingRevision += 1;
  code.value = '';
  explanation = '';
  draw();
  trigger.focus();
}
get('license-close').addEventListener('click', closeDialog);
dialog.addEventListener('cancel', event => { event.preventDefault(); closeDialog(); });
get('license-refresh').addEventListener('click', () => {
  const bridge = api;
  if (bridge && !pending && current?.state !== 'unconfigured' && current?.state !== 'openPreview') void run('refresh', () => bridge.licenseRefresh());
});
get('license-contact').addEventListener('click', async () => {
  const revision = closingRevision;
  const ok = await api?.openAuthor().then(result => result.ok, () => false);
  if (!ok && dialog.open && closingRevision === revision) {
    explanation = 'Không mở được trang của tác giả. Bạn có thể tìm hoangdinhreborn trên GitHub.';
    draw();
  }
});
form.addEventListener('submit', event => {
  event.preventDefault();
  const bridge = api;
  if (!bridge || pending || (current?.state !== 'needsActivation' && current?.state !== 'unavailable')) return;
  const invite = code.value.trim();
  code.value = '';
  if (!invite || invite.length > code.maxLength) {
    explanation = 'Hãy nhập mã mời hợp lệ.';
    draw();
    code.focus();
    return;
  }
  void run('activate', () => bridge.licenseActivate({code: invite}));
});
