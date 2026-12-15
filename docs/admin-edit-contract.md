# Mục 04 · Xác minh trước khi mở thêm trường ghi

Phạm vi: **Phường/Xã của địa chỉ hiện tại**, **Ngày khám**, **Đối tượng khám** và **Địa điểm khám** trên phiếu đã tồn tại. Phần **Thông tin hành chính** chỉ dùng để đối chiếu; có trường đọc được không có nghĩa là đã chứng minh ghi được.

| Tùy chọn | Trường cần đối chiếu | Điều kiện để mở ghi |
| --- | --- | --- |
| Phường/Xã hiện tại | `DiaChiHienTai_XaPhuong`, tỉnh/thành cha `DiaChiHienTai_Tinh` | Xác minh xã thuộc đúng tỉnh của phiếu ngay trước khi ghi; đọc lại cả xã và tỉnh. Không tự đổi tỉnh, địa chỉ văn bản hay xã/phường nơi công tác. |
| Ngày khám | `NgayKham` | Xác minh cách Medinet lưu ngày/giờ và ảnh hưởng tới danh sách theo khoảng ngày. Đọc lại bằng đúng phiếu, không tìm lại theo ngày sau khi đổi. |
| Đối tượng khám | `DoiTuong_M13` | Xác minh kiểu giá trị, danh mục theo mẫu và cách lưu khi có nhiều lựa chọn; không tự xóa đối tượng đang có. |
| Địa điểm khám | `DoiTuongKham` | Xác minh trường và mã danh mục trên biểu mẫu tương ứng. Không nhầm với Đối tượng khám hoặc Hình thức khám. |

## Phạm vi triển khai và xác minh

Mẫu lưu được cung cấp xác nhận tuyến cập nhật phiếu đã tồn tại `mauphieudk` (dùng cho M2/M3), bốn tên trường, các giá trị dạng chuỗi và phản hồi chứa ID phiếu. Không đưa payload cá nhân vào kho mã. M4 dùng tuyến khác nên khi chọn trường mới, MedCat bỏ qua cả phiếu M4. Đổi ngày chỉ hỗ trợ giá trị hiện có theo định dạng ngày lúc nửa đêm không kèm múi giờ; đổi Đối tượng khám chỉ hỗ trợ giá trị đơn.

Ngoại tuyến, dùng phiếu giả để kiểm thử đọc trước, phản hồi lưu và đọc lại. Phản hồi lưu thành công không tự chứng minh giá trị đã thay đổi. MedCat yêu cầu trả đúng ID và đọc lại qua ID phiếu; nếu không khớp, dừng hàng đợi với trạng thái Cần đối chiếu. Để kiểm chứng trực tiếp hoặc mở rộng sang M4, chỉ dùng môi trường thử được phép và dữ liệu giả. Mẫu lưu khi tạo phiếu hoặc bộ chọn Tampermonkey không chứng minh đường cập nhật trên mẫu khác.

Không gửi nguyên HAR, cookie, token, mã hồ sơ, tên, CCCD, ngày sinh hay địa chỉ người bệnh. Thay định danh bằng giá trị giả nhất quán giữa các bước; giữ kiểu dữ liệu và giữ nguyên các mã danh mục công khai đang kiểm tra. Ghi rõ kết quả xác minh xem các trường không chọn có giữ nguyên hay không.

Khi triển khai, kiểm thử ngoại tuyến cả trường hợp đọc trước không đầy đủ (không ghi), lưu được và đọc lại khớp, lưu có phản hồi nhưng đọc lại sai/thiếu (cần đối chiếu, không tự thử lại), ô trống giữ nguyên và hàng đợi không chạy tiếp sau kết quả không xác minh được.
