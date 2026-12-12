# Medinet Desktop — Windows x64

| Ứng dụng | Cách dùng |
| --- | --- |
| Medinet Tổng hợp 3.0 | Mở `.exe`, đăng nhập Medinet. Có **Tra cứu CCCD**, **Kết luận KSK**, **Nhập CLS** và **Nơi công tác**. App dùng Tauri/Rust + WebView2, không cần Electron, Node.js hay Tampermonkey để chạy. |
| Medinet Điền nhanh | App riêng, không thay đổi. |

Trước khi đăng nhập Tổng hợp, mở popup và tích xác nhận [chính sách sử dụng và bảo vệ dữ liệu](<docs/chinh-sach-su-dung.md>). Đây không phải sự đồng ý của người bệnh và không thay thế việc đơn vị xác định quyền và căn cứ xử lý.

Nhập ngày dạng **dd/mm/yyyy** hoặc bấm biểu tượng lịch cạnh ô **Từ ngày** và **Đến ngày** để chọn. Tác giả: **hoangdinhreborn**. Mục **Buy me a coffee** hiển thị VietQR MBBank dành cho người muốn ủng hộ tự nguyện. Trong **Kết luận KSK** hoặc **Nhập CLS**, bấm **Tải tệp mẫu Excel** để lấy các cột đúng định dạng. Góc tài khoản hiển thị thời gian token còn lại nếu xác định được; app tự thử gia hạn khi sắp hết hoặc khi Medinet từ chối token. Nếu máy chủ không chấp nhận gia hạn, đăng nhập lại để tiếp tục.

Bấm **Xuất tệp** ở bảng kết quả hoặc chi tiết **Lịch sử chạy** để lưu toàn bộ lô dưới dạng Excel `.xlsx`, PDF hoặc CSV. Excel giữ CCCD dưới dạng văn bản để không mất số 0 đầu. PDF khổ A4 ngang dùng [Noto Sans (SIL OFL)](<apps/tong-hop/src-tauri/fonts/OFL-NotoSans.txt>) và có thể tìm kiếm tiếng Việt. Tệp xuất không được mã hóa; chỉ lưu và chia sẻ theo quy định của đơn vị.

## Nghỉ giữa lô và tiếp tục ngày hôm sau

1. Khi lô đang chạy, bấm đóng cửa sổ. App chờ dòng đang ghi, lưu tiến độ rồi mới thoát.
2. Mở lại, đăng nhập **cùng tên tài khoản Medinet trên cùng tài khoản Windows**. Vào **Lịch sử chạy**, chọn lô, rồi bấm **Tiếp tục**. Không phải chọn lại file nếu bản sao vẫn đọc được.
3. Xem và xác nhận phần còn lại. App không gửi lại dòng đã ghi. Nếu mất điện, buộc đóng hoặc máy chủ không xác nhận yêu cầu, xem các dòng **Cần đối chiếu** trên Medinet trước khi ghi tiếp.

Lịch sử hiển thị số dòng gốc trong file, phiếu đã chọn, trạng thái và ghi chú; có tìm kiếm theo tên tệp và lọc theo trạng thái. Bản sao file nguồn và hồ sơ được lưu **cục bộ** trong `%LOCALAPPDATA%\vn.medinet.tonghop\jobs.sqlite3`, mã hóa nội dung bằng DPAPI của Windows và tách theo tài khoản Medinet. Không lưu mật khẩu, không đồng bộ lịch sử sang máy khác. Trước khi chuyển từ 2.x, hoàn tất lô cũ trong bản cũ; bản Tauri mới không tự nhập bản nháp Electron.

Bản `.exe` chưa ký số, cần WebView2 Runtime (thường được cài sẵn trên Windows 11). Đã kiểm thử với dữ liệu giả; chưa thử ghi trên Medinet thật. Với các lô ghi và chế độ **Từ chối xét nghiệm**, kiểm tra dữ liệu trước khi xác nhận.

## Đóng gói bằng GitHub Actions

- Push vào `main`: [workflow Windows x64](<.github/workflows/windows.yml>) kiểm thử và đóng gói cả hai app thành hai artifact riêng (`medinet-tong-hop-windows-x64` và `medinet-dien-nhanh-windows-x64`, giữ 14 ngày). GitHub nén artifact khi tải từ Actions; để tải `.exe` trực tiếp, dùng [Releases](https://github.com/hoangdinhreborn/medinet-desktop/releases).
- Phát hành Tổng hợp: tạo và đẩy tag `tong-hop-v3.0.0` (hoặc phiên bản mới hơn). Workflow chỉ build Tổng hợp và đính kèm `Medinet-Tong-Hop-Windows-x64.exe`.
- Phát hành Điền nhanh: tạo và đẩy tag `dien-nhanh-v1.0.0` (hoặc phiên bản mới hơn). Workflow chỉ build Điền nhanh và đính kèm `Medinet-Dien-Nhanh-Windows-x64.exe`.
- Mỗi release chỉ có một tệp đính kèm `.exe`; GitHub vẫn có thể hiện liên kết mã nguồn mặc định. Repo và bản phát hành chỉ dành cho tài khoản có quyền truy cập repo private.
- Không cần lưu tài khoản Medinet hoặc token GitHub riêng trong Actions. Kiểm thử dùng dữ liệu giả; không đưa file hồ sơ, bản xuất, SQLite hay khóa ký số vào repo.

## Cấu trúc và phát triển

- **Tổng hợp:** [giao diện](<apps/tong-hop/ui/index.html>), [IPC Tauri](<apps/tong-hop/src-tauri/src/desktop.rs>), [phiên Medinet](<apps/tong-hop/src-tauri/src/medinet/mod.rs>), [nghiệp vụ](<apps/tong-hop/src-tauri/src/domain/mod.rs>), [lô](<apps/tong-hop/src-tauri/src/jobs.rs>), [SQLite/DPAPI](<apps/tong-hop/src-tauri/src/store.rs>).
- **Điền nhanh:** [app riêng](<desktop/fill/main.cjs>). Nguồn Tổng hợp Electron cũ nằm trong `legacy/manager-electron/` để đối chiếu, không tham gia build.
- **Thiết kế:** [token](<docs/design-token.json>), [bố cục](<docs/layout-spec.yaml>), [bảng màu](<docs/design_systems/color_palette.svg>) và [kiểu chữ](<docs/design_systems/typography.svg>).

Từ mã nguồn, cần Rust Windows x64 (MSVC với Windows SDK hoặc GNU với GCC WinLibs), Node.js và WebView2:

```powershell
npm ci
npm run test:core         # Rust và SQLite, dữ liệu giả
npm run package:windows   # Xuất EXE Tổng hợp
npm start                 # Chạy Tổng hợp từ mã nguồn
npm run package:fill      # Đóng gói riêng Điền nhanh nếu cần
```
