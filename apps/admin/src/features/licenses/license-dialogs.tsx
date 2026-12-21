'use client';

import * as React from 'react';
import { zodResolver } from '@hookform/resolvers/zod';
import { useForm } from 'react-hook-form';
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog';
import { Button } from '@/components/ui/button';
import { Input, Textarea } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Feedback } from '@/components/common/feedback';
import { explainApiError } from '@/lib/api/client';
import { mutateLicense } from '@/lib/api/licenses';
import {
  expiryAfterVietnamDate,
  formatDateTime,
  formatLicenseExpiry,
  formatVietnamDateIso,
  LICENSE_STATUS_LABELS,
} from '@/lib/format';
import {
  createSharedSchema,
  DAY_LIMIT,
  setExpirySchema,
  trialDaysSchema,
  type CreateSharedValues,
  type SetExpiryValues,
  type TrialDaysValues,
} from './schemas';
import type { LicenseDialogState } from './types';

function TrialDaysForm({
  defaultDays,
  submitLabel,
  busy,
  onSubmit,
  onCancel,
}: {
  defaultDays: number;
  submitLabel: string;
  busy: boolean;
  onSubmit: (days: number) => Promise<void>;
  onCancel: () => void;
}) {
  const {
    register,
    handleSubmit,
    formState: { errors },
  } = useForm<TrialDaysValues>({
    resolver: zodResolver(trialDaysSchema),
    defaultValues: { days: defaultDays },
  });

  return (
    <form
      className="grid gap-4"
      onSubmit={handleSubmit(async (values) => {
        await onSubmit(values.days);
      })}
    >
      <div className="grid gap-1.5">
        <Label htmlFor="trial-days">Số ngày dùng thử</Label>
        <Input id="trial-days" type="number" min={1} max={DAY_LIMIT} step={1} inputMode="numeric" {...register('days', { valueAsNumber: true })} />
        {errors.days && <p className="text-xs text-[var(--danger)]">{errors.days.message}</p>}
      </div>
      <DialogFooter>
        <Button variant="outline" type="button" onClick={onCancel} disabled={busy}>
          Hủy
        </Button>
        <Button type="submit" disabled={busy}>
          {busy ? 'Đang xử lý…' : submitLabel}
        </Button>
      </DialogFooter>
    </form>
  );
}

function CreateSharedForm({
  busy,
  onSubmit,
  onCancel,
}: {
  busy: boolean;
  onSubmit: (values: CreateSharedValues) => Promise<void>;
  onCancel: () => void;
}) {
  const now = Date.now();
  const minDate = formatVietnamDateIso(now);
  const maxDate = formatVietnamDateIso(now + DAY_LIMIT * 86_400_000 - 86_400_000);
  const defaultDate = formatVietnamDateIso(now + 30 * 86_400_000);

  const {
    register,
    handleSubmit,
    formState: { errors },
  } = useForm<CreateSharedValues>({
    resolver: zodResolver(createSharedSchema),
    defaultValues: { customCode: '', expiryDate: defaultDate },
  });

  return (
    <form
      className="grid gap-4"
      onSubmit={handleSubmit(async (values) => {
        await onSubmit(values);
      })}
    >
      <div className="grid gap-1.5">
        <Label htmlFor="shared-custom-code">Mã tùy chọn</Label>
        <Input
          id="shared-custom-code"
          className="font-mono"
          maxLength={64}
          autoComplete="off"
          autoCapitalize="off"
          spellCheck={false}
          placeholder="Để trống để tạo ngẫu nhiên"
          {...register('customCode')}
        />
        <p className="text-xs text-[var(--muted-fg)]">
          Để trống để tạo mã ngẫu nhiên. Mã tự nhập dùng 12–64 ký tự: chữ cái, chữ số, dấu gạch ngang hoặc gạch dưới.
        </p>
        {errors.customCode && <p className="text-xs text-[var(--danger)]">{errors.customCode.message}</p>}
      </div>
      <div className="grid gap-1.5">
        <Label htmlFor="shared-expiry-date">Ngày hết hạn</Label>
        <Input id="shared-expiry-date" type="date" min={minDate} max={maxDate} {...register('expiryDate')} />
        <p className="text-xs text-[var(--muted-fg)]">
          Mã dùng được đến hết ngày đã chọn, theo giờ Việt Nam (UTC+7).
        </p>
        {errors.expiryDate && <p className="text-xs text-[var(--danger)]">{errors.expiryDate.message}</p>}
      </div>
      <DialogFooter>
        <Button variant="outline" type="button" onClick={onCancel} disabled={busy}>
          Hủy
        </Button>
        <Button type="submit" disabled={busy}>
          {busy ? 'Đang xử lý…' : 'Tạo mã dùng chung'}
        </Button>
      </DialogFooter>
    </form>
  );
}

function SetExpiryForm({
  currentExpiresAt,
  busy,
  onSubmit,
  onCancel,
}: {
  currentExpiresAt: number | null;
  busy: boolean;
  onSubmit: (values: SetExpiryValues) => Promise<void>;
  onCancel: () => void;
}) {
  const now = Date.now();
  const minDate = formatVietnamDateIso(now);
  const maxDate = formatVietnamDateIso(now + DAY_LIMIT * 86_400_000 - 86_400_000);
  const suggested =
    currentExpiresAt && currentExpiresAt > now ? formatVietnamDateIso(currentExpiresAt - 1) : minDate;

  const {
    register,
    handleSubmit,
    formState: { errors },
  } = useForm<SetExpiryValues>({
    resolver: zodResolver(setExpirySchema),
    defaultValues: { expiryDate: suggested < minDate ? minDate : suggested },
  });

  return (
    <form
      className="grid gap-4"
      onSubmit={handleSubmit(async (values) => {
        await onSubmit(values);
      })}
    >
      <div className="grid gap-1.5">
        <Label htmlFor="edit-expiry-date">Ngày hết hạn</Label>
        <Input id="edit-expiry-date" type="date" min={minDate} max={maxDate} {...register('expiryDate')} />
        <p className="text-xs text-[var(--muted-fg)]">
          Mã dùng được đến hết ngày đã chọn, theo giờ Việt Nam (UTC+7).
        </p>
        {errors.expiryDate && <p className="text-xs text-[var(--danger)]">{errors.expiryDate.message}</p>}
      </div>
      <DialogFooter>
        <Button variant="outline" type="button" onClick={onCancel} disabled={busy}>
          Hủy
        </Button>
        <Button type="submit" disabled={busy}>
          {busy ? 'Đang xử lý…' : 'Lưu ngày hết hạn'}
        </Button>
      </DialogFooter>
    </form>
  );
}

export function LicenseActionDialog({
  dialog,
  onChange,
  onCompleted,
  onSignOutConfirm,
}: {
  dialog: LicenseDialogState | { kind: 'signout' } | null;
  onChange: (next: LicenseDialogState | { kind: 'signout' } | null) => void;
  onCompleted: (message?: string) => Promise<void>;
  onSignOutConfirm: () => void;
}) {
  const [busy, setBusy] = React.useState(false);
  const [error, setError] = React.useState('');

  React.useEffect(() => {
    setError('');
    setBusy(false);
  }, [dialog?.kind]);

  if (!dialog) return null;

  const close = () => {
    if (!busy) onChange(null);
  };

  async function runAction(fn: () => Promise<void>) {
    if (busy) return;
    setBusy(true);
    setError('');
    try {
      await fn();
    } catch (err) {
      setError(explainApiError(err, true));
    } finally {
      setBusy(false);
    }
  }

  let title = '';
  let description = '';
  if (dialog.kind === 'create') {
    title = 'Cấp mã dùng thử';
    description = 'Thời hạn bắt đầu khi người dùng kích hoạt lần đầu. Mã chỉ dùng cho một máy.';
  } else if (dialog.kind === 'createShared') {
    title = 'Tạo mã dùng chung';
    description = 'Cùng một mã có thể dùng trên nhiều máy, không giới hạn số máy.';
  } else if (dialog.kind === 'manage') {
    const row = dialog.license;
    title = 'Quản lý giấy phép';
    description =
      row.mode === 'shared'
        ? `${LICENSE_STATUS_LABELS[row.status]}. Mã dùng chung · ${row.deviceCount} máy đã kích hoạt, không giới hạn số máy.`
        : `${LICENSE_STATUS_LABELS[row.status]}. ${row.bound ? 'Đã gắn một máy.' : 'Chưa gắn máy.'}`;
  } else if (dialog.kind === 'reveal') {
    title = 'Hiện mã dùng chung?';
    description = 'Mã sẽ hiện trong hộp thoại này. Chỉ gửi riêng cho những người được phép sử dụng.';
  } else if (dialog.kind === 'setExpiry') {
    title = 'Đổi ngày hết hạn';
    description = 'Thay thế ngày hết hạn của tất cả máy dùng mã này; không cộng dồn và không cần cấp mã mới.';
  } else if (dialog.kind === 'extend') {
    title = 'Gia hạn giấy phép';
    description = 'Cộng thêm ngày từ hạn hiện tại, hoặc từ hôm nay nếu giấy phép đã hết hạn. Người dùng chỉ cần bấm Kiểm tra lại trong MedCat.';
  } else if (dialog.kind === 'unbind') {
    title = 'Đổi máy sử dụng';
    description = 'Hủy quyền trên máy cũ và tạo mã mời mới. Ngày hết hạn không đổi; nếu đã hết hạn, hãy gia hạn trước khi kích hoạt máy mới.';
  } else if (dialog.kind === 'revoke') {
    title = 'Thu hồi giấy phép';
    description = 'Người dùng sẽ mất quyền sử dụng theo giấy phép này. Không thể hoàn tác. Nếu cần cấp lại, hãy tạo giấy phép mới.';
  } else if (dialog.kind === 'toggleMode') {
    title = dialog.nextRequired ? 'Bật yêu cầu kích hoạt?' : 'Tắt yêu cầu kích hoạt?';
    description = dialog.nextRequired
      ? 'Các máy chạy bản MedCat có nối kiểm tra từ trang này sẽ yêu cầu mã mời còn hạn trong vòng tối đa 5 phút.'
      : 'Người dùng bản MedCat có nối kiểm tra từ trang này sẽ dùng miễn phí mà không cần mã kích hoạt trong vòng tối đa 5 phút.';
  } else if (dialog.kind === 'invite') {
    title = dialog.revealed ? 'Mã dùng chung' : dialog.mode === 'shared' ? 'Mã dùng chung đã tạo' : 'Mã mời kích hoạt';
    description = dialog.revealed
      ? 'Chỉ gửi mã này cho những người được phép dùng.'
      : dialog.mode === 'shared'
        ? 'Hãy sao chép mã ngay hoặc bấm Hiện mã dùng chung khi cần xem lại.'
        : 'Sao chép và gửi riêng cho người dùng. Mã mời chỉ hiện một lần.';
  } else if (dialog.kind === 'signout') {
    title = 'Đăng xuất quản trị?';
    description = 'Bạn sẽ cần xác thực lại để quản lý giấy phép.';
  }

  return (
    <Dialog open onOpenChange={(open) => !open && close()}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{title}</DialogTitle>
          <DialogDescription>{description}</DialogDescription>
        </DialogHeader>

        <div className="soft-scroll grid max-h-[60dvh] gap-3 py-1">
          {'license' in dialog && (
            <div className="grid gap-1 rounded-[var(--radius-md)] bg-[var(--canvas)] p-3 text-xs">
              <span className="font-mono font-semibold text-[var(--ink)]">{dialog.license.licenseId}</span>
              <span className="text-[var(--muted-fg)]">
                Tạo: {formatDateTime(dialog.license.createdAt)} · Kích hoạt: {formatDateTime(dialog.license.activatedAt)} · Hết hạn:{' '}
                {formatLicenseExpiry(dialog.license.mode, dialog.license.expiresAt)}
              </span>
            </div>
          )}

          {dialog.kind === 'invite' && (
            <div className="grid gap-2">
              <span className="font-mono text-xs text-[var(--muted-fg)]">
                {dialog.licenseId} · Hết hạn: {formatLicenseExpiry(dialog.mode, dialog.expiresAt)}
              </span>
              <Label htmlFor="issued-invite-code">
                {dialog.mode === 'shared' ? 'Mã dùng chung' : 'Mã mời kích hoạt'}
              </Label>
              <Textarea id="issued-invite-code" className="font-mono" rows={2} readOnly value={dialog.code} />
            </div>
          )}

          {dialog.kind === 'create' && (
            <TrialDaysForm
              defaultDays={14}
              submitLabel="Tạo mã"
              busy={busy}
              onCancel={close}
              onSubmit={(days) =>
                runAction(async () => {
                  const res = await mutateLicense({ action: 'create', days });
                  onChange({
                    kind: 'invite',
                    licenseId: res.licenseId ?? '',
                    mode: 'trial',
                    expiresAt: null,
                    code: res.code ?? '',
                  });
                  await onCompleted();
                })
              }
            />
          )}

          {dialog.kind === 'createShared' && (
            <CreateSharedForm
              busy={busy}
              onCancel={close}
              onSubmit={(values) =>
                runAction(async () => {
                  const expiresAt = expiryAfterVietnamDate(values.expiryDate);
                  const res = await mutateLicense({
                    action: 'createShared',
                    expiresAt,
                    ...(values.customCode ? { code: values.customCode } : {}),
                  });
                  onChange({
                    kind: 'invite',
                    licenseId: res.licenseId ?? '',
                    mode: 'shared',
                    expiresAt: res.expiresAt ?? expiresAt,
                    code: res.code ?? '',
                  });
                  await onCompleted();
                })
              }
            />
          )}

          {dialog.kind === 'setExpiry' && (
            <SetExpiryForm
              currentExpiresAt={dialog.license.expiresAt}
              busy={busy}
              onCancel={close}
              onSubmit={(values) =>
                runAction(async () => {
                  const expiresAt = expiryAfterVietnamDate(values.expiryDate);
                  await mutateLicense({ action: 'setExpiry', licenseId: dialog.license.licenseId, expiresAt });
                  onChange(null);
                  await onCompleted('Đã cập nhật ngày hết hạn.');
                })
              }
            />
          )}

          {dialog.kind === 'extend' && (
            <TrialDaysForm
              defaultDays={30}
              submitLabel="Xác nhận gia hạn"
              busy={busy}
              onCancel={close}
              onSubmit={(days) =>
                runAction(async () => {
                  await mutateLicense({ action: 'extend', licenseId: dialog.license.licenseId, days });
                  onChange(null);
                  await onCompleted('Đã gia hạn giấy phép.');
                })
              }
            />
          )}

          {dialog.kind === 'manage' && (
            <div className="flex flex-wrap gap-2">
              {dialog.license.mode === 'shared' ? (
                <>
                  {dialog.license.revealable && (
                    <Button variant="outline" type="button" onClick={() => onChange({ kind: 'reveal', license: dialog.license })}>
                      Hiện mã dùng chung
                    </Button>
                  )}
                  {dialog.license.status !== 'revoked' && (
                    <Button variant="outline" type="button" onClick={() => onChange({ kind: 'setExpiry', license: dialog.license })}>
                      Đổi ngày hết hạn
                    </Button>
                  )}
                </>
              ) : (
                <>
                  {dialog.license.status !== 'revoked' && dialog.license.activatedAt !== null && (
                    <Button variant="outline" type="button" onClick={() => onChange({ kind: 'extend', license: dialog.license })}>
                      Gia hạn
                    </Button>
                  )}
                  {dialog.license.status !== 'revoked' && (
                    <Button variant="outline" type="button" onClick={() => onChange({ kind: 'unbind', license: dialog.license })}>
                      Đổi máy
                    </Button>
                  )}
                </>
              )}
              {dialog.license.status !== 'revoked' && (
                <Button variant="destructiveGhost" type="button" onClick={() => onChange({ kind: 'revoke', license: dialog.license })}>
                  Thu hồi
                </Button>
              )}
            </div>
          )}

          <Feedback message={error} tone="error" />
        </div>

        {dialog.kind === 'reveal' && (
          <DialogFooter>
            <Button
              variant="ghost"
              type="button"
              disabled={busy}
              onClick={() =>
                runAction(async () => {
                  const res = await mutateLicense({ action: 'reveal', licenseId: dialog.license.licenseId });
                  onChange({
                    kind: 'invite',
                    licenseId: res.licenseId ?? dialog.license.licenseId,
                    mode: 'shared',
                    expiresAt: res.expiresAt ?? dialog.license.expiresAt,
                    code: res.code ?? '',
                    revealed: true,
                  });
                })
              }
            >
              {busy ? 'Đang lấy mã…' : 'Hiện mã'}
            </Button>
            <Button type="button" autoFocus onClick={close} disabled={busy}>
              Đóng
            </Button>
          </DialogFooter>
        )}

        {dialog.kind === 'unbind' && (
          <DialogFooter>
            <Button
              variant="ghost"
              type="button"
              disabled={busy}
              onClick={() =>
                runAction(async () => {
                  const res = await mutateLicense({ action: 'unbind', licenseId: dialog.license.licenseId });
                  onChange({
                    kind: 'invite',
                    licenseId: res.licenseId ?? dialog.license.licenseId,
                    mode: 'trial',
                    expiresAt: res.expiresAt ?? dialog.license.expiresAt,
                    code: res.code ?? '',
                  });
                  await onCompleted('Đã cấp mã cho máy mới.');
                })
              }
            >
              {busy ? 'Đang xử lý…' : 'Xác nhận đổi máy'}
            </Button>
            <Button type="button" autoFocus onClick={close} disabled={busy}>
              Giữ máy cũ
            </Button>
          </DialogFooter>
        )}

        {dialog.kind === 'revoke' && (
          <DialogFooter>
            <Button
              variant="destructiveGhost"
              type="button"
              disabled={busy}
              onClick={() =>
                runAction(async () => {
                  await mutateLicense({ action: 'revoke', licenseId: dialog.license.licenseId });
                  onChange(null);
                  await onCompleted('Đã thu hồi giấy phép.');
                })
              }
            >
              {busy ? 'Đang thu hồi…' : 'Thu hồi giấy phép'}
            </Button>
            <Button type="button" autoFocus onClick={close} disabled={busy}>
              Giữ giấy phép
            </Button>
          </DialogFooter>
        )}

        {dialog.kind === 'toggleMode' && (
          <DialogFooter>
            <Button
              variant="ghost"
              type="button"
              disabled={busy}
              onClick={() =>
                runAction(async () => {
                  await mutateLicense({ action: 'setActivationMode', activationRequired: dialog.nextRequired });
                  onChange(null);
                  await onCompleted(
                    dialog.nextRequired
                      ? 'Đã bật yêu cầu kích hoạt.'
                      : 'Đã tắt kích hoạt — đang ở chế độ miễn phí.'
                  );
                })
              }
            >
              {busy ? 'Đang cập nhật…' : dialog.nextRequired ? 'Bật kích hoạt' : 'Tắt kích hoạt'}
            </Button>
            <Button type="button" autoFocus onClick={close} disabled={busy}>
              Giữ nguyên
            </Button>
          </DialogFooter>
        )}

        {dialog.kind === 'signout' && (
          <DialogFooter>
            <Button variant="destructiveGhost" type="button" onClick={onSignOutConfirm}>
              Đăng xuất
            </Button>
            <Button type="button" autoFocus onClick={close}>
              Ở lại
            </Button>
          </DialogFooter>
        )}

        {(dialog.kind === 'manage' || dialog.kind === 'invite') && (
          <DialogFooter>
            <Button type="button" autoFocus onClick={close}>
              Đóng
            </Button>
          </DialogFooter>
        )}
      </DialogContent>
    </Dialog>
  );
}
