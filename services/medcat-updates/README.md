# Kênh cập nhật MedCat trên Cloudflare Workers

Kênh chỉ công bố manifest và bộ cài được chọn. Repo GitHub, mã nguồn, dữ liệu cấp phép và token không được đưa lên Worker. Không cần R2: mỗi file phải nhỏ hơn hoặc bằng **25 MiB** theo giới hạn Workers Static Assets. Workflow GitHub vẫn đóng gói và ký sau khi tạo tag; quy trình này chỉ xác minh và đưa bộ cài đã có lên kênh.

| URL | Hành vi |
|---|---|
| `https://medcat.maintaindev.id.vn/updates/latest.json` | Manifest Tauri `windows-x86_64`, `Cache-Control: no-store`. |
| `https://medcat.maintaindev.id.vn/updates/history.json` | Danh sách phiên bản đã công bố, chỉ chứa số phiên bản, dùng để khôi phục staging trên CI. |
| `https://medcat.maintaindev.id.vn/updates/releases/<version>/MedCat-Windows-x64.exe` | Bộ cài cố định theo phiên bản, `Cache-Control: public, max-age=31536000, immutable, no-transform`. |

Chỉ GET/HEAD, không chuyển hướng hoặc chuyển cookie và credential đến vòng tải tệp, không cho đọc phần bù `Range`. URL `/admin/` và `/v1/` không thuộc Worker này. [Cloudflare xác nhận Route có ưu tiên trên Custom Domain cùng hostname](https://developers.cloudflare.com/workers/configuration/routing/routes/#background); [cấu hình](<wrangler.jsonc>) chỉ đăng ký `medcat.maintaindev.id.vn/updates/*`, không đăng ký Custom Domain mới hoặc sửa DNS, Worker cấp phép, rule Access hay D1. `workers.dev` và URL preview bị tắt.

## Phát hành tự động với GitHub Actions

Workflow **MedCat updater · Cloudflare** tự chạy sau khi **Windows x64** hoàn thành thành công từ tag `medcat-v*` chính chủ. Nó chạy mã trên nhánh mặc định đã duyệt, kiểm tra tag vẫn trỏ đến commit vừa đóng gói và đọc secret trực tiếp từ môi trường production; không truyền token qua job đóng gói hoặc workflow gọi lồng. Có thể bấm **Run workflow** trên `main` để đưa một tag ổn định đã phát hành lên updater. Không di chuyển tag cũ. Nếu job thiếu quyền Cloudflare, bản tải GitHub vẫn dùng được; feed không bị thay đổi.

Cấu hình một lần tại **Settings → Environments → `medcat-updater-production`**:

- **Secret `CLOUDFLARE_API_TOKEN`:** dùng token riêng cho CI với `Account → Workers Scripts: Edit` giới hạn đúng tài khoản MedCat và `Zone → Workers Routes: Edit`, `Zone → Zone: Read` giới hạn đúng zone `maintaindev.id.vn`. Không dùng Global API Key hoặc token đăng nhập Wrangler cá nhân. Lưu trực tiếp qua GitHub, không dán vào chat hay commit.
- **Variable `CLOUDFLARE_ACCOUNT_ID`:** account ID của Worker `medcat-updates`. Biến khóa updater công khai `TAURI_UPDATER_PUBLIC_KEY` tiếp tục lấy từ repository variable đã có.
- Nếu dùng Deployment branches/tags, cho phép nhánh `main` và tag `medcat-v*`. Không cấu hình phê duyệt thủ công nếu muốn CI tự chạy hoàn toàn; giới hạn quyền push tag cho maintainer.

CI dựng lại staging từ danh mục live và các asset đã ký trên GitHub. Lần chuyển đổi đầu tiên nhận đúng các bản 3.0.12–3.0.17 theo feed đang chạy. Mỗi bộ cài cũ phải khớp chữ ký **và** khớp byte với bản trên Cloudflare. Sau khi chuyển đổi, thiếu danh mục hoặc bất kỳ bản cũ nào sẽ làm job dừng. Không đổi file theo URL phiên bản đã công bố, không hạ phiên bản; job kiểm tra cả manifest, chữ ký và danh mục sau deploy. Không dùng Wrangler thủ công đồng thời với workflow này.

## Phát hành thủ công trên Windows

Cần Node.js 26, `gh` đã đăng nhập đúng repo riêng, Wrangler đã đăng nhập đúng Cloudflare account. Không truyền token qua tham số dòng lệnh hoặc qua chat. Nếu phiên `gh` không có quyền đọc repository variable, chủ repo có thể đặt `TAURI_UPDATER_PUBLIC_KEY` bằng **khóa công khai Tauri đã tin cậy** của repo (không dùng khóa lấy từ asset cùng release, không dùng khóa riêng).

Một người hoặc một CI job phát hành tại một thời điểm, trên **cùng staging bền vững**. Khi thực hiện từ root repo:

```powershell
node services/medcat-updates/promote.mjs 3.0.12 --bootstrap
node services/medcat-updates/promote.mjs --check --bootstrap
node services/medcat-license/node_modules/wrangler/bin/wrangler.js deploy --config services/medcat-updates/wrangler.jsonc
node services/medcat-updates/promote.mjs --check --published
```

- Chỉ thêm `--bootstrap` nếu kênh **chưa từng triển khai**. Bỏ cờ này khi nâng phiên bản tiếp theo. Không dùng nó để giải quyết kênh mất kết nối hoặc 404 bất ngờ. Lệnh không xóa phiên bản cũ, không deploy, không đổi Cloudflare config và không chỉnh GitHub release.
- `promote` chỉ đọc bản chính thức `medcat-v<version>` từ `hoangdinhreborn/medcat`, không nhận draft/pre-release. Kiểm tra tên asset, kích thước, SHA-256 GitHub nếu có, chữ ký Ed25519 prehashed BLAKE2b-512 và chữ ký toàn cục Minisign/Tauri xác thực đúng trường `version:` trong trusted comment. Chỉ tải `.exe` và `.exe.sig` sang thư mục tạm; bản staging để công bố có duy nhất `.exe` và `latest.json` chứa chữ ký. Không dùng nội dung release note riêng mặc định; muốn thêm ghi chú công khai, duyệt nội dung rồi truyền `--notes <path>`.
- `--check` đọc cả feed live và file live theo đúng URL đã cố định, so sánh với bản lưu đã ký và xác minh lại mọi file trong staging trước khi triển khai. Từ chối hạ phiên bản và từ chối ghi đè file cùng URL. Cơ chế kiểm tra nằm phía công cụ phát hành; không chạy Wrangler thủ công để vượt kiểm tra và không chạy hai publisher đồng thời.
- **Sao lưu nguyên cả thư mục `stage/` gitignored** trước mỗi lần deploy. `stage/assets/` chứa toàn bộ `.exe` phiên bản đã staging để deploy lần sau giữ mọi URL cũ; `stage/signatures/` là hồ sơ chữ ký để xác minh và nằm ngoài assets. Không xóa installer lịch sử hoặc thay file cùng phiên bản. Nếu mất staging, khôi phục từ bản sao đầy đủ trước khi phát hành tiếp; không khởi tạo lại một thư mục trống lên kênh đang chạy. Nếu cần khôi phục thủ công, lấy đúng từng `.exe`/`.sig` trong danh sách phiên bản đã công bố từ release riêng, đặt vào `stage/assets/updates/releases/<version>/` và `stage/signatures/<version>.sig`, lưu lại nguyên manifest live, sau đó chạy `--check`. Không dùng `--bootstrap` trong trường hợp đó.
- Sau khi deploy, mở feed bằng cache bypass và kiểm tra version, HEAD bộ cài, `/v1/check` và Access trên `/admin/`. Với một bản đã có updater, dùng dữ liệu giả để thử kiểm tra và cài bản tiếp theo. Bản chuyển tiếp cần được cài thủ công một lần nếu trước đây bị tắt updater.

```powershell
node --test services/medcat-updates/test-updates.mjs
```
