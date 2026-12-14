# Medinet Điền nhanh · Chrome / Edge

Tiện ích Manifest V3 thử nghiệm chạy ngay trong trang phiếu Medinet. Giữ nguyên phiên trình duyệt đang dùng; không cần Electron hoặc Tampermonkey.

## Cài bản ZIP

1. Giải nén `Medinet-Dien-Nhanh-Chrome-Edge-v0.1.0.zip` vào thư mục riêng. Không di chuyển thư mục sau khi cài.
2. Mở `chrome://extensions` (Chrome) hoặc `edge://extensions` (Edge), bật **Chế độ nhà phát triển**.
3. Chọn **Tải tiện ích đã giải nén**, trỏ tới thư mục chứa `manifest.json`. Nếu đã bật script Điền nhanh trong Tampermonkey, tạm tắt script đó để tránh hai bảng cùng xuất hiện.
4. Tải lại tab Medinet đã mở, vào một phiếu được hỗ trợ. Bản thử chưa lên kho tiện ích; máy cơ quan có thể không cho phép cài thủ công.

## Cách dùng

Bản thử nhận diện phiếu **Hành chính M2/M3/M4** và **Cận lâm sàng M4**, khi mở đúng đường dẫn phiếu Medinet. Chưa có hỗ trợ bảng tiền sử, nút chọn radio tùy biến hay điền đồng loạt như script cũ. Nếu nút không hiện hoặc ô báo không hỗ trợ, tiếp tục nhập tay như bình thường.

- Mở **Điền nhanh**, chọn **Chọn ô** rồi bấm vào ô có thể sửa. Bản thử chỉ làm việc với một ô mỗi lượt; nút, danh sách tuỳ biến, ô khóa và những phiếu chưa nhận diện được không được hỗ trợ.
- Nhập giá trị đã xác minh. Với một số ô có cấu hình cũ, nút **Dùng gợi ý đã đối chiếu** đưa giá trị vào ô nhập của tiện ích để bạn kiểm tra trước. Gợi ý không phải kết quả của người khám, không được chọn sẵn và không nên dùng nếu chưa đối chiếu dữ liệu gốc.
- **Xem trước**, đối chiếu giá trị đang có và giá trị mới, rồi xác nhận điền. Tiện ích chỉ sửa ô đã chọn, không tự bấm **Lưu**; bạn tự rà soát phiếu và lưu trong Medinet nếu phù hợp.
- Tiện ích chỉ chạy trên máy chủ Medinet được cấu hình, không đọc mật khẩu, không giữ hồ sơ hay gửi yêu cầu mạng riêng; dữ liệu nhập chỉ dùng tạm trong bảng điền. Dùng tài khoản và hồ sơ thuộc phạm vi được cấp.

## Kiểm thử và đóng gói

Từ gốc repo, chạy `node --test browser/medinet-quick-fill/tests/*.test.mjs` để kiểm thử và `& ./browser/medinet-quick-fill/build-zip.ps1` trong PowerShell để đóng gói. ZIP thử chỉ chứa manifest và các tệp được manifest khai báo, không chứa mã desktop.
