# Chính sách sử dụng và bảo vệ dữ liệu — MedCat

Chỉ dành cho người được đơn vị cấp quyền xử lý hồ sơ trên Medinet. Chính sách này là hướng dẫn sử dụng ứng dụng, không phải ý kiến pháp lý, không thay thế quy chế của đơn vị và không miễn trách nhiệm pháp lý.

1. **Đúng quyền, đúng mục đích.** Dùng tài khoản được cấp cho mình, xử lý tối thiểu dữ liệu cần cho nhiệm vụ. Không tra cứu vì mục đích cá nhân, không chuyển hoặc chia sẻ dữ liệu với người không được phép.
2. **Kiểm tra trước khi ghi.** Đối chiếu đúng hồ sơ và kết quả gốc; không suy diễn ô CLS trống thành kết quả xét nghiệm. Khi chưa xác định Medinet đã ghi hay chưa, kiểm tra hồ sơ trước khi tiếp tục.
3. **Bảo vệ dữ liệu lưu và xuất.** App gửi yêu cầu đến Medinet để đăng nhập, tra cứu và ghi hồ sơ; mặc định không lưu mật khẩu. Lịch sử và bản sao tệp được mã hóa cục bộ bằng Windows. Tệp Excel, PDF và CSV xuất ra không được app mã hóa. Chỉ dùng máy và thư mục được đơn vị cho phép; tuân thủ thời hạn lưu, quy trình sao lưu và xóa dữ liệu của đơn vị.
4. **Báo sự cố.** Nếu ghi sai phiếu, mất thiết bị hoặc nghi ngờ lộ dữ liệu, dừng xử lý và báo ngay đầu mối bảo vệ dữ liệu hoặc quản lý của đơn vị để xử lý theo quy trình.

Từ phiên bản 3.0.12, bản phát hành MedCat đọc thông tin bản mới từ kênh Cloudflare của dự án. Yêu cầu cập nhật không gửi hồ sơ, tài khoản, mã kích hoạt hay token Medinet. Người dùng tự chọn tải và cài bản mới. Các bản cũ có thể kiểm tra thông tin phát hành từ GitHub hoặc chỉ cập nhật thủ công.

Bản dựng từ v3.0.16 hỏi máy chủ của dự án một chế độ chung (bật hoặc tắt yêu cầu kích hoạt) qua yêu cầu rỗng, không gửi tên, CCCD, hồ sơ khám, mật khẩu hay token Medinet. Khi tắt kích hoạt, app dùng miễn phí nếu kết nối xác nhận được chế độ; mất mạng ở lần mở đầu hoặc quá hạn phiên ngắn sẽ tạm khóa các thao tác Medinet. Chỉ khi bật kích hoạt, app mới gửi mã kích hoạt hoặc token giấy phép MedCat và một mã thiết bị ngẫu nhiên tới dịch vụ cấp phép. Các bản phát hành có thống kê sử dụng chỉ gửi mã thiết bị ngẫu nhiên (được băm một chiều trên máy chủ), phiên bản app, chế độ giấy phép và tổng số lượt/dòng theo công cụ (01–05) để theo dõi tình trạng vận hành chung; không bao giờ gửi CCCD, họ tên, hồ sơ khám, tên tệp, tài khoản hoặc mật khẩu Medinet. Bản v3.0.15 không gọi dịch vụ cấp phép.

Trong mục Chỉnh hành chính, phần **Thông tin hành chính** chỉ đọc phiếu đã chọn khi người dùng bấm xem. Sau khi xác minh, app lưu bản đối chiếu tại thời điểm đọc, mã hóa cục bộ bằng DPAPI và tách theo tài khoản Medinet, kể cả nếu không chạy lô. Chỉ tài khoản đã xem có thể mở hoặc xóa từng bản trong lịch sử. Không gửi bản lưu đi hoặc đưa vào tệp xuất. Chỉ đối chiếu hồ sơ thuộc phạm vi được giao và xóa bản lưu khi hết nhu cầu theo quy định của đơn vị.

Nếu người dùng bật **Giữ đăng nhập trên máy này**, app lưu tài khoản, mật khẩu, mã gia hạn phiên (nếu có) và thông tin gắn với thiết bị, mã hóa cục bộ bằng DPAPI theo tài khoản Windows. Không lưu access token hoặc cookie ra đĩa. Khi mở lại, app ưu tiên gia hạn phiên; nếu không có mã hoặc Medinet báo mã hết hạn, app thử đăng nhập bằng thông tin đã lưu. Nếu Medinet từ chối mật khẩu, app xóa thông tin lưu và yêu cầu nhập lại. Chỉ bật trên tài khoản Windows cá nhân. Đăng xuất xóa thông tin đã lưu; đóng cửa sổ không xóa.

## Căn cứ tham chiếu tại Việt Nam

- [Luật Bảo vệ dữ liệu cá nhân số 91/2025/QH15 — bản PDF Chính phủ](https://datafiles.chinhphu.vn/cpp/files/vbpq/2025/7/91-2025-qh15.pdf): xem nghĩa vụ xử lý dữ liệu đúng mục đích, căn cứ xử lý, bảo mật và quyền của chủ thể dữ liệu.
- Nghị định **356/2025/NĐ-CP** quy định chi tiết và biện pháp thi hành Luật Bảo vệ dữ liệu cá nhân. Tra số văn bản tại [Cổng Văn bản Chính phủ](https://vanban.chinhphu.vn/).
- Luật Khám bệnh, chữa bệnh số **15/2023/QH15**: xem **Điều 10** về bí mật thông tin và **Điều 69** về hồ sơ bệnh án khi áp dụng. Tra tại [Cơ sở dữ liệu quốc gia về văn bản pháp luật](https://vbpl.vn/).

Checkbox trước đăng nhập là cam kết của **người thao tác**, không phải sự đồng ý của người bệnh, không xác lập căn cứ xử lý thay cho đơn vị, và không bảo đảm tránh xử phạt. Ứng dụng không lưu một hồ sơ pháp lý riêng về lần tích checkbox. Đơn vị nên rà soát căn cứ, phân quyền, điều khoản thông báo, thời hạn lưu trữ và quy trình sự cố trước khi triển khai.
