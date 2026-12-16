use std::{
    fmt,
    sync::{Arc, Mutex, MutexGuard},
    time::{Instant, SystemTime, UNIX_EPOCH},
};

use async_trait::async_trait;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::{sync::watch, time::timeout};
use zeroize::Zeroizing;

use super::api::{
    AUTH_JSON, MAX_AUTH_RESPONSE, MAX_QUERY, MAX_RESPONSE, Medinet, ORIGIN, Prepared, READ_ACCEPT,
    RequestKind, RequestSpec, TIMEOUT, Transport, WireRequest, WireResponse, decode, endpoint_url,
    has_control, json_body, new_transport, prepare, reject_credentials,
};
use super::{ApiError, ApiResult};

const LOGIN_PATHS: [&str; 3] = [
    "/api/TokenAuth/Authenticate",
    "/api/services/app/TokenAuth/Authenticate",
    "/api/Account/Authenticate",
];
const REFRESH_PATH: &str = "/api/TokenAuth/RefreshToken";
const REFRESH_AHEAD_SECONDS: f64 = 60.0;
const REFRESH_RETRY_MIN_SECONDS: f64 = 60.0;
const REFRESH_RETRY_MAX_SECONDS: f64 = 300.0;

#[derive(Clone, PartialEq, Eq, Serialize)]
pub struct SessionStatus {
    pub state: String,
    pub account: Option<String>,
    #[serde(rename = "expiresAt", skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<u64>,
    #[serde(skip_serializing)]
    pub key: Option<String>,
}

impl fmt::Debug for SessionStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SessionStatus")
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

/// Privileged storage boundary: implementations must protect data at rest and
/// never expose its contents through IPC or logs. Calls are synchronous under
/// the auth generation lock; implementations must not call back into Session.
pub trait RememberStore: Send + Sync {
    fn load(&self) -> ApiResult<Option<RememberedSession>>;
    fn save(&self, session: &RememberedSession) -> ApiResult<()>;
    fn clear(&self) -> ApiResult<()>;
}

/// Opt-in credentials, without serialization or debugging traits. The native vault owns its disk format.
pub struct RememberedSession {
    account: String,
    device_id: String,
    refresh_token: String,
    password: Option<Zeroizing<String>>,
}

impl RememberedSession {
    pub fn new(account: String, device_id: String, refresh_token: String) -> ApiResult<Self> {
        Self::with_password(account, device_id, refresh_token, None)
    }
    pub fn with_password(
        account: String,
        device_id: String,
        refresh_token: String,
        password: Option<String>,
    ) -> ApiResult<Self> {
        let password = password.map(Zeroizing::new);
        if account.trim() != account
            || !valid_account(&account)
            || !printable(&device_id, 256)
            || password
                .as_deref()
                .is_some_and(|pass| !valid_password(pass))
            || (refresh_token.is_empty() && password.is_none())
            || (!refresh_token.is_empty() && !valid_refresh_token(&refresh_token))
        {
            return Err(ApiError::new("invalid-input"));
        }
        Ok(Self {
            account,
            device_id,
            refresh_token,
            password,
        })
    }

    pub fn account(&self) -> &str {
        &self.account
    }
    pub fn device_id(&self) -> &str {
        &self.device_id
    }
    pub fn refresh_token(&self) -> &str {
        &self.refresh_token
    }
    pub(crate) fn password(&self) -> Option<&str> {
        self.password.as_deref().map(String::as_str)
    }
}

fn valid_password(password: &str) -> bool {
    !password.is_empty() && password.encode_utf16().count() <= 4096
}

struct Tokens {
    access: String,
    refresh: Option<String>,
    expiry: Option<f64>,
    refresh_at: Option<f64>,
}

struct Identity {
    account: String,
    key: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    SignedOut,
    SigningIn,
    Active,
    Expired,
}

struct Scope {
    transport: Arc<dyn Transport>,
    cancelled: watch::Sender<bool>,
}

struct RefreshFlight {
    outcome: watch::Sender<Option<ApiResult<Arc<Tokens>>>>,
}

struct RefreshBackoff {
    error: ApiError,
    until: f64,
    delay: f64,
}

struct Current {
    phase: Phase,
    scope: Option<Arc<Scope>>,
    identity: Option<Identity>,
    tokens: Option<Arc<Tokens>>,
    rejected: bool,
    flight: Option<Arc<RefreshFlight>>,
    refresh_backoff: Option<RefreshBackoff>,
    remember: bool,
    restoring: bool,
}

impl Current {
    fn signed_out() -> Self {
        Self {
            phase: Phase::SignedOut,
            scope: None,
            identity: None,
            tokens: None,
            rejected: false,
            flight: None,
            refresh_backoff: None,
            remember: false,
            restoring: false,
        }
    }

    fn matches(&self, scope: &Arc<Scope>) -> bool {
        self.scope
            .as_ref()
            .is_some_and(|active| Arc::ptr_eq(active, scope))
    }

    fn require(&self, scope: &Arc<Scope>) -> ApiResult<()> {
        if self.matches(scope) {
            Ok(())
        } else {
            Err(ApiError::new("cancelled"))
        }
    }

    fn reset(&mut self, phase: Phase) {
        let previous = self.scope.take();
        self.phase = phase;
        self.tokens = None;
        self.rejected = false;
        self.flight = None;
        self.refresh_backoff = None;
        self.remember = false;
        self.restoring = false;
        if phase != Phase::Expired {
            self.identity = None;
        }
        if let Some(scope) = previous {
            scope.cancelled.send_replace(true);
        }
    }

    fn status(&self) -> SessionStatus {
        let (account, key) = self.identity.as_ref().map_or((None, None), |identity| {
            (Some(identity.account.clone()), Some(identity.key.clone()))
        });
        SessionStatus {
            state: match self.phase {
                Phase::SignedOut => "signed-out",
                Phase::SigningIn => "signing-in",
                Phase::Active if self.flight.is_some() => "refreshing",
                Phase::Active => "active",
                Phase::Expired => "expired",
            }
            .into(),
            account,
            expires_at: self.tokens.as_ref().and_then(|tokens| {
                let millis = tokens.expiry? * 1000.0;
                // The renderer receives a JavaScript number, not a JWT or secret.
                (0.0..=9_007_199_254_740_991.0)
                    .contains(&millis)
                    .then(|| millis as u64)
            }),
            key,
        }
    }
}

type Factory = dyn Fn() -> ApiResult<Arc<dyn Transport>> + Send + Sync;
type Clock = dyn Fn() -> f64 + Send + Sync;

struct Inner {
    current: Mutex<Current>,
    device_id: String,
    factory: Box<Factory>,
    now: Box<Clock>,
    monotonic: Box<Clock>,
    remember_store: Option<Arc<dyn RememberStore>>,
}

#[derive(Clone)]
pub struct Session(Arc<Inner>);

struct LoginGuard<'a> {
    session: &'a Session,
    scope: Arc<Scope>,
}

impl Drop for LoginGuard<'_> {
    fn drop(&mut self) {
        let mut current = self.session.current();
        if current.phase == Phase::SigningIn && current.matches(&self.scope) {
            current.reset(Phase::SignedOut);
        }
    }
}

enum Renewal {
    Available(Arc<Tokens>),
    Pending(Arc<RefreshFlight>),
}

fn epoch_seconds() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

fn printable(value: &str, max_bytes: usize) -> bool {
    !value.is_empty()
        && value.len() <= max_bytes
        && value.bytes().all(|b| (b'!'..=b'~').contains(&b))
}

// The old query form uses encodeURIComponent, not a body or Authorization header.
fn refresh_query(token: &str) -> String {
    const HEX: &[u8] = b"0123456789ABCDEF";
    let mut query = String::from("refreshToken=");
    for byte in token.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            query.push(char::from(byte));
        } else {
            query.push('%');
            query.push(char::from(HEX[(byte >> 4) as usize]));
            query.push(char::from(HEX[(byte & 0x0f) as usize]));
        }
    }
    query
}

fn valid_account(account: &str) -> bool {
    !account.is_empty() && account.encode_utf16().count() <= 256 && !has_control(account)
}

fn valid_refresh_token(token: &str) -> bool {
    printable(token, 11_980) && refresh_query(token).len() + 1 <= MAX_QUERY
}

fn jwt_expiry(access: &str) -> Option<f64> {
    // Scheduling hint only. The server verifies the bearer; claims never decide authorization or identity.
    let payload = URL_SAFE_NO_PAD.decode(access.split('.').nth(1)?).ok()?;
    serde_json::from_slice::<Value>(&payload)
        .ok()?
        .get("exp")?
        .as_f64()
}

fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(value) => value.as_f64().is_some_and(|n| n != 0.0),
        Value::String(value) => !value.is_empty(),
        Value::Object(_) | Value::Array(_) => true,
    }
}

fn parse_tokens(value: &Value, now: f64, previous_refresh: Option<&str>) -> ApiResult<Tokens> {
    let invalid = || ApiError::new("invalid-response");
    if !value.is_object() {
        return Err(invalid());
    }
    let root = |name: &str| value.get(name).filter(|v| !v.is_null());
    let result = |name: &str| value.get("result")?.get(name).filter(|v| !v.is_null());
    let no = Some(&Value::Bool(false));
    if root("success") == no
        || root("error").is_some_and(truthy)
        || root("unAuthorizedRequest") == Some(&Value::Bool(true))
        || result("success") == no
        || result("isSucceeded") == no
        || result("error").is_some_and(truthy)
    {
        return Err(invalid());
    }
    let access = result("accessToken")
        .or_else(|| result("access_token"))
        .or_else(|| root("accessToken"))
        .or_else(|| root("token"))
        .and_then(Value::as_str)
        .filter(|value| printable(value, 16_000))
        .ok_or_else(invalid)?;
    let refresh = match result("refreshToken").or_else(|| root("refreshToken")) {
        Some(value) => {
            let token = value
                .as_str()
                .filter(|token| valid_refresh_token(token))
                .ok_or_else(invalid)?;
            Some(token.into())
        }
        None => previous_refresh.map(str::to_owned),
    };
    let mut expiry = jwt_expiry(access);
    if let Some(lifetime) = result("expireInSeconds").or_else(|| root("expireInSeconds")) {
        let seconds = lifetime.as_f64().filter(|s| *s > 0.0).ok_or_else(invalid)?;
        let provided = now + seconds;
        if !provided.is_finite() {
            return Err(invalid());
        }
        expiry = Some(expiry.map_or(provided, |exp| exp.min(provided)));
    }
    if expiry.is_some_and(|exp| exp <= now) {
        return Err(invalid());
    }
    // Short-lived tokens still get a usable interval rather than every API call
    // immediately triggering a fresh rotation.
    let refresh_at = expiry.map(|at| at - REFRESH_AHEAD_SECONDS.min((at - now) / 2.0));
    Ok(Tokens {
        access: access.into(),
        refresh,
        expiry,
        refresh_at,
    })
}

impl Session {
    pub fn new(device_id: String) -> ApiResult<Self> {
        Self::system(device_id, None)
    }

    pub fn new_with_remember_store(
        device_id: String,
        remember_store: Arc<dyn RememberStore>,
    ) -> ApiResult<Self> {
        Self::system(device_id, Some(remember_store))
    }

    fn system(
        device_id: String,
        remember_store: Option<Arc<dyn RememberStore>>,
    ) -> ApiResult<Self> {
        let started_at = Instant::now();
        Self::from_parts(
            device_id,
            Box::new(new_transport),
            Box::new(epoch_seconds),
            Box::new(move || started_at.elapsed().as_secs_f64()),
            remember_store,
        )
    }

    fn from_parts(
        device_id: String,
        factory: Box<Factory>,
        now: Box<Clock>,
        monotonic: Box<Clock>,
        remember_store: Option<Arc<dyn RememberStore>>,
    ) -> ApiResult<Self> {
        if !printable(&device_id, 256) {
            return Err(ApiError::new("invalid-input"));
        }
        Ok(Self(Arc::new(Inner {
            current: Mutex::new(Current::signed_out()),
            device_id,
            factory,
            now,
            monotonic,
            remember_store,
        })))
    }

    fn current(&self) -> MutexGuard<'_, Current> {
        self.0
            .current
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn status(&self) -> SessionStatus {
        self.current().status()
    }

    fn clear_remembered(&self) -> ApiResult<()> {
        self.0
            .remember_store
            .as_ref()
            .map_or(Ok(()), |store| store.clear())
    }

    fn new_scope(&self) -> ApiResult<Arc<Scope>> {
        Ok(Arc::new(Scope {
            transport: (self.0.factory)()?,
            cancelled: watch::channel(false).0,
        }))
    }

    fn identity(account: &str) -> Identity {
        let key = format!("{:x}", Sha256::digest(format!("{ORIGIN}\0{account}")));
        Identity {
            account: account.into(),
            key,
        }
    }

    fn persist_rotation(&self, current: &mut Current, tokens: &Tokens, new_password: Option<&str>) {
        if !current.remember {
            return;
        }
        let Some(store) = &self.0.remember_store else {
            return;
        };
        let saved = current.identity.as_ref().is_some_and(|identity| {
            // The password is read only while saving a rotation or restoring the session.
            // Do not keep it in Current or expose it through the renderer.
            let existing = if new_password.is_none() {
                match store.load() {
                    Ok(saved) => saved.filter(|entry| {
                        entry.account == identity.account && entry.device_id == self.0.device_id
                    }),
                    Err(_) => return false,
                }
            } else {
                None
            };
            let password =
                new_password.or_else(|| existing.as_ref().and_then(RememberedSession::password));
            let refresh = tokens
                .refresh
                .as_deref()
                .filter(|refresh| *refresh != tokens.access)
                .unwrap_or_default();
            RememberedSession::with_password(
                identity.account.clone(),
                self.0.device_id.clone(),
                refresh.into(),
                password.map(str::to_owned),
            )
            .and_then(|entry| store.save(&entry))
            .is_ok()
        });
        if !saved {
            // Do not keep reintroducing an opted-in token after the vault failed.
            // Auth remains usable for this run; erase any earlier account/rotation.
            current.remember = false;
            let _ = store.clear();
        }
    }

    fn expire_remembered_refresh(&self, current: &Current) {
        let Some(store) = &self.0.remember_store else {
            return;
        };
        if !current.remember {
            return;
        }
        let saved = store.load().ok().flatten();
        let kept_password = saved
            .filter(|entry| {
                current
                    .identity
                    .as_ref()
                    .is_some_and(|identity| identity.account == entry.account)
                    && entry.device_id == self.0.device_id
                    && entry.password().is_some()
            })
            .is_some_and(|mut entry| {
                entry.refresh_token.clear();
                store.save(&entry).is_ok()
            });
        if !kept_password {
            let _ = store.clear();
        }
    }

    pub async fn forget_remembered(&self) -> ApiResult<()> {
        let mut current = self.current();
        if current.restoring {
            current.reset(Phase::SignedOut);
        }
        current.remember = false;
        self.clear_remembered()
    }

    pub async fn logout(&self) -> ApiResult<()> {
        let mut current = self.current();
        // Detach and cancel on first poll. Clear while holding the lock, so an
        // earlier token exchange cannot recreate the vault entry after logout.
        current.reset(Phase::SignedOut);
        self.clear_remembered()
    }

    /// Restore with a refresh token first; only fall back to an opted-in password if it expired.
    /// Never exposes the remembered account or launches protected requests before success.
    pub async fn restore(&self) -> ApiResult<SessionStatus> {
        let (scope, remembered) = {
            let mut current = self.current();
            if !matches!(current.phase, Phase::SignedOut | Phase::Expired) {
                return Err(ApiError::new("busy"));
            }
            let Some(store) = &self.0.remember_store else {
                return Ok(current.status());
            };
            let Some(remembered) = store.load()? else {
                return Ok(current.status());
            };
            if remembered.device_id != self.0.device_id {
                store.clear()?;
                return Ok(current.status());
            }
            let scope = self.new_scope()?;
            current.reset(Phase::SigningIn);
            current.scope = Some(scope.clone());
            current.restoring = true;
            (scope, remembered)
        };
        // The generation owns this exchange even if the caller abandons it after
        // dispatch; publishing the new rotation cannot depend on a UI callback.
        let session = self.clone();
        tokio::spawn(async move { session.complete_restore(scope, remembered).await })
            .await
            .map_err(|_| ApiError::new("auth-unavailable"))?
    }

    async fn complete_restore(
        &self,
        scope: Arc<Scope>,
        remembered: RememberedSession,
    ) -> ApiResult<SessionStatus> {
        let _guard = LoginGuard {
            session: self,
            scope: scope.clone(),
        };
        let refresh =
            (!remembered.refresh_token.is_empty()).then_some(remembered.refresh_token.as_str());
        let mut result = match refresh {
            Some(token) => self.refresh_wire(&scope, Some(token)).await,
            None => Err(ApiError::new("expired")),
        };
        if result.as_ref().is_err_and(|error| error.code == "expired")
            && let Some(password) = remembered.password()
        {
            result = self.login_wire(&scope, &remembered.account, password).await;
        }
        let mut current = self.current();
        current.require(&scope)?;
        match result {
            Ok(tokens) => {
                current.identity = Some(Self::identity(&remembered.account));
                current.remember = true;
                current.restoring = false;
                self.persist_rotation(&mut current, &tokens, remembered.password());
                current.tokens = Some(Arc::new(tokens));
                current.phase = Phase::Active;
                Ok(current.status())
            }
            Err(error) if matches!(error.code, "expired" | "login-rejected") => {
                current.reset(Phase::Expired);
                self.clear_remembered()?;
                Err(error)
            }
            Err(error) if error.code == "permission" => Err(error),
            Err(_) => Err(ApiError::new("auth-unavailable")),
        }
    }

    async fn wire(
        &self,
        scope: &Arc<Scope>,
        req: WireRequest,
        protected: Option<(&Arc<Tokens>, &mut bool, &(dyn Fn() -> ApiResult<()> + Sync))>,
    ) -> ApiResult<WireResponse> {
        let mut cancelled = scope.cancelled.subscribe();
        let send = async {
            {
                let current = self.current();
                current.require(scope)?;
                if let Some((token, dispatched, check)) = protected {
                    // Linearize dispatch against logout and a concurrent token rejection.
                    if current.rejected
                        || current.flight.is_some()
                        || !current
                            .tokens
                            .as_ref()
                            .is_some_and(|known| Arc::ptr_eq(known, token))
                    {
                        return Err(ApiError::new("stale-auth"));
                    }
                    check()?;
                    *dispatched = true;
                }
            }
            scope.transport.send(req).await
        };
        let response = tokio::select! {
            biased;
            _ = cancelled.wait_for(|gone| *gone) => Err(ApiError::new("cancelled")),
            result = timeout(TIMEOUT, send) => result.unwrap_or_else(|_| Err(ApiError::new("timeout"))),
        };
        self.current().require(scope)?;
        response
    }

    async fn send_protected(
        &self,
        scope: &Arc<Scope>,
        input: &Prepared,
        mut token: Arc<Tokens>,
        dispatched: &mut bool,
        check: &(dyn Fn() -> ApiResult<()> + Sync),
    ) -> ApiResult<(WireResponse, Arc<Tokens>)> {
        loop {
            let response = self
                .wire(
                    scope,
                    input.wire(&token.access),
                    Some((&token, &mut *dispatched, check)),
                )
                .await;
            match response {
                Err(error) if error.code == "stale-auth" && !*dispatched => {
                    // No request was sent. Wait for any new auth flight and recheck at dispatch.
                    token = self.ensure_fresh(scope, false).await?;
                }
                result => return result.map(|wire| (wire, token)),
            }
        }
    }

    pub async fn login(&self, username: &str, password: &str) -> ApiResult<SessionStatus> {
        self.login_with_remember(username, password, false).await
    }

    pub async fn login_with_remember(
        &self,
        username: &str,
        password: &str,
        remember: bool,
    ) -> ApiResult<SessionStatus> {
        let account = username.trim();
        if !valid_account(account) || !valid_password(password) {
            return Err(ApiError::new("invalid-input"));
        }
        let scope = {
            let mut current = self.current();
            if !matches!(current.phase, Phase::SignedOut | Phase::Expired) {
                return Err(ApiError::new("busy"));
            }
            if !remember {
                self.clear_remembered()?;
            }
            let scope = self.new_scope()?;
            current.reset(Phase::SigningIn);
            current.scope = Some(scope.clone());
            current.remember = remember && self.0.remember_store.is_some();
            scope
        };
        let _guard = LoginGuard {
            session: self,
            scope: scope.clone(),
        };
        let tokens = self.login_wire(&scope, account, password).await?;
        let mut current = self.current();
        current.require(&scope)?;
        current.identity = Some(Self::identity(account));
        self.persist_rotation(&mut current, &tokens, Some(password));
        current.tokens = Some(Arc::new(tokens));
        current.phase = Phase::Active;
        Ok(current.status())
    }

    async fn login_wire(
        &self,
        scope: &Arc<Scope>,
        account: &str,
        password: &str,
    ) -> ApiResult<Tokens> {
        for (index, path) in LOGIN_PATHS.into_iter().enumerate() {
            let mut body = json!({
                "userNameOrEmailAddress": account,
                "password": password,
                "rememberClient": true
            });
            if index == 0 {
                body["deviceId"] = json!(&self.0.device_id);
            }
            let req = WireRequest {
                url: endpoint_url(path)?,
                body: Some(json_body(&body)?),
                accept: if index == 0 { READ_ACCEPT } else { AUTH_JSON },
                bearer: None,
                max_response: MAX_AUTH_RESPONSE,
            };
            drop(body);
            let response = self.wire(scope, req, None).await?;
            match response.status {
                404 | 405 | 501 => continue,
                400 | 401 | 403 | 422 => return Err(ApiError::new("login-rejected")),
                200..=299 => (),
                _ => return Err(ApiError::new("http")),
            }
            return parse_tokens(&decode(&response, MAX_AUTH_RESPONSE)?, (self.0.now)(), None);
        }
        Err(ApiError::new("http"))
    }

    fn start_refresh(
        &self,
        current: &mut Current,
        scope: &Arc<Scope>,
        token: Arc<Tokens>,
    ) -> ApiResult<Renewal> {
        if let Some(backoff) = &current.refresh_backoff
            && (self.0.monotonic)() < backoff.until
        {
            return Err(backoff.error.clone());
        }
        let flight = Arc::new(RefreshFlight {
            outcome: watch::channel(None).0,
        });
        current.flight = Some(flight.clone());
        let worker_flight = flight.clone();
        let session = self.clone();
        let scope = scope.clone();
        // An individual caller may be dropped. The generation owns the flight until it completes or is cancelled.
        tokio::spawn(async move {
            let result = session.refresh_wire(&scope, token.refresh.as_deref()).await;
            let mut current = session.current();
            let outcome = if !current.matches(&scope) {
                Err(ApiError::new("cancelled"))
            } else {
                current.flight = None;
                match result {
                    Ok(tokens) => {
                        session.persist_rotation(&mut current, &tokens, None);
                        let tokens = Arc::new(tokens);
                        current.tokens = Some(tokens.clone());
                        current.rejected = false;
                        current.refresh_backoff = None;
                        Ok(tokens)
                    }
                    Err(error) if error.code == "expired" => {
                        session.expire_remembered_refresh(&current);
                        current.reset(Phase::Expired);
                        Err(error)
                    }
                    Err(error) => {
                        let error = if error.code == "permission" {
                            error
                        } else {
                            ApiError::new("auth-unavailable")
                        };
                        let delay = current
                            .refresh_backoff
                            .as_ref()
                            .map_or(REFRESH_RETRY_MIN_SECONDS, |backoff| {
                                (backoff.delay * 2.0).min(REFRESH_RETRY_MAX_SECONDS)
                            });
                        current.refresh_backoff = Some(RefreshBackoff {
                            error: error.clone(),
                            until: (session.0.monotonic)() + delay,
                            delay,
                        });
                        Err(error)
                    }
                }
            };
            worker_flight.outcome.send_replace(Some(outcome));
        });
        Ok(Renewal::Pending(flight))
    }

    async fn refresh_wire(
        &self,
        scope: &Arc<Scope>,
        previous_refresh: Option<&str>,
    ) -> ApiResult<Tokens> {
        let mut url = endpoint_url(REFRESH_PATH)?;
        let (accept, body) = if let Some(refresh) = previous_refresh {
            url.set_query(Some(&refresh_query(refresh)));
            if url.query().is_some_and(|query| query.len() + 1 > MAX_QUERY) {
                return Err(ApiError::new("size"));
            }
            (AUTH_JSON, None)
        } else {
            (
                READ_ACCEPT,
                Some(json_body(&json!({ "deviceId": &self.0.device_id }))?),
            )
        };
        let response = self
            .wire(
                scope,
                WireRequest {
                    url,
                    body,
                    accept,
                    bearer: None,
                    max_response: MAX_AUTH_RESPONSE,
                },
                None,
            )
            .await?;
        match response.status {
            400 | 401 => Err(ApiError::new("expired")),
            403 => Err(ApiError::new("permission")),
            200..=299 => parse_tokens(
                &decode(&response, MAX_AUTH_RESPONSE)?,
                (self.0.now)(),
                previous_refresh,
            ),
            _ => Err(ApiError::new("auth-unavailable")),
        }
    }

    async fn resolve(&self, scope: &Arc<Scope>, renewal: Renewal) -> ApiResult<Arc<Tokens>> {
        let outcome = match renewal {
            Renewal::Available(token) => Ok(token),
            Renewal::Pending(flight) => {
                let mut receiver = flight.outcome.subscribe();
                let outcome = receiver
                    .wait_for(Option::is_some)
                    .await
                    .map_err(|_| ApiError::new("cancelled"))?;
                outcome
                    .as_ref()
                    .cloned()
                    .ok_or_else(|| ApiError::new("cancelled"))?
            }
        };
        if !outcome.as_ref().is_err_and(|error| error.code == "expired") {
            self.current().require(scope)?;
        }
        outcome
    }

    async fn ensure_fresh(&self, scope: &Arc<Scope>, proactive: bool) -> ApiResult<Arc<Tokens>> {
        let renewal = {
            let mut current = self.current();
            current.require(scope)?;
            if let Some(flight) = &current.flight {
                Renewal::Pending(flight.clone())
            } else {
                let token = current
                    .tokens
                    .clone()
                    .ok_or_else(|| ApiError::new("expired"))?;
                if current.rejected
                    || (proactive
                        && token
                            .refresh_at
                            .is_some_and(|refresh_at| (self.0.now)() >= refresh_at))
                {
                    self.start_refresh(&mut current, scope, token)?
                } else {
                    Renewal::Available(token)
                }
            }
        };
        self.resolve(scope, renewal).await
    }

    async fn rejected(&self, scope: &Arc<Scope>, used: &Arc<Tokens>) -> ApiResult<Arc<Tokens>> {
        let renewal = {
            let mut current = self.current();
            current.require(scope)?;
            let token = current
                .tokens
                .clone()
                .ok_or_else(|| ApiError::new("expired"))?;
            if Arc::ptr_eq(&token, used) {
                current.rejected = true;
            }
            if let Some(flight) = &current.flight {
                Renewal::Pending(flight.clone())
            } else if current.rejected {
                self.start_refresh(&mut current, scope, token)?
            } else {
                Renewal::Available(token)
            }
        };
        self.resolve(scope, renewal).await
    }

    /// Periodic maintenance. A missing expiry does not schedule renewal unless a request
    /// already proved that the current bearer was rejected. All entry points share one flight.
    pub async fn tick(&self) -> ApiResult<()> {
        let scope = {
            let current = self.current();
            if current.phase != Phase::Active {
                return Ok(());
            }
            current
                .scope
                .clone()
                .ok_or_else(|| ApiError::new("expired"))?
        };
        self.ensure_fresh(&scope, true).await.map(|_| ())
    }

    pub async fn focus(&self) -> ApiResult<()> {
        self.tick().await
    }

    pub async fn request(&self, spec: RequestSpec) -> ApiResult<Value> {
        self.request_guarded(spec, &|| Ok(())).await
    }

    pub(crate) async fn request_guarded(
        &self,
        spec: RequestSpec,
        check: &(dyn Fn() -> ApiResult<()> + Sync),
    ) -> ApiResult<Value> {
        check()?;
        // Capture the initiating account before potentially expensive payload serialization.
        let scope = {
            let current = self.current();
            match current.phase {
                Phase::Active => current
                    .scope
                    .clone()
                    .ok_or_else(|| ApiError::new("expired")),
                Phase::Expired => Err(ApiError::new("expired")),
                Phase::SignedOut => Err(ApiError::new("signed-out")),
                Phase::SigningIn => Err(ApiError::new("busy")),
            }
        };
        let input = prepare(spec)?;
        let scope = scope?;
        let write = input.kind == RequestKind::Write;
        let token = self.ensure_fresh(&scope, true).await?;
        let mut dispatched = false;
        let result = async {
            let (mut response, mut token) = self
                .send_protected(&scope, &input, token, &mut dispatched, check)
                .await?;
            if response.status == 401 {
                let refreshed = self.rejected(&scope, &token).await;
                if write {
                    return Err(ApiError::new("write-unknown"));
                }
                let mut read_replayed = false;
                (response, token) = self
                    .send_protected(&scope, &input, refreshed?, &mut read_replayed, check)
                    .await?;
                if response.status == 401 {
                    let mut current = self.current();
                    current.require(&scope)?;
                    if current
                        .tokens
                        .as_ref()
                        .is_some_and(|active| Arc::ptr_eq(active, &token))
                    {
                        self.expire_remembered_refresh(&current);
                        current.reset(Phase::Expired);
                    }
                    return Err(ApiError::new("expired"));
                }
            }
            match response.status {
                403 => Err(ApiError::new("permission")),
                200..=299 => {
                    let value = decode(&response, MAX_RESPONSE)?;
                    reject_credentials(&value, &token.access, token.refresh.as_deref())?;
                    self.current().require(&scope)?;
                    Ok(value)
                }
                400..=499 if response.status != 408 => Err(ApiError::new("http")),
                _ if write => Err(ApiError::new("write-unknown")),
                _ => Err(ApiError::new("http")),
            }
        }
        .await;
        result.map_err(|error| {
            if write && dispatched && !matches!(error.code, "permission" | "http" | "write-unknown")
            {
                ApiError::new("write-unknown")
            } else {
                error
            }
        })
    }
}

#[async_trait]
impl Medinet for Session {
    async fn request(&self, spec: RequestSpec) -> ApiResult<Value> {
        Session::request(self, spec).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        collections::{BTreeMap, VecDeque},
        sync::atomic::{AtomicU64, AtomicUsize, Ordering::SeqCst},
    };
    use tokio::sync::oneshot;

    const NOW: u64 = 1_900_000_000;
    const PASSWORD: &str = "synthetic-test-password";
    const FIRST: &str = "synthetic-first-bearer";
    const NEXT: &str = "synthetic-next-bearer";
    const REFRESH: &str = "synthetic-refresh+/=?&";
    const ROTATED: &str = "synthetic-rotated-refresh";
    const REPORT: &str = "/api/services/app/DRViewer/PostDataWithDataOutput";
    const UPDATE: &str = "/api/services/app/FormViewer/FormToDataBaseUpdate";

    enum Reply {
        Now(ApiResult<WireResponse>),
        Later(oneshot::Receiver<WireResponse>),
    }

    struct Mock {
        calls: Mutex<Vec<WireRequest>>,
        replies: Mutex<VecDeque<Reply>>,
        called: watch::Sender<usize>,
        factories: AtomicUsize,
    }

    impl Mock {
        async fn reached(&self, count: usize) {
            let mut calls = self.called.subscribe();
            timeout(
                std::time::Duration::from_secs(2),
                calls.wait_for(|actual| *actual >= count),
            )
            .await
            .expect("mock transport not called")
            .expect("transport observer closed");
        }

        fn paths(&self) -> Vec<String> {
            self.calls
                .lock()
                .unwrap()
                .iter()
                .map(|req| req.url.path().into())
                .collect()
        }
    }

    #[async_trait]
    impl Transport for Mock {
        async fn send(&self, req: WireRequest) -> ApiResult<WireResponse> {
            assert_eq!(req.url.origin().ascii_serialization(), ORIGIN);
            let next = {
                let mut calls = self.calls.lock().unwrap();
                calls.push(req);
                let next = self
                    .replies
                    .lock()
                    .unwrap()
                    .pop_front()
                    .expect("unexpected mock request");
                self.called.send_replace(calls.len());
                next
            };
            match next {
                Reply::Now(reply) => reply,
                Reply::Later(reply) => reply.await.map_err(|_| ApiError::new("network")),
            }
        }
    }

    fn fixture(replies: Vec<Reply>) -> (Session, Arc<Mock>, Arc<AtomicU64>) {
        remembered_fixture(replies, None)
    }

    fn remembered_fixture(
        replies: Vec<Reply>,
        store: Option<Arc<dyn RememberStore>>,
    ) -> (Session, Arc<Mock>, Arc<AtomicU64>) {
        let mock = Arc::new(Mock {
            calls: Mutex::default(),
            replies: Mutex::new(replies.into()),
            called: watch::channel(0).0,
            factories: AtomicUsize::new(0),
        });
        let time = Arc::new(AtomicU64::new(NOW));
        let factory = mock.clone();
        let clock = time.clone();
        let monotonic = time.clone();
        let session = Session::from_parts(
            "synthetic-device".into(),
            Box::new(move || {
                factory.factories.fetch_add(1, SeqCst);
                Ok(factory.clone())
            }),
            Box::new(move || clock.load(SeqCst) as f64),
            Box::new(move || monotonic.load(SeqCst) as f64),
            store,
        )
        .unwrap();
        (session, mock, time)
    }

    #[derive(Default)]
    struct Vault {
        entry: Mutex<Option<RememberedSession>>,
        writes: AtomicUsize,
        fail_save: std::sync::atomic::AtomicBool,
    }

    impl Vault {
        fn seed(&self, device: &str) {
            *self.entry.lock().unwrap() = Some(
                RememberedSession::new("Operator".into(), device.into(), REFRESH.into()).unwrap(),
            );
        }

        fn token(&self) -> Option<String> {
            self.entry
                .lock()
                .unwrap()
                .as_ref()
                .map(|entry| entry.refresh_token().to_owned())
        }
    }

    impl RememberStore for Vault {
        fn load(&self) -> ApiResult<Option<RememberedSession>> {
            self.entry
                .lock()
                .unwrap()
                .as_ref()
                .map(|entry| {
                    RememberedSession::with_password(
                        entry.account().to_owned(),
                        entry.device_id().to_owned(),
                        entry.refresh_token().to_owned(),
                        entry.password().map(str::to_owned),
                    )
                })
                .transpose()
        }

        fn save(&self, entry: &RememberedSession) -> ApiResult<()> {
            self.writes.fetch_add(1, SeqCst);
            if self.fail_save.load(SeqCst) {
                return Err(ApiError::new("file"));
            }
            *self.entry.lock().unwrap() = Some(RememberedSession::with_password(
                entry.account().to_owned(),
                entry.device_id().to_owned(),
                entry.refresh_token().to_owned(),
                entry.password().map(str::to_owned),
            )?);
            Ok(())
        }

        fn clear(&self) -> ApiResult<()> {
            *self.entry.lock().unwrap() = None;
            Ok(())
        }
    }

    fn response(status: u16, body: Value) -> WireResponse {
        WireResponse {
            status,
            body: serde_json::to_vec(&body).unwrap(),
        }
    }

    fn ok(body: Value) -> Reply {
        Reply::Now(Ok(response(200, body)))
    }

    fn status(code: u16) -> Reply {
        Reply::Now(Ok(response(code, json!({ "upstream-password": PASSWORD }))))
    }

    fn auth(access: &str, refresh: Option<&str>) -> Value {
        json!({ "result": { "accessToken": access, "refreshToken": refresh } })
    }

    fn jwt(hint: &str, exp: u64) -> String {
        format!(
            "{hint}.{}.fixture",
            URL_SAFE_NO_PAD.encode(format!("{{\"exp\":{exp}}}"))
        )
    }

    fn spec(kind: RequestKind) -> RequestSpec {
        RequestSpec {
            kind,
            path: match kind {
                RequestKind::Read => REPORT.into(),
                RequestKind::Write => UPDATE.into(),
            },
            query: BTreeMap::new(),
            body: json!({ "Id": 10 }),
        }
    }

    #[tokio::test]
    async fn opted_in_session_restores_with_refresh_only_on_a_fresh_generation() {
        let vault = Arc::new(Vault::default());
        let (day, first, clock) = remembered_fixture(
            vec![
                ok(auth(&jwt(FIRST, NOW + 120), Some(REFRESH))),
                ok(auth(NEXT, Some(ROTATED))),
            ],
            Some(vault.clone()),
        );
        let status = day
            .login_with_remember(" Operator ", PASSWORD, true)
            .await
            .unwrap();
        let entry = vault.load().unwrap().unwrap();
        assert_eq!(
            (entry.account(), entry.device_id(), entry.refresh_token()),
            ("Operator", "synthetic-device", REFRESH)
        );
        clock.store(NOW + 61, SeqCst);
        day.tick().await.unwrap();
        assert_eq!(vault.token().as_deref(), Some(ROTATED));
        assert_eq!(first.factories.load(SeqCst), 1);
        drop(day);
        assert_eq!(vault.token().as_deref(), Some(ROTATED));

        let (fresh, reply) = oneshot::channel();
        let (next_day, next, _) = remembered_fixture(
            vec![Reply::Later(reply), ok(json!({"result":"available"}))],
            Some(vault.clone()),
        );
        let restoring = tokio::spawn({
            let session = next_day.clone();
            async move { session.restore().await }
        });
        next.reached(1).await;
        assert_eq!(next_day.status().state, "signing-in");
        assert!(next_day.status().account.is_none());
        error(next_day.request(spec(RequestKind::Read)).await, "busy");
        {
            let req = &next.calls.lock().unwrap()[0];
            assert_eq!(req.url.path(), REFRESH_PATH);
            assert_eq!(
                req.url.query(),
                Some("refreshToken=synthetic-rotated-refresh")
            );
            assert_eq!(req.accept, AUTH_JSON);
            assert!(req.body.is_none() && req.bearer.is_none());
        }
        fresh
            .send(response(200, auth(FIRST, None)))
            .ok()
            .expect("restore still awaiting exchange");
        let restored = restoring.await.unwrap().unwrap();
        assert_eq!(restored.account, status.account);
        assert_eq!(restored.key, status.key);
        assert_eq!(restored.state, "active");
        assert_eq!(
            next_day.request(spec(RequestKind::Read)).await.unwrap(),
            json!({"result":"available"})
        );
        assert_eq!(next.calls.lock().unwrap()[1].bearer.as_deref(), Some(FIRST));
        assert_eq!(next.factories.load(SeqCst), 1);
        assert_eq!(vault.token().as_deref(), Some(ROTATED));
        next_day.logout().await.unwrap();
        assert!(vault.token().is_none());
    }

    #[tokio::test]
    async fn restore_clear_is_definitive_only_and_device_mismatch_never_dispatches() {
        let vault = Arc::new(Vault::default());
        vault.seed("synthetic-device");
        let (session, mock, _) = remembered_fixture(
            vec![status(503), status(403), status(401)],
            Some(vault.clone()),
        );
        error(session.restore().await, "auth-unavailable");
        assert_eq!(session.status().state, "signed-out");
        assert_eq!(vault.token().as_deref(), Some(REFRESH));
        error(session.restore().await, "permission");
        assert_eq!(vault.token().as_deref(), Some(REFRESH));
        error(session.restore().await, "expired");
        assert_eq!(session.status().state, "expired");
        assert!(vault.token().is_none());
        vault.seed("different-device");
        assert_ne!(session.restore().await.unwrap().state, "active");
        assert!(vault.token().is_none());
        assert_eq!(mock.calls.lock().unwrap().len(), 3);
        assert_eq!(mock.factories.load(SeqCst), 3);
    }

    #[tokio::test]
    async fn logout_and_opt_out_cannot_be_resurrected_by_a_late_response() {
        let vault = Arc::new(Vault::default());
        vault.seed("synthetic-device");
        let (late_restore, pending_restore) = oneshot::channel();
        let (late_refresh, pending_refresh) = oneshot::channel();
        let (session, mock, clock) = remembered_fixture(
            vec![
                Reply::Later(pending_restore),
                ok(auth(&jwt(FIRST, NOW + 120), Some(REFRESH))),
                Reply::Later(pending_refresh),
            ],
            Some(vault.clone()),
        );
        let restore = tokio::spawn({
            let session = session.clone();
            async move { session.restore().await }
        });
        mock.reached(1).await;
        session.logout().await.unwrap();
        let _ = late_restore.send(response(200, auth(FIRST, Some(ROTATED))));
        error(restore.await.unwrap(), "cancelled");
        assert_eq!(session.status().state, "signed-out");
        assert!(vault.token().is_none());
        session
            .login_with_remember("Operator", PASSWORD, true)
            .await
            .unwrap();
        clock.store(NOW + 61, SeqCst);
        let refresh = tokio::spawn({
            let session = session.clone();
            async move { session.tick().await }
        });
        mock.reached(3).await;
        session.forget_remembered().await.unwrap();
        let _ = late_refresh.send(response(200, auth(NEXT, Some(ROTATED))));
        refresh.await.unwrap().unwrap();
        assert_eq!(session.status().state, "active");
        assert!(vault.token().is_none());
        assert_eq!(vault.writes.load(SeqCst), 1);
    }

    #[tokio::test]
    async fn opted_in_password_restores_after_expiry_and_never_retries_rejected_credentials() {
        let vault = Arc::new(Vault::default());
        let (initial, _, _) =
            remembered_fixture(vec![ok(auth(FIRST, Some(REFRESH)))], Some(vault.clone()));
        initial
            .login_with_remember("Operator", PASSWORD, true)
            .await
            .unwrap();
        let (offline, transport, _) = remembered_fixture(vec![status(503)], Some(vault.clone()));
        error(offline.restore().await, "auth-unavailable");
        assert_eq!(transport.paths(), [REFRESH_PATH]);
        let (app, transport, _) = remembered_fixture(
            vec![status(400), ok(auth(NEXT, Some(ROTATED)))],
            Some(vault.clone()),
        );
        let restored = app.restore().await.unwrap();
        assert_eq!(restored.state, "active");
        assert!(!serde_json::to_string(&restored).unwrap().contains(PASSWORD));
        assert_eq!(transport.paths(), [REFRESH_PATH, LOGIN_PATHS[0]]);
        assert_eq!(vault.token().as_deref(), Some(ROTATED));
        let (changed, transport, _) =
            remembered_fixture(vec![status(400), status(401)], Some(vault.clone()));
        error(changed.restore().await, "login-rejected");
        assert!(vault.load().unwrap().is_none());
        assert_ne!(changed.restore().await.unwrap().state, "active");
        assert_eq!(transport.paths(), [REFRESH_PATH, LOGIN_PATHS[0]]);
    }

    #[tokio::test]
    async fn logout_during_password_fallback_cannot_restore_credentials() {
        let vault = Arc::new(Vault::default());
        vault
            .save(
                &RememberedSession::with_password(
                    "Operator".into(),
                    "synthetic-device".into(),
                    REFRESH.into(),
                    Some(PASSWORD.into()),
                )
                .unwrap(),
            )
            .unwrap();
        let (reply, pending) = tokio::sync::oneshot::channel();
        let (app, transport, _) = remembered_fixture(
            vec![status(400), Reply::Later(pending)],
            Some(vault.clone()),
        );
        let restore = tokio::spawn({
            let app = app.clone();
            async move { app.restore().await }
        });
        transport.reached(2).await;
        app.logout().await.unwrap();
        let _ = reply.send(response(200, auth(NEXT, Some(ROTATED))));
        error(restore.await.unwrap(), "cancelled");
        assert_eq!(app.status().state, "signed-out");
        assert!(vault.load().unwrap().is_none());
    }

    #[tokio::test]
    async fn password_only_restores_on_restart_and_logout_erases_it() {
        let vault = Arc::new(Vault::default());
        let (initial, _, _) = remembered_fixture(vec![ok(auth(FIRST, None))], Some(vault.clone()));
        initial
            .login_with_remember("Operator", PASSWORD, true)
            .await
            .unwrap();
        assert_eq!(vault.token().as_deref(), Some(""));
        let (app, transport, _) =
            remembered_fixture(vec![ok(auth(NEXT, None))], Some(vault.clone()));
        assert_eq!(app.restore().await.unwrap().state, "active");
        assert_eq!(transport.paths(), [LOGIN_PATHS[0]]);
        app.logout().await.unwrap();
        assert!(vault.load().unwrap().is_none());
    }

    #[tokio::test]
    async fn active_refresh_rejection_drops_token_but_keeps_opted_in_password() {
        let vault = Arc::new(Vault::default());
        let (session, _, clock) = remembered_fixture(
            vec![
                ok(auth(&jwt(FIRST, NOW + 120), Some(REFRESH))),
                status(503),
                status(400),
            ],
            Some(vault.clone()),
        );
        session
            .login_with_remember("Operator", PASSWORD, true)
            .await
            .unwrap();
        clock.store(NOW + 61, SeqCst);
        error(session.tick().await, "auth-unavailable");
        assert_eq!(vault.token().as_deref(), Some(REFRESH));
        clock.store(NOW + 122, SeqCst);
        error(session.tick().await, "expired");
        assert_eq!(session.status().state, "expired");
        assert_eq!(vault.token().as_deref(), Some(""));
        assert!(
            vault
                .load()
                .unwrap()
                .unwrap()
                .password()
                .is_some_and(|pass| pass == PASSWORD)
        );
    }

    #[tokio::test]
    async fn compatibility_login_is_opt_out_and_vault_write_failure_clears_old_entry() {
        let vault = Arc::new(Vault::default());
        vault.seed("synthetic-device");
        let (session, _, _) =
            remembered_fixture(vec![ok(auth(FIRST, Some(ROTATED)))], Some(vault.clone()));
        assert_eq!(
            session.login("Operator", PASSWORD).await.unwrap().state,
            "active"
        );
        assert!(vault.token().is_none());
        assert_eq!(vault.writes.load(SeqCst), 0);
        session.logout().await.unwrap();
        vault.seed("synthetic-device");
        vault.fail_save.store(true, SeqCst);
        let (session, _, _) =
            remembered_fixture(vec![ok(auth(FIRST, Some(ROTATED)))], Some(vault.clone()));
        assert_eq!(
            session
                .login_with_remember("Different", PASSWORD, true)
                .await
                .unwrap()
                .state,
            "active"
        );
        assert!(vault.token().is_none());
        assert_eq!(vault.writes.load(SeqCst), 1);
    }

    async fn login(session: &Session) -> SessionStatus {
        let status = session.login("Operator", PASSWORD).await.unwrap();
        assert_eq!(status.state, "active");
        assert_eq!(status.account.as_deref(), Some("Operator"));
        assert_eq!(status.key.as_ref().unwrap().len(), 64);
        let mut expected = json!({"state":"active", "account":"Operator"});
        if let Some(expires_at) = status.expires_at {
            expected["expiresAt"] = json!(expires_at);
        }
        assert_eq!(serde_json::to_value(&status).unwrap(), expected);
        status
    }

    fn error<T>(result: ApiResult<T>, code: &str) {
        match result {
            Err(error) => {
                assert_eq!(error.code, code);
                let public = serde_json::to_string(&error).unwrap();
                for secret in [
                    FIRST,
                    NEXT,
                    REFRESH,
                    ROTATED,
                    PASSWORD,
                    ORIGIN,
                    "upstream-password",
                ] {
                    assert!(!public.contains(secret));
                }
            }
            Ok(_) => panic!("expected {code}"),
        }
    }

    #[tokio::test]
    async fn exact_login_fallback_and_safe_status() {
        let (session, mock, _) = fixture(vec![status(404), status(405), ok(auth(FIRST, None))]);
        login(&session).await;
        assert_eq!(mock.paths(), LOGIN_PATHS);
        let calls = mock.calls.lock().unwrap();
        assert!(calls.iter().all(|call| call.bearer.is_none()));
        assert_eq!(calls[0].accept, READ_ACCEPT);
        assert_eq!(calls[1].accept, AUTH_JSON);
        assert_eq!(
            serde_json::from_slice::<Value>(calls[0].body.as_ref().unwrap()).unwrap(),
            json!({
                "userNameOrEmailAddress":"Operator","password":PASSWORD,"rememberClient":true,"deviceId":"synthetic-device"
            })
        );
        assert_eq!(
            serde_json::from_slice::<Value>(calls[2].body.as_ref().unwrap()).unwrap(),
            json!({
                "userNameOrEmailAddress":"Operator","password":PASSWORD,"rememberClient":true
            })
        );
    }

    #[tokio::test]
    async fn credential_rejections_and_malformed_auth_never_try_another_path() {
        let (session, mock, _) = fixture(vec![
            status(401),
            ok(auth("bad\r\nheader", None)),
            ok(json!({"success":false,"result":{"accessToken":FIRST}})),
        ]);
        error(session.login("Operator", PASSWORD).await, "login-rejected");
        error(
            session.login("Operator", PASSWORD).await,
            "invalid-response",
        );
        error(
            session.login("Operator", PASSWORD).await,
            "invalid-response",
        );
        assert_eq!(session.status().state, "signed-out");
        assert_eq!(mock.paths(), [LOGIN_PATHS[0]; 3]);
    }

    #[tokio::test]
    async fn focus_at_sixty_seconds_joins_request_and_rotates_both_tokens() {
        let first = jwt("first", NOW + 120);
        let second = jwt("next", NOW + 180);
        let (release, flight) = oneshot::channel();
        let (session, mock, time) = fixture(vec![
            ok(auth(&first, Some(REFRESH))),
            Reply::Later(flight),
            ok(json!({"result": [10]})),
            ok(auth(NEXT, None)),
        ]);
        let active = login(&session).await;
        assert_eq!(active.expires_at, Some((NOW + 120) * 1000));
        time.store(NOW + 59, SeqCst);
        session.focus().await.unwrap();
        assert_eq!(mock.paths(), [LOGIN_PATHS[0]]);
        time.store(NOW + 60, SeqCst);
        let focus = tokio::spawn({
            let session = session.clone();
            async move { session.focus().await }
        });
        mock.reached(2).await;
        assert_eq!(session.status().state, "refreshing");
        let request = tokio::spawn({
            let session = session.clone();
            async move { session.request(spec(RequestKind::Read)).await }
        });
        release
            .send(response(200, auth(&second, Some(ROTATED))))
            .map_err(|_| "abandoned mock refresh")
            .unwrap();
        focus.await.unwrap().unwrap();
        assert_eq!(request.await.unwrap().unwrap(), json!({"result":[10]}));
        assert_eq!(session.status().expires_at, Some((NOW + 180) * 1000));
        time.store(NOW + 120, SeqCst);
        session.focus().await.unwrap();
        assert_eq!(
            session.status(),
            SessionStatus {
                expires_at: None,
                ..active
            }
        );
        assert_eq!(
            mock.paths(),
            [LOGIN_PATHS[0], REFRESH_PATH, REPORT, REFRESH_PATH]
        );
        let calls = mock.calls.lock().unwrap();
        assert_eq!(
            calls[1].url.query(),
            Some("refreshToken=synthetic-refresh%2B%2F%3D%3F%26")
        );
        assert!(calls[1].body.is_none() && calls[1].bearer.is_none());
        assert_eq!(calls[2].bearer.as_deref(), Some(second.as_str()));
        assert_eq!(
            calls[3]
                .url
                .query_pairs()
                .find(|(name, _)| name == "refreshToken")
                .unwrap()
                .1,
            ROTATED
        );
    }

    #[tokio::test]
    async fn tick_renews_an_idle_session_and_publishes_only_numeric_expiry_metadata() {
        let (session, mock, time) = fixture(vec![
            ok(auth(&jwt("first", NOW + 120), Some(REFRESH))),
            ok(json!({"result":{"accessToken": NEXT, "expireInSeconds":180}})),
        ]);
        session.tick().await.unwrap();
        assert!(mock.paths().is_empty());
        login(&session).await;
        time.store(NOW + 59, SeqCst);
        session.tick().await.unwrap();
        assert_eq!(mock.paths(), [LOGIN_PATHS[0]]);
        time.store(NOW + 120, SeqCst);
        session.tick().await.unwrap();
        assert_eq!(mock.paths(), [LOGIN_PATHS[0], REFRESH_PATH]);
        assert_eq!(
            serde_json::to_value(session.status()).unwrap(),
            json!({"state":"active","account":"Operator","expiresAt":(NOW + 300) * 1000})
        );
        session.logout().await.unwrap();
        session.tick().await.unwrap();
        assert_eq!(session.status().expires_at, None);
        assert_eq!(mock.paths().len(), 2);
    }

    #[tokio::test]
    async fn tick_leaves_unknown_expiry_alone_and_transient_failures_back_off() {
        let (session, mock, time) = fixture(vec![
            ok(auth(FIRST, None)),
            ok(auth(&jwt("known", NOW + 2_120), None)),
            status(503),
            status(503),
            status(401),
        ]);
        login(&session).await;
        assert_eq!(session.status().expires_at, None);
        time.store(NOW + 1_000, SeqCst);
        session.tick().await.unwrap();
        assert_eq!(mock.paths(), [LOGIN_PATHS[0]]);
        session.logout().await.unwrap();
        time.store(NOW + 2_000, SeqCst);
        login(&session).await;
        time.store(NOW + 2_060, SeqCst);
        error(session.tick().await, "auth-unavailable");
        time.store(NOW + 2_119, SeqCst);
        error(session.tick().await, "auth-unavailable");
        assert_eq!(mock.paths().len(), 3);
        time.store(NOW + 2_120, SeqCst);
        error(session.tick().await, "auth-unavailable");
        time.store(NOW + 2_239, SeqCst);
        error(session.tick().await, "auth-unavailable");
        assert_eq!(mock.paths().len(), 4);
        time.store(NOW + 2_240, SeqCst);
        error(session.tick().await, "expired");
        assert_eq!(session.status().state, "expired");
        assert_eq!(session.status().expires_at, None);
        session.tick().await.unwrap();
        assert_eq!(mock.paths().len(), 5);
    }

    #[tokio::test]
    async fn reactive_read_refresh_uses_device_then_expires_after_second_401() {
        let (session, mock, _) = fixture(vec![
            ok(auth(FIRST, None)),
            status(401),
            ok(auth(NEXT, None)),
            status(401),
        ]);
        login(&session).await;
        error(session.request(spec(RequestKind::Read)).await, "expired");
        error(session.request(spec(RequestKind::Write)).await, "expired");
        assert_eq!(session.status().state, "expired");
        assert_eq!(mock.paths(), [LOGIN_PATHS[0], REPORT, REFRESH_PATH, REPORT]);
        let calls = mock.calls.lock().unwrap();
        assert_eq!(calls[2].url.query(), None);
        assert_eq!(
            serde_json::from_slice::<Value>(calls[2].body.as_ref().unwrap()).unwrap(),
            json!({"deviceId":"synthetic-device"})
        );
        assert_eq!(calls[3].bearer.as_deref(), Some(NEXT));
    }

    #[tokio::test]
    async fn late_read_401_reuses_rotated_token_instead_of_renewing_again() {
        let (release, old) = oneshot::channel();
        let (session, mock, _) = fixture(vec![
            ok(auth(FIRST, Some(REFRESH))),
            Reply::Later(old),
            status(401),
            ok(auth(NEXT, Some(ROTATED))),
            ok(json!([20])),
            ok(json!([10])),
        ]);
        login(&session).await;
        let delayed = tokio::spawn({
            let session = session.clone();
            async move { session.request(spec(RequestKind::Read)).await }
        });
        mock.reached(2).await;
        assert_eq!(
            session.request(spec(RequestKind::Read)).await.unwrap(),
            json!([20])
        );
        release
            .send(response(401, json!({})))
            .map_err(|_| "abandoned mock read")
            .unwrap();
        assert_eq!(delayed.await.unwrap().unwrap(), json!([10]));
        assert_eq!(
            mock.paths(),
            [LOGIN_PATHS[0], REPORT, REPORT, REFRESH_PATH, REPORT, REPORT]
        );
    }

    #[tokio::test]
    async fn preflight_token_rejection_revalidates_before_a_write_dispatches() {
        let (session, mock, _) = fixture(vec![
            ok(auth(FIRST, Some(REFRESH))),
            ok(auth(NEXT, Some(ROTATED))),
            ok(json!({ "success": true })),
        ]);
        login(&session).await;
        let (scope, old_token) = {
            let mut current = session.current();
            current.rejected = true;
            (
                current.scope.clone().unwrap(),
                current.tokens.clone().unwrap(),
            )
        };
        // Simulate a write that took a token snapshot before the unrelated 401 arrived.
        let mut dispatched = false;
        session
            .send_protected(
                &scope,
                &prepare(spec(RequestKind::Write)).unwrap(),
                old_token,
                &mut dispatched,
                &|| Ok(()),
            )
            .await
            .unwrap();
        assert!(dispatched);
        assert_eq!(mock.paths(), [LOGIN_PATHS[0], REFRESH_PATH, UPDATE]);
        assert_eq!(mock.calls.lock().unwrap()[2].bearer.as_deref(), Some(NEXT));
    }

    #[tokio::test]
    async fn permission_is_not_expiry_and_transient_refresh_pauses_dispatch() {
        let (session, mock, time) = fixture(vec![
            ok(auth(FIRST, Some(REFRESH))),
            status(403),
            status(401),
            status(503),
            status(403),
            ok(auth(NEXT, None)),
            ok(json!({"success":true})),
        ]);
        let active = login(&session).await;
        error(session.request(spec(RequestKind::Read)).await, "permission");
        assert_eq!(session.status(), active);
        error(
            session.request(spec(RequestKind::Read)).await,
            "auth-unavailable",
        );
        error(
            session.request(spec(RequestKind::Write)).await,
            "auth-unavailable",
        );
        time.store(NOW + 60, SeqCst);
        error(
            session.request(spec(RequestKind::Write)).await,
            "permission",
        );
        assert_eq!(session.status(), active);
        time.store(NOW + 180, SeqCst);
        assert_eq!(
            session.request(spec(RequestKind::Write)).await.unwrap(),
            json!({"success":true})
        );
        assert_eq!(
            mock.paths(),
            [
                LOGIN_PATHS[0],
                REPORT,
                REPORT,
                REFRESH_PATH,
                REFRESH_PATH,
                REFRESH_PATH,
                UPDATE
            ]
        );
    }

    #[tokio::test]
    async fn writes_never_replay_and_distinguish_definite_http_rejection() {
        let (session, mock, _) = fixture(vec![
            ok(auth(FIRST, Some(REFRESH))),
            status(401),
            ok(auth(NEXT, None)),
            Reply::Now(Err(ApiError::new("timeout"))),
            status(500),
            status(422),
            status(403),
            ok(json!({"accessToken":NEXT})),
        ]);
        login(&session).await;
        for code in [
            "write-unknown",
            "write-unknown",
            "write-unknown",
            "http",
            "permission",
            "write-unknown",
        ] {
            error(session.request(spec(RequestKind::Write)).await, code);
        }
        assert_eq!(
            mock.paths(),
            [
                LOGIN_PATHS[0],
                UPDATE,
                REFRESH_PATH,
                UPDATE,
                UPDATE,
                UPDATE,
                UPDATE,
                UPDATE
            ]
        );
    }

    #[tokio::test]
    async fn logout_cancels_in_flight_login_and_refresh_without_reusing_the_generation() {
        let (stale_login, pending_login) = oneshot::channel();
        let (stale_refresh, pending_refresh) = oneshot::channel();
        let (stale_write, pending_write) = oneshot::channel();
        let (session, mock, time) = fixture(vec![
            Reply::Later(pending_login),
            ok(auth(&jwt("first", NOW + 120), None)),
            Reply::Later(pending_write),
            Reply::Later(pending_refresh),
            ok(auth(NEXT, None)),
        ]);
        let signing = tokio::spawn({
            let session = session.clone();
            async move { session.login("Operator", PASSWORD).await }
        });
        mock.reached(1).await;
        session.logout().await.unwrap();
        assert_eq!(session.status().state, "signed-out");
        error(signing.await.unwrap(), "cancelled");
        assert!(stale_login.send(response(200, auth(FIRST, None))).is_err());
        login(&session).await;
        let write = tokio::spawn({
            let session = session.clone();
            async move { session.request(spec(RequestKind::Write)).await }
        });
        mock.reached(3).await;
        time.store(NOW + 60, SeqCst);
        let refreshing = tokio::spawn({
            let session = session.clone();
            async move { session.focus().await }
        });
        mock.reached(4).await;
        session.logout().await.unwrap();
        let newer = session.login("Other", PASSWORD).await.unwrap();
        error(refreshing.await.unwrap(), "cancelled");
        error(write.await.unwrap(), "write-unknown");
        assert_eq!(session.status(), newer);
        assert!(
            stale_refresh
                .send(response(200, auth(FIRST, None)))
                .is_err()
        );
        assert!(
            stale_write
                .send(response(200, json!({"success":true})))
                .is_err()
        );
        assert_eq!(mock.factories.load(SeqCst), 3);
    }

    #[tokio::test]
    async fn allowlist_and_caps_prevent_dispatch_or_credential_reflection() {
        let (session, mock, _) = fixture(vec![
            ok(auth(FIRST, Some(REFRESH))),
            Reply::Now(Ok(WireResponse {
                status: 200,
                body: vec![b' '; MAX_RESPONSE + 1],
            })),
            ok(json!({"result":{"message":format!("Bearer {FIRST}")}})),
        ]);
        for path in [
            "https://evil.invalid/",
            "/api/TokenAuth/Authenticate",
            "/api/TokenAuth/RefreshToken",
            "/api/services/app/DRViewer/PostDataWithDataOutput?",
        ] {
            let mut invalid = spec(RequestKind::Read);
            invalid.path = path.into();
            error(session.request(invalid).await, "invalid-input");
        }
        let mut invalid = spec(RequestKind::Write);
        invalid.path = REPORT.into();
        error(session.request(invalid).await, "invalid-input");
        let mut invalid = spec(RequestKind::Read);
        invalid.query.insert("SessionSiteId".into(), "999".into());
        error(session.request(invalid).await, "invalid-input");
        let mut invalid = spec(RequestKind::Read);
        invalid.query.insert("UrlPage".into(), "ợ".repeat(2000));
        error(session.request(invalid).await, "size");
        let mut invalid = spec(RequestKind::Read);
        invalid.body = json!("é".repeat(1024 * 1024));
        error(session.request(invalid).await, "size");
        assert!(mock.paths().is_empty());
        login(&session).await;
        error(session.request(spec(RequestKind::Read)).await, "size");
        error(
            session.request(spec(RequestKind::Read)).await,
            "invalid-response",
        );
        assert_eq!(mock.paths(), [LOGIN_PATHS[0], REPORT, REPORT]);
    }
}
