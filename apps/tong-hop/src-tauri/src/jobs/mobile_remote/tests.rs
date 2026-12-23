use super::*;
use serde_json::{Value, json};
use std::time::Duration;
use tokio::sync::Notify;

const OWNER: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

#[derive(Default)]
struct Offline {
    entered: Notify,
    release: Notify,
    writes: AtomicU64,
}

#[async_trait]
impl Medinet for Offline {
    async fn request(&self, request: RequestSpec) -> ApiResult<Value> {
        if request.kind == RequestKind::Read {
            assert!(request.path.ends_with("FormViewerDataByRecord"));
            return Ok(json!({"result":{"data":{"formData":[{
                "Id": 777, "PhieuKhamId": request.query["record_id"],
                "NgayKham": "2025-06-07T00:00:00"
            }]}}}));
        }
        self.writes.fetch_add(1, Ordering::AcqRel);
        self.entered.notify_one();
        self.release.notified().await;
        Ok(json!({"result": {"isSucceeded": true}}))
    }
}

#[async_trait]
impl Auth for Offline {
    fn status(&self) -> SessionStatus {
        SessionStatus {
            state: "active".into(),
            account: Some("Synthetic account label".into()),
            key: Some(OWNER.into()),
            expires_at: None,
        }
    }
    async fn login(&self, _: &str, _: &str) -> ApiResult<SessionStatus> {
        Ok(self.status())
    }
    async fn logout(&self) -> ApiResult<()> {
        Ok(())
    }
    async fn focus(&self) -> ApiResult<()> {
        Ok(())
    }
}

fn run(rows: usize) -> StoredRun {
    let mut run = StoredRun {
        header: RunHeader {
            id: Uuid::new_v4().to_string(),
            owner: OWNER.into(),
            tool: Tool::Workplace,
            source_name: "synthetic-private-filename.xlsx".into(),
            source_hash: None,
            phase: Phase::Review,
            updated_at: 0,
            message: "synthetic private message".into(),
            count: Counts::default(),
        },
        rows: (1..=rows).map(|number| {
            let record: domain::PreparedRow = serde_json::from_value(json!({
                "id": format!("synthetic-private-row-{number}"),
                "label": "synthetic private row label", "detail": "synthetic private row detail",
                "state": "ready", "message": "synthetic private row message",
                "operation": {"type": "workplace", "workplace": 16223},
                "candidates": [{"id": format!("m3:{number}:{number}"), "label": "synthetic private candidate"}],
                "targets": [{"sample":"m3", "record_id": number,"form_id": number,
                    "cd_id":"777", "name":"synthetic private name", "date":"2025-06-07", "cccd":"001201012345"}]
            })).unwrap();
            record.into()
        }).collect(),
    };
    run.update_counts();
    run
}

fn fixture(
    run: StoredRun,
) -> (
    tempfile::TempDir,
    Arc<Offline>,
    Arc<Controller>,
    Arc<AtomicBool>,
) {
    let base = tempfile::tempdir().unwrap();
    let auth = Arc::new(Offline::default());
    let allowed = Arc::new(AtomicBool::new(true));
    let jobs = Arc::new(Controller::new_with_license(
        auth.clone(),
        Store::open(&base.path().join("jobs.sqlite3")).unwrap(),
        || {},
        {
            let allowed = Arc::clone(&allowed);
            move || allowed.load(Ordering::Acquire)
        },
    ));
    {
        let mut state = jobs.state();
        state.owner = Some(OWNER.into());
        state.live.insert(run.header.tool, run);
    }
    (base, auth, jobs, allowed)
}

async fn completed(controller: &Controller) {
    tokio::time::timeout(Duration::from_secs(5), async {
        while controller.is_busy() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
}

#[test]
fn review_is_exact_and_tracks_local_validation_and_refusal() {
    let mut run = run(2);
    let id = run.header.id.clone();
    run.rows[0].record.requires_refusal_confirmation = true;
    let (_base, api, jobs, allowed) = fixture(run);
    assert!(jobs.mobile_share(&Uuid::new_v4().to_string()).is_err());
    let source = jobs.mobile_share(&id).unwrap();
    let original = source.progress().unwrap();
    assert_eq!(
        (
            original.phase.as_str(),
            original.total,
            original.processed,
            original.failed
        ),
        ("review", 2, 0, 0)
    );
    assert!(original.can_request_start);
    assert!(original.execution.is_none());
    assert!(original.file_index.is_none());
    assert!(original.file_count.is_none());
    let revision = original.revision.unwrap();
    assert_eq!(revision.len(), 64);
    assert!(revision.bytes().all(|b| b.is_ascii_hexdigit()));
    let serialized = serde_json::to_value(source.progress().unwrap()).unwrap();
    assert_eq!(
        serialized,
        json!({
            "phase": "review", "total": 2, "processed": 0, "failed": 0,
            "fileIndex": null, "fileCount": null, "execution": null, "canRequestStart": true
        })
    );
    assert!(!source.stop(&id));
    {
        let mut state = jobs.state();
        let run = state.live.get_mut(&Tool::Workplace).unwrap();
        run.rows[1].state = Mark::Choose;
        let mut second = serde_json::to_value(&run.rows[1].record).unwrap();
        second["candidates"].as_array_mut().unwrap().push(json!({
            "id": "m3:3:3", "label": "synthetic private other candidate"
        }));
        second["targets"].as_array_mut().unwrap().push(json!({
            "sample":"m3", "record_id": 3, "form_id": 3, "cd_id":"777",
            "name":"synthetic private name", "date":"2025-06-07", "cccd":"001201012345"
        }));
        second["state"] = json!("choose");
        run.rows[1].record = serde_json::from_value(second).unwrap();
        state.note_review_change();
    }
    assert!(!source.progress().unwrap().can_request_start);
    jobs.choose(&id, "synthetic-private-row-2", "m3:3:3")
        .unwrap();
    let changed = source.progress().unwrap();
    assert!(changed.can_request_start);
    assert_ne!(changed.revision.as_deref(), Some(revision.as_str()));
    jobs.choose(&id, "synthetic-private-row-2", "m3:2:2")
        .unwrap();
    let changed_again = source.progress().unwrap();
    assert!(changed_again.can_request_start);
    assert_ne!(changed.revision, changed_again.revision);
    allowed.store(false, Ordering::Release);
    assert!(!source.progress().unwrap().can_request_start);
    assert_eq!(api.writes.load(Ordering::Acquire), 0);
}

#[test]
fn a_preparing_share_can_stop_only_its_own_attempt() {
    let first = run(1);
    let id = first.header.id.clone();
    let (_base, _api, jobs, _) = fixture(first);
    let source = jobs.mobile_share(&id).unwrap();
    let unrelated_cancel = Arc::new(AtomicBool::new(false));
    {
        let mut state = jobs.state();
        state.set_active(Uuid::new_v4().to_string(), &unrelated_cancel);
        let unrelated = state.active.as_ref().unwrap().execution.to_string();
        drop(state);
        assert!(!source.progress().unwrap().can_request_start);
        assert!(!source.stop(&unrelated));
        assert!(!unrelated_cancel.load(Ordering::Acquire));
    }
    let preview_cancel = Arc::new(AtomicBool::new(false));
    {
        let mut state = jobs.state();
        state.live.get_mut(&Tool::Workplace).unwrap().header.phase = Phase::Preparing;
        state.set_active(id.clone(), &preview_cancel);
    }
    let preview = jobs.mobile_share(&id).unwrap();
    let preparing = preview.progress().unwrap();
    assert_eq!(preparing.phase, "preparing");
    assert!(preview.stop(preparing.execution.as_deref().unwrap()));
    assert!(preview_cancel.load(Ordering::Acquire));
    assert_eq!(preview.progress().unwrap().phase, "stopping");
}

#[tokio::test]
async fn stop_cannot_replay_after_resume_replacement_or_account_epoch_change() {
    let first = run(3);
    let id = first.header.id.clone();
    let (_base, api, jobs, _) = fixture(first);
    let source = jobs.mobile_share(&id).unwrap();
    jobs.start(&id, false).unwrap();
    tokio::time::timeout(Duration::from_secs(5), api.entered.notified())
        .await
        .unwrap();
    let first_execution = source.progress().unwrap().execution.unwrap();
    assert_ne!(first_execution, id);
    assert!(Uuid::parse_str(&first_execution).is_ok());
    assert!(!source.stop(&id));
    assert!(source.stop(&first_execution));
    assert_eq!(source.progress().unwrap().phase, "stopping");
    assert!(!source.stop(&first_execution));
    api.release.notify_one();
    completed(&jobs).await;
    let stopped = source.progress().unwrap();
    assert_eq!(stopped.phase, "stopped");
    assert_eq!(stopped.processed, 1);
    assert!(stopped.execution.is_none() && !stopped.can_request_start);
    assert!(jobs.mobile_share(&id).is_err());
    assert_eq!(api.writes.load(Ordering::Acquire), 1);

    // A local resume retains the pairing but always creates a fresh stop token.
    jobs.start(&id, false).unwrap();
    tokio::time::timeout(Duration::from_secs(5), api.entered.notified())
        .await
        .unwrap();
    let second_execution = source.progress().unwrap().execution.unwrap();
    assert_ne!(first_execution, second_execution);
    assert!(!source.stop(&first_execution));
    assert!(source.stop(&second_execution));
    api.release.notify_one();
    completed(&jobs).await;

    // Same account, same local run, but login changes the pairing's epoch.
    jobs.login("synthetic-only", "synthetic-only")
        .await
        .unwrap();
    assert!(source.progress().is_none());
    jobs.start(&id, false).unwrap();
    let resumed = jobs.mobile_share(&id).unwrap();
    tokio::time::timeout(Duration::from_secs(5), api.entered.notified())
        .await
        .unwrap();
    let third_execution = resumed.progress().unwrap().execution.unwrap();
    assert_ne!(second_execution, third_execution);
    assert!(!source.stop(&third_execution));
    assert!(!resumed.stop(&second_execution));
    api.release.notify_one();
    completed(&jobs).await;
    assert_eq!(resumed.progress().unwrap().phase, "finished");
    assert_eq!(api.writes.load(Ordering::Acquire), 3);

    // Same tool and account still cannot reuse the pairing for a replacement run.
    let replacement = run(1);
    let replacement_id = replacement.header.id.clone();
    jobs.set_live(&replacement);
    jobs.start(&replacement_id, false).unwrap();
    let new_source = jobs.mobile_share(&replacement_id).unwrap();
    let current = new_source.progress().unwrap().execution.unwrap();
    assert!(resumed.progress().is_none());
    assert!(!resumed.stop(&current));
    assert!(!new_source.stop(&second_execution));
    api.release.notify_one();
    completed(&jobs).await;
}
