import type { DesktopApi, MobileRemoteState, Result } from './contracts.mjs';

export type ShareCandidate = { id: string; label: string };

export function initMobileRemote(api: DesktopApi | undefined, confirmRevoke: (action: () => void) => void) {
  const node = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;
  const dialog = node<HTMLDialogElement>('mobile-dialog');
  const opener = node<HTMLButtonElement>('mobile-open');
  const openerLabel = node('mobile-open-label');
  const image = node<HTMLImageElement>('mobile-qr');
  const placeholder = node('mobile-qr-placeholder');
  const pairing = node('mobile-pairing');
  const notice = node('mobile-error');
  const supported = Boolean(api?.mobileState && api.mobileEnable && api.mobileDisable && api.mobileDismissStart);
  let session = false;
  let candidate: ShareCandidate | undefined;
  let sharedLabel = '';
  let state: MobileRemoteState | undefined;
  let fresh = false;
  let busy = false;
  let opening = false;
  let polling = false;
  let generation = 0;
  let qrSvg: string | null | undefined;

  function showError(text = '') {
    notice.hidden = !text;
    notice.textContent = text;
  }
  function paintPairing(nextQr?: string | null, loading = false) {
    pairing.hidden = !nextQr && !loading;
    pairing.setAttribute('aria-busy', String(loading));
    image.hidden = !nextQr;
    placeholder.hidden = !loading;
    if (nextQr === qrSvg) return;
    qrSvg = nextQr;
    if (qrSvg) image.src = `data:image/svg+xml,${encodeURIComponent(qrSvg)}`;
    else image.removeAttribute('src');
  }
  function paint() {
    opener.hidden = !supported || !session;
    opener.disabled = busy;
    const trigger = state?.startPending && fresh ? 'Có yêu cầu' : 'Kết nối điện thoại';
    if (openerLabel.textContent !== trigger) openerLabel.textContent = trigger;
    if (!dialog.open) return;
    const enabled = Boolean(state?.enabled);
    node('mobile-scope').textContent = enabled
      ? (sharedLabel || 'Chỉ chia sẻ lô đã chọn trên máy này.')
      : candidate?.label ?? 'Mở một lô đang chạy hoặc lô đã xem trước để kết nối.';
    paintPairing(enabled && fresh && !state?.paired ? state?.qrSvg : undefined, opening);
    node('mobile-retry-area').hidden = enabled || opening || !candidate;
    node<HTMLButtonElement>('mobile-retry').disabled = busy || !candidate;
    node('mobile-request').hidden = !fresh || !state?.startPending;
    node<HTMLButtonElement>('mobile-dismiss').disabled = !fresh || !state?.startPending || busy;
    node<HTMLButtonElement>('mobile-disable').hidden = !enabled;
    node<HTMLButtonElement>('mobile-disable').disabled = busy;
    const status = node('mobile-status');
    const message = opening ? 'Đang tạo mã QR…' : !fresh && enabled ? 'Đang kiểm tra kết nối…'
      : state?.paired ? 'Đã kết nối một điện thoại.' : enabled ? 'Đang chờ điện thoại quét QR.' : '';
    if (status.textContent !== message) status.textContent = message;
  }
  async function refresh() {
    if (!session || busy || polling || !api?.mobileState) return;
    polling = true;
    const stamp = generation;
    try {
      const result = await api.mobileState();
      if (stamp !== generation) return;
      fresh = result.ok;
      if (!result.ok) {
        if (dialog.open) showError('Không đọc được trạng thái điện thoại. Hãy thử mở lại bảng điều khiển.');
        return;
      }
      const ended = state?.enabled && !result.value.enabled;
      state = result.value;
      if (ended) {
        sharedLabel = '';
        if (dialog.open) showError('Kết nối đã ngắt hoặc QR hết hạn. Tạo QR mới để kết nối lại.');
      }
    } finally {
      polling = false;
      paint();
    }
  }
  async function perform(call: () => Promise<Result<MobileRemoteState>>, onSuccess?: () => void, creating = false) {
    if (!session || busy) return;
    const stamp = ++generation;
    busy = true;
    opening = creating;
    showError();
    paint();
    try {
      const result = await call();
      if (stamp !== generation || !session) return;
      if (result.ok) {
        state = result.value;
        fresh = true;
        onSuccess?.();
      } else showError(result.error.message);
    } finally {
      busy = opening = false;
      paint();
    }
  }
  function connect() {
    const target = candidate;
    if (!target || !api?.mobileEnable || state?.enabled || busy) return;
    void perform(() => api.mobileEnable!({ jobId: target.id }), () => { sharedLabel = target.label; }, true);
  }
  opener.addEventListener('click', () => {
    if (!supported || !session || dialog.open || opener.disabled) return;
    showError();
    dialog.showModal();
    if (state?.enabled) void refresh();
    else connect();
    paint();
  });
  node('mobile-retry').addEventListener('click', connect);
  node('mobile-close').addEventListener('click', () => dialog.close());
  dialog.addEventListener('close', () => {
    paintPairing();
    if (!opener.hidden && !document.querySelector('dialog[open]')) opener.focus();
  });
  node('mobile-dismiss').addEventListener('click', () => {
    if (!fresh || !state?.startPending || !api?.mobileDismissStart) return;
    void perform(() => api.mobileDismissStart!());
  });
  node('mobile-disable').addEventListener('click', () => {
    if (!api?.mobileDisable || !state?.enabled || busy) return;
    dialog.close();
    confirmRevoke(() => {
      void perform(() => api.mobileDisable!(), () => { sharedLabel = ''; });
    });
  });
  if (supported) {
    const timer = window.setInterval(() => {
      if (session && (dialog.open || state?.enabled)) void refresh();
    }, 2000);
    window.addEventListener('pagehide', () => window.clearInterval(timer), { once: true });
  }
  return (active: boolean, available?: ShareCandidate) => {
    if (!supported) return;
    candidate = available;
    const changed = session !== active;
    session = active;
    if (changed && active) void refresh();
    if (changed && !active) {
      generation++;
      state = undefined;
      fresh = false;
      sharedLabel = '';
      if (dialog.open) dialog.close();
    }
    paint();
  };
}
