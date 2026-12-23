//! Opt-in desktop relay. No local listener: the desktop only posts to the fixed
//! HTTPS relay. A session owns one worker (open, sequential heartbeats, close).
//! Revocation clears local state under the same lock that guards commands, then
//! wakes the worker to close its own remote session on a best-effort basis.

use std::{
    sync::{Arc, Mutex, Weak},
    time::Duration,
};

use async_trait::async_trait;
use qrcode::{QrCode, render::svg};
use reqwest::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::{sync::oneshot, task::JoinHandle, time::Instant};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::mobile_remote::{DesktopState, RemoteProgress, RemoteSource};

const ORIGIN: &str = "https://remote.maintaindev.id.vn";
const HEARTBEAT: Duration = Duration::from_secs(2);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(4);
const PAIR_TTL: Duration = Duration::from_secs(5 * 60);
const START_TTL: Duration = Duration::from_secs(5 * 60);
const RESPONSE_LIMIT: usize = 512;
const NOT_READY: &str = "Chưa có tác vụ trên máy tính để theo dõi từ điện thoại.";
const REVOKED: &str = "Quyền điều khiển từ điện thoại đã thay đổi. Vui lòng thử lại.";
const OFFLINE: &str = "Không kết nối được dịch vụ điều khiển từ điện thoại. Vui lòng thử lại.";

#[derive(Clone, Copy)]
enum Operation {
    Open,
    Sync,
    Close,
}

impl Operation {
    fn path(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Sync => "sync",
            Self::Close => "close",
        }
    }

    fn status(self) -> StatusCode {
        match self {
            Self::Sync => StatusCode::OK,
            Self::Open | Self::Close => StatusCode::NO_CONTENT,
        }
    }
}

#[async_trait]
trait Transport: Send + Sync {
    // No arbitrary URL or headers enter this interface, including from replies.
    async fn post(
        &self,
        id: &str,
        bearer: &str,
        operation: Operation,
        body: Value,
    ) -> Result<Vec<u8>, ()>;
}

struct Https(reqwest::Client);

impl Https {
    fn new() -> Result<Self, &'static str> {
        reqwest::Client::builder()
            .https_only(true)
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .cookie_store(false)
            .no_gzip()
            .retry(reqwest::retry::never())
            .timeout(REQUEST_TIMEOUT)
            .build()
            .map(Self)
            .map_err(|_| OFFLINE)
    }
}

#[async_trait]
impl Transport for Https {
    async fn post(
        &self,
        id: &str,
        bearer: &str,
        operation: Operation,
        body: Value,
    ) -> Result<Vec<u8>, ()> {
        let mut reply = self
            .0
            .post(format!("{ORIGIN}/api/desktop/{id}/{}", operation.path()))
            .bearer_auth(bearer)
            .json(&body)
            .send()
            .await
            .map_err(|_| ())?;
        if reply.status() != operation.status() {
            return Err(());
        }
        if !matches!(operation, Operation::Sync) {
            return Ok(Vec::new());
        }
        if !reply
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.split(';').next())
            .is_some_and(|mime| mime.trim().eq_ignore_ascii_case("application/json"))
            || reply
                .content_length()
                .is_some_and(|length| length > RESPONSE_LIMIT as u64)
        {
            return Err(());
        }
        let mut body = Vec::new();
        while let Some(chunk) = reply.chunk().await.map_err(|_| ())? {
            if chunk.len() > RESPONSE_LIMIT - body.len() {
                return Err(());
            }
            body.extend_from_slice(&chunk);
        }
        Ok(body)
    }
}

struct Connection {
    transport: Arc<dyn Transport>,
    id: String,
    bearer: Zeroizing<String>,
}

impl Connection {
    async fn post(&self, operation: Operation, body: Value) -> Result<Vec<u8>, &'static str> {
        tokio::time::timeout(
            REQUEST_TIMEOUT,
            self.transport.post(&self.id, &self.bearer, operation, body),
        )
        .await
        .map_err(|_| OFFLINE)?
        .map_err(|_| OFFLINE)
    }
}

struct Review {
    revision: String,
    token: String,
    start_consumed: bool,
}

struct Session {
    // The native source binds the exact scope/account and only weakly holds
    // its controller. The worker in turn holds the desktop state weakly.
    source: Arc<dyn RemoteSource>,
    opened: bool,
    paired: bool,
    qr_svg: Option<String>,
    pair_expires: Instant,
    review: Option<Review>,
    start_until: Option<Instant>,
    attempted_stop: Option<String>,
    // Dropping this sender interrupts an in-flight heartbeat after revocation.
    _cancel: oneshot::Sender<()>,
}

impl Session {
    fn desktop(&self) -> DesktopState {
        if !self.opened {
            return DesktopState::default();
        }
        DesktopState {
            enabled: true,
            qr_svg: self.qr_svg.clone(),
            paired: self.paired,
            start_pending: self.start_until.is_some(),
            ..DesktopState::default()
        }
    }

    fn maintain(&mut self, progress: &RemoteProgress, now: Instant) {
        let revision = (progress.phase == "review" && progress.can_request_start)
            .then_some(progress.revision.as_deref())
            .flatten();
        if self.review.as_ref().map(|review| review.revision.as_str()) != revision {
            self.start_until = None;
            self.review = revision.map(|revision| Review {
                revision: revision.to_owned(),
                token: nonce(),
                start_consumed: false,
            });
        } else if self.start_until.is_some_and(|expires| now >= expires) {
            self.start_until = None;
        }
    }
}

#[derive(Default)]
struct Inner {
    generation: u64,
    session: Option<Session>,
}

type Shared = Mutex<Inner>;

impl Inner {
    fn revoke(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.session = None;
    }

    fn refresh(&mut self, now: Instant) -> Option<RemoteProgress> {
        let session = self.session.as_mut()?;
        if (session.paired || now < session.pair_expires)
            && let Some(progress) = session.source.progress().filter(valid_progress)
        {
            session.maintain(&progress, now);
            return Some(progress);
        }
        self.revoke();
        None
    }

    fn desktop(&self) -> DesktopState {
        self.session
            .as_ref()
            .map_or_else(DesktopState::default, Session::desktop)
    }
}

pub(crate) struct MobileRelay {
    shared: Arc<Shared>,
    // Keep one join handle, even if an enable caller is cancelled while
    // waiting for its predecessor. No replacement opens before its close ends.
    worker: tokio::sync::Mutex<Option<JoinHandle<()>>>,
    transport: Option<Arc<dyn Transport>>,
    heartbeat: Duration,
}

impl Default for MobileRelay {
    fn default() -> Self {
        Self {
            shared: Arc::default(),
            worker: tokio::sync::Mutex::default(),
            transport: None,
            heartbeat: HEARTBEAT,
        }
    }
}

impl MobileRelay {
    pub(crate) async fn enable(
        &self,
        source: Arc<dyn RemoteSource>,
    ) -> Result<DesktopState, &'static str> {
        let requested = self.shared.lock().unwrap().generation;
        let mut worker = self.worker.lock().await;
        let generation = {
            let mut inner = self.shared.lock().unwrap();
            if requested != inner.generation {
                return Err(REVOKED);
            }
            inner.revoke();
            inner.generation
        };
        if let Some(previous) = worker.as_mut() {
            let _ = previous.await;
            *worker = None;
        }

        let connection = Connection {
            transport: match &self.transport {
                Some(transport) => transport.clone(),
                None => Arc::new(Https::new()?),
            },
            id: nonce(),
            bearer: random_secret(),
        };
        let (proof, qr_svg) = pairing(&connection.id, &random_secret())?;
        let (cancel, cancelled) = oneshot::channel();
        let (ready, opened) = oneshot::channel();
        let shared = Arc::downgrade(&self.shared);
        {
            let mut inner = self.shared.lock().unwrap();
            if inner.generation != generation {
                return Err(REVOKED);
            }
            if source.progress().filter(valid_progress).is_none() {
                return Err(NOT_READY);
            }
            inner.session = Some(Session {
                source,
                opened: false,
                paired: false,
                qr_svg: Some(qr_svg),
                pair_expires: Instant::now() + PAIR_TTL,
                review: None,
                start_until: None,
                attempted_stop: None,
                _cancel: cancel,
            });
        }
        let mut opening = Opening(Some((shared.clone(), generation)));
        let heartbeat = self.heartbeat;
        *worker = Some(tokio::spawn(async move {
            run(
                shared, generation, connection, proof, ready, cancelled, heartbeat,
            )
            .await;
        }));
        // Do not hold the worker mutex over open. A subsequent enable can
        // revoke this grant immediately and await its cleanup instead.
        drop(worker);
        opened.await.map_err(|_| OFFLINE)??;
        let mut inner = self.shared.lock().unwrap();
        if inner.generation != generation || inner.refresh(Instant::now()).is_none() {
            return Err(REVOKED);
        }
        opening.0 = None;
        Ok(inner.desktop())
    }

    pub(crate) fn state(&self) -> DesktopState {
        let mut inner = self.shared.lock().unwrap();
        inner.refresh(Instant::now());
        inner.desktop()
    }

    pub(crate) fn disable(&self) -> DesktopState {
        self.shared.lock().unwrap().revoke();
        DesktopState::default()
    }

    pub(crate) fn dismiss_start(&self) -> DesktopState {
        let mut inner = self.shared.lock().unwrap();
        inner.refresh(Instant::now());
        if let Some(session) = &mut inner.session {
            session.start_until = None;
        }
        inner.desktop()
    }
}

impl Drop for MobileRelay {
    fn drop(&mut self) {
        self.disable();
    }
}

// Cancellation of the enable future cannot leave an undelivered QR/session.
struct Opening(Option<(Weak<Shared>, u64)>);

impl Drop for Opening {
    fn drop(&mut self) {
        if let Some((shared, generation)) = self.0.take() {
            revoke_current(&shared, generation);
        }
    }
}

fn revoke_current(shared: &Weak<Shared>, generation: u64) {
    if let Some(shared) = shared.upgrade() {
        let mut inner = shared.lock().unwrap();
        if inner.generation == generation {
            inner.revoke();
        }
    }
}

fn current<T>(
    shared: &Weak<Shared>,
    generation: u64,
    apply: impl FnOnce(&mut Session, RemoteProgress, Instant) -> T,
) -> Option<T> {
    let shared = shared.upgrade()?;
    let mut inner = shared.lock().unwrap();
    if inner.generation != generation {
        return None;
    }
    let now = Instant::now();
    let progress = inner.refresh(now)?;
    Some(apply(inner.session.as_mut()?, progress, now))
}

async fn run(
    shared: Weak<Shared>,
    generation: u64,
    connection: Connection,
    proof: String,
    ready: oneshot::Sender<Result<(), &'static str>>,
    mut cancelled: oneshot::Receiver<()>,
    heartbeat: Duration,
) {
    if current(&shared, generation, |_, _, _| ()).is_none() {
        let _ = ready.send(Err(REVOKED));
        return;
    }
    // Let a bounded open settle before close, even if revoked meanwhile. A
    // transport timeout can have an unknown outcome; relay expiry is the backstop.
    let opened = connection
        .post(Operation::Open, json!({"pairProof": proof}))
        .await;
    // Seed progress before displaying the QR so even a fast scan can pair.
    let established = match opened {
        Ok(_) => sync_once(&shared, generation, &connection, &mut cancelled)
            .await
            .and_then(|_| {
                current(&shared, generation, |session, _, _| session.opened = true).ok_or(REVOKED)
            }),
        Err(error) => Err(error),
    };
    let notified = ready.send(established).is_ok();
    if notified && established.is_ok() {
        loop {
            tokio::select! {
                biased;
                _ = &mut cancelled => break,
                _ = tokio::time::sleep(heartbeat) => {}
            }
            if sync_once(&shared, generation, &connection, &mut cancelled)
                .await
                .is_err()
            {
                break;
            }
        }
    }
    revoke_current(&shared, generation);
    let _ = connection.post(Operation::Close, json!({})).await;
}

async fn sync_once(
    shared: &Weak<Shared>,
    generation: u64,
    connection: &Connection,
    cancelled: &mut oneshot::Receiver<()>,
) -> Result<(), &'static str> {
    let sync = current(shared, generation, |session, progress, _| SyncRequest {
        progress,
        review_token: session.review.as_ref().map(|review| review.token.clone()),
        start_pending: session.start_until.is_some(),
    })
    .ok_or(REVOKED)?;
    let body = serde_json::to_value(&sync).map_err(|_| OFFLINE)?;
    let reply = tokio::select! {
        biased;
        _ = &mut *cancelled => return Err(REVOKED),
        reply = connection.post(Operation::Sync, body) => reply?,
    };
    let reply = SyncReply::decode(&reply).ok_or(OFFLINE)?;
    current(shared, generation, |session, fresh, now| {
        apply_reply(session, &sync, fresh, reply, now)
    })
    .ok_or(REVOKED)?
    .then_some(())
    .ok_or(OFFLINE)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SyncRequest {
    progress: RemoteProgress, // revision is serde-skipped; never sent as protocol data.
    review_token: Option<String>,
    start_pending: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SyncReply {
    paired: bool,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    command: Option<Command>,
}

#[derive(Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Command {
    Stop { execution: String },
    RequestStart { review_token: String },
}

impl SyncReply {
    fn decode(body: &[u8]) -> Option<Self> {
        if body.len() > RESPONSE_LIMIT
            || body.iter().find(|byte| !byte.is_ascii_whitespace()) != Some(&b'{')
        {
            return None;
        }
        let reply: Self = serde_json::from_slice(body).ok()?;
        match &reply.command {
            None => Some(reply),
            Some(Command::Stop { execution }) if reply.paired && canonical_attempt(execution) => {
                Some(reply)
            }
            Some(Command::RequestStart { review_token })
                if reply.paired && lower_hex(review_token, 32) =>
            {
                Some(reply)
            }
            _ => None,
        }
    }
}

fn apply_reply(
    session: &mut Session,
    sent: &SyncRequest,
    fresh: RemoteProgress,
    reply: SyncReply,
    now: Instant,
) -> bool {
    if !session.opened {
        // The first sync precedes QR display; there cannot be a legitimate
        // phone or command yet.
        return !reply.paired;
    }
    if !reply.paired {
        // Once consumed, a grant cannot be used to pair again.
        return !session.paired;
    }
    session.paired = true;
    session.qr_svg = None;
    match reply.command {
        Some(Command::Stop { execution })
            if stoppable_attempt(&sent.progress) == Some(execution.as_str())
                && stoppable_attempt(&fresh) == Some(execution.as_str())
                && session.attempted_stop.as_deref() != Some(execution.as_str()) =>
        {
            session.attempted_stop = Some(execution.clone());
            // Under the revocation lock; the source itself atomically checks
            // owner, account epoch, scope and exact active execution again.
            session.source.stop(&execution);
        }
        Some(Command::RequestStart { review_token })
            if sent.review_token.as_deref() == Some(review_token.as_str())
                && fresh.can_request_start
                && fresh.revision == sent.progress.revision =>
        {
            if let Some(review) = &mut session.review
                && review.token == review_token
                && !review.start_consumed
            {
                // Consume once per review, even after dismissal/expiry. This
                // only displays a notification; there is no start method.
                review.start_consumed = true;
                session.start_until = Some(now + START_TTL);
            }
        }
        _ => {}
    }
    true
}

fn stoppable_attempt(progress: &RemoteProgress) -> Option<&str> {
    match progress.phase.as_str() {
        "running" | "preparing" => progress.execution.as_deref(),
        _ => None,
    }
}

fn valid_progress(progress: &RemoteProgress) -> bool {
    // The only strings serialized by RemoteProgress are an enumerated phase
    // and an opaque canonical execution UUID (not a job ID or filename).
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
    ) && progress.execution.as_deref().is_none_or(canonical_attempt)
        && (!matches!(
            progress.phase.as_str(),
            "running" | "preparing" | "stopping"
        ) || progress.execution.is_some())
        && progress.can_request_start == (progress.phase == "review" && progress.revision.is_some())
}

fn canonical_attempt(value: &str) -> bool {
    Uuid::try_parse(value).is_ok_and(|id| id.hyphenated().to_string() == value)
}

fn lower_hex(value: &str, length: usize) -> bool {
    value.len() == length
        && value
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn nonce() -> String {
    Uuid::new_v4().simple().to_string()
}

fn random_secret() -> Zeroizing<String> {
    // Each OS-backed v4 UUID contributes 122 random bits. Hash three so the
    // 32-byte secret does not contain UUID version or variant bit patterns.
    let mut hash = Sha256::new();
    for _ in 0..3 {
        hash.update(Uuid::new_v4().as_bytes());
    }
    Zeroizing::new(format!("{:x}", hash.finalize()))
}

fn pairing(id: &str, token: &str) -> Result<(String, String), &'static str> {
    let proof = format!("{:x}", Sha256::digest(token.as_bytes()));
    let url = Zeroizing::new(format!("{ORIGIN}/s/{id}/#pair={token}"));
    let qr = QrCode::new(url.as_bytes())
        .map_err(|_| "Không tạo được mã QR ghép nối.")?
        .render::<svg::Color>()
        .min_dimensions(240, 240)
        .build();
    Ok((proof, qr))
}

#[cfg(test)]
mod tests;
