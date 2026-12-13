# Phát hành MedCat với cập nhật trong app

MedCat là tên mới của Medinet Tổng hợp. Không đổi `productName` nội bộ của NSIS, `identifier`, tên executable, URL tài sản hay tag kênh updater: các bản đã cài dùng những giá trị này để cập nhật tại chỗ và đọc lại dữ liệu. Tên hiển thị cửa sổ, mục ứng dụng đã cài và lối tắt Start Menu dùng MedCat; một số tiêu đề kỹ thuật của bộ cài cũ vẫn có thể ghi Medinet Tổng hợp.

## Phát beta khi repo là Private

CI vẫn ký bộ cài và xác minh chữ ký, nhưng không bật updater trong app và không đăng manifest cập nhật cho bản private. Chỉ người quản lý cần quyền tải file từ Releases; gửi bộ cài `.exe` qua kênh nội bộ, không chia sẻ token hay cấp quyền repo cho người thử. Bản này không có giới hạn kích hoạt; phân quyền nghiệp vụ vẫn do tài khoản Medinet quyết định. Tệp `.sig` để xác minh phát hành, không cần đưa kèm để chạy bộ cài.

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

## Phát hành và kiểm chứng

1. Tăng phiên bản Tổng hợp đồng nhất ở manifest Node, Cargo, cấu hình Tauri và thêm ghi chú phát hành. Tạo `tong-hop-vX.Y.Z` từ commit đã review; `dien-nhanh-v*` không tham gia luồng này.
2. Kiểm tra workflow công bố bộ cài Windows x64 và manifest cập nhật ở kênh `tong-hop-updater`. Bản địa phương/CI không được ký không bật cài cập nhật trong app.
3. Trên máy Windows thử nghiệm, đóng bản `.exe` chạy trực tiếp, cài bản ký và xác nhận lịch sử/phiên làm việc vẫn dùng được với cùng tài khoản Windows. Sau một bản ký **cao hơn**, mở **Cập nhật → Cập nhật ngay**, xác nhận phiên bản mới, lần mở lại và dữ liệu. Dùng tài khoản/hồ sơ thử; không thực hiện ghi production để thử updater.
