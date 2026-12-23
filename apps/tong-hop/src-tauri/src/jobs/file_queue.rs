use super::*;
use serde::{Deserialize, Serialize};

#[cfg(test)]
mod tests;

const LIMIT: usize = 3;

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Mode {
    Preparing,
    Review,
    Running,
    Stopped,
    Finished,
}

#[derive(Serialize, Deserialize)]
pub(super) struct Queue {
    mode: Mode,
    runs: Vec<StoredRun>,
    seen: BTreeSet<String>,
    message: String,
}

impl Queue {
    pub(super) fn tool(&self) -> Tool {
        self.runs[0].header.tool
    }

    pub(super) fn shares_active(&self, clicked: &str, active: &str) -> bool {
        matches!(self.mode, Mode::Preparing | Mode::Running)
            && self.runs.iter().any(|r| r.header.id == clicked)
            && self.runs.iter().any(|r| r.header.id == active)
    }

    pub(super) fn runs(&self) -> impl Iterator<Item = &StoredRun> {
        self.runs.iter()
    }

    pub(super) fn is_empty(&self) -> bool {
        self.runs.is_empty()
    }

    pub(super) fn editable(&self) -> bool {
        self.mode == Mode::Review
    }

    pub(super) fn remove_run(&mut self, id: &str) -> bool {
        let before = self.runs.len();
        self.runs.retain(|run| run.header.id != id);
        if self.runs.len() == before {
            return false;
        }
        if self.mode == Mode::Review
            && let Some(first) = self.runs.iter().find(|run| run.header.phase != Phase::Discarded)
        {
            self.seen.insert(first.header.id.clone());
        }
        true
    }

    pub(super) fn selected_run(&self) -> Option<StoredRun> {
        self.runs
            .iter()
            .find(|run| run.header.phase != Phase::Discarded)
            .cloned()
    }

    /// Pick the run the user should see after restoring a persisted queue. A
    /// stopped queue resumes at the first run that still has work, so finished
    /// files never hide a paused or unreviewed file that still needs attention.
    pub(super) fn recovered_run(&self) -> Option<StoredRun> {
        if self.mode == Mode::Stopped {
            self.next_pending(0)
                .or_else(|| self.runs.iter().find(|run| run.header.phase != Phase::Discarded))
                .cloned()
        } else {
            self.selected_run()
        }
    }

    fn next_pending(&self, start: usize) -> Option<&StoredRun> {
        self.runs
            .iter()
            .skip(start)
            .find(|run| !matches!(run.header.phase, Phase::Finished | Phase::Discarded))
    }

    pub(super) fn view(&self, live: Option<&StoredRun>) -> FileQueueView {
        FileQueueView {
            tool: self.tool(),
            requires_refusal_confirmation: self.runs.iter().any(|run| {
                run.rows.iter().any(|row| {
                    row.record.requires_refusal_confirmation
                        && matches!(row.state, Mark::Ready | Mark::Choose)
                })
            }),
            phase: match self.mode {
                Mode::Preparing => "preparing",
                Mode::Review => "review",
                Mode::Running => "running",
                Mode::Stopped => "stopped",
                Mode::Finished => "finished",
            },
            entries: self
                .runs
                .iter()
                .map(|r| {
                    let h = live
                        .filter(|l| self.mode != Mode::Preparing && l.header.id == r.header.id)
                        .unwrap_or(r);
                    FileQueueEntry {
                        id: h.header.id.clone(),
                        name: h.header.source_name.clone(),
                        phase: h.header.phase,
                    }
                })
                .collect(),
            message: self.message.clone(),
        }
    }

    pub(super) fn save_selection(&mut self, live: StoredRun) {
        if let Some(previous) = self.runs.iter_mut().find(|r| r.header.id == live.header.id) {
            *previous = live;
        }
    }

    pub(super) fn annotate_duplicates(&self, view: &mut JobView, live: &StoredRun) {
        let Some(selected_file) = self
            .runs
            .iter()
            .position(|run| run.header.id == live.header.id)
        else {
            return;
        };
        let contexts: Vec<_> = self
            .runs
            .iter()
            .enumerate()
            .flat_map(|(file, run)| {
                let run = if run.header.id == live.header.id {
                    live
                } else {
                    run
                };
                run.rows.iter().enumerate().map(move |(index, row)| {
                    crate::duplicates::RowContext {
                        file: Some((file, run.header.source_name.as_str())),
                        index,
                        row,
                    }
                })
            })
            .collect();
        let markers = crate::duplicates::duplicate_markers(self.tool(), &contexts, false, false);
        let start = self
            .runs
            .iter()
            .take(selected_file)
            .map(|run| run.rows.len())
            .sum::<usize>();
        for (index, row) in view.rows.iter_mut().enumerate() {
            row.duplicate_with = markers.get(start + index).cloned().unwrap_or_default();
        }
    }

    #[cfg(any(feature = "desktop", test))]
    pub(super) fn mobile_mode(&self) -> &Mode {
        &self.mode
    }

    #[cfg(any(feature = "desktop", test))]
    pub(super) fn mobile_runs<'a>(
        &'a self,
        live: Option<&'a StoredRun>,
    ) -> impl Iterator<Item = &'a StoredRun> {
        self.runs.iter().map(move |run| {
            live.filter(|live| self.mode != Mode::Preparing && live.header.id == run.header.id)
                .unwrap_or(run)
        })
    }

    #[cfg(any(feature = "desktop", test))]
    pub(super) fn mobile_review_valid(&self, live: Option<&StoredRun>) -> bool {
        // Refusal still requires the normal local confirmation. This only checks
        // eligibility to notify the desktop, with its latest unsaved selections.
        self.mode == Mode::Review && self.verify_runs(self.mobile_runs(live), true).is_ok()
    }

    /// Rebuild a queue persisted before a restart or account switch. Runs whose
    /// preview never finished are discarded; the durable store copy of a run wins
    /// over the queue snapshot because it holds the newest row states; rows
    /// interrupted mid-write become "needs reconciliation" and done rows are
    /// never sent again.
    pub(super) fn recover(mut self, store: &Store, owner: &str) -> Option<Self> {
        for run in &mut self.runs {
            if run.header.phase == Phase::Preparing {
                run.header.phase = Phase::Discarded;
            }
        }
        if matches!(self.mode, Mode::Preparing | Mode::Running) {
            self.mode = Mode::Stopped;
        }
        for run in &mut self.runs {
            if run.header.phase == Phase::Discarded {
                continue;
            }
            if let Ok(Some(mut stored)) = store.load_run(owner, &run.header.id) {
                if stored.header.tool == run.header.tool
                    && stored.header.owner == owner
                    && stored.header.source_hash == run.header.source_hash
                {
                    stored.recover();
                    *run = stored;
                    continue;
                }
            }
            run.recover();
            if run.header.count.remaining == 0 && run.header.phase == Phase::Paused {
                run.header.phase = Phase::Finished;
            }
        }
        if self.is_empty() || self.runs.iter().all(|run| run.header.phase == Phase::Discarded) {
            return None;
        }
        Some(self)
    }

    fn verify(&self, confirm_refusal: bool) -> ApiResult<()> {
        self.verify_runs(self.runs.iter(), confirm_refusal)
    }

    fn verify_runs<'a>(
        &self,
        runs: impl Iterator<Item = &'a StoredRun>,
        confirm_refusal: bool,
    ) -> ApiResult<()> {
        let runs: Vec<&StoredRun> = runs.collect();
        let mut ready_anywhere = false;
        for (file, run) in runs.iter().enumerate() {
            if !self.seen.contains(&run.header.id) {
                return Err(bad("Hãy mở xem trước từng tệp rồi mới xác nhận hàng đợi."));
            }
            let any_ready = run.rows.iter().any(|r| r.state == Mark::Ready);
            let all_skipped = !run.rows.is_empty()
                && run.rows.iter().all(|r| r.state == Mark::Skipped);
            if run.header.phase != Phase::Review || (!any_ready && !all_skipped) {
                return Err(bad(&format!(
                    "Tệp {} chưa có dòng sẵn sàng. Hãy kiểm tra lại hàng đợi.",
                    file + 1
                )));
            }
            for row in &run.rows {
                match row.state {
                    Mark::Ready => {
                        ready_anywhere = true;
                        if row.record.requires_refusal_confirmation && !confirm_refusal {
                            return Err(bad("Cần xác nhận riêng các dòng Từ chối xét nghiệm."));
                        }
                        let id = row.choice.as_deref().or_else(|| {
                            match row.record.candidates.as_slice() {
                                [only] => Some(only.id.as_str()),
                                _ => None,
                            }
                        });
                        id.and_then(|id| {
                            domain::queue_write_keys(run.header.tool, &row.record, id)
                        })
                        .ok_or_else(|| {
                            bad("Chưa xác minh được phiếu đã chọn. Không ghi hàng đợi.")
                        })?;
                    }
                    Mark::Skipped => (),
                    _ => {
                        return Err(bad(&format!(
                            "Tệp {} còn dòng lỗi hoặc chưa chọn phiếu. Không ghi hàng đợi.",
                            file + 1
                        )));
                    }
                }
            }
        }
        if !ready_anywhere {
            return Err(bad("Không có dòng sẵn sàng để ghi. Không ghi hàng đợi."));
        }
        let contexts: Vec<_> = runs
            .iter()
            .enumerate()
            .flat_map(|(file, run)| {
                run.rows.iter().enumerate().map(move |(index, row)| {
                    crate::duplicates::RowContext {
                        file: Some((file, run.header.source_name.as_str())),
                        index,
                        row,
                    }
                })
            })
            .collect();
        let groups = crate::duplicates::find_duplicates(self.tool(), &contexts, false, false);
        if !groups.is_empty() {
            return Err(bad(&crate::duplicates::duplicate_message(
                &contexts, &groups, true,
            )));
        }
        Ok(())
    }

    /// Validate a stopped queue before resuming it. Already finished files are
    /// never sent again; the interrupted file may only resume when it has no
    /// ambiguous rows, valid target selections and explicit refusal confirmation.
    fn verify_resume(&self, start: usize, confirm_refusal: bool) -> ApiResult<()> {
        let mut ready_anywhere = false;
        for (file, run) in self.runs.iter().enumerate().skip(start) {
            if matches!(run.header.phase, Phase::Discarded | Phase::Finished) {
                continue;
            }
            if !self.seen.contains(&run.header.id) {
                return Err(bad("Hãy mở xem trước từng tệp rồi mới xác nhận hàng đợi."));
            }
            if run.header.phase == Phase::Paused {
                if run
                    .rows
                    .iter()
                    .any(|r| matches!(r.state, Mark::Unknown | Mark::Working))
                {
                    return Err(err(
                        "checkpoint",
                        "Đối chiếu các dòng chưa xác minh trước khi ghi tiếp.",
                    ));
                }
                if run.rows.iter().any(|r| r.state == Mark::Choose) {
                    return Err(bad("Cần chọn đúng hồ sơ ở các dòng còn mơ hồ."));
                }
            } else if run.header.phase != Phase::Review {
                return Err(bad(&format!(
                    "Tệp {} chưa sẵn sàng để tiếp tục.",
                    file + 1
                )));
            }
            let mut any_ready = false;
            let mut all_skipped = !run.rows.is_empty();
            for row in &run.rows {
                match row.state {
                    Mark::Ready => {
                        any_ready = true;
                        ready_anywhere = true;
                        all_skipped = false;
                        if row.record.requires_refusal_confirmation && !confirm_refusal {
                            return Err(bad("Cần xác nhận riêng các dòng Từ chối xét nghiệm."));
                        }
                        let id = row.choice.as_deref().or_else(|| {
                            match row.record.candidates.as_slice() {
                                [only] => Some(only.id.as_str()),
                                _ => None,
                            }
                        });
                        id.and_then(|id| {
                            domain::queue_write_keys(run.header.tool, &row.record, id)
                        })
                        .ok_or_else(|| {
                            bad("Chưa xác minh được phiếu đã chọn. Không ghi hàng đợi.")
                        })?;
                    }
                    Mark::Skipped => (),
                    Mark::Choose | Mark::Unknown | Mark::Working => {
                        return Err(bad(&format!(
                            "Tệp {} còn dòng cần đối chiếu. Không ghi hàng đợi.",
                            file + 1
                        )));
                    }
                    Mark::Done | Mark::Failed => (),
                }
            }
            if run.header.phase == Phase::Review && !any_ready && !all_skipped {
                return Err(bad(&format!(
                    "Tệp {} chưa có dòng sẵn sàng. Hãy kiểm tra lại hàng đợi.",
                    file + 1
                )));
            }
            if run.header.phase == Phase::Paused && !any_ready {
                return Err(bad(&format!(
                    "Tệp {} không còn dòng sẵn sàng để ghi tiếp.",
                    file + 1
                )));
            }
        }
        if !ready_anywhere {
            return Err(bad("Không có dòng sẵn sàng để ghi. Không ghi hàng đợi."));
        }
        let contexts: Vec<_> = self
            .runs
            .iter()
            .enumerate()
            .skip(start)
            .flat_map(|(file, run)| {
                run.rows.iter().enumerate().map(move |(index, row)| {
                    crate::duplicates::RowContext {
                        file: Some((file, run.header.source_name.as_str())),
                        index,
                        row,
                    }
                })
            })
            .collect();
        let groups = crate::duplicates::find_duplicates(self.tool(), &contexts, false, false);
        if !groups.is_empty() {
            return Err(bad(&crate::duplicates::duplicate_message(
                &contexts, &groups, true,
            )));
        }
        Ok(())
    }
}

impl Controller {
    pub fn preview_file_queue(
        self: &Arc<Self>,
        input: PreviewInput,
        ids: Vec<String>,
    ) -> ApiResult<()> {
        if !(self.license_allowed)() {
            return Err(license_required());
        }
        if !(2..=LIMIT).contains(&ids.len())
            || input.file_id.is_some()
            || input
                .list
                .as_ref()
                .is_some_and(|list| !list.trim().is_empty())
            || input.from.len() > 20
            || input.to.len() > 20
        {
            return Err(bad("Chọn 2–3 tệp. Không nhập kèm danh sách dán."));
        }
        let tool = input.tool;
        let (files, cancel) = {
            let mut s = self.state();
            Self::idle(&s)?;
            let owner = self.owner(&s)?;
            if s.drafts.contains_key(&tool) || s.file_queue.is_some() {
                return Err(bad(
                    "Hãy tiếp tục lô dở của công cụ này hoặc đóng hàng đợi hiện có trước.",
                ));
            }
            let files = ids
                .iter()
                .map(|id| Self::selected(&s, Some(id), &owner)?.ok_or_else(|| bad("Thiếu tệp.")))
                .collect::<ApiResult<Vec<_>>>()?;
            if files.iter().map(|f| &f.hash).collect::<BTreeSet<_>>().len() != files.len() {
                return Err(bad("Không chọn các tệp có nội dung giống nhau."));
            }
            let runs: Vec<_> = files
                .iter()
                .map(|f| StoredRun {
                    header: RunHeader {
                        id: Uuid::new_v4().to_string(),
                        owner: owner.clone(),
                        tool,
                        source_name: f.name.clone(),
                        source_hash: Some(f.hash.clone()),
                        phase: Phase::Preparing,
                        updated_at: chrono::Utc::now().timestamp_millis(),
                        message: "Đang chuẩn bị bản xem trước…".into(),
                        count: Counts::default(),
                    },
                    rows: Vec::new(),
                })
                .collect();
            let cancel = Arc::new(AtomicBool::new(false));
            s.set_active(runs[0].header.id.clone(), &cancel);
            s.live.insert(tool, runs[0].clone());
            s.file_queue = Some(Queue {
                mode: Mode::Preparing,
                runs,
                seen: BTreeSet::new(),
                message: "Đang đối chiếu từng tệp. Chưa ghi lên Medinet.".into(),
            });
            self.persist_file_queue(&s, &owner);
            (files, cancel)
        };
        self.publish();
        let me = self.clone();
        tokio::spawn(async move {
            me.prepare_file_queue(input, files, cancel).await;
        });
        Ok(())
    }

    async fn prepare_file_queue(
        &self,
        input: PreviewInput,
        files: Vec<Source>,
        cancel: Arc<AtomicBool>,
    ) {
        let tool = input.tool;
        let mut last_index = 0;
        let mut lookup_failed = false;
        for (index, file) in files.into_iter().enumerate() {
            if cancel.load(Ordering::Acquire) {
                break;
            }
            let mut run = {
                let mut s = self.state();
                let run = s.file_queue.as_ref().expect("active queue").runs[index].clone();
                s.set_active(run.header.id.clone(), &cancel);
                s.live.insert(tool, run.clone());
                run
            };
            last_index = index;
            self.publish();
            // All query inputs and file bytes are frozen before any confirmation.
            let query = Self::domain_input(
                PreviewInput {
                    tool,
                    from: input.from.clone(),
                    to: input.to.clone(),
                    list: None,
                    file_id: None,
                    sample: input.sample.clone(),
                    workplace: input.workplace,
                    exam_method: None,
                    payment: None,
                    admin_extra: input.admin_extra.clone(),
                    all: input.all,
                    refuse_blanks: tool == Tool::Cls && input.refuse_blanks,
                },
                Some(file),
            );
            let outcome = async {
                let query = tokio::task::spawn_blocking(move || {
                    domain::preflight::inspect(&query)?.require_valid()?;
                    Ok::<_, ApiError>(query)
                })
                .await
                .map_err(|_| ApiError::new("invalid-response"))??;
                if cancel.load(Ordering::Acquire) {
                    return Err(ApiError::new("cancelled"));
                }
                let source = query.file.as_ref().ok_or_else(|| bad("Thiếu tệp gốc."))?;
                let hash = run
                    .header
                    .source_hash
                    .as_deref()
                    .ok_or_else(|| bad("Thiếu mã tệp gốc."))?;
                self.store
                    .save_source(&run.header.owner, hash, &source.bytes)?;
                let api = LicensedRequest {
                    transport: self.session.as_ref(),
                    allowed: self.license_allowed.as_ref(),
                    reads: true,
                };
                domain::prepare_with(&api, query, &|| cancel.load(Ordering::Acquire), &mut |_| {})
                    .await
            }
            .await;
            match outcome {
                Ok(rows) if !cancel.load(Ordering::Acquire) => {
                    run.rows = rows.into_iter().map(Into::into).collect();
                    run.header.phase = if tool == Tool::Lookup {
                        Phase::Finished
                    } else {
                        Phase::Review
                    };
                    run.header.message = if tool == Tool::Lookup {
                        "Đã tra cứu xong. Kiểm tra các dòng cần lưu ý."
                    } else {
                        "Xem trước tệp này và chọn đúng phiếu trước khi ghi."
                    }
                    .into();
                }
                Ok(_) => break,
                Err(e) => {
                    run.header.phase = Phase::Failed;
                    run.header.message = text_error(&e);
                }
            }
            run.update_counts();
            if tool == Tool::Lookup {
                if run.header.phase == Phase::Finished
                    && let Err(error) = self.store.create_run(&run.header, &run.rows)
                {
                    run.header.phase = Phase::Failed;
                    run.header.message = text_error(&error);
                }
                self.emit_run_metric(&run, cancel.load(Ordering::Acquire));
                lookup_failed = run.header.phase == Phase::Failed || run.header.count.failed > 0;
            }
            let owner = run.header.owner.clone();
            {
                let mut s = self.state();
                s.file_queue.as_mut().expect("active queue").runs[index] = run;
                self.persist_file_queue(&s, &owner);
            }
            self.publish();
            if lookup_failed {
                break;
            }
        }
        let mut s = self.state();
        let queue = s.file_queue.as_mut().expect("active queue");
        let stopped = cancel.load(Ordering::Acquire) || lookup_failed;
        queue.mode = if stopped {
            Mode::Stopped
        } else if tool == Tool::Lookup {
            Mode::Finished
        } else {
            Mode::Review
        };
        queue.message = if lookup_failed {
            "Đã dừng tra cứu. Kiểm tra kết quả tệp hiện tại trước khi tiếp tục."
        } else if stopped && tool == Tool::Lookup {
            "Đã dừng tra cứu. Kết quả các tệp đã hoàn tất vẫn còn trong lịch sử."
        } else if stopped {
            "Đã dừng xem trước. Chưa ghi tệp nào."
        } else if tool == Tool::Lookup {
            "Đã tra cứu hết hàng đợi. Chọn tệp để xem hoặc xuất kết quả."
        } else {
            "Mở từng tệp để kiểm tra trước khi xác nhận ghi."
        }
        .into();
        for run in &mut queue.runs {
            if run.header.phase == Phase::Preparing {
                run.header.phase = Phase::Discarded;
            }
        }
        let queue_owner = queue.runs[0].header.owner.clone();
        let selected = if tool == Tool::Lookup {
            queue
                .runs
                .get(last_index)
                .filter(|run| run.header.phase != Phase::Discarded)
                .or_else(|| {
                    queue
                        .runs
                        .iter()
                        .find(|run| run.header.phase != Phase::Discarded)
                })
        } else {
            let first = &queue.runs[0];
            // The first prepared preview is the one shown after stopping too;
            // recording it as seen lets a stopped preview keep the reviewed file.
            if !stopped || first.header.phase == Phase::Review {
                queue.seen.insert(first.header.id.clone());
            }
            Some(first).filter(|run| run.header.phase != Phase::Discarded)
        }
        .cloned();
        if let Some(run) = selected {
            s.live.insert(tool, run);
        } else {
            s.live.remove(&tool);
        }
        s.active = None;
        self.persist_file_queue(&s, &queue_owner);
        drop(s);
        self.publish();
    }

    pub fn select_file_queue(&self, id: &str) -> ApiResult<()> {
        let mut s = self.state();
        Self::idle(&s)?;
        let owner = self.owner(&s)?;
        let tool = s
            .file_queue
            .as_ref()
            .map(Queue::tool)
            .ok_or_else(|| bad("Không có hàng đợi."))?;
        let previous = s.live.get(&tool).cloned();
        let q = s
            .file_queue
            .as_mut()
            .filter(|q| {
                matches!(q.mode, Mode::Review | Mode::Stopped)
                    || (tool == Tool::Lookup && q.mode == Mode::Finished)
            })
            .ok_or_else(|| bad("Hàng đợi chưa có kết quả để xem."))?;
        if let Some(previous) = previous {
            q.save_selection(previous);
        }
        let run = q
            .runs
            .iter()
            .find(|r| r.header.id == id && r.header.phase != Phase::Discarded)
            .cloned()
            .ok_or_else(|| bad("Không tìm thấy tệp trong hàng đợi."))?;
        let first_visit = q.seen.insert(id.into());
        s.live.insert(tool, run);
        if first_visit {
            s.note_review_change();
        }
        self.persist_file_queue(&s, &owner);
        drop(s);
        self.publish();
        Ok(())
    }

    pub fn clear_file_queue(&self) -> ApiResult<()> {
        let mut s = self.state();
        Self::idle(&s)?;
        let owner = self.owner(&s)?;
        let queue = s
            .file_queue
            .take()
            .ok_or_else(|| bad("Không có hàng đợi."))?;
        let tool = queue.tool();
        if s.live.get(&tool).is_some_and(|live| {
            queue.runs.iter().any(|r| r.header.id == live.header.id)
                && !matches!(live.header.phase, Phase::Finished | Phase::Paused)
        }) {
            s.live.remove(&tool);
        }
        self.store.clear_file_queue(&owner)?;
        drop(s);
        self.publish();
        Ok(())
    }

    fn reserve_queued_run(
        &self,
        s: &mut State,
        mut run: StoredRun,
        cancel: &Arc<AtomicBool>,
    ) -> ApiResult<StoredRun> {
        if cancel.load(Ordering::Acquire) || s.closing || self.owner(s)? != run.header.owner {
            return Err(ApiError::new("cancelled"));
        }
        if !(self.license_allowed)() {
            return Err(license_required());
        }
        let tool = run.header.tool;
        if tool == Tool::Lookup {
            return Err(bad("Không thể bắt đầu ghi lô này."));
        }
        if let Some(existing) = s.drafts.get(&tool)
            && existing.id != run.header.id
        {
            return Err(err("checkpoint", "Đang có lô khác chưa hoàn tất."));
        }
        run.header.phase = Phase::Running;
        run.header.message = "Đang ghi các dòng đã xác nhận…".into();
        run.update_counts();
        if self.store.has_run(&run.header.owner, &run.header.id)? {
            self.store.update_run(&run.header)?;
        } else {
            self.store.create_run(&run.header, &run.rows)?;
        }
        s.drafts.insert(tool, run.header.clone());
        s.live.insert(tool, run.clone());
        s.set_active(run.header.id.clone(), cancel);
        Ok(run)
    }

    pub fn start_file_queue(
        self: &Arc<Self>,
        first_id: &str,
        confirm_refusal: bool,
    ) -> ApiResult<()> {
        let cancel = Arc::new(AtomicBool::new(false));
        let first = {
            let mut s = self.state();
            Self::idle(&s)?;
            let owner = self.owner(&s)?;
            let tool = s
                .file_queue
                .as_ref()
                .map(Queue::tool)
                .ok_or_else(|| bad("Không có hàng đợi."))?;
            let previous = s.live.get(&tool).cloned();
            let queue = s
                .file_queue
                .as_mut()
                .filter(|q| q.mode == Mode::Review)
                .ok_or_else(|| bad("Hàng đợi chưa sẵn sàng."))?;
            if let Some(previous) = previous {
                queue.save_selection(previous);
            }
            if queue
                .runs
                .first()
                .is_none_or(|run| run.header.id != first_id)
            {
                return Err(bad("Hàng đợi đã thay đổi. Hãy xem lại trước khi ghi."));
            }
            queue.verify(confirm_refusal)?;
            if queue.runs.iter().any(|r| r.header.owner != owner) {
                return Err(signed_out());
            }
            let first = queue.runs[0].clone();
            let first = self.reserve_queued_run(&mut s, first, &cancel)?;
            let queue = s.file_queue.as_mut().expect("active queue");
            queue.mode = Mode::Running;
            queue.message = "Đang chạy lần lượt. Chỉ một tệp được ghi tại một thời điểm.".into();
            let owner = first.header.owner.clone();
            self.persist_file_queue(&s, &owner);
            first
        };
        self.publish();
        let me = self.clone();
        tokio::spawn(async move {
            me.execute_file_queue(0, first, cancel).await;
        });
        Ok(())
    }

    /// Resume a stopped queue after a cancellation, crash, or handled file error.
    /// Files already marked finished are skipped so their rows are never sent
    /// again; ambiguous rows block resumption until reconciled.
    pub fn resume_file_queue(
        self: &Arc<Self>,
        confirm_refusal: bool,
    ) -> ApiResult<()> {
        if !(self.license_allowed)() {
            return Err(license_required());
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let (start, first) = {
            let mut s = self.state();
            Self::idle(&s)?;
            let owner = self.owner(&s)?;
            let tool = s
                .file_queue
                .as_ref()
                .map(Queue::tool)
                .ok_or_else(|| bad("Không có hàng đợi."))?;
            if tool == Tool::Lookup {
                return Err(bad("Hàng đợi tra cứu không có gì để ghi tiếp."));
            }
            let previous = s.live.get(&tool).cloned();
            let queue = s
                .file_queue
                .as_mut()
                .filter(|q| q.mode == Mode::Stopped)
                .ok_or_else(|| bad("Hàng đợi không ở trạng thái tạm dừng."))?;
            if let Some(previous) = previous {
                queue.save_selection(previous);
            }
            let start = queue
                .runs
                .iter()
                .position(|run| {
                    !matches!(run.header.phase, Phase::Finished | Phase::Discarded)
                })
                .ok_or_else(|| bad("Không còn tệp nào để tiếp tục."))?;
            queue.verify_resume(start, confirm_refusal)?;
            if queue.runs.iter().any(|run| run.header.owner != owner) {
                return Err(signed_out());
            }
            let first = queue.runs[start].clone();
            let first = self.reserve_queued_run(&mut s, first, &cancel)?;
            let queue = s.file_queue.as_mut().expect("active queue");
            queue.mode = Mode::Running;
            queue.message = "Đang tiếp tục hàng đợi. Tệp đã xong không được ghi lại.".into();
            let owner = first.header.owner.clone();
            self.persist_file_queue(&s, &owner);
            (start, first)
        };
        self.publish();
        let me = self.clone();
        tokio::spawn(async move {
            me.execute_file_queue(start, first, cancel).await;
        });
        Ok(())
    }

    async fn execute_file_queue(
        &self,
        start: usize,
        mut run: StoredRun,
        cancel: Arc<AtomicBool>,
    ) {
        let mut index = start;
        while index < LIMIT {
            let (finished, stored, _) = self.execute_one(run, &cancel, true).await;
            self.emit_run_metric(&finished, cancel.load(Ordering::Acquire));
            let mut s = self.state();
            s.live.insert(finished.header.tool, finished.clone());
            let queue = s.file_queue.as_mut().expect("active queue");
            queue.runs[index] = finished.clone();
            let ok = stored
                && !cancel.load(Ordering::Acquire)
                && finished.header.phase == Phase::Finished
                && finished.header.count.failed == 0;
            let next = queue
                .runs
                .iter()
                .enumerate()
                .skip(index + 1)
                .find(|(_, r)| !matches!(r.header.phase, Phase::Finished | Phase::Discarded))
                .map(|(i, r)| (i, r.clone()));
            let has_next = next.is_some();
            let advance: ApiResult<Option<(usize, StoredRun)>> = if ok {
                next.map(|(next_index, next)| {
                    self.reserve_queued_run(&mut s, next, &cancel)
                        .map(|reserved| (next_index, reserved))
                })
                .transpose()
            } else {
                Err(bad(
                    "Đã dừng hàng đợi. Kiểm tra kết quả tệp hiện tại trước khi tiếp tục.",
                ))
            };
            match advance {
                Ok(Some((next_index, next))) => {
                    run = next;
                    index = next_index;
                    if let Some(owner) = s.owner.clone() {
                        self.persist_file_queue(&s, &owner);
                    }
                    drop(s);
                    self.publish();
                }
                result => {
                    let queue = s.file_queue.as_mut().expect("active queue");
                    // When the last file has no rows left to run (even if it
                    // has failed rows or was cancelled after its final write)
                    // the queue is done; there is nothing to resume.
                    let done = stored && finished.header.phase == Phase::Finished && !has_next;
                    queue.mode = if result.is_ok() || done {
                        Mode::Finished
                    } else {
                        Mode::Stopped
                    };
                    queue.message = match result {
                        Ok(None) => {
                            "Đã xử lý hết hàng đợi. Xem kết quả từng tệp trong Lịch sử chạy.".into()
                        }
                        Ok(Some(_)) => unreachable!(),
                        Err(_) if done => finished.header.message.clone(),
                        Err(e) => text_error(&e),
                    };
                    if queue.mode == Mode::Stopped
                        && let Some(pending) = queue.recovered_run()
                    {
                        s.live.insert(finished.header.tool, pending);
                    }
                    s.active = None;
                    if let Some(owner) = s.owner.clone() {
                        self.persist_file_queue(&s, &owner);
                    }
                    drop(s);
                    self.publish();
                    return;
                }
            }
        }
    }
}
