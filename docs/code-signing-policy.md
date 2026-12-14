# Code signing policy

MedCat đang chuẩn bị hồ sơ [SignPath Foundation](https://signpath.org/apply); **chưa được duyệt hoặc ký Authenticode thông qua chương trình này**. Chữ ký `.sig` của kênh cập nhật hiện là chữ ký Tauri, không phải chứng thư xác minh nhà phát hành của Windows.

- Chủ repo `hoangdinhreborn` chịu trách nhiệm quản lý người commit, review đóng góp và phê duyệt từng yêu cầu ký. Trước khi bật SignPath, bật MFA cho mọi vai trò liên quan trên GitHub và SignPath, đồng thời rà soát quyền tạo tag và thay đổi workflow.
- Chỉ gửi artifact tạo tự động từ mã nguồn của đúng repo và tag đã review. Không gửi bản build cục bộ, bản của repo khác, thành phần không có quyền hoặc dữ liệu bệnh nhân. Không cấp cho workflow từ fork quyền truy cập khóa ký hoặc thông tin hạ tầng.
- Trước lần ký đầu tiên, kiểm kê thành phần đi kèm, rà soát `ProductName`/`ProductVersion` của cả EXE và bộ cài. Tên sản phẩm NSIS cũ được giữ vì khả năng cài đè; cần thỏa thuận tên metadata hoặc kiểm thử một cách di chuyển tương thích trước khi gửi artifact. Đánh giá công bố quyền riêng tư ở bước cài đặt và tùy chọn người dùng theo điều kiện SignPath.
- Nếu được phê duyệt, ký Authenticode cho EXE và bộ cài trước, rồi tạo chữ ký cập nhật Tauri trên byte cuối cùng. Không sử dụng chứng thư hay cấu hình từ dự án khác.

Xem [chính sách dữ liệu](<chinh-sach-su-dung.md>), [quy trình phát hành](<tauri-updater-release.md>) và [điều kiện SignPath](https://signpath.org/terms). Người dùng phải có tài khoản và quyền hợp lệ do đơn vị cấp; việc mở mã nguồn không cấp quyền vào Medinet.
