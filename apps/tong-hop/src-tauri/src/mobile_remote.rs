//! Off-by-default MedCat mobile remote. The HTTP backend is IPv4 loopback only;
//! the IT-managed HTTPS proxy must preserve Host and overwrite
//! X-Forwarded-Proto. Neither header authenticates a caller: the proxy must
//! require private network access or authenticate callers (e.g. through
//! Cloudflare Access) before forwarding. Never expose this backend directly.

use std::{
    net::{Ipv4Addr, SocketAddrV4},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Request, State, rejection::BytesRejection},
    http::{HeaderMap, HeaderValue, Method, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use hyper::{server::conn::http1, service::service_fn};
use hyper_util::rt::{TokioIo, TokioTimer};
use qrcode::{QrCode, render::svg};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use subtle::ConstantTimeEq;
use tokio::{net::TcpListener, task::JoinHandle};
use tower::ServiceExt;
use url::Url;
use uuid::Uuid;

const ADDRESS: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 17389);
const PAIR_TTL: Duration = Duration::from_secs(5 * 60);
const START_TTL: Duration = Duration::from_secs(5 * 60);
const SESSION_TTL: Duration = Duration::from_secs(8 * 60 * 60);
const MAX_CONNECTIONS: usize = 24;
const HEADER_TIMEOUT: Duration = Duration::from_secs(3);
const CONNECTION_TIMEOUT: Duration = Duration::from_secs(10);
// An authenticated proxy may forward an assertion as well as browser cookies.
const HTTP_BUFFER_LIMIT: usize = 32 * 1024;
const BODY_LIMIT: usize = 512;
const MANUAL_CODE_LEN: usize = 12;
const COOKIE: &str = "__Host-MedCatRemote";
const INDEX: &str = include_str!("mobile_remote_web/index.html");
const STYLE: &str = include_str!("mobile_remote_web/style.css");
const SCRIPT: &str = include_str!("mobile_remote_web/app.js");

/// Source implementations must be synchronous, bounded, and must not call back
/// into MobileRemote. `stop` rechecks the owner scope and attempt atomically.
pub(crate) trait RemoteSource: Send + Sync {
    fn progress(&self) -> Option<RemoteProgress>;
    fn stop(&self, execution: &str) -> bool;
}

#[derive(Serialize)]
#[cfg_attr(test, derive(Clone))]
#[serde(rename_all = "camelCase")]
pub(crate) struct RemoteProgress {
    pub(crate) phase: String,
    pub(crate) total: usize,
    pub(crate) processed: usize,
    pub(crate) failed: usize,
    pub(crate) file_index: Option<usize>,
    pub(crate) file_count: Option<usize>,
    pub(crate) execution: Option<String>,
    pub(crate) can_request_start: bool,
    #[serde(skip)]
    pub(crate) revision: Option<String>,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DesktopState {
    pub(crate) enabled: bool,
    #[serde(skip)]
    #[allow(dead_code)] // Internal only; the desktop renderer uses the QR.
    pub(crate) pair_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) pair_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) pair_origin: Option<String>,
    pub(crate) qr_svg: Option<String>,
    pub(crate) pair_pending: bool,
    pub(crate) paired: bool,
    pub(crate) start_pending: bool,
    pub(crate) pair_check: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    paired: bool,
    pending_approval: bool,
    progress: Option<RemoteProgress>,
    start_pending: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pair_check: Option<String>,
}

#[derive(Clone)]
struct ProxyOrigin {
    url: String,
    host: String,
}

impl ProxyOrigin {
    fn parse(raw: &str) -> Result<Self, &'static str> {
        let invalid = "Nhập địa chỉ gốc HTTPS nội bộ hoặc qua Cloudflare Access, không kèm đường dẫn hay dấu / ở cuối.";
        if raw.len() > 300 {
            return Err(invalid);
        }
        let parsed = Url::parse(raw).map_err(|_| invalid)?;
        let host = raw.strip_prefix("https://").ok_or(invalid)?;
        if parsed.origin().ascii_serialization() != raw || parsed.host().is_none() {
            return Err(invalid);
        }
        Ok(Self {
            url: raw.to_owned(),
            host: host.to_owned(),
        })
    }

    fn allows(&self, request: &Request) -> bool {
        let headers = request.headers();
        if request.uri().scheme().is_some()
            || request.uri().authority().is_some()
            || request.uri().query().is_some()
            || !single_header(headers, header::HOST, self.host.as_bytes())
            || !single_header(headers, "x-forwarded-proto", b"https")
        {
            return false;
        }
        if request.method() == Method::POST || headers.contains_key(header::ORIGIN) {
            return single_header(headers, header::ORIGIN, self.url.as_bytes());
        }
        true
    }
}

fn single_header(
    headers: &HeaderMap,
    name: impl axum::http::header::AsHeaderName,
    expected: &[u8],
) -> bool {
    let all = headers.get_all(name);
    let mut values = all.iter();
    values
        .next()
        .is_some_and(|value| value.as_bytes() == expected)
        && values.next().is_none()
}

struct Grant {
    qr_token: String,
    manual_code: String,
    url: String,
    qr: String,
    expires: Instant,
}

impl Grant {
    fn accepts(&self, code: &str) -> bool {
        secret_eq(code, &self.qr_token)
            || normalize_manual_code(code).is_some_and(|normalized| {
                bool::from(normalized.as_slice().ct_eq(self.manual_code.as_bytes()))
            })
    }

    fn display_code(&self) -> String {
        format!(
            "{}-{}-{}",
            &self.manual_code[..4],
            &self.manual_code[4..8],
            &self.manual_code[8..],
        )
    }
}

struct Browser {
    cookie: String,
    expires: Instant,
    pending: Option<PendingApproval>,
}

struct PendingApproval {
    check: String,
    expires: Instant,
}

struct StartIntent {
    revision: String,
    expires: Instant,
}

struct Window {
    since: Instant,
    count: usize,
}

impl Window {
    fn new(now: Instant) -> Self {
        Self {
            since: now,
            count: 0,
        }
    }

    fn allow(&mut self, now: Instant, period: Duration, limit: usize) -> bool {
        if now.duration_since(self.since) >= period {
            *self = Self::new(now);
        }
        if self.count >= limit {
            return false;
        }
        self.count += 1;
        true
    }
}

struct Enabled {
    proxy: ProxyOrigin,
    source: Arc<dyn RemoteSource>,
    grant: Option<Grant>,
    browser: Option<Browser>,
    start: Option<StartIntent>,
    pair_window: Window,
    control_window: Window,
    status_window: Window,
}

impl Enabled {
    fn desktop(&self) -> DesktopState {
        let pending = self
            .browser
            .as_ref()
            .and_then(|browser| browser.pending.as_ref());
        DesktopState {
            enabled: true,
            pair_url: self.grant.as_ref().map(|grant| grant.url.clone()),
            pair_code: self.grant.as_ref().map(Grant::display_code),
            pair_origin: self.grant.as_ref().map(|_| self.proxy.url.clone()),
            qr_svg: self.grant.as_ref().map(|grant| grant.qr.clone()),
            pair_pending: pending.is_some(),
            paired: pending.is_none() && self.browser.is_some(),
            start_pending: self.start.is_some(),
            pair_check: pending.map(|pending| pending.check.clone()),
        }
    }

    fn maintain(&mut self, now: Instant, progress: &RemoteProgress) {
        if self
            .grant
            .as_ref()
            .is_some_and(|grant| now >= grant.expires)
        {
            self.grant = None;
        }
        if self.browser.as_ref().is_some_and(|browser| {
            now >= browser.expires
                || browser
                    .pending
                    .as_ref()
                    .is_some_and(|pending| now >= pending.expires)
        }) {
            self.browser = None;
        }
        if self.browser.is_none()
            || self.start.as_ref().is_some_and(|start| {
                now >= start.expires
                    || !progress.can_request_start
                    || progress.revision.as_deref() != Some(start.revision.as_str())
            })
        {
            self.start = None;
        }
    }

    fn browser(&self, headers: &HeaderMap) -> Result<&Browser, StatusCode> {
        let browser = self.browser.as_ref().ok_or(StatusCode::UNAUTHORIZED)?;
        if !cookie_token(headers).is_some_and(|token| secret_eq(token, &browser.cookie)) {
            return Err(StatusCode::UNAUTHORIZED);
        }
        Ok(browser)
    }

    fn control(&mut self, headers: &HeaderMap, now: Instant) -> Result<(), StatusCode> {
        if self.browser(headers)?.pending.is_some() {
            return Err(StatusCode::FORBIDDEN);
        }
        if !self.control_window.allow(now, Duration::from_secs(10), 8) {
            return Err(StatusCode::TOO_MANY_REQUESTS);
        }
        Ok(())
    }
}

#[derive(Default)]
struct Inner {
    generation: u64,
    enabled: Option<Enabled>,
    server: Option<JoinHandle<()>>,
    // Never reuse a displayed check during this process, including across
    // rotation and disable. It is a UI guard, not an auth credential.
    pair_checks: Option<(u32, u32)>,
}

type Shared = Arc<Mutex<Inner>>;

impl Inner {
    fn revoke(&mut self) {
        self.enabled = None;
        self.generation = self.generation.wrapping_add(1);
        // Retain the handle so a subsequent enable can wait for port release.
        if let Some(server) = &self.server {
            server.abort();
        }
    }

    fn refresh(&mut self, now: Instant) -> Option<RemoteProgress> {
        let enabled = self.enabled.as_mut()?;
        if let Some(progress) = enabled.source.progress().filter(valid_progress) {
            enabled.maintain(now, &progress);
            if enabled.grant.is_some() || enabled.browser.is_some() {
                return Some(progress);
            }
        }
        self.revoke();
        None
    }

    fn next_check(&mut self) -> Option<String> {
        const CHECK_SPACE: u32 = 1 << 24;
        let (offset, count) = self
            .pair_checks
            .get_or_insert_with(|| ((Uuid::new_v4().as_u128() >> 104) as u32, 0));
        if *count == CHECK_SPACE {
            return None;
        }
        let value = (*offset + *count) % CHECK_SPACE;
        *count += 1;
        Some(format!("{value:06X}"))
    }

    fn desktop(&self) -> DesktopState {
        self.enabled
            .as_ref()
            .map_or_else(DesktopState::default, Enabled::desktop)
    }

    fn for_request(
        &mut self,
        generation: u64,
        now: Instant,
    ) -> Result<(&mut Enabled, RemoteProgress), StatusCode> {
        if generation != self.generation {
            return Err(StatusCode::UNAUTHORIZED);
        }
        let progress = self.refresh(now).ok_or(StatusCode::UNAUTHORIZED)?;
        Ok((
            self.enabled.as_mut().ok_or(StatusCode::UNAUTHORIZED)?,
            progress,
        ))
    }
}

#[derive(Default)]
pub(crate) struct MobileRemote {
    shared: Shared,
    enabling: tokio::sync::Mutex<()>,
}

impl MobileRemote {
    pub(crate) async fn enable(
        &self,
        origin: &str,
        source: Arc<dyn RemoteSource>,
    ) -> Result<DesktopState, &'static str> {
        let proxy = ProxyOrigin::parse(origin)?;
        let generation = self.shared.lock().unwrap().generation;
        let qr_token = random_secret();
        let manual_code = random_manual_code();
        let url = format!("{}/#pair={qr_token}", proxy.url);
        let qr = QrCode::new(&url)
            .map_err(|_| "Không tạo được mã QR ghép nối.")?
            .render::<svg::Color>()
            .min_dimensions(240, 240)
            .build();

        let _enabling = self.enabling.lock().await;
        let stale_server = {
            let mut inner = self.shared.lock().unwrap();
            if inner.generation != generation {
                return Err("Cài đặt điều khiển đã thay đổi. Vui lòng thử lại.");
            }
            if inner.enabled.is_none() || inner.server.as_ref().is_some_and(JoinHandle::is_finished)
            {
                inner.server.take()
            } else {
                None
            }
        };
        if let Some(server) = stale_server {
            let _ = server.await;
        }

        let mut inner = self.shared.lock().unwrap();
        if inner.generation != generation {
            return Err("Cài đặt điều khiển đã thay đổi. Vui lòng thử lại.");
        }
        if source.progress().filter(valid_progress).is_none() {
            return Err("Chưa có tác vụ trên máy tính để theo dõi từ điện thoại.");
        }
        if inner.server.is_none() {
            let listener = std::net::TcpListener::bind(ADDRESS)
                .map_err(|_| "Không mở được cổng điều khiển nội bộ 127.0.0.1:17389.")?;
            listener
                .set_nonblocking(true)
                .map_err(|_| "Không thiết lập được kết nối nội bộ.")?;
            let listener = TcpListener::from_std(listener)
                .map_err(|_| "Không thiết lập được kết nối nội bộ.")?;
            inner.server = Some(tokio::spawn(run(listener, self.shared.clone())));
        }
        let now = Instant::now();
        inner.generation = inner.generation.wrapping_add(1);
        inner.enabled = Some(Enabled {
            proxy,
            source,
            grant: Some(Grant {
                qr_token,
                manual_code,
                url,
                qr,
                expires: now + PAIR_TTL,
            }),
            browser: None,
            start: None,
            pair_window: Window::new(now),
            control_window: Window::new(now),
            status_window: Window::new(now),
        });
        Ok(inner.desktop())
    }

    pub(crate) fn state(&self) -> DesktopState {
        let mut inner = self.shared.lock().unwrap();
        inner.refresh(Instant::now());
        inner.desktop()
    }

    pub(crate) fn approve(&self, expected_check: &str) -> Result<DesktopState, &'static str> {
        let mut inner = self.shared.lock().unwrap();
        inner.refresh(Instant::now());
        let browser = inner
            .enabled
            .as_mut()
            .and_then(|enabled| enabled.browser.as_mut());
        let Some(browser) = browser else {
            return Err("Không có điện thoại đang chờ xác nhận.");
        };
        let Some(pending) = &browser.pending else {
            return Err("Không có điện thoại đang chờ xác nhận.");
        };
        if expected_check != pending.check {
            return Err("Mã đối chiếu ghép nối đã thay đổi. Hãy so lại mã trước khi xác nhận.");
        }
        browser.pending = None;
        Ok(inner.desktop())
    }

    pub(crate) fn disable(&self) -> DesktopState {
        self.shared.lock().unwrap().revoke();
        DesktopState::default()
    }

    pub(crate) fn dismiss_start(&self) -> DesktopState {
        let mut inner = self.shared.lock().unwrap();
        inner.refresh(Instant::now());
        if let Some(enabled) = inner.enabled.as_mut() {
            enabled.start = None;
        }
        inner.desktop()
    }
}

impl Drop for MobileRemote {
    fn drop(&mut self) {
        self.disable();
    }
}

fn valid_progress(progress: &RemoteProgress) -> bool {
    // The source supplies an opaque execution ID, not raw job metadata.
    matches!(
        progress.phase.as_str(),
        "preparing"
            | "review"
            | "running"
            | "stopping"
            | "stopped"
            | "paused"
            | "finished"
            | "failed"
    ) && progress
        .execution
        .as_ref()
        .is_none_or(|execution| !execution.is_empty() && execution.len() <= 128)
}

fn random_secret() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

fn random_manual_code() -> String {
    // The first 48 bits of a v4 UUID are random; the version and variant
    // bits are later in the UUID and are not part of the manual code.
    format!("{:012X}", Uuid::new_v4().as_u128() >> 80)
}

fn normalize_manual_code(code: &str) -> Option<[u8; MANUAL_CODE_LEN]> {
    let mut normalized = [0; MANUAL_CODE_LEN];
    let mut len = 0;
    for byte in code.bytes() {
        match byte {
            b' ' | b'\t'..=b'\r' | b'-' => continue,
            b'0'..=b'9' | b'A'..=b'F' | b'a'..=b'f' if len < normalized.len() => {
                normalized[len] = byte.to_ascii_uppercase();
                len += 1;
            }
            _ => return None,
        }
    }
    (len == normalized.len()).then_some(normalized)
}

fn secret_eq(candidate: &str, expected: &str) -> bool {
    candidate.as_bytes().ct_eq(expected.as_bytes()).into()
}

fn cookie_token(headers: &HeaderMap) -> Option<&str> {
    let mut found = None;
    for value in headers.get_all(header::COOKIE) {
        for entry in value.to_str().ok()?.split(';') {
            if let Some((name, token)) = entry.trim().split_once('=')
                && name.trim() == COOKIE
            {
                if found.is_some() {
                    return None;
                }
                found = Some(token);
            }
        }
    }
    found
}

async fn run(listener: TcpListener, shared: Shared) {
    let router = router(shared.clone());
    let mut connections = tokio::task::JoinSet::new();
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    loop {
        tokio::select! {
            biased;
            _ = tick.tick() => {
                if shared.lock().unwrap().refresh(Instant::now()).is_none() {
                    break;
                }
            }
            Some(_) = connections.join_next(), if !connections.is_empty() => {}
            incoming = listener.accept(), if connections.len() < MAX_CONNECTIONS => {
                let Ok((socket, peer)) = incoming else {
                    // Fail closed; don't leave a desktop QR for a dead listener.
                    shared.lock().unwrap().revoke();
                    break;
                };
                if peer.ip() != Ipv4Addr::LOCALHOST {
                    continue;
                }
                let router = router.clone();
                connections.spawn(async move {
                    let mut http = http1::Builder::new();
                    http.keep_alive(false)
                        .timer(TokioTimer::new())
                        .header_read_timeout(HEADER_TIMEOUT)
                        .max_headers(48)
                        .max_buf_size(HTTP_BUFFER_LIMIT);
                    let connection = http.serve_connection(TokioIo::new(socket), service_fn(move |request| {
                        router.clone().oneshot(request)
                    }));
                    let _ = tokio::time::timeout(CONNECTION_TIMEOUT, connection).await;
                });
            }
        }
    }
}

fn router(shared: Shared) -> Router {
    Router::new()
        .route(
            "/",
            get(|| async { asset("text/html; charset=utf-8", INDEX) }),
        )
        .route(
            "/style.css",
            get(|| async { asset("text/css; charset=utf-8", STYLE) }),
        )
        .route(
            "/app.js",
            get(|| async { asset("text/javascript; charset=utf-8", SCRIPT) }),
        )
        .route("/api/pair", post(pair))
        .route("/api/status", get(status))
        .route("/api/stop", post(stop))
        .route("/api/request-start", post(request_start))
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
        .layer(middleware::from_fn_with_state(shared.clone(), gate))
        .with_state(shared)
}

async fn gate(State(shared): State<Shared>, mut request: Request, next: Next) -> Response {
    let generation = {
        let inner = shared.lock().unwrap();
        inner
            .enabled
            .as_ref()
            .and_then(|enabled| enabled.proxy.allows(&request).then_some(inner.generation))
    };
    let mut response = match generation {
        Some(generation) => {
            request.extensions_mut().insert(Generation(generation));
            if request.method() == Method::POST
                && !single_header(request.headers(), header::CONTENT_TYPE, b"application/json")
            {
                StatusCode::UNSUPPORTED_MEDIA_TYPE.into_response()
            } else {
                next.run(request).await
            }
        }
        None => StatusCode::FORBIDDEN.into_response(),
    };
    let headers = response.headers_mut();
    for (name, value) in [
        ("cache-control", "no-store"),
        (
            "content-security-policy",
            "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'",
        ),
        ("cross-origin-resource-policy", "same-origin"),
        ("x-content-type-options", "nosniff"),
        ("x-frame-options", "DENY"),
        // Unlike no-referrer, this preserves Origin on same-origin POSTs.
        // Browsers never include the pairing fragment in Referer.
        ("referrer-policy", "same-origin"),
        (
            "permissions-policy",
            "camera=(), microphone=(), geolocation=()",
        ),
        ("strict-transport-security", "max-age=31536000"),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    response
}

#[derive(Clone, Copy)]
struct Generation(u64);

fn asset(content_type: &'static str, content: &'static str) -> impl IntoResponse {
    ([(header::CONTENT_TYPE, content_type)], content)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PairBody {
    code: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StopBody {
    execution: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StartBody {}

fn body<T: DeserializeOwned>(result: Result<Bytes, BytesRejection>) -> Result<T, StatusCode> {
    let bytes = result.map_err(|err| {
        if err.status() == StatusCode::PAYLOAD_TOO_LARGE {
            StatusCode::PAYLOAD_TOO_LARGE
        } else {
            StatusCode::BAD_REQUEST
        }
    })?;
    // Serde also accepts some structs as JSON arrays by default; this protocol
    // only accepts objects. Never echo parse diagnostics or submitted content.
    if bytes.iter().find(|byte| !byte.is_ascii_whitespace()) != Some(&b'{') {
        return Err(StatusCode::BAD_REQUEST);
    }
    serde_json::from_slice(&bytes).map_err(|_| StatusCode::BAD_REQUEST)
}

async fn pair(
    State(shared): State<Shared>,
    axum::Extension(Generation(generation)): axum::Extension<Generation>,
    json: Result<Bytes, BytesRejection>,
) -> Result<impl IntoResponse, StatusCode> {
    let mut inner = shared.lock().unwrap();
    let now = Instant::now();
    let (enabled, _) = inner.for_request(generation, now)?;
    if !enabled.pair_window.allow(now, Duration::from_secs(60), 10) {
        return Err(StatusCode::TOO_MANY_REQUESTS);
    }
    let data: PairBody = body(json)?;
    if !enabled
        .grant
        .as_ref()
        .is_some_and(|grant| grant.accepts(&data.code))
    {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let check = inner.next_check().ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let enabled = inner.enabled.as_mut().ok_or(StatusCode::UNAUTHORIZED)?;
    let cookie = random_secret();
    // Browser session cookie; the independently enforced hard cap survives
    // browser session restore and cannot be extended by polling or approval.
    let set_cookie = format!("{COOKIE}={cookie}; Secure; HttpOnly; SameSite=Strict; Path=/");
    enabled.grant = None;
    enabled.browser = Some(Browser {
        cookie,
        expires: now + SESSION_TTL,
        pending: Some(PendingApproval {
            check,
            expires: now + PAIR_TTL,
        }),
    });
    Ok((StatusCode::NO_CONTENT, [(header::SET_COOKIE, set_cookie)]))
}

async fn status(
    State(shared): State<Shared>,
    axum::Extension(Generation(generation)): axum::Extension<Generation>,
    headers: HeaderMap,
) -> Result<Json<Status>, StatusCode> {
    let mut inner = shared.lock().unwrap();
    let now = Instant::now();
    let (enabled, progress) = inner.for_request(generation, now)?;
    let pending = enabled
        .browser(&headers)?
        .pending
        .as_ref()
        .map(|pending| pending.check.clone());
    if !enabled
        .status_window
        .allow(now, Duration::from_secs(10), 30)
    {
        return Err(StatusCode::TOO_MANY_REQUESTS);
    }
    Ok(Json(Status {
        paired: pending.is_none(),
        pending_approval: pending.is_some(),
        progress: pending.is_none().then_some(progress),
        start_pending: pending.is_none() && enabled.start.is_some(),
        pair_check: pending,
    }))
}

async fn stop(
    State(shared): State<Shared>,
    axum::Extension(Generation(generation)): axum::Extension<Generation>,
    headers: HeaderMap,
    json: Result<Bytes, BytesRejection>,
) -> Result<StatusCode, StatusCode> {
    let mut inner = shared.lock().unwrap();
    let now = Instant::now();
    let (enabled, progress) = inner.for_request(generation, now)?;
    enabled.control(&headers, now)?;
    let data: StopBody = body(json)?;
    if !matches!(progress.phase.as_str(), "preparing" | "running")
        || progress.execution.as_deref() != Some(data.execution.as_str())
        || !enabled.source.stop(&data.execution)
    {
        return Err(StatusCode::CONFLICT);
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn request_start(
    State(shared): State<Shared>,
    axum::Extension(Generation(generation)): axum::Extension<Generation>,
    headers: HeaderMap,
    json: Result<Bytes, BytesRejection>,
) -> Result<StatusCode, StatusCode> {
    let mut inner = shared.lock().unwrap();
    let now = Instant::now();
    let (enabled, progress) = inner.for_request(generation, now)?;
    enabled.control(&headers, now)?;
    let _: StartBody = body(json)?;
    if !progress.can_request_start {
        return Err(StatusCode::CONFLICT);
    }
    let revision = progress.revision.ok_or(StatusCode::CONFLICT)?;
    if enabled.start.is_none() {
        enabled.start = Some(StartIntent {
            revision,
            expires: now + START_TTL,
        });
    }
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::{Body, to_bytes};
    use serde_json::{Value, json};

    const HOST: &str = "medcat.test:8443";
    const ORIGIN: &str = "https://medcat.test:8443";
    const CODE: &str = "mock-grant";
    const MANUAL_CODE: &str = "ABCD1234EF90";
    const DISPLAY_CODE: &str = "ABCD-1234-EF90";

    struct Source {
        current: Mutex<Option<RemoteProgress>>,
        stops: Mutex<Vec<String>>,
    }

    impl RemoteSource for Source {
        fn progress(&self) -> Option<RemoteProgress> {
            self.current.lock().unwrap().clone()
        }

        fn stop(&self, execution: &str) -> bool {
            let mut current = self.current.lock().unwrap();
            let Some(progress) = current.as_mut() else {
                return false;
            };
            if progress.execution.as_deref() != Some(execution) {
                return false;
            }
            self.stops.lock().unwrap().push(execution.to_owned());
            progress.phase = "stopping".to_owned();
            true
        }
    }

    fn fixture() -> (MobileRemote, Arc<Source>, Router) {
        let source = Arc::new(Source {
            current: Mutex::new(Some(RemoteProgress {
                phase: "review".to_owned(),
                total: 100,
                processed: 0,
                failed: 0,
                file_index: Some(1),
                file_count: Some(2),
                execution: None,
                can_request_start: true,
                revision: Some("desktop-only".to_owned()),
            })),
            stops: Mutex::default(),
        });
        let remote = MobileRemote::default();
        let router = router(remote.shared.clone());
        install_grant(&remote, source.clone());
        (remote, source, router)
    }

    fn install_grant(remote: &MobileRemote, source: Arc<Source>) {
        let now = Instant::now();
        let mut inner = remote.shared.lock().unwrap();
        inner.generation += 1;
        inner.enabled = Some(Enabled {
            proxy: ProxyOrigin::parse(ORIGIN).unwrap(),
            source,
            grant: Some(Grant {
                qr_token: CODE.to_owned(),
                manual_code: MANUAL_CODE.to_owned(),
                url: format!("{ORIGIN}/#pair={CODE}"),
                qr: "synthetic".to_owned(),
                expires: now + PAIR_TTL,
            }),
            browser: None,
            start: None,
            pair_window: Window::new(now),
            control_window: Window::new(now),
            status_window: Window::new(now),
        });
    }

    fn request(method: Method, path: &str, data: String, cookie: Option<&str>) -> Request {
        let mut builder = axum::http::Request::builder()
            .method(method.clone())
            .uri(path)
            .header(header::HOST, HOST)
            .header("x-forwarded-proto", "https");
        if method == Method::POST {
            builder = builder
                .header(header::ORIGIN, ORIGIN)
                .header(header::CONTENT_TYPE, "application/json");
        }
        if let Some(cookie) = cookie {
            builder = builder.header(header::COOKIE, cookie);
        }
        builder.body(Body::from(data)).unwrap()
    }

    async fn post_json(router: &Router, path: &str, data: Value, cookie: Option<&str>) -> Response {
        router
            .clone()
            .oneshot(request(Method::POST, path, data.to_string(), cookie))
            .await
            .unwrap()
    }

    async fn get_status(router: &Router, cookie: Option<&str>) -> Response {
        router
            .clone()
            .oneshot(request(Method::GET, "/api/status", String::new(), cookie))
            .await
            .unwrap()
    }

    async fn json_response(response: Response) -> Value {
        assert_eq!(response.status(), StatusCode::OK);
        serde_json::from_slice(&to_bytes(response.into_body(), 4096).await.unwrap()).unwrap()
    }

    async fn claim(router: &Router) -> String {
        claim_with(router, CODE).await
    }

    async fn claim_with(router: &Router, code: &str) -> String {
        let response = post_json(router, "/api/pair", json!({"code": code}), None).await;
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        let set_cookie = response.headers()[header::SET_COOKIE].to_str().unwrap();
        let (cookie, attributes) = set_cookie.split_once("; ").unwrap();
        assert!(cookie.starts_with(&format!("{COOKIE}=")));
        assert_eq!(attributes, "Secure; HttpOnly; SameSite=Strict; Path=/");
        let cookie = cookie.to_owned();
        assert!(
            to_bytes(response.into_body(), 4096)
                .await
                .unwrap()
                .is_empty()
        );
        cookie
    }

    #[tokio::test]
    async fn only_exact_proxy_origin_host_and_json_are_accepted() {
        let (remote, _, router) = fixture();
        for invalid in [
            "http://medcat.test",
            "https://medcat.test/",
            "https://medcat.test:443",
            "https://test@medcat.test",
            "https://medcat.test?x",
        ] {
            assert!(ProxyOrigin::parse(invalid).is_err());
        }
        for (header_name, bad_value) in [
            (header::HOST, "127.0.0.1:17389"),
            (header::ORIGIN, "https://other.test:8443"),
            (
                header::HeaderName::from_static("x-forwarded-proto"),
                "https,http",
            ),
        ] {
            let mut req = request(
                Method::POST,
                "/api/pair",
                json!({"code": CODE}).to_string(),
                None,
            );
            req.headers_mut()
                .insert(header_name, HeaderValue::from_static(bad_value));
            let response = router.clone().oneshot(req).await.unwrap();
            assert_eq!(response.status(), StatusCode::FORBIDDEN);
            assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
            assert!(
                !response
                    .headers()
                    .contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN)
            );
        }
        let mut req = request(
            Method::POST,
            "/api/pair",
            json!({"code": CODE}).to_string(),
            None,
        );
        req.headers_mut().remove(header::ORIGIN);
        assert_eq!(
            router.clone().oneshot(req).await.unwrap().status(),
            StatusCode::FORBIDDEN
        );
        let mut req = request(
            Method::POST,
            "/api/pair",
            json!({"code": CODE}).to_string(),
            None,
        );
        req.headers_mut()
            .append(header::ORIGIN, HeaderValue::from_static(ORIGIN));
        assert_eq!(
            router.clone().oneshot(req).await.unwrap().status(),
            StatusCode::FORBIDDEN
        );
        let mut req = request(
            Method::POST,
            "/api/pair",
            json!({"code": CODE}).to_string(),
            None,
        );
        req.headers_mut()
            .insert(header::CONTENT_TYPE, HeaderValue::from_static("text/plain"));
        assert_eq!(
            router.clone().oneshot(req).await.unwrap().status(),
            StatusCode::UNSUPPORTED_MEDIA_TYPE
        );
        let home = router
            .clone()
            .oneshot(request(Method::GET, "/", String::new(), None))
            .await
            .unwrap();
        assert_eq!(home.status(), StatusCode::OK);
        assert!(home.headers().contains_key(header::CONTENT_SECURITY_POLICY));
        assert!(
            home.headers()
                .contains_key(header::STRICT_TRANSPORT_SECURITY)
        );
        for asset_path in ["/style.css", "/app.js"] {
            assert_eq!(
                router
                    .clone()
                    .oneshot(request(Method::GET, asset_path, String::new(), None))
                    .await
                    .unwrap()
                    .status(),
                StatusCode::OK
            );
        }
        assert_eq!(
            router
                .clone()
                .oneshot(request(Method::GET, "/api/ipc", String::new(), None))
                .await
                .unwrap()
                .status(),
            StatusCode::NOT_FOUND
        );
        assert!(
            !serde_json::to_value(remote.state())
                .unwrap()
                .as_object()
                .unwrap()
                .contains_key("pairUrl")
        );
    }

    #[test]
    fn manual_code_is_twelve_uppercase_hex_digits() {
        let code = random_manual_code();
        assert_eq!(code.len(), MANUAL_CODE_LEN);
        assert!(
            code.bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'A'..=b'F'))
        );
    }

    #[tokio::test]
    async fn manual_and_qr_codes_consume_the_same_grant() {
        for (first, second) in [
            ("\x0b\tabcd - 1234\r\n-eF90\x0c ", CODE),
            (CODE, MANUAL_CODE),
        ] {
            let (remote, _, router) = fixture();
            let cookie = claim_with(&router, first).await;
            assert_eq!(
                post_json(&router, "/api/pair", json!({"code": second}), None)
                    .await
                    .status(),
                StatusCode::UNAUTHORIZED
            );
            let state = remote.state();
            assert!(state.pair_pending);
            assert!(!state.paired);
            assert!(state.pair_code.is_none());
            assert!(state.pair_origin.is_none());
            assert!(state.qr_svg.is_none());
            let check = state.pair_check.unwrap();
            assert_eq!(
                json_response(get_status(&router, Some(&cookie)).await).await,
                json!({"paired": false, "pendingApproval": true, "progress": null, "startPending": false, "pairCheck": check})
            );
            assert!(remote.approve(first).is_err());
            assert!(remote.approve(&check).unwrap().paired);
        }
    }

    #[tokio::test]
    async fn malformed_manual_codes_and_modified_qr_tokens_are_denied() {
        let (remote, _, router) = fixture();
        for code in [
            "ABCD1234EF9",
            "ABCD1234EF900",
            "ABCG1234EF90",
            "ABCD1234EF91",
            "ABCD_1234_EF90",
            "ABCD–1234–EF90",
            "ABCD\u{00a0}1234EF90",
            "ＡBCD1234EF90",
            " mock-grant",
            "MOCK-GRANT",
        ] {
            let response = post_json(&router, "/api/pair", json!({"code": code}), None).await;
            assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
            assert!(!response.headers().contains_key(header::SET_COOKIE));
            assert!(
                to_bytes(response.into_body(), 4096)
                    .await
                    .unwrap()
                    .is_empty()
            );
        }
        assert_eq!(remote.state().pair_code.as_deref(), Some(DISPLAY_CODE));
        assert_eq!(
            post_json(&router, "/api/pair", json!({"code": MANUAL_CODE}), None)
                .await
                .status(),
            StatusCode::TOO_MANY_REQUESTS
        );
    }

    #[tokio::test]
    async fn manual_grant_is_only_exposed_in_desktop_state() {
        let (remote, _, router) = fixture();
        let state = remote.state();
        let desktop = serde_json::to_value(&state).unwrap();
        assert_eq!(desktop["pairCode"], DISPLAY_CODE);
        assert_eq!(desktop["pairOrigin"], ORIGIN);
        assert!(!state.pair_url.unwrap().contains(MANUAL_CODE));
        assert!(!state.qr_svg.unwrap().contains(DISPLAY_CODE));
        assert_eq!(
            get_status(&router, None).await.status(),
            StatusCode::UNAUTHORIZED
        );
        for path in ["/", "/style.css", "/app.js"] {
            let response = router
                .clone()
                .oneshot(request(Method::GET, path, String::new(), None))
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
            let text = std::str::from_utf8(&bytes).unwrap();
            assert!(!text.contains(MANUAL_CODE) && !text.contains(DISPLAY_CODE));
        }
        let cookie = claim_with(&router, DISPLAY_CODE).await;
        let mobile = json_response(get_status(&router, Some(&cookie)).await).await;
        assert!(mobile.get("pairCode").is_none());
        assert!(mobile.get("pairOrigin").is_none());
        assert!(!mobile.to_string().contains(MANUAL_CODE));
        let desktop = serde_json::to_value(remote.state()).unwrap();
        assert!(desktop.get("pairCode").is_none());
        assert!(desktop.get("pairOrigin").is_none());
    }

    #[tokio::test]
    async fn grant_is_single_use_and_progress_requires_matching_local_confirmation() {
        let (remote, source, router) = fixture();
        assert_eq!(
            get_status(&router, None).await.status(),
            StatusCode::UNAUTHORIZED
        );
        let cookie = claim(&router).await;
        assert_eq!(
            post_json(&router, "/api/pair", json!({"code": CODE}), None)
                .await
                .status(),
            StatusCode::UNAUTHORIZED
        );
        assert!(remote.state().pair_url.is_none());
        assert!(remote.state().qr_svg.is_none());
        let status = json_response(get_status(&router, Some(&cookie)).await).await;
        let check = remote.state().pair_check.unwrap();
        assert_eq!(
            status,
            json!({"paired": false, "pendingApproval": true, "progress": null, "startPending": false, "pairCheck": check})
        );
        assert_eq!(
            post_json(&router, "/api/request-start", json!({}), Some(&cookie))
                .await
                .status(),
            StatusCode::FORBIDDEN
        );
        assert!(remote.approve("not-the-phone").is_err());
        assert!(remote.approve(&check).unwrap().paired);
        let status = json_response(get_status(&router, Some(&cookie)).await).await;
        assert_eq!(
            status,
            json!({"paired": true, "pendingApproval": false, "startPending": false, "progress": {
                "phase": "review", "total": 100, "processed": 0, "failed": 0, "fileIndex": 1, "fileCount": 2, "execution": null, "canRequestStart": true
            }})
        );
        let duplicate = format!("{cookie}; {cookie}");
        assert_eq!(
            get_status(&router, Some(&duplicate)).await.status(),
            StatusCode::UNAUTHORIZED
        );
        install_grant(&remote, source);
        assert_eq!(
            get_status(&router, Some(&cookie)).await.status(),
            StatusCode::UNAUTHORIZED
        );
        let new_cookie = claim(&router).await;
        assert_ne!(cookie, new_cookie);
        assert_ne!(check, remote.state().pair_check.unwrap());
        assert!(remote.approve(&check).is_err());
        assert!(remote.state().pair_pending);
    }

    #[tokio::test]
    async fn start_intent_is_idempotent_revision_bound_and_never_executes() {
        let (remote, source, router) = fixture();
        let cookie = claim(&router).await;
        remote.approve(&remote.state().pair_check.unwrap()).unwrap();
        assert_eq!(
            post_json(&router, "/api/request-start", json!([]), Some(&cookie))
                .await
                .status(),
            StatusCode::BAD_REQUEST
        );
        for _ in 0..2 {
            assert_eq!(
                post_json(&router, "/api/request-start", json!({}), Some(&cookie))
                    .await
                    .status(),
                StatusCode::NO_CONTENT
            );
            assert!(remote.state().start_pending);
        }
        assert!(source.stops.lock().unwrap().is_empty());
        assert!(!remote.dismiss_start().start_pending);
        assert_eq!(
            post_json(&router, "/api/request-start", json!({}), Some(&cookie))
                .await
                .status(),
            StatusCode::NO_CONTENT
        );
        source.current.lock().unwrap().as_mut().unwrap().revision = Some("new-revision".to_owned());
        assert!(!remote.state().start_pending);
        assert_eq!(
            post_json(&router, "/api/request-start", json!({}), Some(&cookie))
                .await
                .status(),
            StatusCode::NO_CONTENT
        );
        remote
            .shared
            .lock()
            .unwrap()
            .enabled
            .as_mut()
            .unwrap()
            .start
            .as_mut()
            .unwrap()
            .expires = Instant::now();
        assert!(!remote.state().start_pending);
        source
            .current
            .lock()
            .unwrap()
            .as_mut()
            .unwrap()
            .can_request_start = false;
        assert_eq!(
            post_json(&router, "/api/request-start", json!({}), Some(&cookie))
                .await
                .status(),
            StatusCode::CONFLICT
        );
    }

    #[tokio::test]
    async fn stop_uses_exact_live_attempt_only_and_scope_loss_revokes() {
        let (remote, source, router) = fixture();
        let cookie = claim(&router).await;
        remote.approve(&remote.state().pair_check.unwrap()).unwrap();
        {
            let mut current = source.current.lock().unwrap();
            let progress = current.as_mut().unwrap();
            progress.phase = "preparing".to_owned();
            progress.execution = Some("live-attempt".to_owned());
            progress.can_request_start = false;
        }
        assert_eq!(
            post_json(
                &router,
                "/api/stop",
                json!({"execution": "previous-attempt"}),
                Some(&cookie)
            )
            .await
            .status(),
            StatusCode::CONFLICT
        );
        assert_eq!(
            post_json(
                &router,
                "/api/stop",
                json!({"execution": "live-attempt"}),
                Some(&cookie)
            )
            .await
            .status(),
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            post_json(
                &router,
                "/api/stop",
                json!({"execution": "live-attempt"}),
                Some(&cookie)
            )
            .await
            .status(),
            StatusCode::CONFLICT
        );
        assert_eq!(*source.stops.lock().unwrap(), ["live-attempt"]);
        *source.current.lock().unwrap() = None;
        assert_eq!(
            get_status(&router, Some(&cookie)).await.status(),
            StatusCode::UNAUTHORIZED
        );
        assert!(!remote.state().enabled);
    }

    #[tokio::test]
    async fn expiry_disables_each_pairing_stage_and_old_requests_cannot_mutate_replacement() {
        let (remote, source, router) = fixture();
        let old_generation = remote.shared.lock().unwrap().generation;
        remote
            .shared
            .lock()
            .unwrap()
            .enabled
            .as_mut()
            .unwrap()
            .grant
            .as_mut()
            .unwrap()
            .expires = Instant::now();
        assert_eq!(
            post_json(&router, "/api/pair", json!({"code": MANUAL_CODE}), None)
                .await
                .status(),
            StatusCode::UNAUTHORIZED
        );
        let expired = remote.state();
        assert!(!expired.enabled);
        assert!(expired.pair_code.is_none());
        assert!(expired.pair_origin.is_none());
        install_grant(&remote, source.clone());
        assert!(matches!(
            remote
                .shared
                .lock()
                .unwrap()
                .for_request(old_generation, Instant::now()),
            Err(StatusCode::UNAUTHORIZED)
        ));
        let _ = claim(&router).await;
        remote
            .shared
            .lock()
            .unwrap()
            .enabled
            .as_mut()
            .unwrap()
            .browser
            .as_mut()
            .unwrap()
            .pending
            .as_mut()
            .unwrap()
            .expires = Instant::now();
        assert!(!remote.state().enabled);
        install_grant(&remote, source);
        let cookie = claim(&router).await;
        remote.approve(&remote.state().pair_check.unwrap()).unwrap();
        remote
            .shared
            .lock()
            .unwrap()
            .enabled
            .as_mut()
            .unwrap()
            .browser
            .as_mut()
            .unwrap()
            .expires = Instant::now();
        assert_eq!(
            get_status(&router, Some(&cookie)).await.status(),
            StatusCode::UNAUTHORIZED
        );
        assert!(!remote.state().enabled);
    }

    #[tokio::test]
    async fn wire_listener_requires_forwarded_https_and_closes_on_disable() {
        let (remote, _, _) = fixture();
        // Exercise the actual HTTP parser and socket lifecycle, without taking
        // the production fixed port or connecting to an external service.
        let listener = TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let address = listener.local_addr().unwrap();
        assert_eq!(address.ip(), Ipv4Addr::LOCALHOST);
        remote.shared.lock().unwrap().server =
            Some(tokio::spawn(run(listener, remote.shared.clone())));
        let local_url = format!("http://{address}");
        let client = reqwest::Client::builder()
            .http1_only()
            .no_proxy()
            .timeout(Duration::from_secs(4))
            .build()
            .unwrap();
        let direct = client.get(&local_url).send().await.unwrap();
        assert_eq!(direct.status(), StatusCode::FORBIDDEN);
        let unverified_forwarding = client
            .get(&local_url)
            .header(header::HOST, HOST)
            .header("x-forwarded-proto", "http")
            .send()
            .await
            .unwrap();
        assert_eq!(unverified_forwarding.status(), StatusCode::FORBIDDEN);
        let proxied = client
            .post(format!("{local_url}/api/pair"))
            .header(header::HOST, HOST)
            .header("x-forwarded-proto", "https")
            .header(header::ORIGIN, ORIGIN)
            // Model the combined header size of an Access assertion and
            // browser cookies, without treating either as authentication.
            .header("cf-access-jwt-assertion", "x".repeat(4700))
            .header(
                header::COOKIE,
                format!("CF_Authorization={}", "y".repeat(4700)),
            )
            .json(&json!({"code": CODE}))
            .send()
            .await
            .unwrap();
        assert_eq!(proxied.status(), StatusCode::NO_CONTENT);
        assert!(proxied.headers().contains_key(header::SET_COOKIE));
        assert!(remote.state().pair_pending);
        assert!(!remote.disable().enabled);
        let shutdown = remote.shared.lock().unwrap().server.take().unwrap();
        let _ = tokio::time::timeout(Duration::from_secs(2), shutdown)
            .await
            .unwrap();
        assert!(tokio::net::TcpStream::connect(address).await.is_err());
    }

    #[tokio::test]
    async fn pairing_and_controls_are_throttled_and_request_bodies_are_bounded() {
        let (remote, source, router) = fixture();
        let huge = post_json(
            &router,
            "/api/pair",
            json!({"code": "X".repeat(BODY_LIMIT)}),
            None,
        )
        .await;
        assert_eq!(huge.status(), StatusCode::PAYLOAD_TOO_LARGE);
        for _ in 0..9 {
            assert_eq!(
                post_json(&router, "/api/pair", json!({"code": "wrong"}), None)
                    .await
                    .status(),
                StatusCode::UNAUTHORIZED
            );
        }
        assert_eq!(
            post_json(&router, "/api/pair", json!({"code": CODE}), None)
                .await
                .status(),
            StatusCode::TOO_MANY_REQUESTS
        );
        install_grant(&remote, source);
        let cookie = claim(&router).await;
        remote.approve(&remote.state().pair_check.unwrap()).unwrap();
        for _ in 0..8 {
            assert_eq!(
                post_json(&router, "/api/request-start", json!({}), Some(&cookie))
                    .await
                    .status(),
                StatusCode::NO_CONTENT
            );
        }
        assert_eq!(
            post_json(&router, "/api/request-start", json!({}), Some(&cookie))
                .await
                .status(),
            StatusCode::TOO_MANY_REQUESTS
        );
        assert!(!remote.disable().enabled);
        assert!(!remote.state().start_pending);
    }
}
