## MedCat 3.1.0 · Theo dõi lô từ điện thoại qua mã QR

- Thêm nút **Kết nối điện thoại** sau khi đăng nhập. Mở một lô đang chuẩn bị, xem trước hoặc đang chạy rồi bấm nút để MedCat tạo kết nối HTTPS đi ra dịch vụ MedCat Remote và hiện **mã QR dùng một lần**. Không cần VPN, connector riêng hay nhập địa chỉ trên máy khách.
- Quét QR bằng Safari hoặc Chrome để xem tiến độ lô được chia sẻ: trạng thái, số dòng tổng hợp, thứ tự tệp và lần chạy. Điện thoại có thể gửi **yêu cầu dừng** đúng lần chạy đang xem hoặc **yêu cầu bắt đầu**; yêu cầu bắt đầu chỉ là lời nhắc, mọi thao tác ghi vẫn phải kiểm tra và xác nhận trên Windows.
- Giới hạn dữ liệu: trang điện thoại không hiện tên tệp, CCCD, tên người bệnh, chi tiết kết quả hay thông tin đăng nhập. QR hết hạn sau 5 phút và dùng một lần; phiên ghép tối đa 8 giờ và tự kết thúc khi đổi phiên Medinet, đăng xuất, đóng app hoặc cài bản cập nhật. Có thể bấm **Ngắt kết nối** trên Windows để thu hồi quyền ngay mà không dừng lô.
- Lỗi kết nối, QR hết hạn, mất mạng hoặc thu hồi được báo rõ trên Windows và trang điện thoại; khi mất mạng, trang khóa điều khiển trên trạng thái cũ và không tự gửi lại yêu cầu.

### Điều kiện sử dụng

- Dịch vụ MedCat Remote dùng chung phải được quản trị viên triển khai trước tại `remote.maintaindev.id.vn` theo [hướng dẫn MedCat Remote](<../docs/mobile-remote-relay.md>) và [quy trình pilot](<../services/medcat-remote/README.md>). Bản mặc định để `RELAY_ENABLED=off`; chỉ bật pilot sau khi đã giới hạn phạm vi, kiểm thử với dữ liệu giả và được đơn vị chấp thuận.
- Máy Windows vẫn phải bật, không ngủ và giữ phiên Medinet còn hiệu lực. Điện thoại không ghi dữ liệu trực tiếp; kết quả ghi chỉ do MedCat trên Windows thực hiện sau xác nhận.

### Kế thừa từ MedCat 3.0.24

Bản 3.1.0 bao gồm các thay đổi của 3.0.24: hàng đợi 2–3 tệp bền qua restart/crash, kéo thả tệp, giới hạn 20.000 dòng/lô, Trung tâm dữ liệu (dung lượng, lưu trữ, xóa, sao lưu/khôi phục), tùy chọn tắt telemetry, giới hạn ân hạn giấy phép ngoại tuyến và form **Nhập một phiếu** kèm **Gửi thử** ở tab Tạo phiếu. Xem chi tiết tại [ghi chú phát hành 3.0.24](<medcat-v3.0.24.md>).
