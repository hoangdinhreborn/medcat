use super::*;
use serde_json::{Value, json};
use std::time::Duration;

const OWNER: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

#[derive(Default)]
struct Fake {
    writes: Mutex<Vec<String>>,
    hold: AtomicBool,
    entered: tokio::sync::Notify,
    released: tokio::sync::Notify,
    unknown: AtomicBool,
    extra_readback_mismatch: AtomicBool,
}

#[async_trait]
impl Medinet for Fake {
    async fn request(&self, r: RequestSpec) -> ApiResult<Value> {
        if r.kind == RequestKind::Write {
            self.writes.lock().unwrap().push(r.query["Id"].clone());
            if self.hold.swap(false, Ordering::AcqRel) {
                self.entered.notify_one();
                self.released.notified().await;
            }
            if self.unknown.load(Ordering::Acquire) {
                return Err(ApiError::new("write-unknown"));
            }
            if self.extra_readback_mismatch.load(Ordering::Acquire) {
                return Ok(
                    json!({"success":true,"unAuthorizedRequest":false,"error":null,"result":{"isSucceeded":true,"data":[{"Id":r.query["Id"].parse::<u64>().unwrap()}]}}),
                );
            }
            Ok(json!({"result":{"isSucceeded":true}}))
        } else if r.path.ends_with("PostDataWithDataOutput") {
            let data = if r.query["id"] == "1002176" {
                (1..=3)
                    .map(|n| {
                        json!({"Id": 90+n, "PhieuKhamId":80+n, "KSKDK_CDID":"777",
                    "KSKDK_DinhDanhCaNhan":format!("00120101234{n}"), "KSKDK_HoVaTen":"Hồ sơ giả",
                    "Age":41, "KSKDK_GioiTinh":263, "KSKDK_NgayKham":"2025-06-07T09:00:00Z"})
                    })
                    .collect::<Vec<_>>()
            } else {
                Vec::new()
            };
            Ok(json!({"result":{"data":data}}))
        } else {
            assert!(r.path.ends_with("FormViewerDataByRecord"));
            Ok(
                json!({"result":{"data":{"formData":[{"Id":777,"PhieuKhamId":r.query["record_id"],"TinhTrangThucHienXetNghiem":5351,"NgayKham":"2025-06-07T00:00:00","HinhThucChiTraKhamSK":"4039","HinhThucChiTraKhamSK_ChiTiet":"5083"}]}}}),
            )
        }
    }
}

#[async_trait]
impl Auth for Fake {
    fn status(&self) -> SessionStatus {
        SessionStatus {
            state: "active".into(),
            account: Some("Fixture".into()),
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

fn run(n: u64, form: u64, sample: &str) -> StoredRun {
    let record: domain::PreparedRow = serde_json::from_value(json!({
        "id": Uuid::new_v4().to_string(), "label":"Phiếu giả", "detail":"", "state":"ready", "message":"",
        "operation":{"type":"workplace","workplace":16223},
        "candidates":[{"id":format!("{sample}:{n}:{form}"),"label":"Phiếu giả"}],
        "targets":[{"sample":sample,"record_id":n,"form_id":form,"cd_id":"777", "name":"Hồ sơ giả","date":"2025-06-07", "cccd":"001201012345"}]
    })).unwrap();
    let mut run = StoredRun {
        header: RunHeader {
            id: Uuid::new_v4().to_string(),
            owner: OWNER.into(),
            tool: Tool::Workplace,
            source_name: format!("fixture-{n}.csv"),
            source_hash: None,
            phase: Phase::Review,
            updated_at: 0,
            message: String::new(),
            count: Counts::default(),
        },
        rows: vec![record.into()],
    };
    run.update_counts();
    run
}

fn fixture(runs: Vec<StoredRun>) -> (tempfile::TempDir, Arc<Fake>, Arc<Controller>, Vec<String>) {
    let ids: Vec<_> = runs.iter().map(|r| r.header.id.clone()).collect();
    let root = tempfile::tempdir().unwrap();
    let fake = Arc::new(Fake::default());
    let controller = Arc::new(Controller::new(
        fake.clone(),
        Store::open(&root.path().join("jobs.sqlite3")).unwrap(),
        || {},
    ));
    {
        let mut state = controller.state();
        state.owner = Some(OWNER.into());
        state.live.insert(Tool::Workplace, runs[0].clone());
        state.file_queue = Some(Queue {
            mode: Mode::Review,
            runs,
            seen: BTreeSet::from([ids[0].clone()]),
            message: String::new(),
        });
    }
    (root, fake, controller, ids)
}

#[test]
fn desktop_snapshot_serializes_admin_catalogs_and_queue_with_bridge_keys() {
    let (_root, _fake, jobs, ids) = fixture(vec![run(1, 81, "m3"), run(2, 82, "m3")]);
    let state = serde_json::to_value(jobs.snapshot()).unwrap();
    for field in ["provinces", "subjects", "locations"] {
        assert!(
            state["adminExtraCatalogs"][field]
                .as_array()
                .is_some_and(|items| !items.is_empty()),
            "missing catalogue {field}"
        );
    }
    assert_eq!(state["fileQueue"]["tool"], "workplace");
    assert_eq!(state["fileQueue"]["entries"][0]["id"], ids[0]);
    assert!(state.get("admin_extra_catalogs").is_none());
    assert!(state.get("file_queue").is_none());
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

#[tokio::test]
async fn mobile_queue_requires_all_reviews_tracks_files_and_cannot_escape_scope() {
    let (_root, fake, jobs, ids) = fixture(vec![run(1, 81, "m3"), run(2, 82, "m3")]);
    let source = jobs.mobile_share(&ids[0]).unwrap();
    let first_review = source.progress().unwrap();
    assert_eq!(first_review.file_count, Some(2));
    assert_eq!(first_review.file_index, Some(1));
    assert_eq!(first_review.total, 2);
    assert!(!first_review.can_request_start);
    jobs.select_file_queue(&ids[1]).unwrap();
    let second_review = source.progress().unwrap();
    assert_eq!(second_review.file_index, Some(2));
    assert!(second_review.can_request_start);
    jobs.select_file_queue(&ids[0]).unwrap();
    assert_eq!(source.progress().unwrap().revision, second_review.revision);
    assert!(fake.writes.lock().unwrap().is_empty());

    fake.hold.store(true, Ordering::Release);
    jobs.start_file_queue(&ids[0], false).unwrap();
    tokio::time::timeout(Duration::from_secs(5), fake.entered.notified())
        .await
        .unwrap();
    let first = source.progress().unwrap();
    assert_eq!(first.phase, "running");
    assert_eq!(first.file_index, Some(1));
    assert!(!first.can_request_start);
    fake.hold.store(true, Ordering::Release);
    fake.released.notify_one();
    tokio::time::timeout(Duration::from_secs(5), fake.entered.notified())
        .await
        .unwrap();
    let second = source.progress().unwrap();
    assert_eq!(second.file_index, Some(2));
    assert_eq!(second.execution, first.execution);
    assert_eq!(second.processed, 1);
    assert!(source.stop(first.execution.as_deref().unwrap()));
    fake.released.notify_one();
    completed(&jobs).await;
    assert_eq!(source.progress().unwrap().phase, "stopped");
    assert!(jobs.mobile_share(&ids[0]).is_err());
    jobs.clear_file_queue().unwrap();
    assert!(source.progress().is_none());
    assert!(!source.stop(first.execution.as_deref().unwrap()));
}

#[tokio::test]
async fn requires_review_and_blocks_duplicate_write_target_across_legacy_samples() {
    let (_root, fake, jobs, ids) = fixture(vec![run(1, 81, "m3"), run(2, 81, "m2")]);
    assert!(
        jobs.start_file_queue(&ids[0], false)
            .unwrap_err()
            .message
            .contains("từng tệp")
    );
    jobs.select_file_queue(&ids[1]).unwrap();
    assert!(
        jobs.start_file_queue(&ids[1], false)
            .unwrap_err()
            .message
            .contains("đã thay đổi")
    );
    assert!(
        jobs.start_file_queue(&ids[0], false)
            .unwrap_err()
            .message
            .contains("Trùng phiếu")
    );
    assert!(fake.writes.lock().unwrap().is_empty());
    assert!(jobs.store.list_runs(OWNER).unwrap().is_empty());
}

async fn prepare(
    tool: Tool,
    csv: impl Fn(u64) -> String,
    refuse_blanks: bool,
) -> (tempfile::TempDir, Arc<Fake>, Arc<Controller>, FileQueueView) {
    let (_root, fake, jobs, _) = fixture(vec![run(1, 81, "m3"), run(2, 82, "m3")]);
    jobs.clear_file_queue().unwrap();
    let files = jobs
        .accept_batch_files(
            OWNER,
            (1..=3)
                .map(|n| (format!("fixture-{n}.csv"), csv(n).into_bytes()))
                .collect(),
        )
        .unwrap();
    let input = PreviewInput {
        tool,
        from: "2025-06-01".into(),
        to: "2025-06-30".into(),
        list: None,
        file_id: None,
        sample: Some(if tool == Tool::Lookup { "m3" } else { "auto" }.into()),
        workplace: (tool == Tool::Workplace).then_some(16223),
        exam_method: None,
        payment: None,
        admin_extra: None,
        all: false,
        refuse_blanks,
    };
    jobs.preview_file_queue(input, files.into_iter().map(|f| f.id).collect())
        .unwrap();
    completed(&jobs).await;
    let view = jobs.snapshot().file_queue.unwrap();
    assert_eq!(view.tool, tool);
    (_root, fake, jobs, view)
}

#[tokio::test]
async fn lookup_saves_each_file_and_never_writes_to_medinet() {
    let (_root, fake, jobs, q) =
        prepare(Tool::Lookup, |n| format!("CCCD\n00120101234{n}\n"), false).await;
    assert_eq!(q.phase, "finished", "{}", q.message);
    assert!(jobs.start_file_queue(&q.entries[0].id, true).is_err());
    for entry in &q.entries {
        assert_eq!(entry.phase, Phase::Finished);
        let saved = jobs.store.load_run(OWNER, &entry.id).unwrap().unwrap();
        assert_eq!(saved.header.tool, Tool::Lookup);
        assert_eq!(saved.rows.len(), 1);
        assert_eq!(saved.rows[0].state, Mark::Done);
        jobs.select_file_queue(&entry.id).unwrap();
        assert_eq!(jobs.snapshot().jobs[&Tool::Lookup].id, entry.id);
    }
    assert!(fake.writes.lock().unwrap().is_empty());
}

#[tokio::test]
async fn conclusion_and_lab_previews_require_confirmation_and_create_individual_runs() {
    for tool in [Tool::Conclusion, Tool::Cls] {
        let (_root, fake, jobs, q) = prepare(
            tool,
            |n| {
                if tool == Tool::Conclusion {
                    format!("CCCD,Tuổi,Đề nghị\n00120101234{n},41,1\n")
                } else {
                    format!("Họ và tên,CCCD,Tuổi,ALT\nHồ sơ giả,00120101234{n},41,20\n")
                }
            },
            false,
        )
        .await;
        assert_eq!(q.phase, "review");
        for entry in &q.entries {
            jobs.select_file_queue(&entry.id).unwrap();
            let state = jobs.state();
            let run = &state.live[&tool];
            assert_eq!(run.header.phase, Phase::Review, "{}", run.header.message);
            assert_eq!(run.rows[0].state, Mark::Ready, "{}", run.rows[0].message);
        }
        assert!(fake.writes.lock().unwrap().is_empty());
        assert!(jobs.store.list_runs(OWNER).unwrap().is_empty());
        jobs.start_file_queue(&q.entries[0].id, false).unwrap();
        completed(&jobs).await;
        assert_eq!(*fake.writes.lock().unwrap(), ["91", "92", "93"]);
        let saved = jobs.store.list_runs(OWNER).unwrap();
        assert_eq!(saved.len(), 3);
        assert!(
            saved
                .iter()
                .all(|h| h.tool == tool && h.phase == Phase::Finished)
        );
    }
}

#[tokio::test]
async fn lab_refusal_in_any_file_requires_explicit_acknowledgement() {
    let (_root, fake, jobs, q) = prepare(
        Tool::Cls,
        |n| {
            format!(
                "Họ và tên,CCCD,Tuổi,ALT\nHồ sơ giả,00120101234{n},41,{}\n",
                if n == 3 { "" } else { "20" }
            )
        },
        true,
    )
    .await;
    assert!(q.requires_refusal_confirmation);
    for entry in &q.entries {
        jobs.select_file_queue(&entry.id).unwrap();
    }
    let err = jobs.start_file_queue(&q.entries[0].id, false).unwrap_err();
    assert!(
        err.message.contains("Từ chối xét nghiệm"),
        "{}",
        err.message
    );
    assert!(fake.writes.lock().unwrap().is_empty());
    assert!(jobs.store.list_runs(OWNER).unwrap().is_empty());
}

#[tokio::test]
async fn queue_extra_date_is_previewed_in_every_file_and_uncertain_readback_stops_queue() {
    let (_root, fake, jobs, _) = fixture(vec![run(1, 81, "m3"), run(2, 82, "m3")]);
    jobs.clear_file_queue().unwrap();
    fake.extra_readback_mismatch.store(true, Ordering::Release);
    let files = jobs
        .accept_batch_files(
            OWNER,
            (1..=3)
                .map(|n| {
                    (
                        format!("fixture-{n}.csv"),
                        format!("CCCD\n00120101234{n}\n").into_bytes(),
                    )
                })
                .collect(),
        )
        .unwrap();
    jobs.preview_file_queue(
        PreviewInput {
            tool: Tool::Workplace,
            from: "2025-06-01".into(),
            to: "2025-06-30".into(),
            list: None,
            file_id: None,
            sample: None,
            workplace: None,
            exam_method: None,
            payment: None,
            all: false,
            refuse_blanks: false,
            admin_extra: Some(domain::AdminExtra {
                exam_date: Some("2025-07-01".into()),
                ..Default::default()
            }),
        },
        files.into_iter().map(|file| file.id).collect(),
    )
    .unwrap();
    completed(&jobs).await;
    let queue = jobs.snapshot().file_queue.unwrap();
    assert_eq!(queue.phase, "review");
    for entry in &queue.entries {
        jobs.select_file_queue(&entry.id).unwrap();
        let state = jobs.state();
        let row = &state.live[&Tool::Workplace].rows[0];
        assert_eq!(row.state, Mark::Ready, "{}", row.message);
        assert_eq!(
            row.record.comparisons[0].changes[0].after.as_deref(),
            Some("2025-07-01T00:00:00")
        );
    }
    assert!(fake.writes.lock().unwrap().is_empty());
    jobs.start_file_queue(&queue.entries[0].id, false).unwrap();
    completed(&jobs).await;
    assert_eq!(*fake.writes.lock().unwrap(), ["81"]);
    assert_eq!(jobs.snapshot().file_queue.unwrap().phase, "stopped");
    assert_eq!(jobs.store.list_runs(OWNER).unwrap().len(), 1);
}

#[tokio::test]
async fn three_csv_sources_preview_read_only_before_any_confirmation() {
    let (_root, fake, jobs, _) = fixture(vec![run(1, 81, "m3"), run(2, 82, "m3")]);
    jobs.clear_file_queue().unwrap();
    let files = jobs
        .accept_batch_files(
            OWNER,
            (1..=3)
                .map(|n| {
                    (
                        format!("fixture-{n}.csv"),
                        format!("CCCD\n00120101234{n}\n").into_bytes(),
                    )
                })
                .collect(),
        )
        .unwrap();
    let input = PreviewInput {
        tool: Tool::Workplace,
        from: "2025-06-01".into(),
        to: "2025-06-30".into(),
        list: None,
        file_id: None,
        sample: None,
        workplace: Some(16223),
        exam_method: None,
        payment: None,
        admin_extra: None,
        all: false,
        refuse_blanks: false,
    };
    jobs.preview_file_queue(input, files.iter().map(|f| f.id.clone()).collect())
        .unwrap();
    completed(&jobs).await;
    let q = jobs.snapshot().file_queue.unwrap();
    assert_eq!(q.phase, "review");
    for (index, entry) in q.entries.iter().enumerate() {
        assert_eq!(entry.name, files[index].name);
        assert_eq!(entry.phase, Phase::Review);
        jobs.select_file_queue(&entry.id).unwrap();
        let live = jobs.state().live.get(&Tool::Workplace).unwrap().clone();
        assert_eq!(live.rows.len(), 1, "{}", live.header.message);
        assert_eq!(live.rows[0].state, Mark::Ready, "{}", live.rows[0].message);
        assert!(
            jobs.store
                .verify_source(OWNER, live.header.source_hash.as_deref().unwrap())
                .unwrap()
        );
    }
    assert!(fake.writes.lock().unwrap().is_empty());
    assert!(jobs.store.list_runs(OWNER).unwrap().is_empty());
}

#[tokio::test]
async fn runs_three_in_order_and_persists_history_separately() {
    let (_root, fake, jobs, ids) =
        fixture(vec![run(1, 81, "m3"), run(2, 82, "m3"), run(3, 83, "m3")]);
    for id in &ids[1..] {
        jobs.select_file_queue(id).unwrap();
    }
    fake.hold.store(true, Ordering::Release);
    jobs.start_file_queue(&ids[0], false).unwrap();
    tokio::time::timeout(Duration::from_secs(3), fake.entered.notified())
        .await
        .unwrap();
    assert_eq!(*fake.writes.lock().unwrap(), ["81"]);
    assert_eq!(jobs.store.list_runs(OWNER).unwrap().len(), 1);
    fake.released.notify_one();
    completed(&jobs).await;
    assert_eq!(*fake.writes.lock().unwrap(), ["81", "82", "83"]);
    for id in ids {
        assert_eq!(
            jobs.store.load_run(OWNER, &id).unwrap().unwrap().rows[0].state,
            Mark::Done
        );
    }
    assert_eq!(jobs.snapshot().file_queue.unwrap().phase, "finished");
}

#[tokio::test]
async fn stop_and_ambiguous_write_never_start_the_next_file() {
    for uncertain in [false, true] {
        let (_root, fake, jobs, ids) = fixture(vec![run(1, 81, "m3"), run(2, 82, "m3")]);
        jobs.select_file_queue(&ids[1]).unwrap();
        fake.hold.store(true, Ordering::Release);
        fake.unknown.store(uncertain, Ordering::Release);
        jobs.start_file_queue(&ids[0], false).unwrap();
        tokio::time::timeout(Duration::from_secs(3), fake.entered.notified())
            .await
            .unwrap();
        if !uncertain {
            jobs.stop(&ids[0]).unwrap();
        }
        fake.released.notify_one();
        completed(&jobs).await;
        assert_eq!(*fake.writes.lock().unwrap(), ["81"]);
        assert!(jobs.store.load_run(OWNER, &ids[1]).unwrap().is_none());
        assert_eq!(jobs.snapshot().file_queue.unwrap().phase, "stopped");
        if uncertain {
            assert_eq!(
                jobs.store.load_run(OWNER, &ids[0]).unwrap().unwrap().rows[0].state,
                Mark::Unknown
            );
            jobs.clear_file_queue().unwrap();
            assert!(jobs.restore(Tool::Workplace, Some(&ids[0]), None).is_ok());
            assert!(jobs.start(&ids[0], false).is_err());
        }
    }
}
