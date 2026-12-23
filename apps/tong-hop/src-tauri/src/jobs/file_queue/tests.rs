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
    rejected: AtomicBool,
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
            if self.rejected.load(Ordering::Acquire) {
                return Err(ApiError::new("write-rejected"));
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

fn single_controller(run: StoredRun) -> (tempfile::TempDir, Arc<Fake>, Arc<Controller>) {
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
        state.live.insert(run.header.tool, run);
    }
    (root, fake, controller)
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
    // The last file finished its final write after the stop request, so the
    // queue has no resumable work left and reports finished to the phone.
    assert_eq!(source.progress().unwrap().phase, "finished");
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
async fn queue_duplicate_error_names_rows_files_and_skipping_row_unblocks_queue() {
    let mut first = run(1, 81, "m3");
    first.header.source_name = "ho-so-a.csv".into();
    first.rows[0].record.label = "Nguyễn Văn A".into();
    first.rows[0].record.detail = "Dòng 7 · CCCD 001".into();
    let mut second = run(2, 81, "m3");
    second.header.source_name = "ho-so-b.csv".into();
    second.rows[0].record.label = "Trần Thị B".into();
    second.rows[0].record.detail = "Dòng 9 · CCCD 002".into();
    let (_root, fake, jobs, ids) = fixture(vec![first, second]);
    let first_row = jobs.state().live[&Tool::Workplace].rows[0].record.id.clone();
    {
        let snap = jobs.snapshot();
        let job = &snap.jobs[&Tool::Workplace];
        assert_eq!(
            job.rows[0].duplicate_with,
            ["Tệp 2 (ho-so-b.csv) · Dòng 9 (Trần Thị B)"]
        );
    }
    jobs.select_file_queue(&ids[1]).unwrap();
    let second_row = jobs.state().live[&Tool::Workplace].rows[0].record.id.clone();
    {
        let snap = jobs.snapshot();
        let job = &snap.jobs[&Tool::Workplace];
        assert_eq!(
            job.rows[0].duplicate_with,
            ["Tệp 1 (ho-so-a.csv) · Dòng 7 (Nguyễn Văn A)"]
        );
    }
    jobs.select_file_queue(&ids[0]).unwrap();
    let error = jobs.start_file_queue(&ids[0], false).unwrap_err();
    assert_eq!(error.code, "invalid-input");
    assert_eq!(
        error.message,
        "Trùng phiếu: Tệp 1 (ho-so-a.csv) · Dòng 7 (Nguyễn Văn A) và Tệp 2 (ho-so-b.csv) · Dòng 9 (Trần Thị B) cùng trỏ tới phiếu “Phiếu giả”. Chọn phiếu khác hoặc bỏ qua một dòng. Không ghi hàng đợi."
    );
    assert!(fake.writes.lock().unwrap().is_empty());
    assert!(jobs.store.list_runs(OWNER).unwrap().is_empty());

    jobs.skip_row(&ids[0], &first_row).unwrap();
    {
        let snap = jobs.snapshot();
        let job = &snap.jobs[&Tool::Workplace];
        assert_eq!(job.rows[0].state, Mark::Skipped);
        assert_eq!(job.rows[0].message, "Đã bỏ qua dòng này.");
        assert!(job.rows[0].duplicate_with.is_empty());
        assert!(job.message.contains("Đã bỏ qua tất cả dòng còn chờ ghi của tệp này."));
        assert_eq!(snap.file_queue.as_ref().unwrap().entries[0].phase, Phase::Review);
    }
    jobs.select_file_queue(&ids[1]).unwrap();
    assert!(
        jobs.snapshot().jobs[&Tool::Workplace].rows[0]
            .duplicate_with
            .is_empty()
    );
    jobs.select_file_queue(&ids[0]).unwrap();
    jobs.start_file_queue(&ids[0], false).unwrap();
    completed(&jobs).await;
    assert_eq!(*fake.writes.lock().unwrap(), ["81"]);
    let skipped = jobs.store.load_run(OWNER, &ids[0]).unwrap().unwrap();
    assert_eq!(skipped.header.phase, Phase::Finished);
    assert_eq!(skipped.rows[0].state, Mark::Skipped);
    let written = jobs.store.load_run(OWNER, &ids[1]).unwrap().unwrap();
    assert_eq!(written.header.phase, Phase::Finished);
    assert_eq!(written.rows[0].state, Mark::Done);
    assert_eq!(written.rows[0].record.id, second_row);
}

#[tokio::test]
async fn queue_skip_restore_updates_markers_and_rejects_empty_or_finished_queue_edits() {
    let (_root, fake, jobs, ids) = fixture(vec![run(1, 81, "m3"), run(2, 81, "m3")]);
    let first_row = jobs.state().live[&Tool::Workplace].rows[0].record.id.clone();
    jobs.select_file_queue(&ids[1]).unwrap();
    let second_row = jobs.state().live[&Tool::Workplace].rows[0].record.id.clone();
    jobs.skip_row(&ids[1], &second_row).unwrap();
    assert!(
        jobs.snapshot().jobs[&Tool::Workplace].rows[0]
            .duplicate_with
            .is_empty()
    );
    jobs.restore_row(&ids[1], &second_row).unwrap();
    {
        let snap = jobs.snapshot();
        let job = &snap.jobs[&Tool::Workplace];
        assert_eq!(job.rows[0].state, Mark::Ready);
        assert_eq!(job.rows[0].message, "Đã khôi phục dòng.");
        assert_eq!(
            job.rows[0].duplicate_with,
            ["Tệp 1 (fixture-1.csv) · Dòng 1 (Phiếu giả)"]
        );
    }
    jobs.select_file_queue(&ids[0]).unwrap();
    jobs.skip_row(&ids[0], &first_row).unwrap();
    jobs.select_file_queue(&ids[1]).unwrap();
    jobs.skip_row(&ids[1], &second_row).unwrap();
    jobs.select_file_queue(&ids[0]).unwrap();
    let error = jobs.start_file_queue(&ids[0], false).unwrap_err();
    assert_eq!(
        error.message,
        "Không có dòng sẵn sàng để ghi. Không ghi hàng đợi."
    );
    assert!(fake.writes.lock().unwrap().is_empty());
    assert!(jobs.store.list_runs(OWNER).unwrap().is_empty());

    jobs.select_file_queue(&ids[1]).unwrap();
    jobs.restore_row(&ids[1], &second_row).unwrap();
    jobs.select_file_queue(&ids[0]).unwrap();
    jobs.start_file_queue(&ids[0], false).unwrap();
    completed(&jobs).await;
    assert_eq!(*fake.writes.lock().unwrap(), ["81"]);
    assert_eq!(jobs.snapshot().file_queue.unwrap().phase, "finished");
    let live_id = jobs.snapshot().jobs[&Tool::Workplace].id.clone();
    let error = jobs.skip_row(&live_id, &second_row).unwrap_err();
    assert!(error.message.contains("hàng đợi đang xem xét"), "{}", error.message);
    let error = jobs.restore_row(&live_id, &first_row).unwrap_err();
    assert!(error.message.contains("hàng đợi đang xem xét"), "{}", error.message);
}

#[test]
fn skip_and_restore_choose_row_returns_to_choose_or_ready() {
    let mut choose = run(1, 81, "m3");
    choose.rows[0].state = Mark::Choose;
    choose.rows[0].message = "Chọn đúng phiếu trước khi ghi.".into();
    choose.rows[0].record.candidates.push(domain::Candidate {
        id: "m3:2:82".into(),
        label: "Phiếu khác".into(),
    });
    choose.update_counts();
    let (_root, _fake, jobs, ids) = fixture(vec![choose]);
    let row_id = jobs.state().live[&Tool::Workplace].rows[0].record.id.clone();
    jobs.skip_row(&ids[0], &row_id).unwrap();
    {
        let state = jobs.state();
        let run = &state.live[&Tool::Workplace];
        assert_eq!(run.rows[0].state, Mark::Skipped);
        assert_eq!(run.header.phase, Phase::Review);
    }
    assert_eq!(jobs.snapshot().jobs[&Tool::Workplace].phase, Phase::Review);
    jobs.restore_row(&ids[0], &row_id).unwrap();
    {
        let state = jobs.state();
        let run = &state.live[&Tool::Workplace];
        assert_eq!(run.rows[0].state, Mark::Choose);
        assert_eq!(run.rows[0].message, "Chọn đúng phiếu trước khi ghi.");
    }
    jobs.choose(&ids[0], &row_id, "m3:2:82").unwrap();
    assert_eq!(
        jobs.state().live[&Tool::Workplace].rows[0].state,
        Mark::Ready
    );
    jobs.skip_row(&ids[0], &row_id).unwrap();
    jobs.restore_row(&ids[0], &row_id).unwrap();
    {
        let state = jobs.state();
        let run = &state.live[&Tool::Workplace];
        assert_eq!(run.rows[0].state, Mark::Ready);
        assert_eq!(run.rows[0].choice.as_deref(), Some("m3:2:82"));
        assert_eq!(run.header.phase, Phase::Review);
    }
    assert!(jobs.skip_row(&ids[0], "missing").is_err());
    assert!(jobs.restore_row(&ids[0], &row_id).is_err());
}

#[tokio::test]
async fn single_start_duplicate_error_names_rows_and_skip_clears_markers() {
    let mut base = run(1, 81, "m3");
    base.rows[0].record.label = "Nguyễn Văn A".into();
    base.rows[0].record.detail = "Dòng 7 · CCCD 001".into();
    let mut extra = run(2, 81, "m3");
    extra.rows[0].record.label = "Trần Thị B".into();
    extra.rows[0].record.detail = "Dòng 9 · CCCD 002".into();
    let second_row = extra.rows[0].record.id.clone();
    base.rows.push(extra.rows.remove(0));
    base.update_counts();
    let (_root, fake, jobs) = single_controller(base);
    let job_id = jobs.state().live[&Tool::Workplace].header.id.clone();
    let error = jobs.start(&job_id, false).unwrap_err();
    assert_eq!(error.code, "invalid-input");
    assert_eq!(
        error.message,
        "Trùng phiếu: Dòng 7 (Nguyễn Văn A) và Dòng 9 (Trần Thị B) cùng trỏ tới phiếu “Phiếu giả”. Chọn phiếu khác hoặc bỏ qua một dòng."
    );
    {
        let snap = jobs.snapshot();
        let job = &snap.jobs[&Tool::Workplace];
        assert_eq!(job.rows[0].duplicate_with, ["Dòng 9 (Trần Thị B)"]);
        assert_eq!(job.rows[1].duplicate_with, ["Dòng 7 (Nguyễn Văn A)"]);
    }
    assert!(fake.writes.lock().unwrap().is_empty());
    jobs.skip_row(&job_id, &second_row).unwrap();
    {
        let snap = jobs.snapshot();
        let job = &snap.jobs[&Tool::Workplace];
        assert_eq!(job.phase, Phase::Review);
        assert_eq!(job.rows[1].state, Mark::Skipped);
        assert!(job.rows.iter().all(|row| row.duplicate_with.is_empty()));
    }
    jobs.start(&job_id, false).unwrap();
    completed(&jobs).await;
    assert_eq!(*fake.writes.lock().unwrap(), ["81"]);
    let saved = jobs.store.load_run(OWNER, &job_id).unwrap().unwrap();
    assert_eq!(saved.header.phase, Phase::Finished);
    assert_eq!(saved.rows[0].state, Mark::Done);
    assert_eq!(saved.rows[1].state, Mark::Skipped);
}

#[tokio::test]
async fn single_skip_all_rows_keeps_unsaved_preview_in_review_and_blocks_start() {
    let (_root, fake, jobs) = single_controller(run(1, 81, "m3"));
    let job_id = jobs.state().live[&Tool::Workplace].header.id.clone();
    let row_id = jobs.state().live[&Tool::Workplace].rows[0].record.id.clone();
    assert!(jobs.history().unwrap().is_empty());
    jobs.skip_row(&job_id, &row_id).unwrap();
    {
        let snap = jobs.snapshot();
        let job = &snap.jobs[&Tool::Workplace];
        assert_eq!(job.phase, Phase::Review);
        assert_eq!(job.rows[0].state, Mark::Skipped);
        assert_eq!(job.rows[0].message, "Đã bỏ qua dòng này.");
        assert_eq!(job.message, "Đã bỏ qua tất cả dòng còn chờ ghi.");
        assert_eq!(job.completed, job.total);
    }
    assert!(jobs.history().unwrap().is_empty());
    let error = jobs.start(&job_id, false).unwrap_err();
    assert!(error.message.contains("Không có dòng sẵn sàng để ghi."));
    assert!(fake.writes.lock().unwrap().is_empty());
    jobs.restore_row(&job_id, &row_id).unwrap();
    {
        let snap = jobs.snapshot();
        let job = &snap.jobs[&Tool::Workplace];
        assert_eq!(job.phase, Phase::Review);
        assert_eq!(job.rows[0].state, Mark::Ready);
        assert_eq!(job.rows[0].message, "Đã khôi phục dòng.");
    }
    assert!(jobs.restore_row(&job_id, &row_id).is_err());
}

#[test]
fn single_skip_and_restore_persist_phase_and_draft_state() {
    let mut paused = run(1, 81, "m3");
    paused.header.phase = Phase::Paused;
    paused.header.message = "Đã tạm dừng.".into();
    paused.update_counts();
    let id = paused.header.id.clone();
    let row_id = paused.rows[0].record.id.clone();
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(&root.path().join("jobs.sqlite3")).unwrap();
    store.create_run(&paused.header, &paused.rows).unwrap();
    let jobs = Arc::new(Controller::new(Arc::new(Fake::default()), store, || {}));
    {
        let mut state = jobs.state();
        state.owner = Some(OWNER.into());
        state.live.insert(Tool::Workplace, paused.clone());
        state.drafts.insert(Tool::Workplace, paused.header.clone());
    }
    assert!(
        jobs.history()
            .unwrap()
            .iter()
            .any(|entry| entry.id == id && entry.resumable)
    );
    jobs.skip_row(&id, &row_id).unwrap();
    {
        let snap = jobs.snapshot();
        let job = &snap.jobs[&Tool::Workplace];
        assert_eq!(job.phase, Phase::Finished);
        assert_eq!(job.rows[0].state, Mark::Skipped);
        assert!(snap.drafts.is_empty());
        let saved = jobs.store.load_run(OWNER, &id).unwrap().unwrap();
        assert_eq!(saved.header.phase, Phase::Finished);
        assert_eq!(saved.header.count.remaining, 0);
        assert_eq!(saved.rows[0].state, Mark::Skipped);
        let entry = jobs
            .history()
            .unwrap()
            .into_iter()
            .find(|entry| entry.id == id)
            .unwrap();
        assert_eq!(entry.phase, Phase::Finished);
        assert!(!entry.resumable);
    }
    jobs.restore_row(&id, &row_id).unwrap();
    {
        let snap = jobs.snapshot();
        let job = &snap.jobs[&Tool::Workplace];
        assert_eq!(job.phase, Phase::Paused);
        assert_eq!(job.rows[0].state, Mark::Ready);
        assert_eq!(job.rows[0].message, "Đã khôi phục dòng.");
        assert!(snap.drafts.contains_key(&Tool::Workplace));
        let saved = jobs.store.load_run(OWNER, &id).unwrap().unwrap();
        assert_eq!(saved.header.phase, Phase::Paused);
        assert_eq!(saved.rows[0].state, Mark::Ready);
        let entry = jobs
            .history()
            .unwrap()
            .into_iter()
            .find(|entry| entry.id == id)
            .unwrap();
        assert_eq!(entry.phase, Phase::Paused);
        assert!(entry.resumable);
    }
}

#[test]
fn delete_history_is_owner_scoped_and_cleans_live_state() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(&root.path().join("jobs.sqlite3")).unwrap();
    let first = run(1, 81, "m3");
    let mut second = run(2, 82, "m3");
    second.header.phase = Phase::Paused;
    second.update_counts();
    const FOREIGN: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    let mut foreign = run(3, 83, "m3");
    foreign.header.owner = FOREIGN.into();
    let first_id = first.header.id.clone();
    let second_id = second.header.id.clone();
    let foreign_id = foreign.header.id.clone();
    store.create_run(&first.header, &first.rows).unwrap();
    store.create_run(&second.header, &second.rows).unwrap();
    store.create_run(&foreign.header, &foreign.rows).unwrap();
    let jobs = Arc::new(Controller::new(Arc::new(Fake::default()), store, || {}));
    {
        let mut state = jobs.state();
        state.owner = Some(OWNER.into());
        state.live.insert(Tool::Workplace, second.clone());
        state
            .drafts
            .insert(Tool::Workplace, second.header.clone());
        state.missing_sources.insert(second_id.clone());
    }
    assert!(jobs.history_details(&first_id).is_ok());
    jobs.delete_history(&first_id).unwrap();
    assert!(jobs.store.load_run(OWNER, &first_id).unwrap().is_none());
    assert!(jobs.history_details(&first_id).is_err());
    assert!(!jobs.history().unwrap().iter().any(|item| item.id == first_id));
    assert!(jobs.store.load_run(OWNER, &second_id).unwrap().is_some());

    assert!(jobs.delete_history(&foreign_id).is_err());
    assert!(jobs.store.has_run(FOREIGN, &foreign_id).unwrap());
    assert!(jobs.store.load_run(OWNER, &foreign_id).unwrap().is_none());
    assert!(jobs.delete_history("missing").is_err());

    jobs.delete_history(&second_id).unwrap();
    assert!(jobs.store.load_run(OWNER, &second_id).unwrap().is_none());
    {
        let state = jobs.state();
        assert!(!state.live.contains_key(&Tool::Workplace));
        assert!(!state.drafts.contains_key(&Tool::Workplace));
        assert!(!state.missing_sources.contains(&second_id));
    }
    let snap = jobs.snapshot();
    assert!(snap.jobs.is_empty());
    assert!(snap.drafts.is_empty());
    assert!(jobs.delete_history(&second_id).is_err());

    let third = run(4, 84, "m3");
    let third_id = third.header.id.clone();
    jobs.store.create_run(&third.header, &third.rows).unwrap();
    jobs.state()
        .set_active("other".into(), &Arc::new(AtomicBool::new(false)));
    assert_eq!(jobs.delete_history(&third_id).unwrap_err().code, "busy");
    assert!(jobs.store.has_run(OWNER, &third_id).unwrap());
    jobs.state().active = None;
    let mut running = third.clone();
    running.header.phase = Phase::Running;
    jobs.state().live.insert(Tool::Workplace, running);
    let error = jobs.delete_history(&third_id).unwrap_err();
    assert!(
        error.message.contains("Không thể xóa lô đang chạy"),
        "{}",
        error.message
    );
    assert!(jobs.store.has_run(OWNER, &third_id).unwrap());

    let preview = run(5, 85, "m3");
    let preview_id = preview.header.id.clone();
    jobs.state().live.insert(Tool::Workplace, preview);
    jobs.delete_history(&preview_id).unwrap();
    assert!(!jobs.state().live.contains_key(&Tool::Workplace));
    assert!(jobs.store.load_run(OWNER, &preview_id).unwrap().is_none());
}

#[tokio::test]
async fn delete_history_updates_queue_selection_and_clears_empty_queue() {
    let (_root, fake, jobs, ids) = fixture(vec![run(1, 81, "m3"), run(2, 82, "m3")]);
    jobs.delete_history(&ids[0]).unwrap();
    {
        let snap = jobs.snapshot();
        let queue = snap.file_queue.unwrap();
        assert_eq!(queue.entries.len(), 1);
        assert_eq!(queue.entries[0].id, ids[1]);
        assert_eq!(snap.jobs[&Tool::Workplace].id, ids[1]);
    }
    jobs.start_file_queue(&ids[1], false).unwrap();
    completed(&jobs).await;
    assert_eq!(*fake.writes.lock().unwrap(), ["82"]);
    assert_eq!(jobs.store.list_runs(OWNER).unwrap().len(), 1);

    let (_root2, _fake2, jobs2, ids2) = fixture(vec![run(1, 81, "m3"), run(2, 82, "m3")]);
    jobs2.delete_history(&ids2[0]).unwrap();
    jobs2.delete_history(&ids2[1]).unwrap();
    let snap = jobs2.snapshot();
    assert!(snap.file_queue.is_none());
    assert!(snap.jobs.is_empty());
    assert!(jobs2.store.list_runs(OWNER).unwrap().is_empty());

    let (_root3, _fake3, jobs3, ids3) = fixture(vec![run(1, 81, "m3"), run(2, 82, "m3")]);
    {
        let mut state = jobs3.state();
        state.file_queue.as_mut().unwrap().runs[0].header.phase = Phase::Running;
        state.live.get_mut(&Tool::Workplace).unwrap().header.phase = Phase::Running;
    }
    let error = jobs3.delete_history(&ids3[0]).unwrap_err();
    assert!(
        error.message.contains("Không thể xóa lô đang chạy"),
        "{}",
        error.message
    );
    assert!(jobs3.snapshot().file_queue.is_some());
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

#[tokio::test]
async fn resume_queue_continues_after_stop_without_rewriting_finished_file() {
    let (_root, fake, jobs, ids) = fixture(vec![run(1, 81, "m3"), run(2, 82, "m3")]);
    jobs.select_file_queue(&ids[1]).unwrap();
    fake.hold.store(true, Ordering::Release);
    jobs.start_file_queue(&ids[0], false).unwrap();
    tokio::time::timeout(Duration::from_secs(3), fake.entered.notified())
        .await
        .unwrap();
    jobs.stop(&ids[0]).unwrap();
    fake.released.notify_one();
    completed(&jobs).await;
    assert_eq!(*fake.writes.lock().unwrap(), ["81"]);
    let view = jobs.snapshot().file_queue.unwrap();
    assert_eq!(view.phase, "stopped");
    assert_eq!(view.entries[0].phase, Phase::Finished);
    assert_eq!(view.entries[1].phase, Phase::Review);
    let shown = &jobs.snapshot().jobs[&Tool::Workplace];
    assert_eq!(shown.id, ids[1]);
    assert_eq!(shown.phase, Phase::Review);

    jobs.resume_file_queue(false).unwrap();
    completed(&jobs).await;
    assert_eq!(*fake.writes.lock().unwrap(), ["81", "82"]);
    let view = jobs.snapshot().file_queue.unwrap();
    assert_eq!(view.phase, "finished");
    assert!(view.entries.iter().all(|entry| entry.phase == Phase::Finished));
    let first = jobs.store.load_run(OWNER, &ids[0]).unwrap().unwrap();
    assert_eq!(first.rows[0].state, Mark::Done);
    let second = jobs.store.load_run(OWNER, &ids[1]).unwrap().unwrap();
    assert_eq!(second.rows[0].state, Mark::Done);
    assert!(jobs.resume_file_queue(false).is_err());
}

#[tokio::test]
async fn resume_mid_file_writes_only_pending_rows_once() {
    let mut first = run(1, 81, "m3");
    let second_row = run(2, 82, "m3");
    first.rows.extend(second_row.rows);
    first.update_counts();
    let first_id = first.header.id.clone();
    let (_root, fake, jobs, _) = fixture(vec![first]);
    fake.hold.store(true, Ordering::Release);
    jobs.start_file_queue(&first_id, false).unwrap();
    tokio::time::timeout(Duration::from_secs(3), fake.entered.notified())
        .await
        .unwrap();
    jobs.stop(&first_id).unwrap();
    fake.released.notify_one();
    completed(&jobs).await;
    assert_eq!(*fake.writes.lock().unwrap(), ["81"]);
    let saved = jobs.store.load_run(OWNER, &first_id).unwrap().unwrap();
    assert_eq!(saved.rows[0].state, Mark::Done);
    assert_eq!(saved.rows[1].state, Mark::Ready);
    assert_eq!(saved.header.phase, Phase::Paused);
    assert_eq!(jobs.snapshot().file_queue.unwrap().phase, "stopped");

    jobs.resume_file_queue(false).unwrap();
    completed(&jobs).await;
    assert_eq!(*fake.writes.lock().unwrap(), ["81", "82"]);
    let saved = jobs.store.load_run(OWNER, &first_id).unwrap().unwrap();
    assert!(saved.rows.iter().all(|row| row.state == Mark::Done));
    assert_eq!(saved.header.phase, Phase::Finished);
    assert_eq!(jobs.snapshot().file_queue.unwrap().phase, "finished");
}

#[tokio::test]
async fn resume_refuses_ambiguous_rows_until_reconciled() {
    let (_root, fake, jobs, ids) = fixture(vec![run(1, 81, "m3"), run(2, 82, "m3")]);
    jobs.select_file_queue(&ids[1]).unwrap();
    fake.unknown.store(true, Ordering::Release);
    jobs.start_file_queue(&ids[0], false).unwrap();
    completed(&jobs).await;
    assert_eq!(*fake.writes.lock().unwrap(), ["81"]);
    assert_eq!(jobs.snapshot().file_queue.unwrap().phase, "stopped");
    let err = jobs.resume_file_queue(false).unwrap_err();
    assert_eq!(err.code, "checkpoint");
    assert_eq!(*fake.writes.lock().unwrap(), ["81"]);

    let row_id = jobs.store.load_run(OWNER, &ids[0]).unwrap().unwrap().rows[0]
        .record
        .id
        .clone();
    fake.unknown.store(false, Ordering::Release);
    jobs.reconcile(&ids[0], &row_id, Mark::Skipped).unwrap();
    jobs.resume_file_queue(false).unwrap();
    completed(&jobs).await;
    assert_eq!(*fake.writes.lock().unwrap(), ["81", "82"]);
    let view = jobs.snapshot().file_queue.unwrap();
    assert_eq!(view.phase, "finished");
    assert!(view.entries.iter().all(|entry| entry.phase == Phase::Finished));
}

#[tokio::test]
async fn recovered_interrupted_queue_requires_reconciliation_before_resuming() {
    let mut job = run(1, 81, "m3");
    let pending = run(2, 82, "m3");
    job.rows.extend(pending.rows);
    job.update_counts();
    job.rows[0].state = Mark::Working;
    job.header.phase = Phase::Running;
    job.update_counts();
    let run_id = job.header.id.clone();
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(&root.path().join("jobs.sqlite3")).unwrap();
    let queue = Queue {
        mode: Mode::Running,
        runs: vec![job],
        seen: BTreeSet::from([run_id.clone()]),
        message: String::new(),
    }
    .recover(&store, OWNER)
    .unwrap();
    assert_eq!(queue.mode, Mode::Stopped);
    assert_eq!(queue.runs[0].header.phase, Phase::Paused);
    assert_eq!(queue.runs[0].rows[0].state, Mark::Unknown);
    assert_eq!(queue.runs[0].rows[1].state, Mark::Ready);
    store
        .create_run(&queue.runs[0].header, &queue.runs[0].rows)
        .unwrap();

    let fake = Arc::new(Fake::default());
    let jobs = Arc::new(Controller::new(fake.clone(), store, || {}));
    {
        let mut state = jobs.state();
        state.owner = Some(OWNER.into());
        state.live.insert(Tool::Workplace, queue.runs[0].clone());
        state.file_queue = Some(queue);
    }
    let err = jobs.resume_file_queue(false).unwrap_err();
    assert_eq!(err.code, "checkpoint");
    assert!(fake.writes.lock().unwrap().is_empty());

    let row_id = jobs.snapshot().jobs[&Tool::Workplace].rows[0].id.clone();
    jobs.reconcile(&run_id, &row_id, Mark::Skipped).unwrap();
    jobs.resume_file_queue(false).unwrap();
    completed(&jobs).await;
    assert_eq!(*fake.writes.lock().unwrap(), ["82"]);
    let saved = jobs.store.load_run(OWNER, &run_id).unwrap().unwrap();
    assert_eq!(saved.rows[0].state, Mark::Skipped);
    assert_eq!(saved.rows[1].state, Mark::Done);
    assert_eq!(jobs.snapshot().file_queue.unwrap().phase, "finished");
}

#[test]
fn file_queue_accepts_only_two_or_three_distinct_files() {
    let (_root, _fake, jobs, _) = fixture(vec![run(1, 81, "m3"), run(2, 82, "m3")]);
    jobs.clear_file_queue().unwrap();
    let make = |n: u64| (format!("fixture-{n}.csv"), format!("CCCD\n00120101234{n}\n").into_bytes());
    assert!(jobs.accept_batch_files(OWNER, vec![make(1)]).is_err());
    assert!(jobs.accept_batch_files(OWNER, (1..=4).map(make).collect()).is_err());
    let files = jobs
        .accept_batch_files(OWNER, (1..=3).map(make).collect())
        .unwrap();
    assert_eq!(files.len(), 3);

    let input = PreviewInput {
        tool: Tool::Lookup,
        from: "2025-06-01".into(),
        to: "2025-06-30".into(),
        list: None,
        file_id: None,
        sample: Some("m3".into()),
        workplace: None,
        exam_method: None,
        payment: None,
        admin_extra: None,
        all: false,
        refuse_blanks: false,
    };
    let ids: Vec<_> = files.iter().map(|file| file.id.clone()).collect();
    let error = jobs
        .preview_file_queue(input, vec![ids[0].clone()])
        .unwrap_err();
    assert!(error.message.contains("2–3 tệp"), "{}", error.message);
    assert!(jobs.snapshot().file_queue.is_none());
    assert!(jobs.store.list_runs(OWNER).unwrap().is_empty());
}

#[tokio::test]
async fn failed_queued_file_stops_and_resume_continues_next_file() {
    let (_root, fake, jobs, ids) = fixture(vec![run(1, 81, "m3"), run(2, 82, "m3")]);
    jobs.select_file_queue(&ids[1]).unwrap();
    fake.rejected.store(true, Ordering::Release);
    jobs.start_file_queue(&ids[0], false).unwrap();
    completed(&jobs).await;
    assert_eq!(*fake.writes.lock().unwrap(), ["81"]);
    let view = jobs.snapshot().file_queue.unwrap();
    assert_eq!(view.phase, "stopped");
    assert_eq!(view.entries[0].phase, Phase::Finished);
    assert_eq!(view.entries[1].phase, Phase::Review);
    let first = jobs.store.load_run(OWNER, &ids[0]).unwrap().unwrap();
    assert_eq!(first.rows[0].state, Mark::Failed);

    fake.rejected.store(false, Ordering::Release);
    jobs.resume_file_queue(false).unwrap();
    completed(&jobs).await;
    assert_eq!(*fake.writes.lock().unwrap(), ["81", "82"]);
    let first = jobs.store.load_run(OWNER, &ids[0]).unwrap().unwrap();
    assert_eq!(first.rows[0].state, Mark::Failed);
    let second = jobs.store.load_run(OWNER, &ids[1]).unwrap().unwrap();
    assert_eq!(second.rows[0].state, Mark::Done);
    assert_eq!(jobs.snapshot().file_queue.unwrap().phase, "finished");
}

#[tokio::test]
async fn failed_last_file_finishes_queue_without_a_dead_end() {
    let (_root, fake, jobs, ids) = fixture(vec![run(1, 81, "m3")]);
    fake.rejected.store(true, Ordering::Release);
    jobs.start_file_queue(&ids[0], false).unwrap();
    completed(&jobs).await;
    let view = jobs.snapshot().file_queue.unwrap();
    assert_eq!(view.phase, "finished");
    assert_eq!(view.entries[0].phase, Phase::Finished);
    let saved = jobs.store.load_run(OWNER, &ids[0]).unwrap().unwrap();
    assert_eq!(saved.rows[0].state, Mark::Failed);
    assert!(jobs.resume_file_queue(false).is_err());
}

#[tokio::test]
async fn resume_queue_skips_discarded_preview_run_without_creating_empty_run() {
    let (_root, fake, jobs, ids) = fixture(vec![run(1, 81, "m3"), run(2, 82, "m3")]);
    {
        let mut state = jobs.state();
        let queue = state.file_queue.as_mut().unwrap();
        queue.mode = Mode::Stopped;
        queue.runs[1].header.phase = Phase::Discarded;
        queue.seen = BTreeSet::from([ids[0].clone()]);
    }
    let view = jobs.snapshot().file_queue.unwrap();
    assert_eq!(view.phase, "stopped");
    assert_eq!(view.entries[1].phase, Phase::Discarded);
    // Discarded preview files stay hidden from selection after resuming.
    assert!(jobs.select_file_queue(&ids[1]).is_err());
    jobs.resume_file_queue(false).unwrap();
    completed(&jobs).await;
    assert_eq!(*fake.writes.lock().unwrap(), ["81"]);
    let view = jobs.snapshot().file_queue.unwrap();
    assert_eq!(view.phase, "finished");
    assert_eq!(view.entries[0].phase, Phase::Finished);
    assert_eq!(view.entries[1].phase, Phase::Discarded);
    assert!(jobs.store.load_run(OWNER, &ids[1]).unwrap().is_none());
    assert!(jobs.resume_file_queue(false).is_err());
}

#[tokio::test]
async fn stopped_queue_selects_other_pending_files_but_resumes_from_first_pending() {
    let (_root, fake, jobs, ids) = fixture(vec![run(1, 81, "m3"), run(2, 82, "m3")]);
    {
        let mut state = jobs.state();
        let queue = state.file_queue.as_mut().unwrap();
        queue.mode = Mode::Stopped;
        queue.seen = BTreeSet::from([ids[0].clone()]);
    }
    jobs.snapshot();
    jobs.select_file_queue(&ids[1]).unwrap();
    {
        let state = jobs.state();
        let queue = state.file_queue.as_ref().unwrap();
        assert!(queue.seen.contains(&ids[1]));
        assert_eq!(state.live[&Tool::Workplace].header.id, ids[1]);
    }
    // Selecting the second file saves the queue selections; resuming still
    // starts at the first pending file and only rewrites what is unfinished.
    jobs.select_file_queue(&ids[0]).unwrap();
    jobs.resume_file_queue(false).unwrap();
    completed(&jobs).await;
    assert_eq!(*fake.writes.lock().unwrap(), ["81", "82"]);
    assert_eq!(jobs.snapshot().file_queue.unwrap().phase, "finished");
}

#[test]
fn recovered_stopped_queue_exposes_first_pending_run() {
    let mut first = run(1, 81, "m3");
    first.header.phase = Phase::Finished;
    first.rows[0].state = Mark::Done;
    first.update_counts();
    let second = run(2, 82, "m3");
    let first_id = first.header.id.clone();
    let second_id = second.header.id.clone();
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(&root.path().join("jobs.sqlite3")).unwrap();
    store.create_run(&first.header, &first.rows).unwrap();
    let queue = Queue {
        mode: Mode::Running,
        runs: vec![first, second],
        seen: BTreeSet::from([first_id]),
        message: String::new(),
    }
    .recover(&store, OWNER)
    .unwrap();
    assert_eq!(queue.mode, Mode::Stopped);
    assert_eq!(queue.recovered_run().unwrap().header.id, second_id);
}

#[test]
fn history_page_maps_inactive_draft_running_to_paused_before_filtering() {
    let (_root, _fake, jobs, ids) = fixture(vec![run(1, 81, "m3"), run(2, 82, "m3")]);
    {
        let mut s = jobs.state();
        let mut live = s.live.get(&Tool::Workplace).unwrap().clone();
        live.header.phase = Phase::Running;
        live.update_counts();
        s.live.insert(Tool::Workplace, live);
    }
    let mut stored = jobs
        .state()
        .file_queue
        .as_ref()
        .unwrap()
        .runs[1]
        .clone();
    stored.header.phase = Phase::Running;
    stored.update_counts();
    jobs.store
        .create_run(&stored.header, &stored.rows)
        .unwrap();

    let query = |offset, phase| HistoryQuery {
        offset,
        limit: 1,
        needle: String::new(),
        tool: Some(Tool::Workplace),
        phase: Some(phase),
    };
    let first = jobs.history_page(query(0, Phase::Paused)).unwrap();
    assert_eq!(first.total, 2);
    assert_eq!(first.entries.len(), 1);
    assert_eq!(first.entries[0].phase, Phase::Paused);
    assert!(first.entries[0].resumable);
    let second = jobs.history_page(query(1, Phase::Paused)).unwrap();
    assert_eq!(second.total, 2);
    assert_eq!(second.entries.len(), 1);
    assert_ne!(first.entries[0].id, second.entries[0].id);
    assert_eq!(
        jobs.history_page(query(0, Phase::Running)).unwrap().total,
        0
    );
    let by_id = jobs.history_page(HistoryQuery {
        offset: 0,
        limit: 10,
        needle: ids[0][..8].to_owned(),
        tool: None,
        phase: None,
    });
    assert_eq!(by_id.unwrap().total, 1);
}

#[test]
fn delete_histories_is_all_or_nothing_for_busy_entries_and_owner_scoped() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(&root.path().join("jobs.sqlite3")).unwrap();
    const FOREIGN: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    let first = run(1, 81, "m3");
    let second = run(2, 82, "m3");
    let running = run(3, 83, "m3");
    let mut foreign = run(4, 84, "m3");
    foreign.header.owner = FOREIGN.into();
    let first_id = first.header.id.clone();
    let second_id = second.header.id.clone();
    let running_id = running.header.id.clone();
    let foreign_id = foreign.header.id.clone();
    store.create_run(&first.header, &first.rows).unwrap();
    store.create_run(&second.header, &second.rows).unwrap();
    store.create_run(&foreign.header, &foreign.rows).unwrap();
    let jobs = Arc::new(Controller::new(Arc::new(Fake::default()), store, || {}));
    {
        let mut state = jobs.state();
        state.owner = Some(OWNER.into());
        state.live.insert(Tool::Workplace, first.clone());
        state.drafts.insert(Tool::Workplace, first.header.clone());
    }
    assert_eq!(
        jobs.delete_histories(vec![first_id.clone(), second_id.clone(), first_id.clone()])
            .unwrap(),
        2
    );
    assert!(jobs.store.load_run(OWNER, &first_id).unwrap().is_none());
    assert!(jobs.store.load_run(OWNER, &second_id).unwrap().is_none());
    assert!(jobs.store.load_run(FOREIGN, &foreign_id).unwrap().is_some());
    assert!(!jobs.state().live.contains_key(&Tool::Workplace));
    assert!(!jobs.state().drafts.contains_key(&Tool::Workplace));

    let mut live_running = running.clone();
    live_running.header.phase = Phase::Running;
    live_running.update_counts();
    jobs.state().live.insert(Tool::Workplace, live_running);
    let other = run(5, 85, "m3");
    let other_id = other.header.id.clone();
    jobs.store.create_run(&other.header, &other.rows).unwrap();
    let error = jobs
        .delete_histories(vec![running_id.clone(), other_id.clone()])
        .unwrap_err();
    assert!(error.message.contains("Không thể xóa lô đang chạy"));
    assert!(jobs.store.has_run(OWNER, &other_id).unwrap());
    assert!(jobs.delete_histories(vec![foreign_id.clone()]).is_err());
    assert!(jobs.store.has_run(FOREIGN, &foreign_id).unwrap());
    assert!(jobs.delete_histories(vec![]).is_err());
}
