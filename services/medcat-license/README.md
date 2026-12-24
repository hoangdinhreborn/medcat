# Dịch vụ dùng thử MedCat · Cloudflare Workers + D1

Dịch vụ cấp phép không có đăng ký công khai. API công khai chỉ kích hoạt và kiểm tra; trang quản trị xác thực bằng Cloudflare Access. API cấp phép không nhận tên, email, CCCD, hồ sơ khám, mật khẩu, token Medinet hay dấu vân tay phần cứng; không log người dùng, IP, body, token hoặc mã trong code. Cloudflare dùng IP kết nối để giới hạn thử mã chung và vẫn có thể xử lý dữ liệu mạng ở tầng nền tảng.

## API MedCat

Chỉ nhận **HTTPS POST** với `Content-Type: application/json`, tối đa **1024 byte**, không có query. Client tạo `deviceId` ngẫu nhiên 16–128 ký tự ASCII `[A-Za-z0-9_-]`; không lấy từ hồ sơ, phần cứng hay tài khoản Medinet. Mã thử `mci_…`, mã chung và token `mct_…` là bí mật. Mã giấy phép `mcl_…` chỉ để liên hệ quản trị, không cấp quyền API. Không công bố bất kỳ mã nào kèm hồ sơ.

| Đường dẫn | JSON gửi | JSON thành công (`200`) |
| --- | --- | --- |
| `/v1/mode` | `{}` | `{"activationRequired":…, "serverTime":…, "validUntil":…}` |
| `/v1/activate` | `{"code":…, "deviceId":…}` | `{"licenseToken":…, "licenseId":…, "serverTime":…, "expiresAt":…, "validUntil":…}` |
| `/v1/check` | `{"licenseToken":…, "deviceId":…}` | `{"licenseId":…, "serverTime":…, "expiresAt":…, "validUntil":…}` |

Mục **Chế độ kích hoạt MedCat** trên trang quản trị cho phép bật hoặc tắt yêu cầu mã (mặc định tắt / miễn phí). Client fail-closed khi mất mạng lúc khởi động hoặc khi lease tối đa 5 phút hết hạn mà chưa kiểm tra lại được.

Mọi timestamp là số nguyên UNIX **mili giây UTC**; `validUntil=min(serverTime+300000, expiresAt)`. Client giữ lease trong RAM, dựa vào đồng hồ đơn điệu tính từ lúc bắt đầu request, không dựa vào giờ Windows. Không lưu lease cho lần mở app sau; mất mạng không cấp thêm lease. Khi lease hết hạn, không gửi lệnh ghi mới; hoàn tất checkpoint của việc đã gửi. Thu hồi ngay ở lần kiểm tra tới, song lease đã cấp vẫn có thể dùng đến hết hạn (tối đa 5 phút).

- `403 {"error":"denied"}`: hết hạn, thu hồi, không đúng máy, mã/token không tồn tại hoặc đã được thay. API không công bố chi tiết lý do.
- `400`/`413 {"error":"invalid_request"}`: sai dữ liệu, sai định dạng/giới hạn. `404`/`405`: đường dẫn/phương thức không hỗ trợ. `503 {"error":"unavailable"}`: dịch vụ, khóa hay D1 không dùng được. Cloudflare có thể trả `429`, trang lỗi hoặc lỗi mạng; client không cần đọc nội dung tùy ý.
- Phản hồi có `Cache-Control: no-store`. Cùng mã mời + cùng thiết bị trả lại cùng token và ngày hết hạn trong thời hạn. Thay thiết bị không đặt lại thời hạn.

### Lưu trữ và đồng thời

**Mã thử một máy:** D1 lưu SHA-256 của mã mời/token có entropy cao và HMAC của mã thiết bị; không lưu plaintext. Token được dẫn xuất bằng HMAC từ ID, thế hệ liên kết và dấu băm thiết bị. Câu lệnh `UPDATE … WHERE … RETURNING` tự kiểm tra trạng thái và thiết bị, chỉ một máy thắng khi kích hoạt đồng thời.

**Mã chung nhiều máy:** D1 lưu HMAC để tra cứu và bản mã AES-GCM để chủ quản trị xem lại trong thời hạn. Không lưu mã rõ. Token vẫn gắn với từng mã thiết bị ngẫu nhiên; các máy dùng chung hạn cố định, không bắt đầu lại khi kích hoạt muộn. Lệnh chèn thiết bị kiểm tra hạn và thu hồi ngay trong SQL. Thu hồi xóa bản mã và ngăn mọi lease mới. Dùng mã ngẫu nhiên nếu không cần tự đặt; không đưa tên, mật khẩu, CCCD hay hồ sơ vào mã. Mã tự đặt phân biệt hoa thường, từ 12–64 ký tự ASCII `A–Z`, `a–z`, `0–9`, `_`, `-`; định dạng `mci_` + 43 ký tự dành riêng cho mã thử. Rate limiter áp dụng ở đầu kích hoạt mã chung; thiếu binding sẽ không kích hoạt được mã chung.

Cả hai chế độ đọc trạng thái từ D1 primary (`first-primary`). Đổi hoặc lộ secret sản xuất cần quy trình cấp lại giấy phép; không xoay khóa tùy tiện. Giới hạn trên là của bản phát hành MedCat chính thức, không phải DRM chống sửa binary.

## Triển khai

Yêu cầu Node.js **22.13+**, tài khoản Cloudflare có Workers + D1, quyền trên tên miền phụ nếu dùng custom domain, và terminal tin cậy. Repo có khóa phiên bản Wrangler: chạy `npm ci` trong thư mục dịch vụ. Dùng OAuth `npx --no-install wrangler login` hoặc thông tin xác thực Cloudflare quyền tối thiểu; không dán token vào chat, source, config hay log. Không có tài khoản nào được tạo tự động bởi code.

1. Tạo D1 `medcat-license` (`npx --no-install wrangler d1 create medcat-license`), lưu UUID DB. Sao chép [mẫu cấu hình Wrangler](<wrangler.example.jsonc>) thành `wrangler.jsonc`, đặt UUID thật cho binding **`DB`** hoặc dùng cấu hình production riêng do người quản lý giao. UUID không phải secret, nhưng không commit biến môi trường hay khóa bí mật. `wrangler.jsonc` và `.dev.vars*` mặc định bị ignore.
2. Nếu dùng **custom domain**: trong config đặt `workers_dev: false`, `preview_urls: false` và thêm `"routes": [{"pattern":"license.example.com", "custom_domain":true}]`. Dùng tên miền phụ riêng có DNS/zone trên Cloudflare, không thay routing của app/site khác. Nếu dùng `workers.dev`, bật `workers_dev` và chỉ nhúng đúng origin HTTPS vào bản MedCat. Giữ `observability.enabled: false`; không cho CDN cache hai route.
3. Khởi tạo D1 đúng mục tiêu, rồi đặt secret Worker **`MEDCAT_LICENSE_SECRET`** = 64 ký tự hex ngẫu nhiên (32 byte, ví dụ dùng `crypto.randomBytes(32).toString('hex')` ở terminal riêng). Lưu secret trong kho bí mật có backup; không gửi cho người dùng, không dùng chung sau triển khai test và production. Chạy `npx --no-install wrangler secret put MEDCAT_LICENSE_SECRET --config wrangler.jsonc` và nhập khóa qua prompt; không đưa secret lên dòng lệnh.
4. Deploy bằng `npx --no-install wrangler deploy --config wrangler.jsonc`. Khi dùng WAF/Rate Limiting khả dụng, giới hạn riêng `/v1/activate` và `/v1/check` (ví dụ giới hạn mềm theo IP và tổng, lưu ý các máy bệnh viện có thể dùng chung IP). Không bật JS challenge/CAPTCHA cho API client native; xem hạn mức Workers/D1 và báo động tổng thể khi lỗi tăng. Khóa entropy cao chống đoán; giới hạn tốc độ nhằm chống lạm dụng tài nguyên. Ngay khi deploy, kiểm thử bằng mã/thiết bị giả do chính bạn tạo, thu hồi mã đó sau thử nghiệm và không gọi Medinet.

```text
cd services/medcat-license
npm ci
npx --no-install wrangler d1 execute DB --remote --config wrangler.jsonc --file schema.sql
npx --no-install wrangler secret put MEDCAT_LICENSE_SECRET --config wrangler.jsonc
npx --no-install wrangler deploy --config wrangler.jsonc
```

Để phát triển tách khỏi cloud, dùng cùng mẫu cấu hình với môi trường dev, thay `--remote` bằng `--local` để nạp schema, đặt secret giả trong `.dev.vars` và chạy Wrangler dev. Luồng MedCat production yêu cầu HTTPS; kiểm thử dưới đây giả lập request HTTPS, không biến HTTP dev thành ngoại lệ production.

## Trang quản trị web (Next.js) & Thống kê sử dụng

[MedCat Admin](https://medcat.maintaindev.id.vn/admin/) được build từ `apps/admin` (Next.js + Tailwind CSS + shadcn/ui + React Hook Form + Zod + Recharts), xuất tĩnh sang `services/medcat-license/admin-dist` và chạy trên Worker **`medcat-license`** cùng D1. Trang gồm:

- **Thống kê sử dụng ẩn danh (`/admin/api/analytics`):** đếm máy hoạt động theo 24 giờ / 7 ngày / 30 ngày, phân bổ phiên bản app, chế độ sử dụng và tổng lượt chạy/số dòng theo từng công cụ (01–05). App Windows chỉ gửi mã thiết bị ngẫu nhiên (được băm một chiều trên máy chủ), phiên bản, loại giấy phép và tổng số lượng; không gửi tên bệnh nhân, CCCD, tên tệp hay tài khoản Medinet.
- **Quản lý giấy phép (`/admin/api/licenses`):** cấp mã thử, tạo mã dùng chung, đổi hạn, gia hạn, đổi máy, thu hồi và bật/tắt chế độ kích hoạt.

1. Với DB đã có trước khi thêm bảng thống kê, chạy migration trước khi deploy: `npx --no-install wrangler d1 execute DB --remote --config wrangler.production.jsonc --file migrations/0003_usage_telemetry.sql`.
2. Build giao diện Next.js và đóng gói vào `admin-dist`: `npm --prefix services/medcat-license run build:admin`.
3. Deploy bằng `npx --no-install wrangler deploy --config wrangler.production.jsonc` (cấu hình đã gồm `LICENSE_ACTIVATION_LIMITER` và `TELEMETRY_LIMITER`). Giữ nguyên `MEDCAT_LICENSE_SECRET`, D1 và chính sách Cloudflare Access chỉ bảo vệ `/admin` và `/admin/*` (không chặn `/v1/*`).

Kiểm thử: `npm --prefix services/medcat-license test`.

## Trang chủ công khai & tải bộ cài

`https://medcat.maintaindev.id.vn/` là trang chủ công khai (Three.js, không cần đăng nhập) dùng làm nơi tải bộ cài khi repo mã nguồn là riêng tư. Trang tĩnh được build từ `apps/home` (Vite + Three.js, font Anton/Rubik/IBM Plex Mono tự lưu) vào `services/medcat-license/admin-dist/_home`; Worker **`medcat-license`** phục vụ `/` và `/_home/*` qua `home-worker.mjs` theo allowlist, không đụng D1, Access hay `/v1/*`. Liên kết tải lấy từ `release-fallback.json` (đã xác minh khi build) rồi cập nhật trực tiếp từ `/updates/latest.json` và `/updates/history.json`.

1. Tự động: workflow **MedCat web · Cloudflare** (`.github/workflows/medcat-web.yml`) chạy khi push vào `main` (thay đổi ở `apps/home`, `apps/admin`, `services/medcat-license` hoặc chính workflow), khi **MedCat updater** hoàn tất thành công trên `main`, hoặc khi bấm **Run workflow** trên `main`. Workflow cài dependency đã khóa, chạy test Worker + trang chủ, `sync-fallback` (nếu kênh cập nhật đọc được), build `apps/admin` + `apps/home`, kiểm tra `wrangler deploy --dry-run`, rồi deploy Worker bằng `CLOUDFLARE_API_TOKEN`/`CLOUDFLARE_ACCOUNT_ID` trong environment `medcat-updater-production` và xác minh `/`, asset, `/updates/latest.json`, `/admin/`. Pull request chỉ build/test, không deploy.
2. Thủ công khi cần: cập nhật fallback `npm --prefix apps/home run sync-fallback`, build `npm --prefix services/medcat-license run build:admin`, rồi `npx --no-install wrangler deploy --config wrangler.production.jsonc`. Không cần cấu hình thêm route hay DNS.

## Cấp mã và gia hạn (CLI cục bộ)

Dịch vụ production dùng `https://medcat.maintaindev.id.vn` với [cấu hình production](<wrangler.production.jsonc>) và D1. Chạy từ thư mục `services/medcat-license`, sau khi đăng nhập Wrangler đúng tài khoản. Thêm `--config wrangler.production.jsonc` sau `--remote` nếu không tạo `wrangler.jsonc` riêng.

CLI mặc định **`--local`** để tránh sửa dữ liệu thật. Dùng `--remote` chỉ khi có quyền Cloudflare/D1 và cần thao tác thật. Các tùy chọn `--remote` / `--config` đặt trước lệnh. Không cần xem/đưa Worker secret cho CLI.

```text
node admin.mjs --remote create
node admin.mjs --remote create --days 14
node admin.mjs --remote list
node admin.mjs --remote extend <mã-giấy-phép-hoặc-prefix> --days 30
node admin.mjs --remote unbind <mã-giấy-phép-hoặc-prefix>
node admin.mjs --remote revoke <mã-giấy-phép-hoặc-prefix>
```

- **`create`** cấp 1 máy; mặc định 14 ngày kể từ kích hoạt đầu tiên. Chỉ in mã bí mật **một lần**. Mã chưa dùng chưa bắt đầu đếm, thu hồi nếu không phát nữa. Gửi mã qua kênh riêng, không công bố mã hoặc ghi lại stdout trong log.
- **`list`** hiện tối đa 1.000 mục mới nhất với mã rút gọn, thời điểm và trạng thái `unactivated`, `active`, `expired`, `unbound`, `revoked`. Lệnh quản trị nhận mã đầy đủ hoặc prefix của `ref` (có thể bỏ `…`). Nếu trùng prefix, dùng mã đầy đủ do người dùng cung cấp.
- **`extend`** chỉ cho giấy phép đã kích hoạt và chưa thu hồi; cộng ngày từ ngày hết hạn, hoặc từ bây giờ nếu đã hết hạn. Token cũ trên máy tiếp tục dùng được, không cần tạo mã nữa. Tối đa 3650 ngày về sau.
- **`unbind`** ngắt máy cũ, thu hồi token/mã mời cũ và cấp mã mời mới, giữ nguyên hạn. Nếu hết hạn thì gia hạn trước khi kích hoạt lại. Mã mới chỉ có ở stdout của lần chạy đó; nếu gọi lỗi/gián đoạn sau khi cập nhật D1, kiểm tra `list` trước khi thao tác lại.
- **`revoke`** thu hồi vĩnh viễn; nếu cần cấp lại, tạo giấy phép mới. Không tự động mở thêm slot; mọi thay đổi quản trị là một câu lệnh SQL có điều kiện, fail-closed khi prefix trùng.

## Kiểm thử

`node --test services/medcat-license/test-license.mjs` tại gốc repo. Adapter D1 giả sử dụng SQLite thật trong RAM; không gọi Cloudflare, không dùng secret production và không cần cài Wrangler. Kiểm tra race kích hoạt / thu hồi / đổi máy, idempotency, hết hạn và gia hạn, không lưu plaintext, giới hạn request và không có endpoint admin. Sau khi deploy phải smoke test lại với D1 thật: cấp mã riêng, activate, check, thu hồi, check trả `403`.
