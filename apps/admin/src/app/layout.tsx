import type { Metadata } from 'next';
import './globals.css';

export const metadata: Metadata = {
  title: 'Quản trị · MedCat',
  description: 'Bảng điều khiển thống kê sử dụng ẩn danh và quản lý giấy phép MedCat.',
};

export default function RootLayout({ children }: Readonly<{ children: React.ReactNode }>) {
  return (
    <html lang="vi">
      <body className="min-h-dvh">{children}</body>
    </html>
  );
}
