import type { Action, DesktopApi, LicenseStatus, Result, Snapshot, UpdateProgress } from './contracts.mjs';

type NativeBridge = {
  core: { invoke<T>(command: string, args: Record<string, unknown>): Promise<T> };
  event: { listen<T>(event: string, callback: (event: { payload: T }) => void): Promise<() => void> };
};
const native = (window as Window & { __TAURI__?: NativeBridge }).__TAURI__;

async function call<T>(action: Action, payload?: unknown): Promise<Result<T>> {
  try {
    if (!native) throw new Error('Native bridge unavailable');
    return { ok: true, value: await native.core.invoke<T>('medinet', { action, payload: payload ?? null }) };
  } catch (e) {
    const shape = e as { code?: unknown; message?: unknown } | null;
    const code = typeof shape?.code === 'string' ? shape.code : 'app-error';
    const message = typeof shape?.code === 'string' && typeof shape.message === 'string' ? shape.message : 'Không thể thực hiện thao tác trong ứng dụng.';
    return { ok: false, error: { code, message } };
  }
}

const bridge: DesktopApi = {
  mobileState: () => call('mobileState'), mobileEnable: input => call('mobileEnable', input),
  mobileDisable: () => call('mobileDisable'),
  mobileDismissStart: () => call('mobileDismissStart'),
  adminWards: input => call('adminWards', input),
  intakeAddresses: input => call('intakeAddresses', input),
  intakeTemplate: () => call('intakeTemplate'), intakeInspect: input => call('intakeInspect', input),
  intakeExport: input => call('intakeExport', input),
  intakeTrialSave: input => call('intakeTrialSave', input),
  intakeTrialSaveManual: input => call('intakeTrialSaveManual', input),
  openAuthor: () => call('openAuthor'), checkUpdate: () => call('checkUpdate'), openUpdate: input => call('openUpdate', input),
  installUpdate: input => call('installUpdate', input),
  licenseStatus: () => call('licenseStatus'), licenseActivate: input => call('licenseActivate', input), licenseRefresh: () => call('licenseRefresh'),
  onLicenseChange(callback) {
    let closed = false;
    let stop: (() => void) | undefined;
    if (native) void native.event.listen<LicenseStatus>('medcat-license-state', event => {
      if (!closed) callback(event.payload);
    }).then(unlisten => { if (closed) unlisten(); else stop = unlisten; }).catch(() => {});
    return () => { closed = true; stop?.(); };
  },
  onUpdateProgress(callback) {
    let closed = false;
    let stop: (() => void) | undefined;
    if (native) void native.event.listen<UpdateProgress>('medinet-update-progress', event => {
      if (!closed) callback(event.payload);
    }).then(unlisten => { if (closed) unlisten(); else stop = unlisten; }).catch(() => {});
    return () => { closed = true; stop?.(); };
  },
  state: () => call('state'), login: input => call('login', input), restoreSession: () => call('restoreSession'), logout: () => call('logout'), pickFile: () => call('pickFile'),
  pickBatchFiles: () => call('pickBatchFiles'), previewFileQueue: input => call('previewFileQueue', input),
  selectFileQueue: input => call('selectFileQueue', input), startFileQueue: input => call('startFileQueue', input), resumeFileQueue: input => call('resumeFileQueue', input), clearFileQueue: () => call('clearFileQueue'),
  checkSource: input => call('checkSource', input), exportRetry: input => call('exportRetry', input),
  preview: input => call('preview', input), choose: input => call('choose', input), skipRow: input => call('skipRow', input), restoreRow: input => call('restoreRow', input), start: input => call('start', input), stop: input => call('stop', input),
  restore: input => call('restore', input), discard: input => call('discard', input), reconcile: input => call('reconcile', input), exportReport: input => call('exportReport', input),
  history: () => call('history'),
  historyPage: input => call('historyPage', input),
  historyDetails: input => call('historyDetails', input), deleteHistory: input => call('deleteHistory', input),
  deleteHistories: input => call('deleteHistories', input),
  lookupDetails: input => call('lookupDetails', input), adminDetails: input => call('adminDetails', input),
  listAdminSnapshots: () => call('listAdminSnapshots'), getAdminSnapshot: input => call('getAdminSnapshot', input),
  deleteAdminSnapshot: input => call('deleteAdminSnapshot', input),
  telemetrySettings: () => call('telemetrySettings'),
  setTelemetryEnabled: input => call('setTelemetryEnabled', input),
  dataPreferences: () => call('dataPreferences'),
  setOfflineGraceHours: input => call('setOfflineGraceHours', input),
  setPurgeOnLogout: input => call('setPurgeOnLogout', input),
  dataStats: () => call('dataStats'),
  setRetentionDays: input => call('setRetentionDays', input),
  purgeData: input => call('purgeData', input),
  backupData: () => call('backupData'),
  restoreData: () => call('restoreData'),
  acceptDroppedFiles: input => call('acceptDroppedFiles', input),
  listExportLogs: () => call('listExportLogs'),
  downloadTemplate: input => call('downloadTemplate', input),
  onChange(callback) {
    let closed = false;
    let stop: (() => void) | undefined;
    if (native) void native.event.listen<Snapshot>('medinet-state', event => {
      if (!closed) callback(event.payload);
    }).then(unlisten => { if (closed) unlisten(); else stop = unlisten; }).catch(() => {});
    return () => { closed = true; stop?.(); };
  },
};
// An in-memory fixture can provide the same bridge in the offline UI tests.
if (!window.medinet) window.medinet = bridge;
