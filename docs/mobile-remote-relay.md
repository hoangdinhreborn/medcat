# MedCat Remote · kết nối qua trang chung

## Trải nghiệm

Người vận hành mở một lô trên Windows rồi bấm **Kết nối điện thoại**. Nếu kết nối thành công, MedCat hiện một QR dùng một lần. Quét QR bằng camera và mở Safari/Chrome: trang hiện tiến độ của đúng lô đã chia sẻ. Không cần VPN, connector riêng, nhập địa chỉ hoặc nhập mã. Máy Windows vẫn phải bật và có Internet. Việc ghi hồ sơ vẫn cần người vận hành xác nhận trên Windows.

## Ranh giới dữ liệu

- Windows khởi tạo kết nối HTTPS đi ra địa chỉ cố định của MedCat Remote theo thao tác bấm nút; không lắng nghe cổng hay mở router.
- Mỗi nút bấm chia sẻ một lô trong đúng phiên Medinet. Relay giữ các kết nối tách biệt bằng ID ngẫu nhiên, QR đủ entropy + dùng một lần. Trình duyệt nhận quyền theo phiên ghép này, không theo công cụ, tên máy hay tài khoản Medinet.
- Chỉ cho phép trạng thái, số dòng tổng hợp, thứ tự tệp, mã lần chạy ngẫu nhiên và hai hành động hẹp. Không gửi tệp, tên tệp, dữ liệu hồ sơ, khóa thiết bị, mật khẩu, mã phiên Medinet, lịch sử hay IPC tùy ý.
- QR là quyền truy cập tạm thời: **người quét đầu tiên** có thể xem tiến độ và yêu cầu dừng lô. Không gửi ảnh QR; dùng **Ngắt kết nối** trên Windows nếu nghi lộ mã. Khi mất mạng, web khóa điều khiển trên trạng thái cũ và không tự gửi lại yêu cầu.
- **Dừng** chỉ áp dụng cho đúng lần chạy, theo cơ chế dừng tại điểm an toàn của MedCat. **Yêu cầu bắt đầu** chỉ gửi thông báo; không có API cho điện thoại duyệt hoặc khởi động lệnh ghi.

## Triển khai

Một Worker + Durable Objects cho toàn bộ khách; `remote.maintaindev.id.vn` là hostname dành riêng. Người quản trị MedCat triển khai dịch vụ một lần trước khi phát hành bộ cài thử nghiệm. Khách không cần tài khoản Cloudflare. Không đổi Worker cấp phép/cập nhật hoặc trỏ hostname này vào Tunnel của một máy khách. Không bật trang đăng nhập Cloudflare Access trên đường dẫn QR của relay.

**Pilot mặc định tắt.** [Cấu hình Worker](<../services/medcat-remote/wrangler.jsonc>) để `RELAY_ENABLED=off`, không có `workers.dev` và không ghi log payload. Chỉ bật pilot sau khi đã giới hạn đăng ký desktop ở Cloudflare cho nhóm thử nghiệm (ví dụ allowlist nguồn cho `/api/desktop/*`), kiểm tra ngưỡng tải và chặn ngoài phạm vi. `/s/*` cần mở được từ trình duyệt điện thoại; chỉ QR hợp lệ mới cấp phiên. Rate limit tại edge là hạn mức gần đúng theo điểm hiện diện, không thay cho kiểm soát đăng ký thiết bị hoặc hạn ngạch chung khi mở cho toàn bộ khách hàng. Nhịp HTTPS ngắn chỉ chạy trong lúc chia sẻ; cần đo chi phí/tải trước khi mở rộng.

Chỉ thử đầu cuối với dữ liệu giả trước khi bật cho hồ sơ thật. Phải kiểm tra hai máy chia sẻ đồng thời không thể dùng phiên/QR của nhau, QR không được tái dùng, mất mạng/thu hồi chặn điều khiển, và không ghi trước xác nhận Windows. Không triển khai pilot trên hồ sơ thật nếu đơn vị chưa chấp thuận việc xử lý tiến độ tổng hợp qua nhà cung cấp dịch vụ.

Xem [quy trình triển khai pilot](<../services/medcat-remote/README.md>). Sau khi người quản trị kiểm tra pilot thật, đặt biến GitHub Actions `MEDCAT_REMOTE_PILOT_VERIFIED=true` mới có thể phát hành prerelease tiếp theo. Workflow còn kiểm tra trang HTTPS có phản hồi trước khi công bố. Artifact CI dùng cho thử nghiệm nội bộ; không thay thế bước xác minh này.
