# MedCat · điều khiển từ điện thoại qua VPN

Điện thoại dùng trình duyệt Android/iOS; không cần cài ứng dụng. MedCat trên Windows vẫn chạy lô, lưu dữ liệu và giao tiếp với Medinet. Máy Windows phải bật, không ngủ, và giữ phiên Medinet còn hiệu lực.

## Dùng trên điện thoại

1. Kết nối điện thoại vào VPN của đơn vị. Trên Windows, mở lô đã đối chiếu hoặc lô đang chạy; chọn **Điện thoại** trên thanh công cụ, nhập địa chỉ HTTPS nội bộ do quản trị viên cấp, rồi chọn **Tạo mã QR**.
2. Quét mã bằng camera điện thoại. So sánh mã hiện trên hai màn hình, rồi chọn **Mã khớp · Chấp nhận** trên Windows. Mã QR dùng một lần, hết hạn sau 5 phút; không chụp hoặc gửi mã cho người khác.
3. Điện thoại chỉ xem trạng thái, số dòng và thứ tự tệp trong lô được chia sẻ. Không hiện tên tệp, CCCD, tên người bệnh, chi tiết kết quả hoặc thông tin đăng nhập.
4. **Yêu cầu bắt đầu** gửi lời nhắc sang Windows cho lô đã đủ điều kiện xem trước; điện thoại không trực tiếp chạy lô. Trên Windows, mở đúng lô, kiểm tra rồi dùng nút ghi và hộp xác nhận như thông thường. Nếu lô có dòng từ chối xét nghiệm, vẫn phải xác nhận riêng trên Windows.
5. **Yêu cầu dừng** gửi tín hiệu dừng cho đúng lần chạy mà điện thoại đang xem. Dòng đã gửi có thể hoàn tất; không hoàn tác ghi, không tự chạy tệp kế tiếp. Khi mất kết nối, kiểm tra trên Windows: mất kết nối không có nghĩa lô đã dừng.

Để thu hồi quyền của điện thoại, chọn **Điện thoại → Ngắt kết nối** trên Windows. Việc này không dừng lô. Phiên điện thoại tối đa 8 giờ và cũng chấm dứt khi đổi phiên Medinet, đóng app, đăng xuất hoặc cài bản cập nhật. Yêu cầu bắt đầu hết hạn sau 5 phút hoặc khi nội dung xem trước thay đổi. Ngắt kết nối và tạo QR mới để chia sẻ lô khác; mặc định tính năng tắt và không nhớ phiên ghép cặp sau khi mở lại app.

## Thiết lập cho quản trị viên

MedCat chỉ lắng nghe **`127.0.0.1:17389`** khi bật ghép cặp. Không mở cổng này ra mạng. Chạy reverse proxy **trên cùng máy Windows**, cấp một tên DNS riêng và chứng chỉ HTTPS được cả Android/iOS tin cậy. Chỉ cho thiết bị được phép trong VPN tới cổng HTTPS của proxy bằng VPN ACL và Windows Firewall; không chuyển tiếp cổng từ Internet, không cấu hình tunnel công khai và không bỏ qua cảnh báo chứng chỉ.

- Trang mobile và API phải dùng cùng origin gốc, ví dụ `https://medcat-vpn.example.org`. Nhập đúng origin vào MedCat (không có đường dẫn, query hoặc fragment).
- Proxy toàn bộ host dành riêng này tới `http://127.0.0.1:17389`. Giữ đúng `Host` bên ngoài. **Ghi đè** `X-Forwarded-Proto` thành `https` thay vì chuyển tiếp giá trị từ máy khách; giữ nguyên `Origin` của trình duyệt. Không chia sẻ host với ứng dụng bên thứ ba và không ghi log cookie, body hay phản hồi.
- Tắt truy cập công khai và HTTP trực tiếp. Kiểm tra đường đi từ mạng VPN thật (bao gồm IPv6 nếu có), từ Wi‑Fi thường và từ Internet. Chỉ thiết bị được cấp quyền qua VPN mới thấy trang ghép cặp. Chỉ thiết bị đã ghép cặp mới xem được tình trạng lô.

Ví dụ **Caddy** (thay hostname, địa chỉ bind và đường dẫn chứng chỉ bằng thông số do đơn vị cấp; nếu VPN đi qua gateway, dùng địa chỉ/cổng ingress đúng thiết kế của đơn vị):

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

Trước khi dùng hồ sơ thật, thử với dữ liệu giả: quét và so mã trên cả iOS/Android, kiểm tra không đọc được khi chưa ghép hoặc đã thu hồi, yêu cầu chạy không tự ghi, và yêu cầu dừng không làm chạy tệp tiếp theo. Không đăng mã QR ghép cặp, ảnh hồ sơ hoặc log nhạy cảm vào GitHub Issues.
