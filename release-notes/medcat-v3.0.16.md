## MedCat 3.0.16 · Chế độ kích hoạt điều khiển từ trang quản trị

- App hỏi chế độ sử dụng (`POST /v1/mode`) từ dịch vụ quản trị khi mở và định kỳ mỗi 60 giây.
- **Khi quản trị tắt kích hoạt (mặc định):** app chạy miễn phí và ẩn nút **Giấy phép** ngay khi xác nhận được chế độ.
- **Khi quản trị bật kích hoạt:** các máy đang chạy chuyển sang yêu cầu mã mời còn hạn trong vòng tối đa 5 phút.
- **An toàn khi mất mạng:** nếu chưa xác nhận được chế độ khi mới mở app hoặc khi hết hạn phiên ngắn 5 phút mà mất kết nối, app tạm khóa các thao tác Medinet cho tới khi có mạng và bấm **Kiểm tra lại**. Vẫn cần tài khoản Medinet được cấp.
- Từ v3.0.12, bấm **Cập nhật** trong app sau khi lô đã lưu xong. Bộ cài có chữ ký Tauri cho kênh cập nhật, chưa có Authenticode.
