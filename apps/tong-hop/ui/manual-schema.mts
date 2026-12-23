import { z } from './zod.mjs';
import type { IntakeCatalogs, ManualIntakeRow } from './contracts.mjs';

export type ManualField = keyof ManualIntakeRow;
export type ManualErrors = Partial<Record<ManualField, string>>;
export type ManualValidation =
  | { ok: true; value: ManualIntakeRow }
  | { ok: false; errors: ManualErrors };

export const MANUAL_FIELD_ORDER: readonly ManualField[] = [
  'cccd', 'fullName', 'birthDate', 'gender', 'phone', 'examDate', 'address',
  'province', 'ward', 'subject', 'location', 'payment', 'examMethod', 'labStatus',
];

const controlChars = /[\u0000-\u001f\u007f-\u009f\u202a-\u202e\u2066-\u2069]/;
const formulaStart = /^[=+\-@＝＋－＠]/;
const dateShape = /^(?:(\d{2})\/(\d{2})\/(\d{4})|(\d{4})-(\d{2})-(\d{2}))$/;

/** Parse dd/mm/yyyy or yyyy-mm-dd into an ISO date within the same 1900–2100 window the backend enforces. */
export function toIsoDate(value: string): string | null {
  const match = dateShape.exec(value.trim());
  if (!match) return null;
  const [year, month, day] = match[3]
    ? [match[3], match[2], match[1]]
    : [match[4], match[5], match[6]];
  const iso = `${year}-${month}-${day}`;
  const parsed = new Date(`${iso}T00:00:00Z`);
  if (!Number.isFinite(parsed.getTime()) || parsed.toISOString().slice(0, 10) !== iso) return null;
  if (iso < '1900-01-01' || iso > '2100-12-31') return null;
  return iso;
}

function plainText(label: string) {
  return z.string().trim()
    .min(1, `Thiếu ${label}.`)
    .superRefine((value, ctx) => {
      if (!value) return;
      if (controlChars.test(value)) {
        ctx.addIssue({ code: 'custom', message: `Ô ${label} chứa ký tự điều khiển; hãy nhập văn bản một dòng.` });
      } else if (formulaStart.test(value)) {
        ctx.addIssue({ code: 'custom', message: `Ô ${label} có công thức hoặc giá trị không đọc được; hãy nhập giá trị văn bản.` });
      } else if ([...value].length > 255) {
        ctx.addIssue({ code: 'custom', message: `Ô ${label} dài hơn 255 ký tự.` });
      }
    });
}

function catalogChoice(label: string, allowed: ReadonlySet<string>) {
  return z.string().trim()
    .min(1, `Chọn ${label}.`)
    .superRefine((value, ctx) => {
      if (value && !allowed.has(value)) {
        ctx.addIssue({ code: 'custom', message: `${label} không nằm trong danh mục.` });
      }
    });
}

function dateText(label: string) {
  return z.string().trim()
    .min(1, `Thiếu ${label}.`)
    .superRefine((value, ctx) => {
      if (value && !toIsoDate(value)) {
        ctx.addIssue({ code: 'custom', message: `${label} không hợp lệ. Dùng dd/mm/yyyy.` });
      }
    });
}

export function createManualRowSchema(catalogs: IntakeCatalogs, wards: readonly { id: number }[]) {
  const ids = (items: readonly { id: number }[]) => new Set(items.map(item => String(item.id)));
  return z.object({
    cccd: z.string().trim()
      .min(1, 'Thiếu CCCD.')
      .superRefine((value, ctx) => {
        if (value && (!/^\d{12}$/.test(value) || /^0+$/.test(value))) {
          ctx.addIssue({ code: 'custom', message: 'CCCD phải có đúng 12 chữ số và không toàn số 0.' });
        }
      }),
    fullName: plainText('Họ tên')
      .refine(value => /\p{L}/u.test(value), 'Họ tên phải có ít nhất một chữ cái.'),
    birthDate: dateText('Ngày sinh'),
    gender: catalogChoice('Giới tính', ids(catalogs.genders)),
    phone: z.string().trim()
      .min(1, 'Thiếu Số điện thoại.')
      .superRefine((value, ctx) => {
        if (value && !/^0\d{9}$/.test(value)) {
          ctx.addIssue({ code: 'custom', message: 'Số điện thoại phải có 10 chữ số và bắt đầu bằng 0.' });
        }
      }),
    address: plainText('Địa chỉ'),
    province: catalogChoice('Tỉnh/Thành', ids(catalogs.provinces)),
    ward: catalogChoice('Xã/Phường', ids(wards)),
    examDate: dateText('Ngày khám'),
    subject: catalogChoice('Đối tượng', ids(catalogs.subjects)),
    location: catalogChoice('Địa điểm khám', ids(catalogs.locations)),
    payment: catalogChoice('Chi trả', ids(catalogs.payments)),
    examMethod: catalogChoice('Hình thức khám', ids(catalogs.methods)),
    labStatus: catalogChoice('Tình trạng xét nghiệm', ids(catalogs.labs)),
  }).superRefine((row, ctx) => {
    const birth = toIsoDate(row.birthDate);
    const exam = toIsoDate(row.examDate);
    if (birth && exam && birth > exam) {
      ctx.addIssue({ code: 'custom', path: ['examDate'], message: 'Ngày sinh không được sau ngày khám.' });
    }
  });
}

export function validateManualRow(
  input: ManualIntakeRow,
  catalogs: IntakeCatalogs,
  wards: readonly { id: number }[],
): ManualValidation {
  const parsed = createManualRowSchema(catalogs, wards).safeParse(input);
  if (parsed.success) return { ok: true, value: parsed.data };
  const errors: ManualErrors = {};
  for (const issue of parsed.error.issues) {
    const field = issue.path?.[0];
    if (typeof field === 'string' && !(field in errors)) {
      errors[field as ManualField] = issue.message;
    }
  }
  return { ok: false, errors };
}
