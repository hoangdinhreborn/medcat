## MedCat 3.0.24 · Ổn định nền, hàng đợi bền và hoàn thiện luồng dữ liệu

### Ổn định nền (P0)

- Suy giảm giấy phép ngoại tuyến có thời gian ân hạn, chống lùi đồng hồ và giới hạn cứng tối đa 72 giờ. Trong Trung tâm dữ liệu có thể tắt ân hạn hoặc chọn 24–72 giờ (mặc định 72 giờ); giấy phép bị thu hồi hoặc hết hạn vẫn khóa ngay.
- Hàng đợi 2–3 tệp bền qua restart/crash: lưu tiến độ, không gửi lại dòng đã hoàn tất, dừng an toàn khi gặp dòng cần đối chiếu và chỉ tiếp tục sau khi đã xử lý dòng đó. Có thể kéo thả 2–3 tệp Excel/CSV hoặc chọn từ máy.
- Hàng đợi dừng giữa chừng hiển thị đúng tệp còn việc để tiếp tục; tệp đã xong không bị ghi lại. Tệp cuối cùng lỗi hoặc bị dừng sau dòng cuối không còn để lại hàng đợi “kẹt” không thể đóng/tiếp tục.
- Retry CSV chỉ xuất các dòng lỗi/chưa xong, tối đa 12 MB.
- Trung tâm dữ liệu cục bộ: xem dung lượng, đặt lưu trữ theo ngày (0–3.650 ngày), xóa lịch sử/bản lưu/toàn bộ dữ liệu tài khoản, bật xóa lịch sử khi đăng xuất.
- Sao lưu/khôi phục tách theo tài khoản: khôi phục chỉ thay dữ liệu của tài khoản đang đăng nhập, giữ nguyên tùy chọn telemetry và ân hạn ngoại tuyến của thiết bị. Phần mở rộng sao lưu mới là `.medcatbackup`; bản `.sqlite3` cũ vẫn khôi phục được.
- Telemetry có quyền tắt trong Trung tâm dữ liệu; lựa chọn được lưu trên thiết bị và không bị restore/purge ghi đè.
- Chính sách sử dụng và bảo vệ dữ liệu được cập nhật theo giới hạn tệp, ân hạn ngoại tuyến, sao lưu và giới hạn mã hóa xuất tệp.

### Hàng đợi và lịch sử (phase 1–2)

- Lịch sử chạy tải theo trang phía backend (`historyPage`, 12 mục/trang), lọc theo công cụ, trạng thái và từ khóa tên/mã lô; sắp xếp ổn định trước khi phân trang để `total`/`offset` khớp danh sách hiển thị.
- Hỗ trợ chọn nhiều lô để xóa (`deleteHistories`, tối đa 500 mục/lần), kiểm tra toàn bộ trước khi xóa và từ chối nếu có lô đang chạy.
- Gom nhóm lịch sử theo ngày, giữ bộ lọc khi làm mới và cập nhật chi tiết lô đang chọn.
- Nhập liệu và lưu trữ nâng giới hạn lên 20.000 dòng/lô (64 MB dữ liệu dòng trong kho cục bộ); tệp nguồn tối đa 24 MB. Thông báo lỗi và biểu mẫu mẫu đã đồng bộ giới hạn mới.
- Trung tâm dữ liệu hiển thị nhật ký xuất gần đây (định dạng, tên nguồn, số dòng, thời điểm); nhật ký bị xóa theo lưu trữ/xóa dữ liệu và được thay theo bản sao lưu khi khôi phục.

### Tạo phiếu khám

- Tab **Tạo phiếu** có nút **Gửi thử** cho từng dòng hợp lệ và form **Nhập một phiếu** để điền trực tiếp không cần tệp Excel: xác nhận, kiểm tra danh mục và phiếu trùng trên Medinet, gửi một yêu cầu `SAVE` rồi đọc lại phiếu để xác nhận CCCD trước khi báo đã tạo.
- Người chưa có phiếu `mauphieudk` trên Medinet vẫn tạo được phiếu mới (server tự cấp mã công dân); app đọc lại để xác nhận. Phản hồi không xác định, bị từ chối hoặc đọc lại không khớp được báo rõ; app không tự gửi lại và khóa dòng đã gửi trong phiên làm việc.
- Kéo thả 2–3 tệp Excel/CSV vào cửa sổ để tạo hàng đợi.

### Giới hạn đã biết

- **Tạo phiếu hàng loạt chưa bật.** Tab **Tạo phiếu** chỉ gửi thử từng dòng một; chưa có luồng tạo nhiều phiếu tự động. Hợp đồng `SAVE` với `Id=0` mới được kiểm thử bằng fixture giả lập và cần đối chiếu với phản hồi tạo phiếu thật trên Medinet khi thử nghiệm.
- **Xuất báo cáo và sao lưu chưa có mật khẩu/mã hóa ZIP.** Tệp Excel, PDF, CSV xuất ra không được ứng dụng mã hóa. Bản sao lưu `.medcatbackup` là tệp SQLite có các bản ghi được mã hóa bằng DPAPI theo tài khoản Windows hiện tại, nhưng bản thân tệp không có mật khẩu riêng; cần cất giữ trong thư mục được bảo vệ.
- Bản sao lưu là ảnh chụp cơ sở dữ liệu cục bộ trên máy; thao tác khôi phục chỉ thay dữ liệu của tài khoản đang đăng nhập, không thay đổi tài khoản khác hay cài đặt cấp thiết bị.
