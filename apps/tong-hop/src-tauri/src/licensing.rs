//! Native-only licensing. No Medinet credentials or exam data leave this module.

use crate::medinet::{ApiError, ApiResult};
use reqwest::{Client, StatusCode, header};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    path::Path,
    sync::Mutex,
    time::{Duration, Instant},
};
use url::Url;

const MAX_RESPONSE: usize = 4096;
const MAX_LEASE_MS: u64 = 5 * 60 * 1000;
const MILLIS_PER_DAY: u64 = 24 * 60 * 60 * 1000;
const MAX_TIMESTAMP: u64 = 253_402_300_799_999;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LicenseState {
    Unconfigured,
    OpenPreview,
    NeedsActivation,
    Active,
    Expired,
    Revoked,
    Unavailable,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LicenseStatus {
    pub state: LicenseState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub license_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub valid_until: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remaining_days: Option<u64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ActivationRequest<'a> {
    code: &'a str,
    device_id: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CheckRequest<'a> {
    license_token: &'a str,
    device_id: &'a str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunMetric {
    pub tool: &'static str,
    pub outcome: &'static str,
    pub total: usize,
    pub done: usize,
    pub failed: usize,
    pub skipped: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TelemetryHeartbeat<'a> {
    kind: &'static str,
    device_id: &'a str,
    app_version: &'a str,
    license_mode: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TelemetryRun<'a> {
    kind: &'static str,
    device_id: &'a str,
    app_version: &'a str,
    license_mode: &'a str,
    tool: &'a str,
    outcome: &'a str,
    total: usize,
    done: usize,
    failed: usize,
    skipped: usize,
}

#[derive(Deserialize)]
struct TelemetryAck {
    ok: bool,
}

#[derive(Serialize)]
struct EmptyRequest {}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ModeResponse {
    activation_required: bool,
    server_time: u64,
    valid_until: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Grant {
    license_id: String,
    server_time: u64,
    expires_at: u64,
    valid_until: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Activation {
    license_token: String,
    license_id: String,
    server_time: u64,
    expires_at: u64,
    valid_until: u64,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StoredGrant {
    version: u8,
    origin: String,
    device_id: String,
    license_id: String,
    license_token: String,
}

#[derive(Clone, Copy)]
struct Lease {
    started: Instant,
    expires: Instant,
    deadline: Instant,
    expires_at: u64,
    valid_until: u64,
}

impl Lease {
    fn new(grant: &Grant, expected_id: &str, started: Instant, now: Instant) -> Option<Self> {
        if !license_id(&grant.license_id) || grant.license_id != expected_id {
            return None;
        }
        if grant.server_time == 0
            || grant.expires_at > MAX_TIMESTAMP
            || grant.valid_until > grant.expires_at
        {
            return None;
        }
        let ttl = grant.valid_until.checked_sub(grant.server_time)?;
        if !(1..=MAX_LEASE_MS).contains(&ttl) {
            return None;
        }
        // Start at dispatch, not at response receipt: network delay must not extend a grant.
        let deadline = started.checked_add(Duration::from_millis(ttl))?;
        let expires =
            started.checked_add(Duration::from_millis(grant.expires_at - grant.server_time))?;
        (now >= started && now < deadline).then_some(Self {
            started,
            expires,
            deadline,
            expires_at: grant.expires_at,
            valid_until: grant.valid_until,
        })
    }

    fn new_mode(
        server_time: u64,
        valid_until: u64,
        started: Instant,
        now: Instant,
    ) -> Option<Self> {
        if server_time == 0 || valid_until > MAX_TIMESTAMP {
            return None;
        }
        let ttl = valid_until.checked_sub(server_time)?;
        if !(1..=MAX_LEASE_MS).contains(&ttl) {
            return None;
        }
        let deadline = started.checked_add(Duration::from_millis(ttl))?;
        (now >= started && now < deadline).then_some(Self {
            started,
            expires: deadline,
            deadline,
            expires_at: valid_until,
            valid_until,
        })
    }

    fn permits(&self, now: Instant) -> bool {
        now >= self.started && now < self.deadline && now < self.expires
    }
}

struct State {
    static_free: bool,
    last: LicenseState,
    stored: Option<StoredGrant>,
    lease: Option<Lease>,
}

impl State {
    fn allowed(&self, now: Instant) -> bool {
        self.static_free
            || ((self.last == LicenseState::OpenPreview || self.last == LicenseState::Active)
                && self.lease.is_some_and(|lease| lease.permits(now)))
    }

    fn view(&self, now: Instant) -> LicenseStatus {
        let active = self.allowed(now);
        let expired = !self.static_free
            && self.last != LicenseState::OpenPreview
            && self.lease.is_some_and(|lease| now >= lease.expires);
        let state = if self.static_free || (self.last == LicenseState::OpenPreview && active) {
            LicenseState::OpenPreview
        } else if active {
            LicenseState::Active
        } else if expired {
            LicenseState::Expired
        } else if matches!(self.last, LicenseState::Active | LicenseState::OpenPreview) {
            LicenseState::Unavailable
        } else {
            self.last
        };
        let show_grant = state != LicenseState::OpenPreview;
        LicenseStatus {
            state,
            license_id: show_grant
                .then(|| self.stored.as_ref().map(|stored| stored.license_id.clone()))
                .flatten(),
            expires_at: show_grant
                .then(|| self.lease.map(|lease| lease.expires_at))
                .flatten(),
            valid_until: self
                .lease
                .filter(|lease| active && lease.permits(now))
                .map(|lease| lease.valid_until),
            remaining_days: show_grant
                .then(|| {
                    self.lease.map(|lease| {
                        u64::try_from(lease.expires.saturating_duration_since(now).as_millis())
                            .unwrap_or(0)
                            .div_ceil(MILLIS_PER_DAY)
                    })
                })
                .flatten(),
        }
    }

    fn apply_mode(
        &mut self,
        mode: Result<ModeResponse, RemoteFailure>,
        started: Instant,
        now: Instant,
    ) -> Option<(String, String)> {
        match mode {
            Ok(mode) if !mode.activation_required => {
                match Lease::new_mode(mode.server_time, mode.valid_until, started, now) {
                    Some(lease) => {
                        self.lease = Some(lease);
                        self.last = LicenseState::OpenPreview;
                    }
                    None => self.unavailable(now),
                }
                None
            }
            Ok(_) => {
                if self.stored.is_none() {
                    self.lease = None;
                    if self.last != LicenseState::Revoked {
                        self.last = LicenseState::NeedsActivation;
                    }
                    return None;
                }
                if self.last == LicenseState::OpenPreview {
                    self.lease = None;
                    self.last = LicenseState::Unavailable;
                }
                self.stored
                    .as_ref()
                    .map(|stored| (stored.license_id.clone(), stored.license_token.clone()))
            }
            Err(_) => {
                self.unavailable(now);
                None
            }
        }
    }

    fn denied(&mut self) {
        // Retain the server time observation for display and the token for manual extension;
        // the active permission is immediately invalidated by the state transition.
        self.last = LicenseState::Revoked;
    }

    fn unavailable(&mut self, now: Instant) {
        if !self.allowed(now) && self.last != LicenseState::Revoked {
            self.last = LicenseState::Unavailable;
        }
    }
}

fn opaque(value: &str, prefix: &str, len: usize) -> bool {
    value.strip_prefix(prefix).is_some_and(|part| {
        part.len() == len
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    })
}
fn license_id(value: &str) -> bool {
    opaque(value, "mcl_", 22)
}
fn token(value: &str) -> bool {
    opaque(value, "mct_", 43)
}
fn invite(value: &str) -> bool {
    (12..=64).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}
fn device(value: &str) -> bool {
    (16..=128).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn origin(raw: &str) -> Option<Url> {
    let tail = raw.strip_prefix("https://")?;
    if raw.len() > 512
        || tail.is_empty()
        || raw
            .bytes()
            .any(|b| b.is_ascii_control() || b.is_ascii_whitespace())
        || tail.contains(['@', '?', '#', '\\'])
    {
        return None;
    }
    let authority = tail.strip_suffix('/').unwrap_or(tail);
    if authority.is_empty() || authority.contains('/') {
        return None;
    }
    let url = Url::parse(raw).ok()?;
    (url.scheme() == "https" && url.host().is_some() && url.path() == "/").then_some(url)
}

struct Endpoint {
    origin: Url,
    client: Client,
}

#[derive(Debug, PartialEq, Eq)]
enum RemoteFailure {
    Denied,
    Malformed,
    Unavailable,
}

impl Endpoint {
    fn new(origin: Url) -> Option<Self> {
        let client = Client::builder()
            .user_agent(concat!("MedCat/", env!("CARGO_PKG_VERSION")))
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .connect_timeout(Duration::from_secs(4))
            .timeout(Duration::from_secs(8))
            .referer(false)
            .no_gzip()
            .build()
            .ok()?;
        Some(Self { origin, client })
    }

    async fn post<T: DeserializeOwned>(
        &self,
        method: Method,
        body: &impl Serialize,
    ) -> Result<T, RemoteFailure> {
        let url = self
            .origin
            .join(match method {
                Method::Mode => "/v1/mode",
                Method::Activate => "/v1/activate",
                Method::Check => "/v1/check",
                Method::Telemetry => "/v1/telemetry",
            })
            .map_err(|_| RemoteFailure::Unavailable)?;
        let mut response = self
            .client
            .post(url)
            .header(header::ACCEPT, "application/json")
            .json(body)
            .send()
            .await
            .map_err(|_| RemoteFailure::Unavailable)?;
        let status = response.status();
        if !matches!(
            status,
            StatusCode::OK
                | StatusCode::FORBIDDEN
                | StatusCode::BAD_REQUEST
                | StatusCode::PAYLOAD_TOO_LARGE
        ) {
            return Err(RemoteFailure::Unavailable);
        }
        let content_type = response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.split(';').next());
        if !content_type.is_some_and(|value| value.trim().eq_ignore_ascii_case("application/json"))
            || response
                .content_length()
                .is_some_and(|size| size == 0 || size > MAX_RESPONSE as u64)
        {
            return Err(RemoteFailure::Unavailable);
        }
        let mut data = Vec::with_capacity(MAX_RESPONSE);
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| RemoteFailure::Unavailable)?
        {
            if chunk.len() > MAX_RESPONSE - data.len() {
                return Err(RemoteFailure::Unavailable);
            }
            data.extend_from_slice(&chunk);
        }
        decode(status, &data)
    }
}

#[derive(Clone, Copy)]
enum Method {
    Mode,
    Activate,
    Check,
    Telemetry,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FailureBody {
    error: String,
}

fn decode<T: DeserializeOwned>(status: StatusCode, data: &[u8]) -> Result<T, RemoteFailure> {
    if data.is_empty() || data.len() > MAX_RESPONSE {
        return Err(RemoteFailure::Unavailable);
    }
    if status == StatusCode::OK {
        serde_json::from_slice(data).map_err(|_| RemoteFailure::Unavailable)
    } else {
        let failure: FailureBody =
            serde_json::from_slice(data).map_err(|_| RemoteFailure::Unavailable)?;
        Err(match (status, failure.error.as_str()) {
            (StatusCode::FORBIDDEN, "denied") => RemoteFailure::Denied,
            (StatusCode::BAD_REQUEST | StatusCode::PAYLOAD_TOO_LARGE, "invalid_request") => {
                RemoteFailure::Malformed
            }
            _ => RemoteFailure::Unavailable,
        })
    }
}

struct Vault {
    #[cfg(windows)]
    inner: crate::remember_vault::RememberVault,
}

impl Vault {
    fn open(base: &Path) -> Option<Self> {
        // Reuse the DPAPI + atomic SQLite store in a dedicated directory, never the
        // Medinet session DB. StoredGrant has a separate, device- and origin-bound schema.
        #[cfg(windows)]
        {
            crate::remember_vault::RememberVault::open(&base.join("license-v1"))
                .ok()
                .map(|inner| Self { inner })
        }
        #[cfg(not(windows))]
        {
            let _ = base;
            None
        }
    }

    fn load(&self) -> Result<Option<StoredGrant>, ()> {
        #[cfg(windows)]
        {
            self.inner
                .load()
                .map_err(|_| ())?
                .map(|bytes| serde_json::from_slice(&bytes).map_err(|_| ()))
                .transpose()
        }
        #[cfg(not(windows))]
        {
            Err(())
        }
    }

    fn save(&self, grant: &StoredGrant) -> Result<(), ()> {
        #[cfg(windows)]
        {
            let bytes = serde_json::to_vec(grant).map_err(|_| ())?;
            self.inner.save(&bytes).map_err(|_| ())
        }
        #[cfg(not(windows))]
        {
            let _ = grant;
            Err(())
        }
    }
}

fn unavailable() -> ApiError {
    ApiError {
        code: "license-unavailable",
        message: "Chưa kết nối được dịch vụ cấp phép hoặc không lưu được giấy phép. Hãy thử lại."
            .into(),
    }
}
fn invalid_code() -> ApiError {
    ApiError {
        code: "license-activation-rejected",
        message:
            "Mã không hợp lệ, đã hết hạn hoặc không được cấp cho máy này. Hãy liên hệ tác giả."
                .into(),
    }
}

/// Created natively with the Windows app-data location and its stable random UUID.
/// The renderer cannot set an endpoint, token, device identifier or lease.
pub struct License {
    endpoint: Option<Endpoint>,
    device_id: String,
    vault: Option<Vault>,
    state: Mutex<State>,
    serial: tokio::sync::Mutex<()>,
}

fn same_license_service(stored: &str, configured: &str) -> bool {
    stored == configured
        || (stored == "https://license.maintaindev.id.vn/"
            && configured == "https://medcat.maintaindev.id.vn/")
}

fn static_free_build() -> bool {
    option_env!("MEDCAT_OPEN_PREVIEW") == Some("1")
        || (option_env!("MEDCAT_LICENSE_URL").is_none()
            && option_env!("MEDCAT_REQUIRE_LICENSE") != Some("1"))
}

impl License {
    pub fn new(base: &Path, device_id: impl FnOnce() -> String) -> Self {
        if static_free_build() {
            // Local builds without a configured service URL run without activation.
            // Official builds set MEDCAT_LICENSE_URL and follow the admin toggle via /v1/mode.
            return Self {
                endpoint: None,
                device_id: String::new(),
                vault: None,
                state: Mutex::new(State {
                    static_free: true,
                    last: LicenseState::OpenPreview,
                    stored: None,
                    lease: None,
                }),
                serial: tokio::sync::Mutex::new(()),
            };
        }
        Self::with_origin(base, device_id(), option_env!("MEDCAT_LICENSE_URL"))
    }

    pub fn uses_remote(&self) -> bool {
        self.endpoint.is_some()
    }

    fn with_origin(base: &Path, device_id: String, configured: Option<&str>) -> Self {
        let endpoint = configured.and_then(origin).and_then(Endpoint::new);
        let vault = endpoint
            .as_ref()
            .filter(|_| device(&device_id))
            .and_then(|_| Vault::open(base));
        let (last, stored) = match (&endpoint, &vault) {
            (Some(endpoint), Some(vault)) => match vault.load() {
                Ok(Some(stored))
                    if stored.version == 1
                        && stored.device_id == device_id
                        && same_license_service(&stored.origin, endpoint.origin.as_str())
                        && license_id(&stored.license_id)
                        && token(&stored.license_token) =>
                {
                    (LicenseState::Unavailable, Some(stored))
                }
                Ok(_) => (LicenseState::Unavailable, None),
                Err(_) => (LicenseState::Unavailable, None),
            },
            (Some(_), None) => (LicenseState::Unavailable, None),
            (None, _) => (LicenseState::Unconfigured, None),
        };
        Self {
            endpoint,
            device_id,
            vault,
            state: Mutex::new(State {
                static_free: false,
                last,
                stored,
                lease: None,
            }),
            serial: tokio::sync::Mutex::new(()),
        }
    }

    pub fn allowed(&self) -> bool {
        self.state
            .lock()
            .is_ok_and(|state| state.allowed(Instant::now()))
    }

    pub fn status(&self) -> LicenseStatus {
        self.state.lock().map_or_else(
            |_| {
                State {
                    static_free: false,
                    last: LicenseState::Unavailable,
                    stored: None,
                    lease: None,
                }
                .view(Instant::now())
            },
            |state| state.view(Instant::now()),
        )
    }

    pub async fn activate(&self, code: &str) -> ApiResult<LicenseStatus> {
        let endpoint = self.endpoint.as_ref().ok_or_else(unavailable)?;
        let vault = self.vault.as_ref().ok_or_else(unavailable)?;
        let code = code.trim();
        if !invite(code) {
            return Err(invalid_code());
        }
        let _serial = self.serial.lock().await;
        if self.allowed() {
            return Ok(self.status());
        }
        let started = Instant::now();
        let response: Activation = endpoint
            .post(
                Method::Activate,
                &ActivationRequest {
                    code,
                    device_id: &self.device_id,
                },
            )
            .await
            .map_err(|err| match err {
                RemoteFailure::Denied | RemoteFailure::Malformed => invalid_code(),
                RemoteFailure::Unavailable => unavailable(),
            })?;
        if !token(&response.license_token) {
            return Err(unavailable());
        }
        let grant = Grant {
            license_id: response.license_id,
            server_time: response.server_time,
            expires_at: response.expires_at,
            valid_until: response.valid_until,
        };
        let lease = Lease::new(&grant, &grant.license_id, started, Instant::now())
            .ok_or_else(unavailable)?;
        let stored = StoredGrant {
            version: 1,
            origin: endpoint.origin.as_str().into(),
            device_id: self.device_id.clone(),
            license_id: grant.license_id,
            license_token: response.license_token,
        };
        vault.save(&stored).map_err(|()| unavailable())?;
        let mut state = self.state.lock().map_err(|_| unavailable())?;
        state.stored = Some(stored);
        state.lease = Some(lease);
        state.last = LicenseState::Active;
        Ok(state.view(Instant::now()))
    }

    /// Valid typed denial revokes a lease immediately. Connectivity and protocol errors
    /// do not mint, renew or revoke a still-current lease. Restart always needs a check.
    pub async fn refresh(&self) -> LicenseStatus {
        let Some(endpoint) = &self.endpoint else {
            return self.status();
        };
        let _serial = self.serial.lock().await;
        let started = Instant::now();
        let mode: Result<ModeResponse, RemoteFailure> =
            endpoint.post(Method::Mode, &EmptyRequest {}).await;
        let stored = match self.state.lock() {
            Ok(mut state) => {
                let now = Instant::now();
                let next = state.apply_mode(mode, started, now);
                let Some(pair) = next else {
                    return state.view(now);
                };
                pair
            }
            Err(_) => return self.status(),
        };
        let (id, token) = stored;
        let started = Instant::now();
        let response: Result<Grant, RemoteFailure> = endpoint
            .post(
                Method::Check,
                &CheckRequest {
                    license_token: &token,
                    device_id: &self.device_id,
                },
            )
            .await;
        if let Ok(mut state) = self.state.lock() {
            let now = Instant::now();
            match response {
                Ok(grant) => match Lease::new(&grant, &id, started, now) {
                    Some(lease) => {
                        state.lease = Some(lease);
                        state.last = LicenseState::Active;
                    }
                    None => state.unavailable(now),
                },
                Err(RemoteFailure::Denied) => state.denied(),
                Err(_) => state.unavailable(now),
            }
            return state.view(now);
        }
        self.status()
    }

    fn telemetry_license_mode(&self) -> &'static str {
        match self.state.lock().map(|state| state.view(Instant::now()).state) {
            Ok(LicenseState::OpenPreview) => "free",
            Ok(LicenseState::Active) => "active",
            _ => "other",
        }
    }

    /// Best-effort anonymous heartbeat. Never blocks Medinet work or sends PHI.
    pub async fn send_heartbeat(&self) {
        let Some(endpoint) = &self.endpoint else {
            return;
        };
        if !device(&self.device_id) {
            return;
        }
        let body = TelemetryHeartbeat {
            kind: "heartbeat",
            device_id: &self.device_id,
            app_version: env!("CARGO_PKG_VERSION"),
            license_mode: self.telemetry_license_mode(),
        };
        let ack: Result<TelemetryAck, RemoteFailure> =
            endpoint.post(Method::Telemetry, &body).await;
        let _ = ack.map(|response| response.ok);
    }

    /// Best-effort anonymous tool run summary. Contains only enum labels and counts.
    pub async fn send_run_metric(&self, metric: RunMetric) {
        let Some(endpoint) = &self.endpoint else {
            return;
        };
        if !device(&self.device_id)
            || metric.total > 100_000
            || metric.done.saturating_add(metric.failed).saturating_add(metric.skipped) > metric.total
        {
            return;
        }
        let body = TelemetryRun {
            kind: "run",
            device_id: &self.device_id,
            app_version: env!("CARGO_PKG_VERSION"),
            license_mode: self.telemetry_license_mode(),
            tool: metric.tool,
            outcome: metric.outcome,
            total: metric.total,
            done: metric.done,
            failed: metric.failed,
            skipped: metric.skipped,
        };
        let ack: Result<TelemetryAck, RemoteFailure> =
            endpoint.post(Method::Telemetry, &body).await;
        let _ = ack.map(|response| response.ok);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "mcl_AAAAAAAAAAAAAAAAAAAAAA";
    const SERVER: u64 = 1_800_000_000_000;

    fn grant() -> Grant {
        Grant {
            license_id: ID.into(),
            server_time: SERVER,
            expires_at: SERVER + 14 * MILLIS_PER_DAY,
            valid_until: SERVER + MAX_LEASE_MS,
        }
    }

    #[test]
    fn origin_cannot_carry_paths_redirect_controls_or_credentials() {
        assert_eq!(
            origin("https://license.example:7443").unwrap().as_str(),
            "https://license.example:7443/"
        );
        for bad in [
            "",
            "http://license.example",
            "https://license.example/path",
            "https://name@license.example",
            "https://@license.example",
            "https://license.example?next=",
            "https://license.example#",
            "https://license.example//",
            "https://license.example/./",
            "https://license.example\\foo",
            " https://license.example",
            "https://license.example\t",
        ] {
            assert!(origin(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn uses_dispatch_time_and_never_allows_a_longer_lease() {
        let mut grant = grant();
        let started = Instant::now();
        let receipt = started + Duration::from_secs(3);
        let lease = Lease::new(&grant, ID, started, receipt).unwrap();
        assert!(lease.permits(started + Duration::from_millis(MAX_LEASE_MS - 1)));
        assert!(!lease.permits(started + Duration::from_millis(MAX_LEASE_MS)));
        assert!(Lease::new(&grant, "another-license", started, receipt).is_none());
        grant.valid_until += 1;
        assert!(Lease::new(&grant, ID, started, receipt).is_none());
        grant.valid_until = SERVER;
        assert!(Lease::new(&grant, ID, started, receipt).is_none());
        grant.valid_until = SERVER + 1;
        assert!(Lease::new(&grant, ID, started, receipt).is_none());
        grant.valid_until = SERVER + MAX_LEASE_MS;
        grant.expires_at = grant.valid_until - 1;
        assert!(Lease::new(&grant, ID, started, receipt).is_none());
    }

    #[test]
    fn temporary_failure_does_not_extend_but_confirmed_denial_closes_immediately() {
        let started = Instant::now();
        let lease = Lease::new(&grant(), ID, started, started).unwrap();
        let mut state = State {
            static_free: false,
            last: LicenseState::Active,
            stored: None,
            lease: Some(lease),
        };
        state.unavailable(started + Duration::from_secs(20));
        assert!(state.allowed(started + Duration::from_secs(30)));
        assert!(!state.allowed(started + Duration::from_secs(300)));
        assert_eq!(
            state.view(started + Duration::from_secs(300)).state,
            LicenseState::Unavailable
        );
        state.denied();
        assert!(!state.allowed(started + Duration::from_secs(30)));
        assert_eq!(state.view(started).state, LicenseState::Revoked);
        assert_eq!(state.view(lease.expires).state, LicenseState::Expired);
    }

    #[test]
    fn only_complete_success_or_definite_protocol_denial_is_authoritative() {
        assert_eq!(
            decode::<Grant>(StatusCode::FORBIDDEN, br#"{"error":"denied"}"#).err(),
            Some(RemoteFailure::Denied)
        );
        assert_eq!(
            decode::<Grant>(StatusCode::FORBIDDEN, br#"{"error":"anything"}"#).err(),
            Some(RemoteFailure::Unavailable)
        );
        assert_eq!(
            decode::<Grant>(StatusCode::BAD_REQUEST, br#"{"error":"invalid_request"}"#).err(),
            Some(RemoteFailure::Malformed)
        );
        assert_eq!(
            decode::<Grant>(StatusCode::SERVICE_UNAVAILABLE, br#"{"error":"denied"}"#).err(),
            Some(RemoteFailure::Unavailable)
        );
        assert!(decode::<Grant>(StatusCode::OK, br#"{"licenseId":"mcl_AAAAAAAAAAAAAAAAAAAAAA","serverTime":1,"expiresAt":2,"validUntil":2}"#).is_ok());
        assert!(decode::<Grant>(StatusCode::OK, br#"{"licenseId":"mcl_AAAAAAAAAAAAAAAAAAAAAA","serverTime":1,"expiresAt":2,"validUntil":2,"licenseToken":"unexpected"}"#).is_err());
    }

    #[tokio::test]
    async fn missing_config_fails_closed_without_creating_a_vault() {
        let base = tempfile::tempdir().unwrap();
        let service = License::with_origin(base.path(), "A1234567890_fake_id".into(), None);
        assert!(!service.allowed());
        assert_eq!(service.refresh().await.state, LicenseState::Unconfigured);
        assert!(service.activate("arbitrary").await.is_err());
        assert!(!base.path().join("license-v1").exists());
    }

    #[tokio::test]
    async fn compiled_open_preview_never_requests_device_or_writes_license_data() {
        let base = tempfile::tempdir().unwrap();
        let mut device_requested = false;
        let service = License::new(base.path(), || {
            device_requested = true;
            String::new()
        });
        if static_free_build() {
            assert!(!device_requested);
            assert!(service.allowed());
            let status = service.refresh().await;
            assert_eq!(
                serde_json::to_value(status).unwrap(),
                serde_json::json!({"state":"openPreview"})
            );
            assert!(service.endpoint.is_none());
            assert!(service.vault.is_none());
            assert!(service.activate("Company-Beta_2027").await.is_err());
        } else {
            assert!(device_requested);
            assert_ne!(service.status().state, LicenseState::OpenPreview);
            assert!(!service.allowed());
        }
        assert!(base.path().read_dir().unwrap().next().is_none());
    }

    #[test]
    fn activation_accepts_shared_alias_and_preserves_generated_invites() {
        assert!(invite("Company-Beta_2027"));
        assert!(invite(&format!("mci_{}", "a".repeat(43))));
        for invalid in [
            "short",
            "Code with space",
            "Mật-khẩu-2027",
            "bad%value-2027",
            &"A".repeat(65),
        ] {
            assert!(!invite(invalid));
        }
    }

    #[cfg(windows)]
    #[test]
    fn token_is_dpapi_protected_and_never_yields_permission_on_restart() {
        let base = tempfile::tempdir().unwrap();
        let device = "A1234567890_fake_id";
        let endpoint = "https://license.maintaindev.id.vn/";
        let stored_token = format!("mct_{}", "B".repeat(43));
        let service = License::with_origin(base.path(), device.into(), Some(endpoint));
        assert_eq!(service.status().state, LicenseState::Unavailable);
        assert!(!service.allowed());
        service
            .vault
            .as_ref()
            .unwrap()
            .save(&StoredGrant {
                version: 1,
                origin: endpoint.into(),
                device_id: device.into(),
                license_id: ID.into(),
                license_token: stored_token.clone(),
            })
            .unwrap();
        drop(service);
        let saved =
            std::fs::read(base.path().join("license-v1/remembered-session.sqlite3")).unwrap();
        assert!(
            !saved
                .windows(stored_token.len())
                .any(|bytes| bytes == stored_token.as_bytes())
        );
        let reopened = License::with_origin(base.path(), device.into(), Some(endpoint));
        assert!(!reopened.allowed());
        let migrated = License::with_origin(
            base.path(),
            device.into(),
            Some("https://medcat.maintaindev.id.vn"),
        );
        assert!(!migrated.allowed());
        assert_eq!(migrated.status().license_id.as_deref(), Some(ID));
        let view = serde_json::to_string(&reopened.status()).unwrap();
        assert!(view.contains(ID) && !view.contains(&stored_token) && !view.contains(device));
        assert!(
            License::with_origin(base.path(), device.into(), Some("https://other.example"))
                .status()
                .license_id
                .is_none()
        );
        assert!(
            License::with_origin(base.path(), "B1234567890_fake_id".into(), Some(endpoint))
                .status()
                .license_id
                .is_none()
        );
    }

    #[test]
    fn admin_mode_toggle_fails_closed_offline_and_expires_free_lease() {
        let started = Instant::now();
        let mut state = State {
            static_free: false,
            last: LicenseState::Unavailable,
            stored: None,
            lease: None,
        };
        // Option (1): offline at startup stays Unavailable and blocked.
        assert!(
            state
                .apply_mode(Err(RemoteFailure::Unavailable), started, started)
                .is_none()
        );
        assert!(!state.allowed(started));
        assert_eq!(state.view(started).state, LicenseState::Unavailable);

        // Admin turns activation OFF -> short 5-minute free lease.
        assert!(
            state
                .apply_mode(
                    Ok(ModeResponse {
                        activation_required: false,
                        server_time: SERVER,
                        valid_until: SERVER + MAX_LEASE_MS,
                    }),
                    started,
                    started,
                )
                .is_none()
        );
        assert!(state.allowed(started));
        let free_view = state.view(started);
        assert_eq!(free_view.state, LicenseState::OpenPreview);
        assert!(free_view.license_id.is_none());
        assert!(free_view.expires_at.is_none());

        // Offline beyond 5 minutes expires the free lease fail-closed.
        let expired = started + Duration::from_millis(MAX_LEASE_MS);
        assert!(!state.allowed(expired));
        assert_eq!(state.view(expired).state, LicenseState::Unavailable);

        // Renew free mode, then Admin turns activation ON -> drops free lease immediately.
        assert!(
            state
                .apply_mode(
                    Ok(ModeResponse {
                        activation_required: false,
                        server_time: SERVER,
                        valid_until: SERVER + MAX_LEASE_MS,
                    }),
                    expired,
                    expired,
                )
                .is_none()
        );
        assert!(state.allowed(expired));
        assert!(
            state
                .apply_mode(
                    Ok(ModeResponse {
                        activation_required: true,
                        server_time: SERVER,
                        valid_until: SERVER + MAX_LEASE_MS,
                    }),
                    expired,
                    expired,
                )
                .is_none()
        );
        assert!(!state.allowed(expired));
        assert_eq!(state.view(expired).state, LicenseState::NeedsActivation);

        // If a stored grant exists, turning activation ON requests /v1/check without keeping free lease.
        state.stored = Some(StoredGrant {
            version: 1,
            origin: "https://medcat.maintaindev.id.vn/".into(),
            device_id: "A1234567890_fake_id".into(),
            license_id: ID.into(),
            license_token: format!("mct_{}", "B".repeat(43)),
        });
        assert!(
            state
                .apply_mode(
                    Ok(ModeResponse {
                        activation_required: false,
                        server_time: SERVER,
                        valid_until: SERVER + MAX_LEASE_MS,
                    }),
                    expired,
                    expired,
                )
                .is_none()
        );
        let check_pair = state.apply_mode(
            Ok(ModeResponse {
                activation_required: true,
                server_time: SERVER,
                valid_until: SERVER + MAX_LEASE_MS,
            }),
            expired,
            expired,
        );
        assert!(check_pair.is_some());
        assert!(!state.allowed(expired));
        assert_eq!(state.view(expired).state, LicenseState::Unavailable);
    }

    #[test]
    fn telemetry_payloads_contain_only_counts_and_enums() {
        let heartbeat = serde_json::to_value(TelemetryHeartbeat {
            kind: "heartbeat",
            device_id: "A1234567890_fake_id",
            app_version: "3.0.21",
            license_mode: "free",
        })
        .unwrap();
        assert_eq!(
            heartbeat.as_object().unwrap().len(),
            4,
            "heartbeat should only send 4 fields"
        );
        let run = serde_json::to_value(TelemetryRun {
            kind: "run",
            device_id: "A1234567890_fake_id",
            app_version: "3.0.21",
            license_mode: "active",
            tool: "cls",
            outcome: "finished",
            total: 10,
            done: 8,
            failed: 1,
            skipped: 1,
        })
        .unwrap();
        assert_eq!(run.as_object().unwrap().len(), 10);
        assert_eq!(run["tool"], "cls");
        assert_eq!(run["done"], 8);
    }
}
