<div align="center">

<img src="apps/tong-hop/src-tauri/icons/icon.png" alt="MedCat" width="96" height="96">

# MedCat

Công cụ hỗ trợ đối chiếu và xử lý hồ sơ khám sức khỏe trên Medinet.<br>**MedCat** là ứng dụng Windows x64 cho tác vụ hàng loạt; **Điền nhanh** là userscript Tampermonkey dùng ngay trên phiếu Medinet.

[![Windows x64 CI](https://github.com/hoangdinhreborn/medcat/actions/workflows/windows.yml/badge.svg?branch=main)](https://github.com/hoangdinhreborn/medcat/actions/workflows/windows.yml)
[![Latest Release](https://img.shields.io/github/v/release/hoangdinhreborn/medcat?filter=medcat-v*&label=Release&color=4338CA)](https://github.com/hoangdinhreborn/medcat/releases/latest)

[**Tải MedCat mới nhất**](https://github.com/hoangdinhreborn/medcat/releases/latest) · [**Tất cả bản phát hành**](https://github.com/hoangdinhreborn/medcat/releases) · [Có gì mới](<release-notes/medcat-v3.1.0.md>) · [Chính sách bảo vệ dữ liệu](<docs/chinh-sach-su-dung.md>) · [Code signing policy](<docs/code-signing-policy.md>) · [Apache-2.0](<LICENSE>)

</div>

| Ứng dụng | Phạm vi | Bản tải |
| --- | --- | --- |
| **MedCat** | Tra cứu CCCD, kết luận KSK, nhập CLS và cập nhật nơi công tác. | [MedCat mới nhất](https://github.com/hoangdinhreborn/medcat/releases/latest) |
| **Medinet Điền nhanh · Tampermonkey** | Điền nhanh ngay trên phiếu Medinet, không tự lưu. | [Cài từ Gist](https://gist.github.com/hoangdinhreborn/32dc3479d83b93af88bafe23f5c91363/raw/medinet-dien-nhanh.user.js) · [Mã nguồn](<medinet-dien-nhanh.user.js>) |

### Đồng bộ Tampermonkey lên Gist

[Workflow đồng bộ Gist](<.github/workflows/medinet-userscript-gist.yml>) chạy khi mã userscript thay đổi trên `main`. Trong repository, vào **Settings → Secrets and variables → Actions** và tạo repository secret **`MEDINET_GIST_TOKEN`**. Dùng personal access token **classic** của tài khoản sở hữu Gist, chỉ chọn quyền **`gist`**. Không dùng `GITHUB_TOKEN`.

Sau khi thêm secret, vào **Actions → Publish Medinet userscript to Gist → Run workflow** trên nhánh `main` để đồng bộ ngay. Tăng `@version` mỗi lần phát hành để Tampermonkey nhận bản mới.

## Bắt đầu với MedCat

1. Tải và mở `MedCat-Windows-x64.exe` từ mục **Assets** của bản MedCat. Cần **Microsoft Edge WebView2 Runtime**; thường đã có sẵn trên Windows 11. Với bản thử, nhận bộ cài trực tiếp từ người quản lý, chạy bộ cài rồi mở **MedCat** từ Start Menu. Windows vẫn có thể cảnh báo nếu bộ cài không có chữ ký Authenticode.
2. Đọc chính sách, tích xác nhận rồi đăng nhập bằng tài khoản Medinet do đơn vị cấp. Không cần cài Electron, Node.js hoặc Tampermonkey để chạy MedCat.
3. Chọn công cụ, nhập ngày theo `dd/mm/yyyy` hoặc mở lịch, rồi đối chiếu kết quả xem trước. Cả bốn công cụ có nút **Tải tệp mẫu Excel**. Mẫu **Kết luận KSK** và **Chỉnh hành chính** có danh sách thả xuống theo tên; vẫn nhận mã số từ tệp cũ. Mẫu **Tra cứu** chỉ cần cột CCCD/CMND.
4. Chỉ xác nhận ghi sau khi kiểm tra hồ sơ. Nếu cần báo cáo, chọn **Xuất tệp** ở bảng kết quả hoặc trong **Lịch sử chạy**. App xuất toàn bộ lô ra Excel, PDF hoặc CSV. Excel giữ số 0 đầu của CCCD; PDF A4 ngang có thể tìm kiếm chữ tiếng Việt.

### Hàng đợi 2–3 tệp · Công cụ 01–04

Từ v3.0.17, bấm **Chọn 2–3 tệp** trong một công cụ.

Bản 3.0.24 bổ sung: kéo thả 2–3 tệp Excel/CSV, lưu và khôi phục hàng đợi sau restart/crash, nút **Tiếp tục hàng đợi** để không ghi lại dòng/tệp đã xong, giới hạn 20.000 dòng/lô, trung tâm dữ liệu/dung lượng/retention/xóa hàng loạt/sao lưu-khôi phục, quyền opt-out telemetry trong UI và nút **Gửi thử** tạo phiếu từng dòng ở tab **Tạo phiếu**. Các tệp dùng chung tùy chọn của công cụ; không nhập kèm danh sách dán. MedCat xử lý từng tệp theo thứ tự hiển thị, mỗi lần chỉ chạy một hàng đợi.

- **01 · Tra cứu:** bấm **Tra cứu cả hàng đợi**. Chọn từng tệp đã hoàn tất để xem hoặc xuất kết quả; mỗi tệp có mục riêng trong **Lịch sử chạy**.
- **02–04:** mở **Xem trước** của từng tệp rồi bấm **Ghi cả hàng đợi**. App chặn nếu trùng phiếu giữa các tệp hoặc còn dòng lỗi/chưa chọn đúng phiếu. Với CLS, dòng từ chối xét nghiệm vẫn cần xác nhận rõ vì có thể xóa kết quả cũ.
- Nếu dừng, gặp lỗi ghi hoặc không xác minh được kết quả, app không chuyển sang tệp sau. Tệp đã bắt đầu ghi giữ tiến độ riêng; tệp chưa bắt đầu cần chọn và xem trước lại nếu đóng hàng đợi hoặc thoát app.

### Theo dõi lô từ điện thoại

Từ v3.1.0, mở lô đang chuẩn bị, xem trước hoặc đang chạy trên Windows rồi bấm **Kết nối điện thoại** và quét mã QR dùng một lần bằng Safari/Chrome. Điện thoại xem được tiến độ tổng hợp, thứ tự tệp và gửi yêu cầu dừng hoặc yêu cầu bắt đầu; mọi thao tác ghi vẫn kiểm tra và xác nhận trên Windows. Không cần VPN hay cài ứng dụng trên điện thoại. Dịch vụ MedCat Remote dùng chung phải được quản trị viên triển khai và bật pilot trước khi dùng với hồ sơ thật — xem [hướng dẫn MedCat Remote](<docs/mobile-remote-relay.md>) và [quy trình pilot](<services/medcat-remote/README.md>).

### 01 · Tra cứu

Bấm **Chi tiết** ở dòng khớp CCCD/CMND để xem các trường nghiệp vụ mà báo cáo Medinet trả về. Excel/CSV đưa mỗi trường vào cột riêng, giữ đúng mã cột nguồn; PDF có phụ lục chi tiết. Giá trị `null` hoặc trường không có ở dòng đó để trống. App không truy thêm hồ sơ, tải tệp đính kèm hay xuất dữ liệu phiên. Nếu lô có nhiều cột hoặc trường vượt giới hạn xử lý, app sẽ báo rõ. Lô cũ vẫn xem được bản tóm tắt; chạy tra cứu lại nếu cần lưu các trường mở rộng.

### 04 · Chỉnh hành chính

Dán danh sách CCCD/CMND và chọn **Nơi công tác**, **Hình thức khám** hoặc **Hình thức chi trả** cần thay đổi; lựa chọn **Giữ nguyên** không ghi đè. Với Excel/CSV, dùng cột `CCCD`, `Hình thức khám`, `Hình thức chi trả`; ghi tên đầy đủ hoặc mã Medinet. Hai cột để trống không lấy giá trị từ danh sách dán. Nếu chọn **Nơi công tác** chung, app áp dụng lựa chọn đó cho cả tệp và danh sách dán; để **Giữ nguyên** nếu không muốn đổi.

Mặc định xử lý phiếu mới nhất. App dùng danh mục chi trả theo mẫu của phiếu: các lựa chọn chung được quy đổi sang mã riêng của M4 (`5052`, `5053`, `5054`). **Người sử dụng lao động chi trả** chỉ có ở M2/M3; phiếu M4 yêu cầu mục này sẽ bị bỏ qua. Chỉ đổi sang **Nguồn khác** khi phiếu đã có diễn giải. Kiểm tra trước khi xác nhận ghi; nếu lần đọc lại không khớp, app đánh dấu **Cần đối chiếu**, không tự gửi lại.

Ở bước 2, các trường hiển thị ngay bên dưới các tùy chọn hành chính hiện có: **Phường/Xã hiện tại**, **Ngày khám mới**, **Đối tượng khám** hoặc **Địa điểm khám**. Bỏ trống để giữ nguyên. Đổi phường/xã cần chọn đúng tỉnh/thành đang có trên phiếu và chọn xã/phường trong danh mục Medinet tải theo tỉnh đó; app không đổi tỉnh hay địa chỉ nơi công tác. Ngày khám mới tách riêng khoảng ngày tìm kiếm; phiếu có giờ ngoài định dạng ngày đã xác minh sẽ không được ghi. Đối tượng khám chọn theo tên; trước khi xem trước và ghi, app dò đúng một mã trong danh mục Medinet của biểu mẫu, không dùng số từ giao diện để ghi. Phiếu có nhiều đối tượng không bị ghi đè. M2/M3/M4 dùng chung ô Đối tượng khám. Nếu danh mục của phiếu không có tên đã chọn, app giữ nguyên cả phiếu. Nếu chọn đổi phường/xã, ngày khám hoặc địa điểm khám, app vẫn bỏ qua phiếu M4.

Các lựa chọn mới và **Nơi công tác** dùng chung cho hàng đợi; hình thức khám và chi trả vẫn lấy từ từng dòng trong tệp. App hiển thị giá trị trước/sau, kiểm tra phiếu lại trước khi ghi và đọc lại đúng phiếu sau khi ghi. Nếu kết quả không khớp, app đánh dấu **Cần đối chiếu**, không tự gửi lại. Bốn tùy chọn này có từ v3.0.17.

Trong lô **Xem trước**, chọn đúng phiếu rồi bấm **Thông tin hành chính** để đối chiếu. Khi đọc và xác minh thành công, MedCat lưu bản đối chiếu cùng thời điểm xem, kể cả khi chưa chạy lô. Vào **Lịch sử chạy → Đối chiếu hành chính** để tìm theo tên phiếu hoặc nguồn, xem thời điểm lưu và xóa từng bản. Đây là dữ liệu tại thời điểm đọc, không phải kết quả ghi hay dữ liệu hiện tại trên Medinet. **Chưa có dữ liệu** nghĩa là phiếu không trả giá trị có thể hiển thị cho mục đó. Bản lưu được mã hóa trên máy, tách theo tài khoản Medinet, không xuất kèm báo cáo. Tối đa 5.000 bản lưu mỗi tài khoản; đọc lại cùng phiếu trong cùng dòng/lô cập nhật bản lưu hiện có.

### Tạo phiếu khám · Kiểm tra và gửi thử

Chọn tab **Tạo phiếu**, cạnh **Nơi công tác**. Có hai cách nhập cho mẫu `mauphieudk`: tải mẫu `.xlsx` có hướng dẫn rồi nhập Excel/CSV, hoặc điền trực tiếp form **Nhập một phiếu** (không cần tệp). App kiểm tra trường bắt buộc, danh mục đã biết và trùng CCCD + ngày trong tệp. Ở cột **Xã/Phường**, nhập tên đầy đủ hoặc ID Medinet nếu đã biết. Ví dụ: **Tỉnh Tuyên Quang** (`5`) và **Xã Yên Cường** (`351`). Bấm **Đối chiếu Xã/Phường** để kiểm tra theo tỉnh; app không gửi thông tin người khám và không tự sửa tệp Excel. Xuất kết quả kiểm tra cục bộ dưới dạng Excel hoặc CSV; tệp xuất không được mã hóa.

Mỗi dòng hợp lệ có nút **Gửi thử**; form nhập tay có nút **Gửi tạo phiếu**. Sau khi xác nhận, app kiểm tra lại danh mục, đối chiếu phiếu trùng trên Medinet, rồi chỉ gửi đúng một `SAVE` tạo phiếu. Nếu Medinet chưa có phiếu `mauphieudk` nào cho CCCD này, app vẫn gửi tạo mới (server tự cấp mã công dân) và đọc lại phiếu vừa tạo để xác nhận đúng CCCD trước khi báo đã tạo; phản hồi không rõ ràng được báo là chưa xác định và không tự gửi lại. Mỗi dòng chỉ gửi thử một lần trong phiên làm việc.

### Kiểm tra dữ liệu, so sánh và xử lý dòng lỗi

- **Kiểm tra dữ liệu** đọc tệp hoặc danh sách ngay trên máy. App báo dòng lỗi, dòng trùng và cột thiếu; khi còn lỗi, app không truy vấn Medinet. Ở bước **Xem trước**, bạn có thể xác nhận tiếp tục nếu chỉ còn lưu ý.
- Sau khi xem trước Kết luận, CLS hoặc Nơi công tác, chọn đúng phiếu rồi bấm **So sánh**. Cột **Hiện tại** là dữ liệu báo cáo tại thời điểm đối chiếu; **Chưa xác minh** không có nghĩa là ô đang trống.
- Trong **Xuất tệp → Tải riêng dòng lỗi**, app tạo CSV dành cho các dòng xác định chưa ghi. Sửa CSV rồi tạo lô mới, giữ CCCD dạng văn bản trong Excel và không chèn lại các dòng đã xử lý. App từ chối xuất nếu không xác minh được dòng gốc hoặc cùng định danh có trạng thái không thể tách an toàn. Dòng **Cần đối chiếu** không được tự chạy lại.

### Giữ đăng nhập

Tích **Giữ đăng nhập trên máy này** trước khi đăng nhập nếu bạn dùng tài khoản Windows cá nhân. App lưu tài khoản, mật khẩu và mã gia hạn phiên được mã hóa bằng DPAPI. Khi mở lại, app ưu tiên gia hạn; nếu mã hết hạn hoặc không có, app thử đăng nhập lại một lần. Nếu đã dùng tính năng này từ bản cũ, cần đăng nhập thủ công một lần với tùy chọn được bật để lưu thêm mật khẩu. **Đăng xuất** để xóa thông tin đã lưu. Không bật trên máy dùng chung hoặc tài khoản Windows dùng chung.

### Tạm dừng và tiếp tục lô

Đóng cửa sổ khi cần nghỉ: app chờ dòng đang ghi rồi lưu tiến độ. Mở lại trên cùng tài khoản Windows, đăng nhập cùng tài khoản Medinet, vào **Lịch sử chạy** và bấm **Tiếp tục**. Nếu bản sao nguồn còn đọc được, bạn không cần chọn lại tệp. Các dòng đã ghi không được gửi lại. Hãy kiểm tra trực tiếp trên Medinet nếu một dòng được đánh dấu **Cần đối chiếu** trước khi chạy tiếp.

## Cập nhật và tính năng mới

- **MedCat v3.0.12 trở lên:** dùng mục **Cập nhật** trong app. MedCat kiểm tra kênh Cloudflare và xác minh chữ ký bộ cài; bạn chọn lúc cài, app không bắt đầu cài khi đang xử lý lô. Người dùng v3.0.11 trở về trước cần cài đè bản chuyển tiếp một lần. Không cần tài khoản GitHub hay quyền vào kho mã nguồn.
- **Trên GitHub:** chọn **Watch → Custom → Releases** ở đầu repo để nhận tin khi có bản phát hành. Kênh nhận tin do [cài đặt thông báo GitHub](https://docs.github.com/en/subscriptions-and-notifications/get-started/configuring-notifications#configuring-your-watch-settings-for-an-individual-repository) của bạn quyết định.
- **Chuyển từ bản `.exe` chạy trực tiếp:** đóng MedCat cũ, nhận bộ cài beta từ người quản lý và cài một lần bằng cùng tài khoản Windows. Không xóa thư mục dữ liệu. Bộ cài giữ nguyên mã ứng dụng và vị trí dữ liệu; đăng nhập cùng tài khoản Medinet để tiếp tục lô đã lưu. Điền nhanh không thay đổi.

## Bảo mật và sử dụng đúng quyền

- Chỉ xử lý hồ sơ trong phạm vi được đơn vị giao. Xác nhận trong app không thay cho sự đồng ý của người bệnh hoặc trách nhiệm xác định căn cứ xử lý của đơn vị.
- App chỉ lưu mật khẩu nếu bạn bật **Giữ đăng nhập trên máy này**. Bản sao tệp và lịch sử lô được mã hóa bằng DPAPI của Windows, lưu cục bộ và phân tách theo tài khoản Medinet. Dữ liệu bản Electron 2.x không tự nhập vào Tauri.
- MedCat chỉ truy cập kênh Cloudflare riêng để kiểm tra bản cập nhật, không gửi danh tính, giấy phép hoặc dữ liệu hồ sơ cho kênh cập nhật. Các yêu cầu Medinet vẫn dùng phiên đăng nhập Medinet được cấp. Bản xuất Excel, PDF và CSV **không được mã hóa**; lưu và chia sẻ theo quy định của đơn vị.
- Kiểm thử dùng dữ liệu giả. Không đưa hồ sơ, bản xuất, cơ sở dữ liệu, mật khẩu hoặc khóa ký số lên repo hay vào báo cáo lỗi công khai.

## Phát triển và phát hành

- **MedCat:** [giao diện](<apps/tong-hop/ui/index.html>) · [IPC Tauri](<apps/tong-hop/src-tauri/src/desktop.rs>) · [nghiệp vụ Rust](<apps/tong-hop/src-tauri/src/domain/mod.rs>) · [lưu lô và DPAPI](<apps/tong-hop/src-tauri/src/store.rs>).
- **Điền nhanh:** [userscript Tampermonkey](<medinet-dien-nhanh.user.js>).
- **Thiết kế:** [token](<docs/design-token.json>) · [bố cục](<docs/layout-spec.yaml>) · [bảng màu](<docs/design_systems/color_palette.svg>) · [kiểu chữ](<docs/design_systems/typography.svg>).

[Workflow Windows x64](<.github/workflows/windows.yml>) kiểm thử và đóng gói MedCat trên `main`. Artifacts trên Actions được giữ 14 ngày; tag `medcat-v*` phát hành bộ cài `.exe` tại Releases. MedCat dùng bộ cài NSIS theo người dùng Windows. Trước khi phát hành, quản trị viên cần thiết lập [khóa ký và quy trình updater](<docs/tauri-updater-release.md>). Nếu phát hành MedCat, cập nhật ghi chú trong thư mục `release-notes/` theo tag, ví dụ [ghi chú v3.0.1](<release-notes/tong-hop-v3.0.1.md>).

<details>
<summary>Các lệnh chạy từ mã nguồn</summary>

Cần Node.js, Rust Windows x64 (MSVC với Windows SDK hoặc GNU với GCC WinLibs) và WebView2.

```powershell
npm ci
npm run test:desktop       # Kiểm thử ngoại tuyến
npm start                  # Chạy MedCat
npm run package:windows    # Đóng gói MedCat trên máy nếu cần
```

</details>

## Hỗ trợ và đóng góp

- Gửi lỗi hoặc đề xuất không nhạy cảm qua [GitHub Issues](https://github.com/hoangdinhreborn/medcat/issues). Ghi phiên bản app, phiên bản Windows và các bước tái hiện bằng dữ liệu giả. Không đăng CCCD, hồ sơ, ảnh chụp chứa dữ liệu bệnh nhân, tệp xuất, thông tin đăng nhập hoặc token.
- Với lỗ hổng bảo mật hoặc nghi ngờ lộ dữ liệu, **không mở issue công khai**. Báo riêng cho người quản trị repo qua kênh liên hệ của đơn vị; đồng thời làm theo quy trình báo sự cố của đơn vị nếu có dữ liệu bị ảnh hưởng.
- Mã nguồn do dự án sở hữu theo [Apache-2.0](<LICENSE>); xem [NOTICE](<NOTICE>) về ngoại lệ và thành phần bên thứ ba. Giấy phép mã nguồn không cấp quyền truy cập hệ thống Medinet hay hồ sơ người bệnh. Bản `v3.0.16` trở đi cho phép quản trị bật/tắt chế độ kích hoạt từ trang quản trị và yêu cầu kết nối mạng để xác minh chế độ khi mở app (vẫn cần tài khoản Medinet được cấp). Khi bật kích hoạt, dùng mã thử một máy hoặc mã dùng chung theo hạn quản trị; không chia sẻ mã công khai. Xem [hướng dẫn quản trị Cloudflare](<services/medcat-license/README.md>).

## Buy me a coffee

Tác giả: [hoangdinhreborn](https://github.com/hoangdinhreborn). Nếu ứng dụng giúp bạn tiết kiệm thời gian, bạn có thể ủng hộ tự nguyện qua **MBBank · 0329997881**. Việc ủng hộ không ảnh hưởng đến quyền sử dụng ứng dụng. Mã VietQR không đặt sẵn số tiền; hãy kiểm tra tên người nhận trước khi xác nhận.

![VietQR MBBank cho số tài khoản 0329997881](<apps/tong-hop/ui/vietqr-mbbank.svg>)
