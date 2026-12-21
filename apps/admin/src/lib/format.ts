const DAY_MS = 86_400_000;
const VN_OFFSET_MS = 7 * 3_600_000;

const numberFormatter = new Intl.NumberFormat('vi-VN');
const dateTimeFormatter = new Intl.DateTimeFormat('vi-VN', {
  dateStyle: 'short',
  timeStyle: 'short',
  timeZone: 'Asia/Ho_Chi_Minh',
});
const dateFormatter = new Intl.DateTimeFormat('vi-VN', {
  dateStyle: 'short',
  timeZone: 'Asia/Ho_Chi_Minh',
});

export function isValidInstant(ms: unknown): ms is number {
  return typeof ms === 'number' && Number.isSafeInteger(ms) && ms > 0 && ms <= 8_640_000_000_000_000;
}

export function formatNumber(value: number): string {
  return numberFormatter.format(value);
}

export function formatDateTime(ms: unknown): string {
  return isValidInstant(ms) ? dateTimeFormatter.format(ms) : '—';
}

export function formatVietnamDateIso(ms: number): string {
  return new Date(ms + VN_OFFSET_MS).toISOString().slice(0, 10);
}

export function formatShortDay(isoDay: string): string {
  const parts = isoDay.split('-');
  return parts.length === 3 ? `${parts[2]}/${parts[1]}` : isoDay;
}

export function expiryAfterVietnamDate(date: string): number {
  if (!/^\d{4}-\d{2}-\d{2}$/u.test(date)) return Number.NaN;
  const midnight = Date.parse(`${date}T00:00:00+07:00`);
  return isValidInstant(midnight) && formatVietnamDateIso(midnight) === date ? midnight + DAY_MS : Number.NaN;
}

export function formatLicenseExpiry(mode: string | undefined, expiresAt: number | null): string {
  if (!isValidInstant(expiresAt)) return '—';
  if (mode === 'shared' && (expiresAt + VN_OFFSET_MS) % DAY_MS === 0) {
    return `Hết ngày ${dateFormatter.format(expiresAt - 1)}`;
  }
  return formatDateTime(expiresAt);
}

export const LICENSE_STATUS_LABELS: Record<string, string> = {
  unactivated: 'Chưa kích hoạt',
  active: 'Đang hoạt động',
  expired: 'Hết hạn',
  unbound: 'Chờ đổi máy',
  revoked: 'Đã thu hồi',
};

export const TOOL_LABELS: Record<string, string> = {
  lookup: '01 · Tra cứu',
  conclusion: '02 · Kết luận',
  cls: '03 · Cận lâm sàng',
  workplace: '04 · Chỉnh hành chính',
  intake: '05 · Tạo phiếu',
};

export const LICENSE_MODE_LABELS: Record<string, string> = {
  free: 'Miễn phí',
  trial: 'Dùng thử (1 máy)',
  shared: 'Dùng chung',
  other: 'Chế độ khác',
};
