# Kiểm thử chuyển thư mục cài MedCat trên Windows

Dùng Windows Sandbox, VM hoặc tài khoản Windows thử nghiệm riêng. Không thử gỡ/cài đè trên máy đang chạy lô MedCat. Bộ cài chỉ chuyển **thư mục chương trình**; dữ liệu cục bộ vẫn thuộc định danh ứng dụng `vn.medinet.tonghop`. Không tự đổi tên thư mục cũ bằng File Explorer.

| Kịch bản | Điều kiện đạt |
| --- | --- |
| Cài mới | Tên và thư mục mặc định là MedCat; chạy từ Start Menu; trình gỡ cài đặt trỏ đúng vị trí. |
| Nâng từ vị trí mặc định cũ | Cài đè và cập nhật trong app đều chạy bản mới từ vị trí MedCat. Không có hai mục gỡ cài đặt. Giữ lịch sử thử và dữ liệu cục bộ của cùng tài khoản Windows. |
| Nâng từ thư mục tự chọn | Không tự chuyển thư mục tự chọn. |
| Đã có thư mục đích hoặc dữ liệu không nhận diện được | Không ghi đè, trộn hoặc xóa dữ liệu không thuộc bộ cài. |
| Từ chối hoặc cài lỗi | Không coi lần chuyển thất bại là đã cập nhật thành công. Kiểm tra vẫn có đường phục hồi mà không xóa lịch sử. |
| Gỡ và cài lại | Gỡ đúng thư mục chương trình và lối tắt; không chủ động xóa dữ liệu MedCat nếu người dùng không yêu cầu. |

Dùng fixture giả để thử lịch sử và dữ liệu. Không thực hiện ghi thật lên Medinet để kiểm thử bộ cài.
