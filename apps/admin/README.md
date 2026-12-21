# MedCat Admin (Next.js)

Trang quản trị Next.js (App Router, `output: 'export'`, `basePath: '/admin'`), dùng Tailwind CSS, các thành phần `shadcn/ui` (Radix + `cva`), `react-hook-form`, `zod` và `recharts`.

## Cấu trúc thư mục

- `src/app/`: Entry App Router (`layout.tsx`, `page.tsx`, `globals.css`).
- `src/components/ui/`: Các thành phần giao diện dùng lại theo chuẩn `shadcn/ui` (`button`, `card`, `badge`, `dialog`, `input`, `label`, `select`, `tabs`, `table`).
- `src/components/layout/`, `src/components/common/`: Khung header và thành phần dùng chung (`AdminHeader`, `Feedback`).
- `src/features/analytics/`: Kiểu dữ liệu và màn hình thống kê sử dụng ẩn danh (`AnalyticsOverview`).
- `src/features/licenses/`: Schema Zod, kiểu dữ liệu, bảng danh sách và hộp thoại React Hook Form quản lý giấy phép (`LicenseDirectory`, `LicenseActionDialog`).
- `src/lib/`: Tiện ích định dạng (`format.ts`, `utils.ts`) và lớp gọi API (`lib/api/{client,analytics,licenses}.ts`).

## Lệnh phát triển

```bash
npm install
npm run typecheck
npm run build
```

Để đóng gói vào Worker `medcat-license`, chạy `npm --prefix services/medcat-license run build:admin`.
