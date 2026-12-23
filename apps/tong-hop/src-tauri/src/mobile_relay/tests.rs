use super::*;
use tokio::sync::mpsc;

const ATTEMPT_A: &str = "662050f2-fcf8-4dd1-ac12-1eced379a3ac";
const ATTEMPT_B: &str = "93b30bc7-d318-41b7-85a9-bd5ad56dec5b";

struct Source {
    progress: Mutex<Option<RemoteProgress>>,
    stops: Mutex<Vec<String>>,
}

impl RemoteSource for Source {
    fn progress(&self) -> Option<RemoteProgress> {
        self.progress.lock().unwrap().clone()
    }

    fn stop(&self, execution: &str) -> bool {
        self.stops.lock().unwrap().push(execution.to_owned());
        // An exact native check can still reject a command. Never retry it.
        false
    }
}

fn review(revision: &str) -> RemoteProgress {
    RemoteProgress {
        phase: "review".to_owned(),
        total: 4,
        processed: 1,
        failed: 0,
        file_index: Some(1),
        file_count: Some(2),
        execution: None,
        can_request_start: true,
        revision: Some(revision.to_owned()),
    }
}

fn active(execution: &str) -> RemoteProgress {
    RemoteProgress {
        phase: "running".to_owned(),
        execution: Some(execution.to_owned()),
        can_request_start: false,
        revision: None,
        ..review("unused")
    }
}

struct Call {
    operation: Operation,
    id: String,
    bearer: String,
    body: Value,
    respond: oneshot::Sender<Result<Vec<u8>, ()>>,
}

impl Call {
    fn respond(self, body: Value) {
        self.respond
            .send(Ok(body.to_string().into_bytes()))
            .unwrap();
    }

    fn success(self) {
        self.respond.send(Ok(Vec::new())).unwrap();
    }

    fn fail(self) {
        self.respond.send(Err(())).unwrap();
    }
}

struct Mock(mpsc::UnboundedSender<Call>);

#[async_trait]
impl Transport for Mock {
    async fn post(
        &self,
        id: &str,
        bearer: &str,
        operation: Operation,
        body: Value,
    ) -> Result<Vec<u8>, ()> {
        let (respond, result) = oneshot::channel();
        self.0
            .send(Call {
                operation,
                id: id.to_owned(),
                bearer: bearer.to_owned(),
                body,
                respond,
            })
            .map_err(|_| ())?;
        result.await.map_err(|_| ())?
    }
}

struct Fixture {
    relay: Arc<MobileRelay>,
    source: Arc<Source>,
    calls: mpsc::UnboundedReceiver<Call>,
}

impl Fixture {
    fn new(progress: RemoteProgress) -> Self {
        let (transport, calls) = mpsc::unbounded_channel();
        let mut relay = MobileRelay::default();
        relay.transport = Some(Arc::new(Mock(transport)));
        relay.heartbeat = Duration::from_millis(1);
        Self {
            relay: Arc::new(relay),
            source: Arc::new(Source {
                progress: Mutex::new(Some(progress)),
                stops: Mutex::default(),
            }),
            calls,
        }
    }

    fn begin(&self) -> JoinHandle<Result<DesktopState, &'static str>> {
        let relay = self.relay.clone();
        let source = self.source.clone();
        tokio::spawn(async move { relay.enable(source).await })
    }

    async fn next(&mut self, operation: Operation) -> Call {
        let call = tokio::time::timeout(Duration::from_secs(2), self.calls.recv())
            .await
            .expect("worker did not call transport")
            .unwrap();
        assert_eq!(call.operation.path(), operation.path());
        call
    }

    async fn open(&mut self) -> (DesktopState, String, String) {
        let enabling = self.begin();
        let open = self.next(Operation::Open).await;
        let (id, bearer) = (open.id.clone(), open.bearer.clone());
        assert!(lower_hex(&id, 32));
        assert_eq!(Uuid::try_parse(&id).unwrap().simple().to_string(), id);
        assert!(lower_hex(&bearer, 64));
        let proof = open.body["pairProof"].as_str().unwrap();
        assert_eq!(open.body.as_object().unwrap().len(), 1);
        assert!(lower_hex(proof, 64));
        assert_ne!(proof, bearer);
        assert!(!self.relay.state().enabled);
        open.success();
        self.seed(&id, &bearer).await;
        (enabling.await.unwrap().unwrap(), id, bearer)
    }

    async fn seed(&mut self, id: &str, bearer: &str) {
        let sync = self.next(Operation::Sync).await;
        assert_eq!(sync.id, id);
        assert_eq!(sync.bearer, bearer);
        let pending = self.relay.state();
        assert!(!pending.enabled && pending.qr_svg.is_none());
        sync.respond(json!({"paired": false, "command": null}));
    }

    fn progress(&self, progress: Option<RemoteProgress>) {
        *self.source.progress.lock().unwrap() = progress;
    }
}

fn token(call: &Call) -> String {
    let token = call.body["reviewToken"].as_str().unwrap();
    assert!(lower_hex(token, 32));
    token.to_owned()
}

fn paired() -> Value {
    json!({"paired": true, "command": null})
}

fn request_start(token: &str) -> Value {
    json!({"paired": true, "command": {"kind": "requestStart", "reviewToken": token}})
}

fn stop(execution: &str) -> Value {
    json!({"paired": true, "command": {"kind": "stop", "execution": execution}})
}

#[test]
fn pairing_encodes_fixed_fragment_url_and_hashes_utf8_hex() {
    let id = "662050f2fcf84dd1ac121eced379a3ac";
    let token = "a".repeat(64);
    let (proof, qr) = pairing(id, &token).unwrap();
    assert_eq!(
        proof,
        "ffe054fe7ae0cb6dc65c3af9b61d5209f439851db43d0ba5997337df154668eb"
    );
    assert_eq!(
        qr,
        QrCode::new(format!(
            "https://remote.maintaindev.id.vn/s/{id}/#pair={token}"
        ))
        .unwrap()
        .render::<svg::Color>()
        .min_dimensions(240, 240)
        .build()
    );
    assert!(!qr.contains(&token));
}

#[tokio::test]
async fn wire_allowlist_pairing_and_offline_cleanup() {
    let mut f = Fixture::new(review("local-only-review-digest"));
    let (state, id, bearer) = f.open().await;
    assert!(state.enabled && !state.paired && state.qr_svg.is_some());
    assert!(state.pair_url.is_none() && state.pair_origin.is_none());
    assert!(!state.pair_pending && state.pair_check.is_none());

    let first = f.next(Operation::Sync).await;
    assert_eq!(first.id, id);
    assert_eq!(first.bearer, bearer);
    let review_token = token(&first);
    assert_eq!(
        first.body,
        json!({"progress": {
        "phase": "review", "total": 4, "processed": 1, "failed": 0,
        "fileIndex": 1, "fileCount": 2, "execution": null, "canRequestStart": true
    }, "reviewToken": review_token, "startPending": false})
    );
    first.respond(paired());

    let second = f.next(Operation::Sync).await;
    assert_eq!(token(&second), review_token);
    let state = f.relay.state();
    assert!(state.enabled && state.paired && state.qr_svg.is_none());
    second.fail();
    let close = f.next(Operation::Close).await;
    assert_eq!(close.id, id);
    assert_eq!(close.bearer, bearer);
    assert_eq!(close.body, json!({}));
    assert!(!f.relay.state().enabled);
    close.success();
}

#[tokio::test]
async fn stop_rechecks_exact_attempt_and_does_not_retry_native_rejection() {
    let mut f = Fixture::new(active(ATTEMPT_A));
    f.open().await;
    let held = f.next(Operation::Sync).await;
    assert_eq!(held.body["progress"]["execution"], ATTEMPT_A);
    assert_eq!(held.body["reviewToken"], Value::Null);
    f.progress(Some(active(ATTEMPT_B)));
    held.respond(stop(ATTEMPT_A));
    let fresh = f.next(Operation::Sync).await;
    assert!(f.source.stops.lock().unwrap().is_empty());
    fresh.respond(stop(ATTEMPT_B));
    f.next(Operation::Sync).await.respond(stop(ATTEMPT_B));
    let _ = f.next(Operation::Sync).await;
    assert_eq!(*f.source.stops.lock().unwrap(), [ATTEMPT_B]);
    f.relay.disable();
    f.next(Operation::Close).await.success();
}

#[tokio::test]
async fn start_is_only_a_notification_bound_to_review_dismissal_and_ttl() {
    let mut f = Fixture::new(review("revision-a"));
    f.open().await;
    let old = f.next(Operation::Sync).await;
    let a = token(&old);
    f.progress(Some(review("revision-b")));
    old.respond(request_start(&a));
    let new = f.next(Operation::Sync).await;
    let b = token(&new);
    assert_ne!(a, b);
    assert_eq!(new.body["startPending"], false);
    new.respond(request_start(&b));

    let pending = f.next(Operation::Sync).await;
    assert_eq!(token(&pending), b);
    assert_eq!(pending.body["startPending"], true);
    assert!(f.relay.state().start_pending);
    assert!(!f.relay.dismiss_start().start_pending);
    pending.respond(request_start(&b));

    let after_dismissal = f.next(Operation::Sync).await;
    assert_eq!(token(&after_dismissal), b);
    assert_eq!(after_dismissal.body["startPending"], false);
    after_dismissal.respond(request_start(&b));
    let repeated = f.next(Operation::Sync).await;
    assert_eq!(repeated.body["startPending"], false);
    f.progress(Some(review("revision-c")));
    repeated.respond(paired());

    let changed = f.next(Operation::Sync).await;
    let c = token(&changed);
    assert_ne!(b, c);
    changed.respond(request_start(&c));
    let after_request = f.next(Operation::Sync).await;
    assert_eq!(token(&after_request), c);
    assert_eq!(after_request.body["startPending"], true);
    f.relay
        .shared
        .lock()
        .unwrap()
        .session
        .as_mut()
        .unwrap()
        .start_until = Some(Instant::now());
    assert!(!f.relay.state().start_pending);
    after_request.respond(request_start(&c));

    let expired = f.next(Operation::Sync).await;
    assert_eq!(token(&expired), c);
    assert_eq!(expired.body["startPending"], false);
    assert!(f.source.stops.lock().unwrap().is_empty());
    f.relay.disable();
    f.next(Operation::Close).await.success();
}

#[tokio::test]
async fn disable_cancels_held_sync_before_replacement_and_old_reply_cannot_stop() {
    let mut f = Fixture::new(active(ATTEMPT_A));
    let (_, old_id, old_bearer) = f.open().await;
    let held = f.next(Operation::Sync).await;
    assert!(!f.relay.disable().enabled);
    let enabling = f.begin();
    let close = f.next(Operation::Close).await;
    assert_eq!(close.id, old_id);
    assert_eq!(close.bearer, old_bearer);
    assert!(
        held.respond
            .send(Ok(stop(ATTEMPT_A).to_string().into_bytes()))
            .is_err()
    );
    assert!(!f.relay.state().enabled);
    close.success();

    let replacement = f.next(Operation::Open).await;
    assert_ne!(replacement.id, old_id);
    assert_ne!(replacement.bearer, old_bearer);
    let id = replacement.id.clone();
    let bearer = replacement.bearer.clone();
    replacement.success();
    f.seed(&id, &bearer).await;
    assert!(enabling.await.unwrap().unwrap().enabled);
    let sync = f.next(Operation::Sync).await;
    assert_eq!(sync.body["progress"]["execution"], ATTEMPT_A);
    assert!(f.source.stops.lock().unwrap().is_empty());
    f.relay.disable();
    f.next(Operation::Close).await.success();
}

#[tokio::test]
async fn failed_first_sync_does_not_publish_qr() {
    let mut f = Fixture::new(active(ATTEMPT_A));
    let enabling = f.begin();
    f.next(Operation::Open).await.success();
    let seed = f.next(Operation::Sync).await;
    assert!(!f.relay.state().enabled);
    seed.fail();
    assert_eq!(enabling.await.unwrap().err(), Some(OFFLINE));
    let close = f.next(Operation::Close).await;
    assert!(f.relay.state().qr_svg.is_none());
    close.success();
}

#[tokio::test]
async fn disable_during_open_never_installs_qr_and_still_attempts_close() {
    let mut f = Fixture::new(active(ATTEMPT_A));
    let enabling = f.begin();
    let open = f.next(Operation::Open).await;
    let id = open.id.clone();
    assert!(!f.relay.disable().enabled);
    open.success();
    assert_eq!(enabling.await.unwrap().err(), Some(REVOKED));
    let close = f.next(Operation::Close).await;
    assert_eq!(close.id, id);
    assert!(f.relay.state().qr_svg.is_none());
    close.success();
}

#[tokio::test]
async fn pair_expiry_and_native_scope_loss_revoke() {
    let mut f = Fixture::new(review("revision-a"));
    f.open().await;
    let sync = f.next(Operation::Sync).await;
    f.relay
        .shared
        .lock()
        .unwrap()
        .session
        .as_mut()
        .unwrap()
        .pair_expires = Instant::now();
    assert!(!f.relay.state().enabled);
    let close = f.next(Operation::Close).await;
    assert!(
        sync.respond
            .send(Ok(paired().to_string().into_bytes()))
            .is_err()
    );
    close.success();

    f.open().await;
    f.next(Operation::Sync).await.respond(paired());
    let sync = f.next(Operation::Sync).await;
    assert!(f.relay.state().paired);
    f.progress(None);
    // Even without polling desktop state, the held reply triggers revalidation.
    sync.respond(paired());
    let close = f.next(Operation::Close).await;
    assert!(!f.relay.state().enabled);
    close.success();
}

#[test]
fn malformed_or_oversized_replies_are_rejected() {
    for body in [
        json!([true, null]),
        json!({"paired": true}),
        json!({"paired": true, "command": null, "unrecognized": true}),
        json!({"paired": true, "command": {"kind": "start"}}),
        json!({"paired": true, "command": {"kind": "stop", "execution": ATTEMPT_A, "extra": 1}}),
        json!({"paired": false, "command": {"kind": "stop", "execution": ATTEMPT_A}}),
        stop("other-attempt"),
        request_start(&"A".repeat(32)),
        request_start(&"a".repeat(RESPONSE_LIMIT)),
    ] {
        assert!(
            SyncReply::decode(body.to_string().as_bytes()).is_none(),
            "{body}"
        );
    }
    assert!(SyncReply::decode(paired().to_string().as_bytes()).is_some());
}
