# Phát hành MedCat với cập nhật trong app

Ở bản mới, repo là `hoangdinhreborn/medcat` và tệp tải là `MedCat-Windows-x64.exe`. Giữ `productName` nội bộ của NSIS, `identifier` và tên executable để nhận ra bản đã cài và giữ dữ liệu. Từ v3.0.15, vị trí mặc định là `%LOCALAPPDATA%\MedCat`; xem [quy trình kiểm thử chuyển thư mục](<windows-install-migration.md>). Bản v3.0.11 trở về trước cần cài thủ công một lần để chuyển sang kênh Cloudflare từ v3.0.12. Không đổi hay xóa tag lịch sử.

## Phát beta khi repo là Private

CI đóng gói từ tag tin cậy, ký và xác minh chữ ký trước khi đưa bộ cài lên Releases riêng tư. Người quản lý đưa bộ cài đã xác minh lên [kênh Cloudflare](<../services/medcat-updates/README.md>). Kênh này chỉ phân phối bộ cài và metadata cập nhật; không cấp quyền vào repo, không chia sẻ token và không gửi thông tin giấy phép. Bản có cấp phép dùng [dịch vụ giấy phép MedCat](<../services/medcat-license/README.md>); phân quyền nghiệp vụ vẫn do tài khoản Medinet quyết định. Tệp `.sig` để xác minh phát hành, không cần đưa kèm để chạy bộ cài.

## Trước bản cài có ký đầu tiên

Chủ repo tạo và sao lưu một cặp khóa ký Tauri có mật khẩu ở nơi riêng, ngoài checkout. Dùng bản Tauri CLI đã khóa trong repo, ví dụ `npx tauri signer generate --help` để xem tùy chọn tạo khóa và vị trí lưu. Nhập mật khẩu trực tiếp ở terminal tin cậy; không truyền khóa/mật khẩu qua chat, issue, tham số lệnh hoặc tệp được commit.

Thiết lập trong GitHub Actions (**Settings → Secrets and variables → Actions**):

| Loại | Tên | Giá trị |
|---|---|---|
| Secret | `TAURI_SIGNING_PRIVATE_KEY` | Nội dung khóa bí mật đã mã hóa |
| Secret | `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | Mật khẩu của khóa |
| Variable | `TAURI_UPDATER_PUBLIC_KEY` | Toàn bộ nội dung khóa công khai Tauri tương ứng |

Giữ bản sao khóa và mật khẩu trong kho bí mật mà chủ repo có thể khôi phục nếu máy Windows hỏng. Bản sao DPAPI trên máy phát hành chỉ mở được bằng đúng hồ sơ người dùng Windows; GitHub Actions không cho đọc lại secret đã lưu.

Giữ cùng cặp khóa cho các bản sau: app đã cài chỉ tin khóa công khai được đóng gói ở lần phát hành đó. Mất khóa hoặc thay khóa không đúng quy trình có thể buộc người dùng cài thủ công lại. Hạn chế người có quyền phát hành tag và sửa workflow; không chia sẻ các secrets với môi trường build không tin cậy. Đây là chữ ký xác minh của Tauri Updater, không phải chứng chỉ Authenticode hay bảo đảm Windows SmartScreen sẽ không hiện cảnh báo.

## Windows Unknown Publisher

Bản beta hiện không có Authenticode. Nếu Windows báo **Unknown Publisher**, kiểm tra bộ cài bằng `Get-AuthenticodeSignature -FilePath .\MedCat-Windows-x64.exe`; trạng thái `NotSigned` nghĩa là chữ ký `.sig` của Tauri không xác minh được nhà phát hành cho Windows. Khi có chứng thư Authenticode tin cậy, ký executable trước khi đóng gói, ký bộ cài cuối cùng, rồi mới tạo `.sig` Tauri trên đúng byte của bộ cài đã ký. Không đưa chứng thư/khóa riêng vào repo. Authenticode xác minh danh tính nhà phát hành; không bảo đảm SmartScreen bỏ cảnh báo nếu tập tin chưa có uy tín.

## Phát hành và kiểm chứng

1. Tăng phiên bản Tổng hợp đồng nhất ở manifest Node, Cargo, cấu hình Tauri và thêm ghi chú phát hành. Tạo `medcat-vX.Y.Z` từ commit đã review; `dien-nhanh-v*` không tham gia luồng này.
2. Kiểm tra workflow phát hành bộ cài Windows x64 vào Releases riêng tư. Sau đó quảng bá đúng bộ cài và chữ ký đã xác minh theo [hướng dẫn kênh Cloudflare](<../services/medcat-updates/README.md>). Bản địa phương hoặc CI không phải tag phát hành không bật updater.
3. Trên máy Windows thử nghiệm, đóng bản `.exe` chạy trực tiếp, cài bản ký và xác nhận lịch sử/phiên làm việc vẫn dùng được với cùng tài khoản Windows. Sau một bản ký **cao hơn**, mở **Cập nhật → Cập nhật ngay**, xác nhận phiên bản mới, lần mở lại và dữ liệu. Dùng tài khoản/hồ sơ thử; không thực hiện ghi production để thử updater.
