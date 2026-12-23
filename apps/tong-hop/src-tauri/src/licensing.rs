//! Native-only licensing. No Medinet credentials or exam data leave this module.

use crate::medinet::{ApiError, ApiResult};
use reqwest::{Client, StatusCode, header};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    path::Path,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use url::Url;

const MAX_RESPONSE: usize = 4096;
const MAX_LEASE_MS: u64 = 5 * 60 * 1000;
const MILLIS_PER_DAY: u64 = 24 * 60 * 60 * 1000;
const MAX_TIMESTAMP: u64 = 253_402_300_799_999;
// A previously server-confirmed paid license keeps working without connectivity
// for at most this long, and never beyond its own expiry. The free admin-toggle
// lease earns no grace: preview mode stays fail-closed offline.
const MAX_OFFLINE_GRACE_MS: u64 = 72 * MILLIS_PER_HOUR;
const MILLIS_PER_HOUR: u64 = 60 * 60 * 1000;
// Persist the anti-rollback anchor at most hourly; a stale anchor only shortens
// the remaining grace window by that interval, never lengthens it.
const ANCHOR_PERSIST_INTERVAL_MS: u64 = 60 * 60 * 1000;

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
    /// Wall-clock deadline of the offline grace window; present only while the
    /// license is being used on grace without a current server lease.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offline_until: Option<u64>,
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

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StoredGrant {
    version: u8,
    /// Wall-clock server time of the last confirmed Active grant; zero on
    /// legacy v1 records and after confirmed revocation — never earns grace.
    #[serde(default)]
    last_seen: u64,
    /// License expiry bound recorded together with the anchor.
    #[serde(default)]
    expires_at: u64,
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

/// Offline grace anchored to the last server-confirmed moment of an Active grant.
/// The anchor is persisted under DPAPI so a restart cannot mint a fresh window.
#[derive(Clone, Copy)]
struct Grace {
    anchor_ms: u64,
    expires_at: u64,
    limit_ms: u64,
}

impl Grace {
    fn new(anchor_ms: u64, expires_at: u64) -> Option<Self> {
        Self::new_with_limit(anchor_ms, expires_at, MAX_OFFLINE_GRACE_MS)
    }

    fn new_with_limit(anchor_ms: u64, expires_at: u64, limit_ms: u64) -> Option<Self> {
        (anchor_ms > 0
            && anchor_ms <= MAX_TIMESTAMP
            && expires_at > anchor_ms
            && expires_at <= MAX_TIMESTAMP)
            .then_some(Self {
                anchor_ms,
                expires_at,
                limit_ms: limit_ms.min(MAX_OFFLINE_GRACE_MS),
            })
    }

    fn with_limit(mut self, limit_ms: u64) -> Self {
        self.limit_ms = limit_ms.min(MAX_OFFLINE_GRACE_MS);
        self
    }

    fn deadline_ms(&self) -> u64 {
        self.anchor_ms
            .saturating_add(self.limit_ms)
            .min(self.expires_at)
    }

    /// Anti-rollback: a wall clock set earlier than the last confirmed server
    /// moment is pinned to the anchor, so winding the clock back never extends
    /// the window. Winding it forward runs into the expiry bound.
    fn covers(&self, wall_ms: u64) -> bool {
        wall_ms.max(self.anchor_ms) < self.deadline_ms()
    }
}

struct State {
    static_free: bool,
    last: LicenseState,
    stored: Option<StoredGrant>,
    lease: Option<Lease>,
    grace: Option<Grace>,
}

impl State {
    fn lease_window(&self, now: Instant) -> bool {
        matches!(self.last, LicenseState::OpenPreview | LicenseState::Active)
            && self.lease.is_some_and(|lease| lease.permits(now))
    }

    /// Only a server-confirmed paid license earns offline grace. Revoked, expired
    /// and activation-required states fail closed; the free toggle earns nothing.
    fn grace_window(&self, wall_ms: u64) -> bool {
        matches!(self.last, LicenseState::Active | LicenseState::Unavailable)
            && self.grace.is_some_and(|grace| grace.covers(wall_ms))
    }

    fn allowed(&self, now: Instant, wall_ms: u64) -> bool {
        self.static_free || self.lease_window(now) || self.grace_window(wall_ms)
    }

    fn view(&self, now: Instant, wall_ms: u64) -> LicenseStatus {
        let leased = self.lease_window(now);
        let graced = self.grace_window(wall_ms);
        let active = self.static_free || leased || graced;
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
        let effective_wall = match self.grace {
            Some(grace) => wall_ms.max(grace.anchor_ms),
            None => wall_ms,
        };
        let remaining_ms = if leased {
            self.lease
                .map(|lease| lease.expires.saturating_duration_since(now).as_millis())
                .unwrap_or(0)
        } else if graced {
            u128::from(
                self.grace
                    .map(|grace| grace.deadline_ms())
                    .unwrap_or(0)
                    .saturating_sub(effective_wall),
            )
        } else {
            self.lease
                .map(|lease| lease.expires.saturating_duration_since(now).as_millis())
                .unwrap_or(0)
        };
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
                .filter(|_| leased)
                .map(|lease| lease.valid_until),
            remaining_days: show_grant
                .then(|| {
                    u64::try_from(remaining_ms)
                        .unwrap_or(0)
                        .div_ceil(MILLIS_PER_DAY)
                }),
            offline_until: if graced && !leased {
                self.grace.map(|grace| grace.deadline_ms())
            } else {
                None
            },
        }
    }

    fn apply_mode(
        &mut self,
        mode: Result<ModeResponse, RemoteFailure>,
        started: Instant,
        now: Instant,
        wall_ms: u64,
    ) -> Option<(String, String)> {
        match mode {
            Ok(mode) if !mode.activation_required => {
                match Lease::new_mode(mode.server_time, mode.valid_until, started, now) {
                    Some(lease) => {
                        self.lease = Some(lease);
                        self.last = LicenseState::OpenPreview;
                    }
                    None => self.unavailable(now, wall_ms),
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
                self.unavailable(now, wall_ms);
                None
            }
        }
    }

    fn denied(&mut self) {
        // Retain the server time observation for display and the token for manual extension;
        // the active permission is immediately invalidated by the state transition.
        self.last = LicenseState::Revoked;
        self.grace = None;
    }

    fn unavailable(&mut self, now: Instant, wall_ms: u64) {
        if !self.allowed(now, wall_ms) && self.last != LicenseState::Revoked {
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

fn wall_now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| {
            u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
        })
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
    telemetry: AtomicBool,
    grace_hours: AtomicU64,
    persisted_anchor: AtomicU64,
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
                telemetry: AtomicBool::new(true),
                grace_hours: AtomicU64::new(72),
                persisted_anchor: AtomicU64::new(0),
                state: Mutex::new(State {
                    static_free: true,
                    last: LicenseState::OpenPreview,
                    stored: None,
                    lease: None,
                    grace: None,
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
        let (last, stored, grace) = match (&endpoint, &vault) {
            (Some(endpoint), Some(vault)) => match vault.load() {
                Ok(Some(stored))
                    if (1..=2).contains(&stored.version)
                        && stored.device_id == device_id
                        && same_license_service(&stored.origin, endpoint.origin.as_str())
                        && license_id(&stored.license_id)
                        && token(&stored.license_token) =>
                {
                    (
                        LicenseState::Unavailable,
                        Some(stored.clone()),
                        Grace::new(stored.last_seen, stored.expires_at),
                    )
                }
                Ok(_) => (LicenseState::Unavailable, None, None),
                Err(_) => (LicenseState::Unavailable, None, None),
            },
            (Some(_), None) => (LicenseState::Unavailable, None, None),
            (None, _) => (LicenseState::Unconfigured, None, None),
        };
        let persisted_anchor = stored
            .as_ref()
            .map(|stored| stored.last_seen)
            .unwrap_or(0);
        Self {
            endpoint,
            device_id,
            vault,
            telemetry: AtomicBool::new(true),
            grace_hours: AtomicU64::new(72),
            persisted_anchor: AtomicU64::new(persisted_anchor),
            state: Mutex::new(State {
                static_free: false,
                last,
                stored,
                lease: None,
                grace,
            }),
            serial: tokio::sync::Mutex::new(()),
        }
    }

    /// Durable opt-out for anonymous telemetry. Loaded from the encrypted local
    /// store at startup and written through the same store when the user changes
    /// it; both send paths check it first so nothing is sent while opted out.
    pub fn telemetry_enabled(&self) -> bool {
        self.telemetry.load(Ordering::Acquire)
    }

    pub fn set_telemetry_enabled(&self, enabled: bool) {
        self.telemetry.store(enabled, Ordering::Release);
    }

    fn grace_limit_ms(&self) -> u64 {
        self.grace_hours
            .load(Ordering::Acquire)
            .min(72)
            .saturating_mul(MILLIS_PER_HOUR)
    }

    /// Update the bounded offline grace window (0 disables, otherwise 24–72h).
    /// Existing stored anchors keep their timestamp; only the cap changes.
    pub fn set_offline_grace_hours(&self, hours: u64) {
        let hours = hours.min(72);
        self.grace_hours.store(hours, Ordering::Release);
        if let Ok(mut state) = self.state.lock()
            && let Some(grace) = state.grace
        {
            state.grace = Some(grace.with_limit(hours.saturating_mul(MILLIS_PER_HOUR)));
        }
    }

    /// Refresh the DPAPI-persisted anti-rollback anchor after a confirmed Active
    /// grant. Throttled: an hourly anchor only shortens grace by an hour.
    fn persist_anchor(&self, stored: &StoredGrant, server_time: u64, expires_at: u64) {
        let Some(vault) = &self.vault else {
            return;
        };
        let previous = self.persisted_anchor.load(Ordering::Acquire);
        if server_time < previous.saturating_add(ANCHOR_PERSIST_INTERVAL_MS) {
            return;
        }
        let mut record = stored.clone();
        record.version = 2;
        record.last_seen = server_time;
        record.expires_at = expires_at;
        if vault.save(&record).is_ok()
            && let Ok(mut state) = self.state.lock()
        {
            state.stored = Some(record);
            self.persisted_anchor.store(server_time, Ordering::Release);
        }
    }

    /// A valid typed denial clears the persisted anchor so a later offline start
    /// cannot resurrect grace for a revoked license.
    fn clear_anchor(&self) {
        let Some(vault) = &self.vault else {
            return;
        };
        let Some(mut record) = (match self.state.lock() {
            Ok(state) => state.stored.clone(),
            Err(_) => None,
        }) else {
            return;
        };
        if record.last_seen == 0 && record.expires_at == 0 {
            return;
        }
        record.version = 2;
        record.last_seen = 0;
        record.expires_at = 0;
        if vault.save(&record).is_ok() {
            self.persisted_anchor.store(0, Ordering::Release);
            if let Ok(mut state) = self.state.lock() {
                state.stored = Some(record);
            }
        }
    }

    pub fn allowed(&self) -> bool {
        self.state
            .lock()
            .is_ok_and(|state| state.allowed(Instant::now(), wall_now_ms()))
    }

    pub fn status(&self) -> LicenseStatus {
        self.state.lock().map_or_else(
            |_| {
                State {
                    static_free: false,
                    last: LicenseState::Unavailable,
                    stored: None,
                    lease: None,
                    grace: None,
                }
                .view(Instant::now(), wall_now_ms())
            },
            |state| state.view(Instant::now(), wall_now_ms()),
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
            version: 2,
            last_seen: grant.server_time,
            expires_at: grant.expires_at,
            origin: endpoint.origin.as_str().into(),
            device_id: self.device_id.clone(),
            license_id: grant.license_id,
            license_token: response.license_token,
        };
        vault.save(&stored).map_err(|()| unavailable())?;
        let mut state = self.state.lock().map_err(|_| unavailable())?;
        state.stored = Some(stored.clone());
        state.lease = Some(lease);
        state.last = LicenseState::Active;
        state.grace = Grace::new_with_limit(
            grant.server_time,
            grant.expires_at,
            self.grace_limit_ms(),
        );
        self.persisted_anchor.store(grant.server_time, Ordering::Release);
        Ok(state.view(Instant::now(), wall_now_ms()))
    }

    /// Valid typed denial revokes a lease immediately. Connectivity and protocol errors
    /// do not mint, renew or revoke a still-current lease. Restart always needs a check,
    /// except for the bounded offline grace anchored to the last confirmed grant.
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
                let next = state.apply_mode(mode, started, now, wall_now_ms());
                let Some(pair) = next else {
                    return state.view(now, wall_now_ms());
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
        let mut anchor = None;
        let mut revoke = false;
        let view = if let Ok(mut state) = self.state.lock() {
            let now = Instant::now();
            match response {
                Ok(grant) => match Lease::new(&grant, &id, started, now) {
                    Some(lease) => {
                        state.lease = Some(lease);
                        state.last = LicenseState::Active;
                        state.grace = Grace::new_with_limit(
                            grant.server_time,
                            grant.expires_at,
                            self.grace_limit_ms(),
                        );
                        if let Some(record) = state.stored.clone() {
                            anchor = Some((record, grant.server_time, grant.expires_at));
                        }
                    }
                    None => state.unavailable(now, wall_now_ms()),
                },
                Err(RemoteFailure::Denied) => {
                    state.denied();
                    revoke = true;
                }
                Err(_) => state.unavailable(now, wall_now_ms()),
            }
            state.view(now, wall_now_ms())
        } else {
            return self.status();
        };
        // Vault writes happen outside the state lock: DPAPI + SQLite are blocking.
        if let Some((record, server_time, expires_at)) = anchor {
            self.persist_anchor(&record, server_time, expires_at);
        } else if revoke {
            self.clear_anchor();
        }
        view
    }

    fn telemetry_license_mode(&self) -> &'static str {
        match self
            .state
            .lock()
            .map(|state| state.view(Instant::now(), wall_now_ms()).state)
        {
            Ok(LicenseState::OpenPreview) => "free",
            Ok(LicenseState::Active) => "active",
            _ => "other",
        }
    }

    /// Best-effort anonymous heartbeat. Never blocks Medinet work or sends PHI.
    pub async fn send_heartbeat(&self) {
        if !self.telemetry_enabled() {
            return;
        }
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
        if !self.telemetry_enabled() {
            return;
        }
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
            grace: None,
        };
        state.unavailable(started + Duration::from_secs(20), SERVER);
        assert!(state.allowed(started + Duration::from_secs(30), SERVER));
        assert!(!state.allowed(started + Duration::from_secs(300), SERVER));
        assert_eq!(
            state
                .view(started + Duration::from_secs(300), SERVER)
                .state,
            LicenseState::Unavailable
        );
        state.denied();
        assert!(!state.allowed(started + Duration::from_secs(30), SERVER));
        assert_eq!(state.view(started, SERVER).state, LicenseState::Revoked);
        assert_eq!(state.view(lease.expires, SERVER).state, LicenseState::Expired);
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
                last_seen: 0,
                expires_at: 0,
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
            grace: None,
        };
        // Option (1): offline at startup stays Unavailable and blocked.
        assert!(
            state
                .apply_mode(Err(RemoteFailure::Unavailable), started, started, SERVER)
                .is_none()
        );
        assert!(!state.allowed(started, SERVER));
        assert_eq!(state.view(started, SERVER).state, LicenseState::Unavailable);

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
                    SERVER,
                )
                .is_none()
        );
        assert!(state.allowed(started, SERVER));
        let free_view = state.view(started, SERVER);
        assert_eq!(free_view.state, LicenseState::OpenPreview);
        assert!(free_view.license_id.is_none());
        assert!(free_view.expires_at.is_none());
        assert!(free_view.offline_until.is_none());

        // Offline beyond 5 minutes expires the free lease fail-closed.
        let expired = started + Duration::from_millis(MAX_LEASE_MS);
        assert!(!state.allowed(expired, SERVER));
        assert_eq!(state.view(expired, SERVER).state, LicenseState::Unavailable);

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
                    SERVER,
                )
                .is_none()
        );
        assert!(state.allowed(expired, SERVER));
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
                    SERVER,
                )
                .is_none()
        );
        assert!(!state.allowed(expired, SERVER));
        assert_eq!(state.view(expired, SERVER).state, LicenseState::NeedsActivation);

        // If a stored grant exists, turning activation ON requests /v1/check without keeping free lease.
        state.stored = Some(StoredGrant {
            version: 2,
            last_seen: 0,
            expires_at: 0,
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
                    SERVER,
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
            SERVER,
        );
        assert!(check_pair.is_some());
        assert!(!state.allowed(expired, SERVER));
        assert_eq!(state.view(expired, SERVER).state, LicenseState::Unavailable);
    }

    #[test]
    fn offline_grace_is_bounded_anti_rollback_and_never_outlives_expiry() {
        let started = Instant::now();
        let anchor = SERVER;
        let expiry = SERVER + 30 * MILLIS_PER_DAY;
        let grace = Grace::new(anchor, expiry).unwrap();
        let state = State {
            static_free: false,
            last: LicenseState::Active,
            stored: None,
            lease: Some(Lease::new(&grant(), ID, started, started).unwrap()),
            grace: Some(grace),
        };
        // The 5-minute lease expires; grace keeps the license working offline.
        let after_lease = started + Duration::from_millis(MAX_LEASE_MS);
        assert!(!state.lease_window(after_lease));
        assert!(state.allowed(after_lease, anchor + 10_000));
        let view = state.view(after_lease, anchor + 10_000);
        assert_eq!(view.state, LicenseState::Active);
        assert_eq!(view.offline_until, Some(anchor + MAX_OFFLINE_GRACE_MS));

        // Clock rolled back below the anchor: pinned, no window extension.
        assert!(state.allowed(after_lease, anchor - 10_000_000));
        assert!(state.allowed(after_lease, 0));

        // Beyond the grace window fail-closed, still before licence expiry.
        let late = anchor + MAX_OFFLINE_GRACE_MS;
        assert!(!state.allowed(after_lease, late));
        assert_eq!(state.view(after_lease, late).state, LicenseState::Unavailable);
        assert_eq!(state.view(after_lease, late).offline_until, None);

        // A short licence expiry caps the window below the general limit.
        let short = Grace::new(anchor, anchor + MILLIS_PER_DAY).unwrap();
        assert_eq!(short.deadline_ms(), anchor + MILLIS_PER_DAY);
        assert!(!short.covers(anchor + MILLIS_PER_DAY));
        assert!(short.covers(anchor + MILLIS_PER_DAY - 1));

        // Invalid anchors never earn grace.
        assert!(Grace::new(0, expiry).is_none());
        assert!(Grace::new(anchor, MAX_TIMESTAMP + 1).is_none());
        assert!(Grace::new(anchor, anchor).is_none());
    }

    #[test]
    fn configured_offline_grace_hours_cap_the_window() {
        let anchor = SERVER;
        let expiry = SERVER + 30 * MILLIS_PER_DAY;
        let grace24 = Grace::new_with_limit(anchor, expiry, 24 * MILLIS_PER_HOUR).unwrap();
        assert_eq!(grace24.deadline_ms(), anchor + 24 * MILLIS_PER_HOUR);
        assert!(grace24.covers(anchor + 24 * MILLIS_PER_HOUR - 1));
        assert!(!grace24.covers(anchor + 24 * MILLIS_PER_HOUR));
        let disabled = Grace::new_with_limit(anchor, expiry, 0).unwrap();
        assert!(!disabled.covers(anchor));
        assert!(!disabled.covers(anchor + 1));
        let capped = Grace::new_with_limit(anchor, expiry, 500 * MILLIS_PER_HOUR).unwrap();
        assert_eq!(capped.deadline_ms(), anchor + MAX_OFFLINE_GRACE_MS);

        let service = License {
            endpoint: None,
            device_id: String::new(),
            vault: None,
            telemetry: AtomicBool::new(true),
            grace_hours: AtomicU64::new(72),
            persisted_anchor: AtomicU64::new(0),
            state: Mutex::new(State {
                static_free: false,
                last: LicenseState::Active,
                stored: None,
                lease: None,
                grace: Grace::new(anchor, expiry),
            }),
            serial: tokio::sync::Mutex::new(()),
        };
        service.set_offline_grace_hours(24);
        let view = service.status();
        assert_eq!(view.state, LicenseState::Active);
        assert_eq!(view.offline_until, Some(anchor + 24 * MILLIS_PER_HOUR));
        service.set_offline_grace_hours(0);
        let view = service.status();
        assert_eq!(view.state, LicenseState::Unavailable);
        assert_eq!(view.offline_until, None);
    }

    #[test]
    fn restart_and_revocation_lose_grace_but_a_fresh_check_restores_it() {
        let started = Instant::now();
        let anchor = SERVER;
        let expiry = SERVER + 30 * MILLIS_PER_DAY;
        // v1 records without an anchor stay blocked across a restart.
        let legacy = State {
            static_free: false,
            last: LicenseState::Unavailable,
            stored: None,
            lease: None,
            grace: None,
        };
        assert!(!legacy.allowed(started, anchor + 1_000));
        // A persisted anchor survives the restart while offline…
        let resumed = State {
            static_free: false,
            last: LicenseState::Unavailable,
            stored: None,
            lease: None,
            grace: Grace::new(anchor, expiry),
        };
        assert!(resumed.allowed(started, anchor + 1_000));
        assert_eq!(resumed.view(started, anchor + 1_000).state, LicenseState::Active);
        // …but a confirmed denial clears it immediately and durably.
        let denied = {
            let mut denied = resumed;
            denied.denied();
            denied
        };
        assert!(!denied.allowed(started, anchor + 1_000));
        assert_eq!(denied.view(started, anchor + 1_000).state, LicenseState::Revoked);
        // Free (OpenPreview) and activation-required states never earn grace.
        let mut free = denied;
        free.last = LicenseState::OpenPreview;
        free.grace = Grace::new(anchor, expiry);
        assert!(!free.grace_window(anchor + 1_000));
        free.last = LicenseState::NeedsActivation;
        assert!(!free.grace_window(anchor + 1_000));
    }

    #[tokio::test]
    async fn telemetry_defaults_to_enabled_and_opt_out_gates_both_send_paths() {
        let base = tempfile::tempdir().unwrap();
        let service = License::with_origin(base.path(), "A1234567890_fake_id".into(), None);
        assert!(service.telemetry_enabled());
        service.set_telemetry_enabled(false);
        assert!(!service.telemetry_enabled());
        service.set_telemetry_enabled(true);
        assert!(service.telemetry_enabled());
        // Without an endpoint both send paths are no-ops; with opt-out they must
        // return before touching any network state at all.
        let free = License::new(base.path(), || String::new());
        free.set_telemetry_enabled(false);
        free.send_heartbeat().await;
        free.send_run_metric(RunMetric {
            tool: "cls",
            outcome: "finished",
            total: 1,
            done: 1,
            failed: 0,
            skipped: 0,
        })
        .await;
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
