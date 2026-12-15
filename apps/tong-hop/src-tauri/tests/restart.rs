#![cfg(windows)]

use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

use async_trait::async_trait;
use medinet_tong_hop::{
    domain::Tool,
    jobs::{Auth, Controller},
    medinet::{ApiError, ApiResult, Medinet, RequestKind, RequestSpec, SessionStatus},
    models::{JobView, Mark, Phase, PreviewInput},
    store::Store,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::{
    sync::{Notify, oneshot},
    time::{sleep, timeout},
};

const A: &str = "mock-account-a";
const B: &str = "mock-account-b";
const CCCD_1: &str = "001201012345";
const CCCD_2: &str = "001201098765";
const FILE: &str = "ban-giao-ca-gia-lap.csv";
const NAME_1: &str = "Hồ Sơ Giả Một";
const NAME_2: &str = "Hồ Sơ Giả Hai";
const READ: &str = "/api/services/app/DRViewer/PostDataWithDataOutput";
const WRITE: &str = "/api/services/app/DRViewerUtility/ActionWithParamIdAndReturnOutput";
const DEADLINE: Duration = Duration::from_secs(15);

fn payload() -> Vec<u8> {
    format!(
        "\u{feff}Họ tên,CCCD,Tuổi,Đề nghị\r\n{NAME_1},{CCCD_1},40,1\r\n{NAME_2},{CCCD_2},41,2\r\n"
    )
    .into_bytes()
}

fn fingerprint(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn signed_out() -> SessionStatus {
    SessionStatus {
        state: "signed-out".into(),
        account: None,
        expires_at: None,
        key: None,
    }
}

struct MockTransport {
    status: Mutex<SessionStatus>,
    reads: Mutex<Vec<String>>,
    writes: Mutex<Vec<String>>,
    first_write_seen: Notify,
    hold_first_write: Mutex<Option<oneshot::Receiver<()>>>,
    first_is_unknown: bool,
}

impl MockTransport {
    fn new(hold_first_write: Option<oneshot::Receiver<()>>, first_is_unknown: bool) -> Self {
        Self {
            status: Mutex::new(signed_out()),
            reads: Mutex::new(Vec::new()),
            writes: Mutex::new(Vec::new()),
            first_write_seen: Notify::new(),
            hold_first_write: Mutex::new(hold_first_write),
            first_is_unknown,
        }
    }

    fn writes(&self) -> Vec<String> {
        self.writes.lock().unwrap().clone()
    }
    fn reads(&self) -> Vec<String> {
        self.reads.lock().unwrap().clone()
    }
}

#[async_trait]
impl Auth for MockTransport {
    fn status(&self) -> SessionStatus {
        self.status.lock().unwrap().clone()
    }

    async fn login(&self, user: &str, pass: &str) -> ApiResult<SessionStatus> {
        assert!([A, B].contains(&user));
        assert_eq!(pass, "fixture-only-password");
        assert_eq!(self.status().state, "signed-out");
        let next = SessionStatus {
            state: "active".into(),
            account: Some(user.into()),
            expires_at: None,
            key: Some(fingerprint(user.as_bytes())),
        };
        *self.status.lock().unwrap() = next.clone();
        Ok(next)
    }

    async fn restore_session(&self) -> ApiResult<SessionStatus> {
        assert_eq!(self.status().state, "signed-out");
        let restored = SessionStatus {
            state: "active".into(),
            account: Some(A.into()),
            expires_at: None,
            key: Some(fingerprint(A.as_bytes())),
        };
        *self.status.lock().unwrap() = restored.clone();
        Ok(restored)
    }

    async fn logout(&self) -> ApiResult<()> {
        *self.status.lock().unwrap() = signed_out();
        Ok(())
    }

    async fn focus(&self) -> ApiResult<()> {
        Ok(())
    }
}

fn var<'a>(spec: &'a RequestSpec, name: &str) -> &'a Value {
    &spec
        .body
        .as_array()
        .unwrap()
        .iter()
        .find(|field| field["Varible"] == name)
        .unwrap()["Value"]
}

#[async_trait]
impl Medinet for MockTransport {
    async fn request(&self, spec: RequestSpec) -> ApiResult<Value> {
        assert_eq!(
            self.status().account.as_deref(),
            Some(A),
            "only the owning account can run fixtures"
        );
        match (spec.kind, spec.path.as_str()) {
            (RequestKind::Read, READ) => {
                assert_eq!(spec.query["id"], "1002176");
                let cccd = var(&spec, "KSKDK_DinhDanhCaNhan").as_str().unwrap();
                let (record, form, citizen, name, age) = match cccd {
                    CCCD_1 => (91, 81, "777", NAME_1, 40),
                    CCCD_2 => (92, 82, "778", NAME_2, 41),
                    other => panic!("unexpected fixture lookup {other}"),
                };
                self.reads.lock().unwrap().push(cccd.into());
                Ok(json!({"result": {"data": [{
                    "Id": record, "PhieuKhamId": form, "KSKDK_CDID": citizen,
                    "KSKDK_DinhDanhCaNhan": cccd, "KSKDK_HoVaTen": name, "Age": age,
                    "KSKDK_NgayKham": "2025-06-07T09:20:00Z", "KSKDK_GioiTinh": 263,
                    "SDT": "0000000000", "DiaChiHienTai": null
                }]}}))
            }
            (RequestKind::Write, WRITE) => {
                assert_eq!(spec.query["StoreName"], "KSKDK_KetLuanKham_Set");
                let record = spec.query["Id"].as_str();
                assert!(["91", "92"].contains(&record));
                self.writes.lock().unwrap().push(record.into());
                if record == "91" {
                    let release = self.hold_first_write.lock().unwrap().take();
                    self.first_write_seen.notify_one();
                    if let Some(release) = release {
                        timeout(DEADLINE, release)
                            .await
                            .expect("test should release first write")
                            .unwrap();
                    }
                    if self.first_is_unknown {
                        return Err(ApiError::new("write-unknown"));
                    }
                }
                Ok(json!({"result":{"isSucceeded":true}}))
            }
            _ => panic!("unexpected mock endpoint: {}", spec.path),
        }
    }
}

fn controller(file: &Path, mock: Arc<MockTransport>) -> Arc<Controller> {
    Arc::new(Controller::new(mock, Store::open(file).unwrap(), || ()))
}

async fn login(controller: &Controller, user: &str) {
    controller
        .login(user, "fixture-only-password")
        .await
        .unwrap();
}

async fn wait_idle(controller: &Controller) {
    timeout(DEADLINE, async {
        while controller.is_busy() {
            sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("Controller did not finish the active operation");
}

fn marks(view: &JobView) -> Vec<Mark> {
    view.rows.iter().map(|row| row.state).collect()
}

#[tokio::test]
async fn lookup_details_are_owner_bound_and_survive_restart_without_network() {
    let temp = tempfile::tempdir().unwrap();
    let file = temp.path().join("jobs.db");
    let gateway = Arc::new(MockTransport::new(None, false));
    let jobs = controller(&file, gateway.clone());
    login(&jobs, A).await;
    jobs.preview(PreviewInput {
        tool: Tool::Lookup,
        from: "2025-01-02".into(),
        to: "2026-12-30".into(),
        list: Some(CCCD_1.into()),
        file_id: None,
        sample: Some("m3".into()),
        workplace: None,
        exam_method: None,
        payment: None,
        admin_extra: None,
        all: false,
        refuse_blanks: false,
    })
    .unwrap();
    wait_idle(&jobs).await;
    let view = &jobs.snapshot().jobs[&Tool::Lookup];
    let job_id = view.id.clone();
    let row_id = view.rows[0].id.clone();
    assert!(view.rows[0].has_lookup_details);
    assert!(
        !serde_json::to_string(view)
            .unwrap()
            .contains("DiaChiHienTai")
    );
    assert_eq!(
        jobs.lookup_details(&job_id, &row_id).unwrap().fields["SDT"],
        "0000000000"
    );
    assert_eq!(gateway.reads.lock().unwrap().len(), 1);
    drop(jobs);
    let fresh = Arc::new(MockTransport::new(None, false));
    let reopened = controller(&file, fresh.clone());
    login(&reopened, B).await;
    assert!(reopened.lookup_details(&job_id, &row_id).is_err());
    reopened.logout().await.unwrap();
    login(&reopened, A).await;
    assert_eq!(
        reopened.lookup_details(&job_id, &row_id).unwrap().fields["DiaChiHienTai"],
        ""
    );
    assert!(reopened.lookup_details(&job_id, "bad row").is_err());
    assert!(fresh.reads.lock().unwrap().is_empty());
}

async fn prepare(controller: &Arc<Controller>) -> String {
    let file = controller
        .accept_file(&controller.account_key().unwrap(), FILE.into(), payload())
        .unwrap();
    controller
        .preview(PreviewInput {
            tool: Tool::Conclusion,
            from: "2025-01-02".into(),
            to: "2026-12-30".into(),
            list: None,
            file_id: Some(file.id),
            sample: Some("m3".into()),
            workplace: None,
            exam_method: None,
            payment: None,
            admin_extra: None,
            all: false,
            refuse_blanks: false,
        })
        .unwrap();
    wait_idle(controller).await;
    let state = controller.snapshot();
    let view = &state.jobs[&Tool::Conclusion];
    assert_eq!(view.phase, Phase::Review, "{}", view.message);
    assert_eq!(marks(view), [Mark::Ready, Mark::Ready], "{}", view.message);
    view.id.clone()
}

#[tokio::test]
async fn invalid_local_input_never_reaches_medinet_even_without_renderer_check() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("jobs.sqlite3");
    let transport = Arc::new(MockTransport::new(None, false));
    let ctrl = controller(&path, transport.clone());
    login(&ctrl, A).await;
    let bytes = format!("CCCD,Tuổi,Đề nghị\n{CCCD_1},40,99\n").into_bytes();
    let owner = ctrl.account_key().unwrap();
    let picked = ctrl
        .accept_file(&owner, FILE.into(), bytes.clone())
        .unwrap();
    ctrl.preview(PreviewInput {
        tool: Tool::Conclusion,
        from: "2026-01-01".into(),
        to: "2026-01-02".into(),
        list: None,
        file_id: Some(picked.id),
        sample: Some("m3".into()),
        workplace: None,
        exam_method: None,
        payment: None,
        admin_extra: None,
        all: false,
        refuse_blanks: false,
    })
    .unwrap();
    wait_idle(&ctrl).await;
    assert_eq!(ctrl.snapshot().jobs[&Tool::Conclusion].phase, Phase::Failed);
    assert!(transport.reads().is_empty() && transport.writes().is_empty());
    assert!(
        !Store::open(&path)
            .unwrap()
            .verify_source(&owner, &fingerprint(&bytes))
            .unwrap()
    );
}

#[tokio::test]
async fn revoked_license_pauses_between_writes_without_locking_history() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("jobs.sqlite3");
    let (release, held) = oneshot::channel();
    let transport = Arc::new(MockTransport::new(Some(held), false));
    let allowed = Arc::new(AtomicBool::new(true));
    let gate = allowed.clone();
    let app = Arc::new(Controller::new_with_license(
        transport.clone(),
        Store::open(&path).unwrap(),
        || (),
        move || gate.load(Ordering::Acquire),
    ));
    login(&app, A).await;
    let id = prepare(&app).await;
    app.start(&id, false).unwrap();
    timeout(DEADLINE, transport.first_write_seen.notified())
        .await
        .unwrap();
    allowed.store(false, Ordering::Release);
    release.send(()).unwrap();
    wait_idle(&app).await;
    let history = app.history_details(&id).unwrap();
    assert_eq!(history.phase, Phase::Paused);
    assert_eq!(marks(&history), [Mark::Done, Mark::Ready]);
    assert_eq!(app.start(&id, false).unwrap_err().code, "license-required");
    assert_eq!(transport.writes(), ["91"]);
}

#[tokio::test]
async fn close_pauses_after_current_row_restart_shows_history_and_runs_only_pending_row() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("jobs.sqlite3");
    let (release, held) = oneshot::channel();
    let first = Arc::new(MockTransport::new(Some(held), false));
    let evening = controller(&path, first.clone());
    login(&evening, A).await;
    let run = prepare(&evening).await;
    assert_eq!(first.reads(), [CCCD_1, CCCD_2]);
    assert!(first.writes().is_empty());
    assert!(
        Store::open(&path)
            .unwrap()
            .verify_source(&evening.account_key().unwrap(), &fingerprint(&payload()))
            .unwrap(),
        "the actual source bytes are retained at preparation, before any write"
    );
    evening.start(&run, false).unwrap();
    timeout(DEADLINE, first.first_write_seen.notified())
        .await
        .expect("first row write started");
    assert!(evening.is_busy());
    assert_eq!(first.writes(), ["91"]);

    evening.pause_for_close();
    release.send(()).unwrap();
    wait_idle(&evening).await;
    assert_eq!(
        first.writes(),
        ["91"],
        "closing must finish this row and not dispatch the next"
    );
    let paused = evening.snapshot();
    assert_eq!(paused.jobs[&Tool::Conclusion].phase, Phase::Paused);
    assert_eq!(
        marks(&paused.jobs[&Tool::Conclusion]),
        [Mark::Done, Mark::Ready]
    );
    // Drop the Controller and its connection; neither the picked-file handles nor auth carry over.
    drop(evening);
    drop(first);

    let next = Arc::new(MockTransport::new(None, false));
    let morning = controller(&path, next.clone());
    assert_eq!(morning.snapshot().session.state, "signed-out");
    login(&morning, B).await;
    assert!(morning.history().unwrap().is_empty());
    assert_eq!(
        morning.history_details(&run).err().unwrap().code,
        "invalid-input"
    );
    assert_eq!(
        morning
            .restore(Tool::Conclusion, Some(&run), None)
            .unwrap_err()
            .code,
        "invalid-input"
    );
    morning.logout().await.unwrap();
    morning.restore_session().await.unwrap();
    assert_eq!(morning.snapshot().session.account.as_deref(), Some(A));

    let history = morning.history().unwrap();
    assert_eq!(history.len(), 1);
    let item = &history[0];
    assert_eq!(item.id, run);
    assert_eq!(item.source_name, FILE);
    assert_eq!(item.phase, Phase::Paused);
    assert!(item.resumable);
    assert_eq!(
        (
            item.count.total,
            item.count.done,
            item.count.remaining,
            item.count.unknown
        ),
        (2, 1, 1, 0)
    );
    let details = morning.history_details(&run).unwrap();
    assert_eq!(marks(&details), [Mark::Done, Mark::Ready]);
    assert!(details.rows[0].label.contains(CCCD_1));
    assert!(details.rows[0].detail.starts_with("Dòng 2 ·"));
    assert!(details.rows[1].label.contains(CCCD_2));
    assert!(details.rows[1].detail.starts_with("Dòng 3 ·"));
    assert!(!morning.snapshot().drafts[&Tool::Conclusion].requires_file);
    // No accept_file in the second Controller, and restore itself must not reach Medinet.
    morning.restore(Tool::Conclusion, Some(&run), None).unwrap();
    assert!(next.reads().is_empty() && next.writes().is_empty());
    morning.start(&run, false).unwrap();
    wait_idle(&morning).await;
    assert_eq!(next.writes(), ["92"]);
    let details = morning.history_details(&run).unwrap();
    assert_eq!(details.phase, Phase::Finished);
    assert_eq!(marks(&details), [Mark::Done, Mark::Done]);
    let item = &morning.history().unwrap()[0];
    assert_eq!(
        (item.count.done, item.count.remaining, item.resumable),
        (2, 0, false)
    );
}

#[tokio::test]
async fn unknown_write_remains_in_history_and_requires_reconciliation_before_resume() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("jobs.sqlite3");
    let first = Arc::new(MockTransport::new(None, true));
    let evening = controller(&path, first.clone());
    login(&evening, A).await;
    let run = prepare(&evening).await;
    evening.start(&run, false).unwrap();
    wait_idle(&evening).await;
    assert_eq!(first.writes(), ["91"]);
    assert_eq!(
        marks(&evening.history_details(&run).unwrap()),
        [Mark::Unknown, Mark::Ready]
    );
    drop(evening);

    let next = Arc::new(MockTransport::new(None, false));
    let morning = controller(&path, next.clone());
    login(&morning, A).await;
    let history = morning.history().unwrap();
    assert_eq!(
        (history[0].count.unknown, history[0].count.remaining),
        (1, 2)
    );
    morning.restore(Tool::Conclusion, Some(&run), None).unwrap();
    assert_eq!(morning.start(&run, false).unwrap_err().code, "checkpoint");
    let details = morning.history_details(&run).unwrap();
    morning
        .reconcile(&run, &details.rows[0].id, Mark::Skipped)
        .unwrap();
    assert!(next.writes().is_empty());
    morning.start(&run, false).unwrap();
    wait_idle(&morning).await;
    assert_eq!(next.writes(), ["92"]);
    assert_eq!(
        marks(&morning.history_details(&run).unwrap()),
        [Mark::Skipped, Mark::Done]
    );
}
