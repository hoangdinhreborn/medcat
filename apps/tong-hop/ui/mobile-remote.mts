import type { DesktopApi, MobileRemoteState, Result } from './contracts.mjs';

export type ShareCandidate = { id: string; label: string };

export function initMobileRemote(api: DesktopApi | undefined, confirmRevoke: (action: () => void) => void) {
  const node = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;
  const dialog = node<HTMLDialogElement>('mobile-dialog');
  const opener = node<HTMLButtonElement>('mobile-open');
  const setup = node<HTMLFormElement>('mobile-setup');
  const origin = node<HTMLInputElement>('mobile-origin');
  const image = node<HTMLImageElement>('mobile-qr');
  const pairing = node('mobile-pairing');
  const qrPairing = node('mobile-pair-qr');
  const manualPairing = node('mobile-pair-manual');
  const pairOrigin = node('mobile-pair-origin');
  const pairCode = node('mobile-pair-code');
  const notice = node('mobile-error');
  const supported = Boolean(api?.mobileState && api.mobileEnable && api.mobileApprove && api.mobileDisable && api.mobileDismissStart);
  let session = false;
  let candidate: ShareCandidate | undefined;
  let sharedLabel = '';
  let state: MobileRemoteState | undefined;
  let fresh = false;
  let busy = false;
  let polling = false;
  let generation = 0;
  let qrSvg: string | null | undefined;

  function showError(text = '') {
    notice.hidden = !text;
    notice.textContent = text;
  }
  function paintManualPairing(address = '', code = '') {
    manualPairing.hidden = !address || !code;
    if (pairOrigin.textContent !== address) pairOrigin.textContent = address;
    if (pairCode.textContent !== code) pairCode.textContent = code;
  }
  function paint() {
    opener.hidden = !supported || !session;
    const trigger = state?.startPending && fresh ? 'Điện thoại · Có yêu cầu'
      : state?.pairPending && fresh ? 'Điện thoại · Chờ ghép' : 'Điện thoại';
    if (opener.textContent !== trigger) opener.textContent = trigger;
    if (!dialog.open) return;
    const enabled = Boolean(state?.enabled);
    setup.hidden = enabled;
    node('mobile-scope').textContent = enabled
      ? (sharedLabel || 'Chỉ chia sẻ lô đã chọn trên máy này.')
      : candidate?.label ?? 'Mở một lô đang chạy hoặc lô đã xem trước trước khi tạo mã.';
    node<HTMLButtonElement>('mobile-enable').disabled = !candidate || !fresh || busy;
    const hasGrant = enabled && fresh && !state?.pairPending && !state?.paired;
    const manualOrigin = hasGrant && state?.pairCode ? state.pairOrigin ?? '' : '';
    const manualCode = manualOrigin ? state?.pairCode ?? '' : '';
    paintManualPairing(manualOrigin, manualCode);
    const nextQr = hasGrant ? state?.qrSvg : undefined;
    qrPairing.hidden = !nextQr;
    pairing.hidden = qrPairing.hidden && manualPairing.hidden;
    if (nextQr !== qrSvg) {
      qrSvg = nextQr;
      if (qrSvg) image.src = `data:image/svg+xml,${encodeURIComponent(qrSvg)}`;
      else image.removeAttribute('src');
    }
    const pending = Boolean(state?.pairPending && state.pairCheck && fresh);
    node('mobile-approval').hidden = !pending;
    node('mobile-pair-check').textContent = pending ? state?.pairCheck ?? '' : '';
    node<HTMLButtonElement>('mobile-approve').disabled = !pending || busy;
    node('mobile-request').hidden = !fresh || !state?.startPending;
    node<HTMLButtonElement>('mobile-dismiss').disabled = !fresh || !state?.startPending || busy;
    node<HTMLButtonElement>('mobile-disable').hidden = !enabled;
    node<HTMLButtonElement>('mobile-disable').disabled = busy;
    const status = node('mobile-status');
    const message = !fresh ? 'Đang kiểm tra kết nối…' : state?.paired ? 'Đã kết nối một điện thoại.'
      : pending ? 'Đang chờ chấp nhận ghép cặp trên Windows.' : enabled ? 'Đang chờ điện thoại ghép cặp.' : '';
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
      if (result.ok) state = result.value;
      else if (dialog.open) showError('Không đọc được trạng thái điện thoại. Hãy thử mở lại bảng điều khiển.');
    } finally {
      polling = false;
      paint();
    }
  }
  async function perform(call: () => Promise<Result<MobileRemoteState>>, onSuccess?: () => void) {
    if (!session || busy) return;
    const stamp = ++generation;
    busy = true;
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
      busy = false;
      paint();
    }
  }
  opener.addEventListener('click', () => {
    if (!supported || !session || dialog.open) return;
    showError();
    dialog.showModal();
    paint();
    void refresh();
  });
  node('mobile-close').addEventListener('click', () => dialog.close());
  dialog.addEventListener('close', () => {
    qrSvg = undefined;
    image.removeAttribute('src');
    pairing.hidden = true;
    qrPairing.hidden = true;
    paintManualPairing();
    node('mobile-pair-check').textContent = '';
    if (!opener.hidden && !document.querySelector('dialog[open]')) opener.focus();
  });
  setup.addEventListener('submit', event => {
    event.preventDefault();
    const target = candidate;
    if (!target || !api?.mobileEnable || !fresh || state?.enabled) return;
    const address = origin.value.trim().replace(/\/$/, '');
    void perform(() => api.mobileEnable!({ origin: address, jobId: target.id }), () => { sharedLabel = target.label; });
  });
  node('mobile-approve').addEventListener('click', () => {
    const pairCheck = state?.pairCheck;
    if (!pairCheck || !fresh || !state?.pairPending || !api?.mobileApprove) return;
    void perform(() => api.mobileApprove!({ pairCheck }));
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
      origin.value = '';
      if (dialog.open) dialog.close();
    }
    paint();
  };
}
