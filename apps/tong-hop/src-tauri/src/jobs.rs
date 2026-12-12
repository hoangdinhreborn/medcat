use crate::domain::{self, Input, Tool, Upload};
use crate::medinet::{ApiError, ApiResult, Medinet, Session, SessionStatus};
use crate::models::*;
use crate::store::Store;
use async_trait::async_trait;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{
    Arc, Mutex, MutexGuard,
    atomic::{AtomicBool, Ordering},
};
use uuid::Uuid;

pub const MAX_FILE: usize = 12 * 1024 * 1024;
fn err(code: &'static str, message: &str) -> ApiError {
    ApiError {
        code,
        message: message.into(),
    }
}
fn bad(message: &str) -> ApiError {
    err("invalid-input", message)
}
fn busy() -> ApiError {
    err(
        "busy",
        "Đang xử lý tác vụ khác. Hãy chờ hoặc dừng tác vụ đó.",
    )
}
fn signed_out() -> ApiError {
    err("signed-out", "Cần đăng nhập Medinet để tiếp tục.")
}
fn is_draft(h: &RunHeader) -> bool {
    h.tool != Tool::Lookup
        && h.count.remaining > 0
        && matches!(h.phase, Phase::Running | Phase::Paused)
}
fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn text_error(error: &ApiError) -> String {
    if error.code == "write-unknown" {
        "Chưa xác minh được kết quả ghi. Kiểm tra hồ sơ trực tiếp trên Medinet.".into()
    } else {
        error.message.clone()
    }
}

#[async_trait]
pub trait Auth: Medinet {
    fn status(&self) -> SessionStatus;
    async fn login(&self, user: &str, pass: &str) -> ApiResult<SessionStatus>;
    async fn logout(&self) -> ApiResult<()>;
    async fn focus(&self) -> ApiResult<()>;
}
#[async_trait]
impl Auth for Session {
    fn status(&self) -> SessionStatus {
        Session::status(self)
    }
    async fn login(&self, user: &str, pass: &str) -> ApiResult<SessionStatus> {
        Session::login(self, user, pass).await
    }
    async fn logout(&self) -> ApiResult<()> {
        Session::logout(self).await
    }
    async fn focus(&self) -> ApiResult<()> {
        Session::focus(self).await
    }
}
#[derive(Clone)]
struct Source {
    id: String,
    owner: String,
    name: String,
    hash: String,
    bytes: Vec<u8>,
}
struct Active {
    id: String,
    cancel: Arc<AtomicBool>,
}
#[derive(Default)]
struct State {
    owner: Option<String>,
    live: BTreeMap<Tool, StoredRun>,
    drafts: BTreeMap<Tool, RunHeader>,
    missing_sources: BTreeSet<String>,
    files: Vec<Source>,
    active: Option<Active>,
    switching: bool,
    closing: bool,
}
struct ChangeGuard<'a>(&'a Controller);
impl Drop for ChangeGuard<'_> {
    fn drop(&mut self) {
        self.0.state().switching = false;
        self.0.publish();
    }
}

pub struct Controller {
    session: Arc<dyn Auth>,
    store: Store,
    state: Mutex<State>,
    changed: Box<dyn Fn() + Send + Sync>,
}
impl Controller {
    pub fn new(
        session: Arc<dyn Auth>,
        store: Store,
        changed: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        Self {
            session,
            store,
            state: Mutex::new(State::default()),
            changed: Box::new(changed),
        }
    }
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().expect("job state mutex poisoned")
    }
    fn owner(&self, state: &State) -> ApiResult<String> {
        let session = self.session.status();
        if state.switching {
            return Err(busy());
        }
        if !matches!(session.state.as_str(), "active" | "refreshing") || state.owner != session.key
        {
            return Err(signed_out());
        }
        session.key.ok_or_else(signed_out)
    }
    fn idle(state: &State) -> ApiResult<()> {
        if state.active.is_some() || state.switching || state.closing {
            Err(busy())
        } else {
            Ok(())
        }
    }
    fn publish(&self) {
        (self.changed)();
    }
    pub fn is_busy(&self) -> bool {
        let s = self.state();
        s.active.is_some() || s.switching
    }
    pub fn pause_for_close(&self) {
        let mut s = self.state();
        s.closing = true;
        if let Some(task) = &s.active {
            task.cancel.store(true, Ordering::Release);
        }
        drop(s);
        self.publish();
    }
    pub async fn focus(&self) {
        let _ = self.session.focus().await;
        self.publish();
    }

    pub async fn tick(&self) {
        if self.state().closing {
            return;
        }
        let before = self.session.status();
        // Focus and the timer run the same renewal logic in the session. Only notify the
        // renderer on actual changes rather than re-emitting every running batch every tick.
        let _ = self.session.focus().await;
        if self.session.status() != before {
            self.publish();
        }
    }

    pub fn snapshot(&self) -> Snapshot {
        let session = self.session.status();
        let s = self.state();
        let same = session.key.is_some()
            && session.key == s.owner
            && matches!(session.state.as_str(), "active" | "refreshing");
        let jobs = if same {
            s.live
                .iter()
                .map(|(tool, run)| (*tool, run.into()))
                .collect()
        } else {
            BTreeMap::new()
        };
        let drafts = if same {
            s.drafts
                .iter()
                .filter(|(_, h)| is_draft(h))
                .map(|(tool, h)| {
                    (
                        *tool,
                        DraftInfo {
                            tool: *tool,
                            source_name: h.source_name.clone(),
                            updated_at: h.updated_at,
                            requires_file: s.missing_sources.contains(&h.id),
                            total: h.count.total,
                            remaining: h.count.remaining,
                        },
                    )
                })
                .collect()
        } else {
            BTreeMap::new()
        };
        Snapshot {
            session,
            jobs,
            drafts,
            workplaces: domain::workplaces(),
        }
    }
    pub async fn login(&self, user: &str, pass: &str) -> ApiResult<()> {
        {
            let mut s = self.state();
            Self::idle(&s)?;
            s.switching = true;
        }
        let _done = ChangeGuard(self);
        self.publish();
        let auth = self.session.login(user, pass).await?;
        let owner = auth.key.ok_or_else(signed_out)?;
        let drafts = match self.store.list_runs(&owner) {
            Ok(list) => list
                .into_iter()
                .filter(is_draft)
                .map(|h| (h.tool, h))
                .collect(),
            Err(e) => {
                let _ = self.session.logout().await;
                return Err(e);
            }
        };
        let mut s = self.state();
        if s.owner.as_deref() != Some(&owner) {
            s.live.clear();
            s.files.clear();
            s.missing_sources.clear();
        }
        s.owner = Some(owner);
        s.drafts = drafts;
        Ok(())
    }
    pub async fn logout(&self) -> ApiResult<()> {
        {
            let mut s = self.state();
            Self::idle(&s)?;
            s.switching = true;
            s.owner = None;
            s.live.clear();
            s.drafts.clear();
            s.files.clear();
            s.missing_sources.clear();
        }
        let _done = ChangeGuard(self);
        self.session.logout().await
    }
    pub fn account_key(&self) -> ApiResult<String> {
        self.owner(&self.state())
    }
    pub fn accept_file(&self, owner: &str, name: String, bytes: Vec<u8>) -> ApiResult<PickedFile> {
        let mut s = self.state();
        if self.owner(&s)? != owner {
            return Err(signed_out());
        }
        if bytes.is_empty() || bytes.len() > MAX_FILE {
            return Err(bad("File phải khác rỗng và tối đa 12 MB."));
        }
        if !["csv", "xlsx", "xlsm", "xls"].contains(
            &name
                .rsplit('.')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase()
                .as_str(),
        ) {
            return Err(bad("Chỉ hỗ trợ file Excel hoặc CSV."));
        }
        if s.files.len() >= 4 {
            s.files.remove(0);
        }
        let id = Uuid::new_v4().to_string();
        let info = PickedFile {
            id: id.clone(),
            name: name.clone(),
            size: bytes.len(),
        };
        s.files.push(Source {
            id,
            owner: owner.into(),
            name,
            hash: digest(&bytes),
            bytes,
        });
        Ok(info)
    }
    fn selected(s: &State, id: Option<&str>, owner: &str) -> ApiResult<Option<Source>> {
        id.map(|id| {
            s.files
                .iter()
                .find(|f| f.id == id && f.owner == owner)
                .cloned()
                .ok_or_else(|| bad("Hãy chọn lại file từ máy tính."))
        })
        .transpose()
    }
    fn live_by_id(s: &State, id: &str) -> ApiResult<StoredRun> {
        s.live
            .values()
            .find(|run| run.header.id == id)
            .cloned()
            .ok_or_else(|| bad("Không tìm thấy lô trong phiên này."))
    }
    fn set_live(&self, run: &StoredRun) {
        self.state().live.insert(run.header.tool, run.clone());
    }
    fn finish(&self, mut run: StoredRun) {
        run.update_counts();
        let mut s = self.state();
        if s.active.as_ref().is_some_and(|a| a.id == run.header.id) {
            s.active = None;
        }
        if s.owner.as_deref() == Some(&run.header.owner) {
            s.live.insert(run.header.tool, run);
        }
        drop(s);
        self.publish();
    }

    pub fn preview(self: &Arc<Self>, input: PreviewInput) -> ApiResult<()> {
        if input.from.len() > 20
            || input.to.len() > 20
            || input.list.as_ref().is_some_and(|list| list.len() > 250000)
        {
            return Err(bad("Thông tin yêu cầu quá dài."));
        }
        let (owner, file, mut run, cancel) = {
            let mut s = self.state();
            Self::idle(&s)?;
            let owner = self.owner(&s)?;
            if s.drafts.get(&input.tool).is_some_and(is_draft) {
                return Err(err(
                    "checkpoint",
                    "Có lô chưa hoàn tất. Hãy tiếp tục hoặc đóng lô đó trước.",
                ));
            }
            let file = Self::selected(&s, input.file_id.as_deref(), &owner)?;
            if matches!(input.tool, Tool::Conclusion | Tool::Cls) && file.is_none() {
                return Err(bad("Hãy chọn file danh sách trước."));
            }
            let id = Uuid::new_v4().to_string();
            let run = StoredRun {
                header: RunHeader {
                    id: id.clone(),
                    owner: owner.clone(),
                    tool: input.tool,
                    source_name: file
                        .as_ref()
                        .map_or_else(|| "Danh sách CCCD".into(), |f| f.name.clone()),
                    source_hash: file.as_ref().map(|f| f.hash.clone()),
                    phase: Phase::Preparing,
                    updated_at: chrono::Utc::now().timestamp_millis(),
                    message: "Đang đối chiếu dữ liệu với Medinet…".into(),
                    count: Counts::default(),
                },
                rows: Vec::new(),
            };
            let cancel = Arc::new(AtomicBool::new(false));
            s.active = Some(Active {
                id,
                cancel: cancel.clone(),
            });
            s.live.insert(input.tool, run.clone());
            (owner, file, run, cancel)
        };
        self.publish();
        let me = Arc::clone(self);
        tokio::spawn(async move {
            if let Some(source) = &file {
                if let Err(e) = me.store.save_source(&owner, &source.hash, &source.bytes) {
                    run.header.phase = Phase::Failed;
                    run.header.message = text_error(&e);
                    me.finish(run);
                    return;
                }
            }
            let query = Input {
                tool: input.tool,
                from: input.from,
                to: input.to,
                list: input.list,
                file: file.map(|f| Upload {
                    name: f.name,
                    bytes: f.bytes,
                }),
                sample: input.sample,
                workplace: input.workplace,
                all: input.all,
                refuse_blanks: input.refuse_blanks,
            };
            let mut last = std::time::Instant::now();
            let mut progress = |record: &domain::PreparedRow| {
                run.rows.push(record.clone().into());
                if last.elapsed().as_millis() >= 220 {
                    run.update_counts();
                    me.set_live(&run);
                    me.publish();
                    last = std::time::Instant::now();
                }
            };
            match domain::prepare_with(
                me.session.as_ref(),
                query,
                &|| cancel.load(Ordering::Acquire),
                &mut progress,
            )
            .await
            {
                Ok(rows) => {
                    run.rows = rows.into_iter().map(Into::into).collect();
                    run.header.phase = if input.tool == Tool::Lookup || run.rows.is_empty() {
                        Phase::Finished
                    } else {
                        Phase::Review
                    };
                    run.header.message = if input.tool == Tool::Lookup {
                        "Đã tra cứu xong."
                    } else {
                        "Xem trước danh sách và chọn đúng hồ sơ trước khi ghi."
                    }
                    .into();
                }
                Err(e) => {
                    run.header.phase = Phase::Failed;
                    run.header.message = text_error(&e);
                }
            }
            run.update_counts();
            if input.tool == Tool::Lookup
                && let Err(e) = me.store.create_run(&run.header, &run.rows)
            {
                run.header.message = text_error(&e);
            }
            me.finish(run);
        });
        Ok(())
    }
    pub fn stop(&self, id: &str) -> ApiResult<()> {
        {
            let mut s = self.state();
            self.owner(&s)?;
            let a = s
                .active
                .as_ref()
                .filter(|a| a.id == id)
                .ok_or_else(|| bad("Lô này không chạy."))?;
            a.cancel.store(true, Ordering::Release);
            if let Some(run) = s.live.values_mut().find(|r| r.header.id == id) {
                run.header.message = "Đang dừng sau dòng hiện tại…".into();
            }
        }
        self.publish();
        Ok(())
    }
    pub fn choose(&self, id: &str, row_id: &str, choice: &str) -> ApiResult<()> {
        let mut s = self.state();
        Self::idle(&s)?;
        self.owner(&s)?;
        let mut run = Self::live_by_id(&s, id)?;
        let idx = run
            .rows
            .iter()
            .position(|r| {
                r.record.id == row_id
                    && matches!(r.state, Mark::Ready | Mark::Choose)
                    && r.record.candidates.iter().any(|p| p.id == choice)
            })
            .ok_or_else(|| bad("Phiếu không thuộc dòng cần xử lý."))?;
        let row = &mut run.rows[idx];
        row.choice = Some(choice.into());
        row.state = Mark::Ready;
        row.message = "Đã chọn phiếu.".into();
        run.update_counts();
        if s.drafts.get(&run.header.tool).is_some_and(|h| h.id == id) {
            self.store.update_row(&run.header, idx, &run.rows[idx])?;
            s.drafts.insert(run.header.tool, run.header.clone());
        }
        s.live.insert(run.header.tool, run);
        drop(s);
        self.publish();
        Ok(())
    }
    pub fn start(self: &Arc<Self>, id: &str, confirm_refusal: bool) -> ApiResult<()> {
        let (run, cancel) = {
            let mut s = self.state();
            Self::idle(&s)?;
            self.owner(&s)?;
            let mut run = Self::live_by_id(&s, id)?;
            let tool = run.header.tool;
            if tool == Tool::Lookup || !matches!(run.header.phase, Phase::Paused | Phase::Review) {
                return Err(bad("Lô chưa sẵn sàng để ghi."));
            }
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
            let mut ids = BTreeSet::new();
            for r in run.rows.iter().filter(|r| r.state == Mark::Ready) {
                if r.record.requires_refusal_confirmation && !confirm_refusal {
                    return Err(bad("Cần xác nhận riêng các dòng Từ chối xét nghiệm."));
                }
                let selected = r
                    .choice
                    .as_deref()
                    .or_else(|| r.record.candidates.first().map(|c| c.id.as_str()))
                    .ok_or_else(|| bad("Thiếu thông tin phiếu."))?;
                if !ids.insert(selected) {
                    return Err(bad(
                        "Một phiếu xuất hiện nhiều lần. Hãy kiểm tra danh sách.",
                    ));
                }
            }
            if ids.is_empty() {
                return Err(bad("Không có dòng sẵn sàng để ghi."));
            }
            run.header.phase = Phase::Running;
            run.header.message = "Đang ghi các dòng đã xác nhận…".into();
            run.update_counts();
            if let Some(existing) = s.drafts.get(&tool) {
                if existing.id != id {
                    return Err(err("checkpoint", "Đang có lô khác chưa hoàn tất."));
                }
                self.store.update_run(&run.header)?;
            } else {
                self.store.create_run(&run.header, &run.rows)?;
            }
            s.drafts.insert(tool, run.header.clone());
            s.live.insert(tool, run.clone());
            let cancel = Arc::new(AtomicBool::new(false));
            s.active = Some(Active {
                id: id.into(),
                cancel: cancel.clone(),
            });
            (run, cancel)
        };
        self.publish();
        let me = Arc::clone(self);
        tokio::spawn(async move { me.execute(run, cancel).await });
        Ok(())
    }
    async fn execute(self: Arc<Self>, mut run: StoredRun, cancel: Arc<AtomicBool>) {
        let mut last = std::time::Instant::now();
        let mut persist_problem = false;
        for i in 0..run.rows.len() {
            if cancel.load(Ordering::Acquire) {
                break;
            }
            if run.rows[i].state != Mark::Ready {
                continue;
            }
            run.rows[i].state = Mark::Working;
            run.update_counts();
            if let Err(e) = self.store.update_row(&run.header, i, &run.rows[i]) {
                run.rows[i].state = Mark::Ready;
                run.header.message = text_error(&e);
                persist_problem = true;
                break;
            }
            if cancel.load(Ordering::Acquire) {
                run.rows[i].state = Mark::Ready;
                run.update_counts();
                if self.store.update_row(&run.header, i, &run.rows[i]).is_err() {
                    run.rows[i].state = Mark::Unknown;
                    persist_problem = true;
                }
                break;
            }
            let result = domain::execute(
                self.session.as_ref(),
                &run.rows[i].record,
                run.rows[i].choice.as_deref(),
            )
            .await;
            let row = &mut run.rows[i];
            match result {
                Ok(message) => {
                    row.state = Mark::Done;
                    row.message = message;
                }
                Err(error) => {
                    row.message = text_error(&error);
                    row.state = match error.code {
                        "signed-out" | "expired" | "auth-unavailable" | "cancelled" | "busy" => {
                            Mark::Ready
                        }
                        "write-rejected" | "invalid-input" | "permission" => Mark::Failed,
                        _ => Mark::Unknown,
                    };
                    if matches!(row.state, Mark::Ready | Mark::Unknown) {
                        run.header.message = row.message.clone();
                    }
                }
            }
            run.update_counts();
            if self.store.update_row(&run.header, i, &run.rows[i]).is_err() {
                run.rows[i].state = Mark::Unknown;
                run.rows[i].message =
                    "Kết quả chưa được lưu vào nhật ký. Đối chiếu trên Medinet.".into();
                run.header.message =
                    "Không lưu được tiến độ. Đã dừng trước khi ghi dòng tiếp theo.".into();
                persist_problem = true;
                break;
            }
            if last.elapsed().as_millis() >= 180 {
                self.set_live(&run);
                self.publish();
                last = std::time::Instant::now();
            }
            if matches!(run.rows[i].state, Mark::Ready | Mark::Unknown) {
                break;
            }
        }
        run.update_counts();
        run.header.phase = if run.header.count.remaining == 0 {
            Phase::Finished
        } else {
            Phase::Paused
        };
        if !persist_problem {
            if cancel.load(Ordering::Acquire) {
                run.header.message = "Đã lưu tiến độ và dừng sau dòng hiện tại.".into();
            } else if run.header.phase == Phase::Finished {
                run.header.message = "Đã xử lý xong lô. Kiểm tra các dòng cần lưu ý.".into();
            }
        }
        if let Err(e) = self.store.update_run(&run.header) {
            run.header.message = text_error(&e);
        }
        // Reload the durable header when a storage error leaves an in-flight marker behind.
        let saved = self
            .store
            .load_run(&run.header.owner, &run.header.id)
            .ok()
            .flatten()
            .map(|saved| saved.header)
            .unwrap_or_else(|| run.header.clone());
        {
            let mut s = self.state();
            if is_draft(&saved) {
                s.drafts.insert(saved.tool, saved);
            } else {
                s.drafts.remove(&saved.tool);
            }
        }
        self.finish(run);
    }

    pub fn restore(&self, tool: Tool, id: Option<&str>, file: Option<&str>) -> ApiResult<()> {
        let mut s = self.state();
        Self::idle(&s)?;
        let owner = self.owner(&s)?;
        let head = s
            .drafts
            .get(&tool)
            .filter(|h| id.is_none_or(|id| h.id == id))
            .cloned()
            .ok_or_else(|| bad("Không có lô dở của tài khoản này."))?;
        let mut run = self
            .store
            .load_run(&owner, &head.id)?
            .ok_or_else(|| bad("Không tìm thấy lô đã lưu."))?;
        if let Some(hash) = &head.source_hash {
            if let Some(f) = Self::selected(&s, file, &owner)? {
                if &f.hash != hash {
                    return Err(bad("Cần chọn đúng bản gốc của file."));
                }
                self.store.save_source(&owner, hash, &f.bytes)?;
            } else if !self.store.verify_source(&owner, hash)? {
                s.missing_sources.insert(head.id.clone());
                drop(s);
                self.publish();
                return Err(err(
                    "file",
                    "Không xác minh được bản sao. Hãy chọn đúng file gốc để khôi phục.",
                ));
            }
        }
        let interrupted = run
            .rows
            .iter()
            .enumerate()
            .filter(|(_, r)| r.state == Mark::Working)
            .map(|(i, _)| i)
            .collect::<Vec<_>>();
        run.recover();
        run.header.phase = Phase::Paused;
        run.header.message = "Đã mở lô đã lưu. Các dòng đã ghi không được gửi lại.".into();
        run.update_counts();
        for idx in interrupted {
            self.store.update_row(&run.header, idx, &run.rows[idx])?;
        }
        self.store.update_run(&run.header)?;
        s.missing_sources.remove(&head.id);
        s.drafts.insert(tool, run.header.clone());
        s.live.insert(tool, run);
        drop(s);
        self.publish();
        Ok(())
    }
    pub fn discard(&self, tool: Tool) -> ApiResult<()> {
        let mut s = self.state();
        Self::idle(&s)?;
        self.owner(&s)?;
        let mut head = s
            .drafts
            .get(&tool)
            .cloned()
            .ok_or_else(|| bad("Không có lô để đóng."))?;
        head.phase = Phase::Discarded;
        head.updated_at = chrono::Utc::now().timestamp_millis();
        head.message = "Đã đóng lô. Không ghi các dòng còn chờ.".into();
        self.store.update_run(&head)?;
        s.missing_sources.remove(&head.id);
        s.drafts.remove(&tool);
        s.live.remove(&tool);
        drop(s);
        self.publish();
        Ok(())
    }
    pub fn reconcile(&self, id: &str, row_id: &str, mark: Mark) -> ApiResult<()> {
        if !matches!(mark, Mark::Done | Mark::Skipped) {
            return Err(bad("Trạng thái đối chiếu không hợp lệ."));
        }
        let mut s = self.state();
        Self::idle(&s)?;
        self.owner(&s)?;
        let mut run = Self::live_by_id(&s, id)?;
        let idx = run
            .rows
            .iter()
            .position(|r| r.record.id == row_id && r.state == Mark::Unknown)
            .ok_or_else(|| bad("Chỉ có thể đánh dấu dòng cần đối chiếu."))?;
        run.rows[idx].state = mark;
        run.rows[idx].message = if mark == Mark::Done {
            "Đã đối chiếu: hồ sơ đã ghi."
        } else {
            "Đã đối chiếu và bỏ qua."
        }
        .into();
        run.update_counts();
        if run.header.count.remaining == 0 {
            run.header.phase = Phase::Finished;
        }
        self.store.update_row(&run.header, idx, &run.rows[idx])?;
        if is_draft(&run.header) {
            s.drafts.insert(run.header.tool, run.header.clone());
        } else {
            s.drafts.remove(&run.header.tool);
        }
        s.live.insert(run.header.tool, run);
        drop(s);
        self.publish();
        Ok(())
    }
    pub fn history(&self) -> ApiResult<Vec<HistoryInfo>> {
        let s = self.state();
        let owner = self.owner(&s)?;
        let mut entries = self
            .store
            .list_runs(&owner)?
            .into_iter()
            .map(|h| (h.id.clone(), h))
            .collect::<BTreeMap<_, _>>();
        for run in s.live.values() {
            if run.header.phase != Phase::Review {
                entries.insert(run.header.id.clone(), run.header.clone());
            }
        }
        let mut result = entries
            .into_values()
            .map(|h| {
                let active = s.active.as_ref().is_some_and(|a| a.id == h.id);
                let resumable = !active && is_draft(&h);
                HistoryInfo {
                    id: h.id,
                    tool: h.tool,
                    source_name: h.source_name,
                    updated_at: h.updated_at,
                    phase: if resumable && h.phase == Phase::Running {
                        Phase::Paused
                    } else {
                        h.phase
                    },
                    count: h.count,
                    resumable,
                }
            })
            .collect::<Vec<_>>();
        result.sort_by(|a, b| {
            b.updated_at
                .cmp(&a.updated_at)
                .then_with(|| a.id.cmp(&b.id))
        });
        Ok(result)
    }
    fn report(&self, id: &str) -> ApiResult<StoredRun> {
        let s = self.state();
        let owner = self.owner(&s)?;
        if let Ok(run) = Self::live_by_id(&s, id) {
            return Ok(run);
        }
        let mut run = self
            .store
            .load_run(&owner, id)?
            .ok_or_else(|| bad("Không tìm thấy lô của tài khoản này."))?;
        run.recover();
        Ok(run)
    }
    pub fn history_details(&self, id: &str) -> ApiResult<JobView> {
        Ok((&self.report(id)?).into())
    }
    pub fn csv(&self, id: &str) -> ApiResult<(Tool, Vec<u8>)> {
        let run = self.report(id)?;
        if run.rows.is_empty() {
            return Err(bad("Chưa có dữ liệu để xuất."));
        }
        let tool = run.header.tool;
        let mut writer = csv::Writer::from_writer(Vec::from("\u{feff}".as_bytes()));
        let map = |_: csv::Error| err("file", "Không tạo được CSV.");
        if tool == Tool::Lookup {
            writer
                .write_record([
                    "CCCD",
                    "Mẫu",
                    "Họ tên",
                    "Ngày khám",
                    "Mã bản ghi",
                    "Mã phiếu",
                    "Tình trạng",
                    "Hình thức chi trả",
                    "Kết quả xử lý",
                    "Ghi chú",
                ])
                .map_err(map)?;
        } else {
            writer
                .write_record([
                    "Dòng",
                    "Thông tin",
                    "Hồ sơ",
                    "Phiếu đã chọn",
                    "Trạng thái",
                    "Ghi chú",
                ])
                .map_err(map)?;
        }
        for (i, row) in run.rows.iter().enumerate() {
            let label = row
                .choice
                .as_ref()
                .and_then(|id| row.record.candidates.iter().find(|c| &c.id == id))
                .or_else(|| (row.record.candidates.len() == 1).then(|| &row.record.candidates[0]))
                .map(|c| c.label.as_str())
                .unwrap_or("");
            let fields = if tool == Tool::Lookup {
                match &row.record.lookup {
                    Some(x) => vec![
                        x.cccd.as_str(),
                        x.sample.as_str(),
                        x.name.as_str(),
                        x.date.as_str(),
                        x.record_id.as_str(),
                        x.form_id.as_str(),
                        x.status_text.as_str(),
                        x.payment.as_str(),
                        row.state.label(),
                        &row.message,
                    ],
                    None => vec![
                        &row.record.label,
                        &row.record.detail,
                        "",
                        "",
                        "",
                        "",
                        "",
                        "",
                        row.state.label(),
                        &row.message,
                    ],
                }
            } else {
                vec![
                    "",
                    &row.record.label,
                    &row.record.detail,
                    label,
                    row.state.label(),
                    &row.message,
                ]
            };
            let mut fields = fields.into_iter().map(csv_cell).collect::<Vec<_>>();
            if tool != Tool::Lookup {
                fields[0] = (i + 1).to_string();
            }
            writer.write_record(fields).map_err(map)?;
        }
        Ok((
            tool,
            writer
                .into_inner()
                .map_err(|_| err("file", "Không tạo được CSV."))?,
        ))
    }
}
fn csv_cell(text: &str) -> String {
    if text.starts_with(['\t', '\r', '\n'])
        || text
            .trim_start()
            .starts_with(['=', '+', '-', '@', '＝', '＋', '－', '＠'])
    {
        format!("'{text}")
    } else {
        text.into()
    }
}
