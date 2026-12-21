import { z } from 'zod';
import { expiryAfterVietnamDate, formatVietnamDateIso } from '@/lib/format';

export const DAY_LIMIT = 3650;
export const SHARED_CODE_PATTERN = /^(?!mci_[A-Za-z0-9_-]{43}$)[A-Za-z0-9_-]{12,64}$/u;

export const trialDaysSchema = z.object({
  days: z
    .number({ message: 'Nhập số ngày nguyên từ 1 đến 3650.' })
    .int('Nhập số ngày nguyên từ 1 đến 3650.')
    .min(1, 'Số ngày tối thiểu là 1.')
    .max(DAY_LIMIT, `Số ngày tối đa là ${DAY_LIMIT}.`),
});

export type TrialDaysValues = z.infer<typeof trialDaysSchema>;

export const createSharedSchema = z
  .object({
    customCode: z
      .string()
      .trim()
      .refine(
        (value) => value === '' || SHARED_CODE_PATTERN.test(value),
        'Mã tùy chọn phải gồm 12–64 ký tự chữ, số, "_" hoặc "-" (không bắt đầu theo định dạng mci_…).'
      ),
    expiryDate: z
      .string()
      .regex(/^\d{4}-\d{2}-\d{2}$/u, 'Chọn ngày hết hạn hợp lệ.'),
  })
  .superRefine((data, ctx) => {
    const now = Date.now();
    const today = formatVietnamDateIso(now);
    const maxDate = formatVietnamDateIso(now + DAY_LIMIT * 86_400_000 - 86_400_000);
    if (data.expiryDate < today || data.expiryDate > maxDate || Number.isNaN(expiryAfterVietnamDate(data.expiryDate))) {
      ctx.addIssue({
        code: z.ZodIssueCode.custom,
        path: ['expiryDate'],
        message: 'Ngày hết hạn phải từ hôm nay trở đi và trong vòng 10 năm.',
      });
    }
  });

export type CreateSharedValues = z.infer<typeof createSharedSchema>;

export const setExpirySchema = z
  .object({
    expiryDate: z
      .string()
      .regex(/^\d{4}-\d{2}-\d{2}$/u, 'Chọn ngày hết hạn hợp lệ.'),
  })
  .superRefine((data, ctx) => {
    const now = Date.now();
    const today = formatVietnamDateIso(now);
    const maxDate = formatVietnamDateIso(now + DAY_LIMIT * 86_400_000 - 86_400_000);
    if (data.expiryDate < today || data.expiryDate > maxDate || Number.isNaN(expiryAfterVietnamDate(data.expiryDate))) {
      ctx.addIssue({
        code: z.ZodIssueCode.custom,
        path: ['expiryDate'],
        message: 'Ngày hết hạn phải từ hôm nay trở đi và trong vòng 10 năm.',
      });
    }
  });

export type SetExpiryValues = z.infer<typeof setExpirySchema>;
