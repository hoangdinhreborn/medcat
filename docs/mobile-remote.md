# MedCat · điều khiển từ điện thoại (beta QR qua VPN/Tunnel)

Hướng dẫn này dành cho beta `medcat-beta-v3.0.21-qr.1`. Bản dùng [trang chung MedCat Remote](<mobile-remote-relay.md>) không dùng cấu hình VPN/Tunnel riêng trên mỗi máy khách.

Điện thoại dùng Safari/Chrome; không cần cài ứng dụng. MedCat trên Windows vẫn chạy lô, lưu dữ liệu và giao tiếp với Medinet. Máy Windows phải bật, không ngủ và giữ phiên Medinet còn hiệu lực.

## Dùng qua Internet, không cần VPN

Sau khi quản trị viên cấu hình **Cloudflare Tunnel + Access** theo hướng dẫn bên dưới:

1. Trên Windows, mở lô đã đối chiếu hoặc lô đang chạy, chọn **Điện thoại**, nhập `https://remote.maintaindev.id.vn` rồi chọn **Tạo mã QR ghép cặp**.
2. Trên điện thoại, mở `https://remote.maintaindev.id.vn` trong Safari hoặc Chrome và đăng nhập Access bằng email được cấp quyền. Sau đó quét QR bằng camera và mở trong **cùng trình duyệt**. Nếu Access yêu cầu đăng nhập lại, đăng nhập xong rồi quét lại. QR dùng một lần, hết hạn sau 5 phút; nếu hết hạn thì tạo QR mới, không gửi ảnh QR cho người khác.
3. So sánh **mã đối chiếu** trên hai màn hình, rồi bấm **Mã khớp · Chấp nhận** trên Windows. Không nhập mã này trên điện thoại và không nhập tài khoản Medinet trên trang remote.

Điện thoại chỉ xem trạng thái, số dòng và thứ tự tệp trong lô được chia sẻ. Không hiện tên tệp, CCCD, tên người bệnh, chi tiết kết quả hoặc thông tin đăng nhập.

- **Yêu cầu bắt đầu** gửi lời nhắc sang Windows, không trực tiếp chạy lô. Người vận hành vẫn phải kiểm tra và xác nhận ghi trên Windows; với dòng từ chối xét nghiệm, xác nhận riêng vẫn bắt buộc.
- **Yêu cầu dừng** áp dụng cho đúng lần chạy đang xem. Dòng đã gửi có thể hoàn tất; không hoàn tác ghi. Mất mạng không có nghĩa lô đã dừng.
- **Điện thoại → Ngắt kết nối** thu hồi quyền ngay nhưng không dừng lô. Phiên ghép cặp dài tối đa 8 giờ và chấm dứt khi đổi phiên Medinet, đóng app, đăng xuất hoặc cài cập nhật. Yêu cầu bắt đầu hết hạn sau 5 phút hoặc khi nội dung xem trước thay đổi.

## Thiết lập Internet một lần trên máy Windows

Chỉ triển khai khi đơn vị cho phép truy cập từ xa và xử lý lưu lượng qua Cloudflare. Dùng hostname riêng cho MedCat Remote, không sửa hostname cấp phép/cập nhật hiện tại. MedCat luôn chỉ lắng nghe `127.0.0.1:17389` khi bật ghép cặp. **Không** mở cổng router/firewall, dùng IP công khai hay dùng Quick Tunnel không có Access.

1. **Tạo Access trước khi thêm DNS/route.** Trong Cloudflare Zero Trust → **Access controls → Applications**, tạo app Self-hosted cho toàn bộ `remote.maintaindev.id.vn`. Chỉ thêm chính xác email hoặc nhóm được phép. Chọn nhà cung cấp danh tính của đơn vị có MFA, hoặc dùng One-time PIN qua email nếu đơn vị cho phép. Không dùng Everyone, Bypass hoặc đường dẫn được miễn, kể cả `/api/*`. Đặt thời hạn đăng nhập phù hợp và sao lại Team name, AUD từ ứng dụng Access.
2. Trong **Networking → Tunnels**, tạo tunnel riêng; chạy `cloudflared` theo lệnh cài dành cho Windows trong Dashboard, **trên đúng máy chạy MedCat**. Nhập lệnh có token trên máy đó, không dán token vào chat, repo hay log. Tunnel kết nối đi ra Cloudflare; không cần cổng vào.
3. Thêm **Published application route** hostname `remote.maintaindev.id.vn` → **HTTP** `127.0.0.1:17389`. Trong phần thông số của route, bật **Protect with Access**, dùng đúng Team name và AUD của app bước 1 để `cloudflared` xác minh token trước khi chuyển vào MedCat. Nếu cần HTTP Host Header, đặt đúng `remote.maintaindev.id.vn`; giữ nguyên `Origin` từ trình duyệt và chỉ cho HTTPS ở phía người dùng. Không cấu hình cache cho hostname này, không chèn script bên thứ ba như Rocket Loader hoặc trình theo dõi.
4. Kiểm tra bằng cửa sổ riêng tư và mạng 4G/5G **trước khi dùng hồ sơ thật**: trang `/`, `/api/status` và `/api/pair` đều phải bị Access chặn nếu chưa đăng nhập. Email ngoài danh sách phải bị từ chối. Sau đăng nhập đúng, trang ghép mở được nhưng trạng thái lô chỉ hiện sau khi ghép và xác nhận trên Windows. Dùng lô dữ liệu giả để thử yêu cầu chạy (không tự ghi), dừng (không chạy tệp sau), mã hết hạn và thu hồi.

Bật chuyển hướng HTTP → HTTPS cho riêng hostname này. Khi cần chặn từ xa ngay, thu hồi phiên ở MedCat và dừng connector hoặc gỡ route; không gỡ chính sách Access để “tạm sửa lỗi” khi route vẫn hoạt động.

Tham khảo [tạo ứng dụng Access](https://developers.cloudflare.com/cloudflare-one/access-controls/applications/http-apps/self-hosted-public-app/), [tạo Tunnel từ Dashboard](https://developers.cloudflare.com/cloudflare-one/networks/connectors/cloudflare-tunnel/get-started/create-remote-tunnel/) và [Protect with Access](https://developers.cloudflare.com/cloudflare-one/networks/connectors/cloudflare-tunnel/configure-tunnels/origin-parameters/#access). Nếu đơn vị dùng tunnel quản lý cục bộ, có thể bắt đầu với [mẫu ingress yêu cầu xác thực Access](<mobile-remote-cloudflared.example.yml>).

## Tuỳ chọn: dùng trong VPN của đơn vị

Đặt reverse proxy trên cùng máy Windows, cấp hostname nội bộ và chứng chỉ được điện thoại tin cậy. Firewall và ACL chỉ cho thiết bị VPN được cấp quyền tới cổng HTTPS; không cho truy cập từ Wi‑Fi thường hoặc Internet. Proxy toàn bộ host riêng tới `http://127.0.0.1:17389`, giữ nguyên `Host` và `Origin`, ghi đè `X-Forwarded-Proto` thành `https`. Không ghi log cookie, request body hay nội dung phản hồi.

Ví dụ Caddy (thay hostname, địa chỉ VPN và đường dẫn chứng chỉ):

```caddyfile
{
    auto_https disable_redirects
}

https://medcat-vpn.example.org {
    bind 10.8.0.20
    tls C:/MedCatVPN/cert.pem C:/MedCatVPN/key.pem
    reverse_proxy 127.0.0.1:17389 {
        header_up X-Forwarded-Proto https
    }
}
```
