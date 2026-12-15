## MedCat 3.0.17 · Hàng đợi nhiều tệp và thêm tùy chọn hành chính

- **Công cụ 01–04:** chọn 2–3 tệp để xử lý tuần tự. Tra cứu chỉ đọc và lưu kết quả riêng cho từng tệp. Với tác vụ ghi, xem trước từng tệp rồi xác nhận cả hàng đợi; phiếu trùng bị chặn trước khi ghi.
- **04 · Chỉnh hành chính:** thêm Phường/Xã của địa chỉ hiện tại, Ngày khám mới, Đối tượng khám và Địa điểm khám. Bỏ trống để giữ nguyên. Chỉ hỗ trợ phiếu M2/M3 theo tuyến `mauphieudk`; nếu chọn trường mới, app bỏ qua phiếu M4. Phường/Xã phải thuộc tỉnh/thành hiện có. Đối tượng khám chỉ thay giá trị đơn; ngày mới tách riêng khoảng ngày tìm phiếu.
- **Đối chiếu khi ghi:** app kiểm tra lại phiếu trước khi lưu và đọc lại đúng phiếu để xác minh. Dừng trước tệp tiếp theo nếu bạn bấm dừng, ghi thất bại hoặc kết quả chưa xác minh được. Tệp đã bắt đầu có lịch sử riêng; các tệp đang chờ không tự chạy sau khi mở lại app.
- **Cài đặt:** dùng `MedCat-Windows-x64.exe` hoặc nút **Cập nhật** trong app sau khi lô đã lưu xong. Bản cập nhật có chữ ký Tauri; bộ cài chưa có Authenticode.

Kiểm thử ngoại tuyến với dữ liệu giả; không dùng hồ sơ thật để thử các thay đổi.
