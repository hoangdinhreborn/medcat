use crate::domain::{self, Input, Tool, Upload};
use crate::medinet::{
    ApiError, ApiResult, Medinet, RequestKind, RequestSpec, Session, SessionStatus,
};
use crate::models::*;
use crate::store::{
    DataStats, PurgeKind, PurgeResult, RestoreResult, RetentionResult, Store,
};
use async_trait::async_trait;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{
    Arc, Mutex, MutexGuard,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use uuid::Uuid;

mod file_queue;
use file_queue::Queue;
#[cfg(any(feature = "desktop", test))]
mod mobile_remote;

pub const MAX_FILE: usize = 24 * 1024 * 1024;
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
fn history_info(header: RunHeader, active: bool) -> HistoryInfo {
    let resumable = !active && is_draft(&header);
    HistoryInfo {
        id: header.id,
        tool: header.tool,
        source_name: header.source_name,
        updated_at: header.updated_at,
        phase: if resumable && header.phase == Phase::Running {
            Phase::Paused
        } else {
            header.phase
        },
        count: header.count,
        resumable,
    }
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
    async fn request_guarded(
        &self,
        spec: RequestSpec,
        check: &(dyn Fn() -> ApiResult<()> + Sync),
    ) -> ApiResult<serde_json::Value> {
        check()?;
        self.request(spec).await
    }
    fn status(&self) -> SessionStatus;
    async fn login(&self, user: &str, pass: &str) -> ApiResult<SessionStatus>;
    async fn login_remembered(
        &self,
        user: &str,
        pass: &str,
        remember: bool,
    ) -> ApiResult<SessionStatus> {
        if remember {
            return Err(ApiError::new("invalid-input"));
        }
        self.login(user, pass).await
    }
    async fn restore_session(&self) -> ApiResult<SessionStatus> {
        Ok(self.status())
    }
    async fn logout(&self) -> ApiResult<()>;
    async fn focus(&self) -> ApiResult<()>;
}
#[async_trait]
impl Auth for Session {
    async fn request_guarded(
        &self,
        spec: RequestSpec,
        check: &(dyn Fn() -> ApiResult<()> + Sync),
    ) -> ApiResult<serde_json::Value> {
        Session::request_guarded(self, spec, check).await
    }
    fn status(&self) -> SessionStatus {
        Session::status(self)
    }
    async fn login(&self, user: &str, pass: &str) -> ApiResult<SessionStatus> {
        Session::login(self, user, pass).await
    }
    async fn login_remembered(
        &self,
        user: &str,
        pass: &str,
        remember: bool,
    ) -> ApiResult<SessionStatus> {
        self.login_with_remember(user, pass, remember).await
    }
    async fn restore_session(&self) -> ApiResult<SessionStatus> {
        self.restore().await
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
    #[cfg(any(feature = "desktop", test))]
    execution: Uuid,
}
impl State {
    fn set_active(&mut self, id: String, cancel: &Arc<AtomicBool>) {
        self.active = Some(Active {
            id,
            cancel: cancel.clone(),
            // A queue passes the same flag between files; preview, start and resume
            // each create a new flag and must not accept a previous attempt's stop.
            #[cfg(any(feature = "desktop", test))]
            execution: self
                .active
                .as_ref()
                .filter(|active| Arc::ptr_eq(&active.cancel, cancel))
                .map_or_else(Uuid::new_v4, |active| active.execution),
        });
    }

    // Existing Review scopes have frozen inputs; only local selections and first
    // visits to queued files can change their readiness/fingerprint in place.
    fn note_review_change(&mut self) {
        #[cfg(any(feature = "desktop", test))]
        {
            self.review_generation = self.review_generation.wrapping_add(1);
        }
    }
}
#[derive(Default)]
struct State {
    owner: Option<String>,
    live: BTreeMap<Tool, StoredRun>,
    drafts: BTreeMap<Tool, RunHeader>,
    missing_sources: BTreeSet<String>,
    files: Vec<Source>,
    file_queue: Option<Queue>,
    active: Option<Active>,
    #[cfg(any(feature = "desktop", test))]
    stopped_single: BTreeMap<Tool, String>,
    #[cfg(any(feature = "desktop", test))]
    review_generation: u64,
    switching: bool,
    closing: bool,
    updating: bool,
}

#[cfg(feature = "desktop")]
pub(crate) struct InstallGuard(Arc<Controller>);

#[cfg(feature = "desktop")]
impl Drop for InstallGuard {
    fn drop(&mut self) {
        self.0.state().updating = false;
        self.0.publish();
    }
}

#[cfg(feature = "desktop")]
pub(crate) enum CloseDisposition {
    Allow,
    WaitForCheckpoint,
    InstallerOwnsShutdown,
}
struct ChangeGuard<'a>(&'a Controller);
impl Drop for ChangeGuard<'_> {
    fn drop(&mut self) {
        self.0.state().switching = false;
        self.0.publish();
    }
}

type LicenseGate = dyn Fn() -> bool + Send + Sync;

fn license_required() -> ApiError {
    err(
        "license-required",
        "MedCat chưa có giấy phép còn hiệu lực. Đã giữ tiến độ; hãy kiểm tra quyền sử dụng trước khi chạy tiếp.",
    )
}

struct LicensedRequest<'a> {
    transport: &'a dyn Auth,
    allowed: &'a LicenseGate,
    reads: bool,
}

#[async_trait]
impl Medinet for LicensedRequest<'_> {
    async fn request(&self, spec: RequestSpec) -> ApiResult<serde_json::Value> {
        if self.reads || spec.kind == RequestKind::Write {
            return self
                .transport
                .request_guarded(spec, &|| {
                    if (self.allowed)() {
                        Ok(())
                    } else {
                        Err(license_required())
                    }
                })
                .await;
        }
        // Allow verification of a write that was already sent under a valid lease.
        self.transport.request(spec).await
    }
}

/// A supplemental detail lookup may only dispatch a read. The checked session epoch
/// is atomic because Session may call the guard while holding its own auth lock.
struct AdminReadRequest<'a> {
    transport: &'a dyn Auth,
    check: &'a (dyn Fn() -> ApiResult<()> + Sync),
}

#[async_trait]
impl Medinet for AdminReadRequest<'_> {
    async fn request(&self, spec: RequestSpec) -> ApiResult<serde_json::Value> {
        if spec.kind != RequestKind::Read {
            return Err(ApiError::new("permission"));
        }
        self.transport.request_guarded(spec, self.check).await
    }
}

pub struct Controller {
    session: Arc<dyn Auth>,
    license_allowed: Box<LicenseGate>,
    account_epoch: AtomicU64,
    admin_read: tokio::sync::Mutex<()>,
    store: Store,
    state: Mutex<State>,
    changed: Box<dyn Fn() + Send + Sync>,
    #[cfg(any(feature = "desktop", test))]
    on_run_metric: Option<Box<dyn Fn(crate::licensing::RunMetric) + Send + Sync>>,
}
impl Controller {
    pub fn new(
        session: Arc<dyn Auth>,
        store: Store,
        changed: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        Self::new_with_license(session, store, changed, || true)
    }

    pub fn new_with_license(
        session: Arc<dyn Auth>,
        store: Store,
        changed: impl Fn() + Send + Sync + 'static,
        allowed: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Self {
        Self {
            session,
            license_allowed: Box::new(allowed),
            account_epoch: AtomicU64::new(0),
            admin_read: tokio::sync::Mutex::new(()),
            store,
            state: Mutex::new(State::default()),
            changed: Box::new(changed),
            #[cfg(any(feature = "desktop", test))]
            on_run_metric: None,
        }
    }

    #[cfg(any(feature = "desktop", test))]
    pub fn with_run_metric(
        mut self,
        callback: impl Fn(crate::licensing::RunMetric) + Send + Sync + 'static,
    ) -> Self {
        self.on_run_metric = Some(Box::new(callback));
        self
    }

    fn emit_run_metric(&self, run: &StoredRun, cancelled: bool) {
        #[cfg(any(feature = "desktop", test))]
        if let Some(callback) = &self.on_run_metric {
            let tool = match run.header.tool {
                Tool::Lookup => "lookup",
                Tool::Conclusion => "conclusion",
                Tool::Cls => "cls",
                Tool::Workplace => "workplace",
            };
            let outcome = match run.header.phase {
                Phase::Finished => "finished",
                Phase::Failed => "failed",
                Phase::Paused if cancelled => "stopped",
                Phase::Paused => "paused",
                _ => return,
            };
            let skipped = run
                .rows
                .iter()
                .filter(|row| row.state == Mark::Skipped)
                .count();
            callback(crate::licensing::RunMetric {
                tool,
                outcome,
                total: run.header.count.total,
                done: run.header.count.done,
                failed: run.header.count.failed,
                skipped,
            });
        }
        #[cfg(not(any(feature = "desktop", test)))]
        let _ = (run, cancelled);
    }
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().expect("job state mutex poisoned")
    }
    /// Best-effort durable copy of the open file queue. Losing it must never
    /// block the action that changed the queue; it only costs durability.
    fn persist_file_queue(&self, s: &State, owner: &str) {
        if let Some(queue) = &s.file_queue {
            let _ = self.store.save_file_queue(owner, queue);
        }
    }
    fn owner(&self, state: &State) -> ApiResult<String> {
        let session = self.session.status();
        if state.switching || state.updating {
            return Err(busy());
        }
        if !matches!(session.state.as_str(), "active" | "refreshing") || state.owner != session.key
        {
            return Err(signed_out());
        }
        session.key.ok_or_else(signed_out)
    }
    fn idle(state: &State) -> ApiResult<()> {
        if state.active.is_some() || state.switching || state.closing || state.updating {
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
    #[cfg(feature = "desktop")]
    pub(crate) fn require_update_idle(&self) -> ApiResult<()> {
        Self::idle(&self.state())
    }

    #[cfg(feature = "desktop")]
    pub(crate) fn reserve_install(self: &Arc<Self>) -> ApiResult<InstallGuard> {
        let mut state = self.state();
        Self::idle(&state)?;
        // Job workers clear the active slot only after their SQLite transactions finish.
        // Setting updating under the same lock prevents any subsequent write or account switch.
        state.updating = true;
        Ok(InstallGuard(self.clone()))
    }

    #[cfg(feature = "desktop")]
    pub(crate) fn request_window_close(&self) -> CloseDisposition {
        let mut state = self.state();
        if state.updating {
            return CloseDisposition::InstallerOwnsShutdown;
        }
        // Even an idle browser close must win the race against a later installer handoff.
        state.closing = true;
        if let Some(task) = &state.active {
            task.cancel.store(true, Ordering::Release);
        }
        let wait = state.active.is_some() || state.switching;
        drop(state);
        if wait {
            self.publish();
            CloseDisposition::WaitForCheckpoint
        } else {
            CloseDisposition::Allow
        }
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
        if self.shutting_down() {
            return;
        }
        let _ = self.session.focus().await;
        self.publish();
    }

    fn shutting_down(&self) -> bool {
        let state = self.state();
        state.closing || state.updating
    }

    pub async fn tick(&self) {
        if self.shutting_down() {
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
        let mut jobs: BTreeMap<Tool, JobView> = if same {
            s.live
                .iter()
                .map(|(tool, run)| (*tool, run.into()))
                .collect()
        } else {
            BTreeMap::new()
        };
        if same
            && let Some(queue) = &s.file_queue
            && let Some(live) = s.live.get(&queue.tool())
            && let Some(view) = jobs.get_mut(&queue.tool())
        {
            queue.annotate_duplicates(view, live);
        }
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
            admin_extra_catalogs: domain::admin_extra_catalogs(),
            intake_catalogs: crate::intake::ui_catalogs(),
            file_queue: if same {
                s.file_queue
                    .as_ref()
                    .map(|queue| queue.view(s.live.get(&queue.tool())))
            } else {
                None
            },
        }
    }
    pub async fn login(&self, user: &str, pass: &str) -> ApiResult<()> {
        self.login_remembered(user, pass, false).await
    }
    pub async fn login_remembered(&self, user: &str, pass: &str, remember: bool) -> ApiResult<()> {
        self.enter_session(self.session.login_remembered(user, pass, remember))
            .await
    }
    pub async fn restore_session(&self) -> ApiResult<()> {
        self.enter_session(self.session.restore_session()).await
    }
    async fn enter_session(
        &self,
        authentication: impl std::future::Future<Output = ApiResult<SessionStatus>>,
    ) -> ApiResult<()> {
        {
            let mut s = self.state();
            Self::idle(&s)?;
            self.account_epoch.fetch_add(1, Ordering::AcqRel);
            s.switching = true;
        }
        let _done = ChangeGuard(self);
        self.publish();
        let auth = authentication.await?;
        let Some(owner) = auth.key.filter(|_| auth.state == "active") else {
            return Ok(());
        };
        // Retention is enforced before listing so resumed work reflects the
        // kept window. Queue runs survive here: they are current work.
        if let Ok(days) = self.store.retention_days(&owner)
            && days > 0
        {
            let _ = self.store.prune_retention(&owner, days);
        }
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
        let changed_owner = s.owner.as_deref() != Some(&owner);
        if changed_owner {
            s.live.clear();
            #[cfg(any(feature = "desktop", test))]
            s.stopped_single.clear();
            s.files.clear();
            s.file_queue = None;
            s.missing_sources.clear();
        }
        s.owner = Some(owner.clone());
        s.drafts = drafts;
        // A persisted queue resumes across restarts and account switches. Corrupt
        // or absent copies simply start without a queue.
        if s.file_queue.is_none()
            && let Some(queue) = self
                .store
                .load_file_queue::<Queue>(&owner)
                .ok()
                .flatten()
                .and_then(|queue| queue.recover(&self.store, &owner))
        {
            let tool = queue.tool();
            if let Some(run) = queue.recovered_run() {
                s.live.insert(tool, run);
            }
            s.file_queue = Some(queue);
        }
        Ok(())
    }
    pub async fn logout(&self) -> ApiResult<()> {
        {
            let mut s = self.state();
            Self::idle(&s)?;
            let purge = match self.owner(&s) {
                Ok(owner) => self
                    .store
                    .purge_on_logout(&owner)
                    .unwrap_or(false)
                    .then_some(owner),
                Err(_) => None,
            };
            if let Some(owner) = purge {
                self.store.purge(&owner, PurgeKind::All)?;
                // Keep the opt-in preference so the next sign-in on this account
                // does not silently forget the user's privacy choice.
                let _ = self.store.set_purge_on_logout(&owner, true);
            }
            self.account_epoch.fetch_add(1, Ordering::AcqRel);
            s.switching = true;
            s.owner = None;
            s.live.clear();
            #[cfg(any(feature = "desktop", test))]
            s.stopped_single.clear();
            s.drafts.clear();
            s.files.clear();
            s.file_queue = None;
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
        Self::validate_file(&name, &bytes)?;
        Ok(Self::insert_file(&mut s, owner, name, bytes))
    }
    fn validate_file(name: &str, bytes: &[u8]) -> ApiResult<()> {
        if bytes.is_empty() || bytes.len() > MAX_FILE {
            return Err(bad("File phải khác rỗng và tối đa 24 MB."));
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
        Ok(())
    }
    fn insert_file(s: &mut State, owner: &str, name: String, bytes: Vec<u8>) -> PickedFile {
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
        info
    }
    pub fn accept_batch_files(
        &self,
        owner: &str,
        files: Vec<(String, Vec<u8>)>,
    ) -> ApiResult<Vec<PickedFile>> {
        let mut s = self.state();
        Self::idle(&s)?;
        if self.owner(&s)? != owner {
            return Err(signed_out());
        }
        if !(2..=3).contains(&files.len()) {
            return Err(bad("Hãy chọn 2–3 tệp."));
        }
        for (name, bytes) in &files {
            Self::validate_file(name, bytes)?;
        }
        Ok(files
            .into_iter()
            .map(|(name, bytes)| Self::insert_file(&mut s, owner, name, bytes))
            .collect())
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
    #[cfg(feature = "desktop")]
    pub(crate) fn intake_file(&self, id: &str, expected_owner: &str) -> ApiResult<Upload> {
        let s = self.state();
        if self.owner(&s)? != expected_owner {
            return Err(ApiError::new("cancelled"));
        }
        let source = Self::selected(&s, Some(id), expected_owner)?
            .ok_or_else(|| bad("Hãy chọn file trước."))?;
        Ok(Upload {
            name: source.name,
            bytes: source.bytes,
        })
    }

    #[cfg(feature = "desktop")]
    pub(crate) async fn intake_addresses(
        &self,
        id: &str,
        owner: &str,
    ) -> ApiResult<crate::intake::AddressCheck> {
        if !(self.license_allowed)() {
            return Err(license_required());
        }
        let file = self.intake_file(id, owner)?;
        let api = LicensedRequest {
            transport: self.session.as_ref(),
            allowed: self.license_allowed.as_ref(),
            reads: true,
        };
        let outcome = crate::intake::verify_addresses(&api, file).await;
        if self.account_key()? != owner {
            return Err(ApiError::new("cancelled"));
        }
        outcome
    }

    /// Single-row trial save: re-reads the stored file, resolves catalogs and the
    /// citizen on Medinet, dispatches exactly one `SAVE`, then verifies by read-back.
    /// The license gate applies to every read and to the write itself.
    #[cfg(feature = "desktop")]
    pub(crate) async fn intake_trial_save(
        &self,
        id: &str,
        line: usize,
        owner: &str,
    ) -> ApiResult<crate::intake::TrialSaveReport> {
        if !(self.license_allowed)() {
            return Err(license_required());
        }
        let file = self.intake_file(id, owner)?;
        let api = LicensedRequest {
            transport: self.session.as_ref(),
            allowed: self.license_allowed.as_ref(),
            reads: true,
        };
        let outcome = crate::intake::trial_save(&api, file, line).await;
        if self.account_key()? != owner {
            return Err(ApiError::new("cancelled"));
        }
        outcome
    }

    /// Single-row trial save from a manually typed form: same validation, catalog
    /// resolution, confirmed `SAVE`, and read-back as a spreadsheet row.
    #[cfg(feature = "desktop")]
    pub(crate) async fn intake_trial_save_manual(
        &self,
        input: crate::intake::ManualRow,
        owner: &str,
    ) -> ApiResult<crate::intake::TrialSaveReport> {
        if !(self.license_allowed)() {
            return Err(license_required());
        }
        self.owner(&self.state())?;
        let api = LicensedRequest {
            transport: self.session.as_ref(),
            allowed: self.license_allowed.as_ref(),
            reads: true,
        };
        let outcome = crate::intake::trial_save_manual(&api, input).await;
        if self.account_key()? != owner {
            return Err(ApiError::new("cancelled"));
        }
        outcome
    }

    #[cfg(feature = "desktop")]
    pub(crate) async fn admin_wards(&self, province: u32) -> ApiResult<Vec<domain::Workplace>> {
        let epoch = self.account_epoch.load(Ordering::Acquire);
        let owner = self.account_key()?;
        let check = || {
            if self.account_epoch.load(Ordering::Acquire) != epoch {
                return Err(ApiError::new("cancelled"));
            }
            if !(self.license_allowed)() {
                return Err(license_required());
            }
            Ok(())
        };
        check()?;
        let api = AdminReadRequest {
            transport: self.session.as_ref(),
            check: &check,
        };
        let entries = crate::intake::legacy_ward_catalog(&api, province).await?;
        check()?;
        if self.account_key()? != owner {
            return Err(ApiError::new("cancelled"));
        }
        Ok(entries
            .into_iter()
            .map(|(id, name)| domain::Workplace { id, name })
            .collect())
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
    fn finish(&self, mut run: StoredRun, stopped: bool) {
        run.update_counts();
        let mut s = self.state();
        if s.active.as_ref().is_some_and(|a| a.id == run.header.id) {
            s.active = None;
        }
        if s.owner.as_deref() == Some(&run.header.owner) {
            #[cfg(any(feature = "desktop", test))]
            if stopped {
                s.stopped_single
                    .insert(run.header.tool, run.header.id.clone());
            } else {
                s.stopped_single.remove(&run.header.tool);
            }
            #[cfg(not(any(feature = "desktop", test)))]
            let _ = stopped;
            s.live.insert(run.header.tool, run);
        }
        drop(s);
        self.publish();
    }

    fn domain_input(input: PreviewInput, file: Option<Source>) -> Input {
        Input {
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
            exam_method: input.exam_method,
            payment: input.payment,
            admin_extra: input.admin_extra,
            all: input.all,
            refuse_blanks: input.refuse_blanks,
        }
    }

    #[cfg(feature = "desktop")]
    pub(crate) fn check_source(
        &self,
        input: PreviewInput,
    ) -> ApiResult<domain::preflight::Preflight> {
        let file = {
            let s = self.state();
            let owner = self.owner(&s)?;
            Self::selected(&s, input.file_id.as_deref(), &owner)?
        };
        domain::preflight::inspect(&Self::domain_input(input, file))
    }

    pub fn preview(self: &Arc<Self>, input: PreviewInput) -> ApiResult<()> {
        if !(self.license_allowed)() {
            return Err(license_required());
        }
        if input.from.len() > 20
            || input.to.len() > 20
            || input.list.as_ref().is_some_and(|list| list.len() > 1_000_000)
        {
            return Err(bad("Thông tin yêu cầu quá dài."));
        }
        let (file, mut run, cancel) = {
            let mut s = self.state();
            Self::idle(&s)?;
            let owner = self.owner(&s)?;
            if s.file_queue
                .as_ref()
                .is_some_and(|queue| queue.tool() == input.tool)
            {
                return Err(bad("Hãy đóng hàng đợi của công cụ này trước."));
            }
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
            s.set_active(id, &cancel);
            s.live.insert(input.tool, run.clone());
            (file, run, cancel)
        };
        self.publish();
        let me = Arc::clone(self);
        let tool = input.tool;
        let query = Self::domain_input(input, file);
        tokio::spawn(async move {
            // A direct IPC caller cannot skip validation; no query or durable source write precedes it.
            let checked = tokio::task::spawn_blocking(move || {
                domain::preflight::inspect(&query)?.require_valid()?;
                Ok::<_, ApiError>(query)
            })
            .await
            .unwrap_or_else(|_| Err(ApiError::new("invalid-response")));
            let query = match checked {
                Ok(query) => query,
                Err(error) => {
                    run.header.phase = Phase::Failed;
                    run.header.message = text_error(&error);
                    me.finish(run, false);
                    return;
                }
            };
            if let Some(source) = &query.file
                && let Some(hash) = &run.header.source_hash
                && let Err(e) = me.store.save_source(&run.header.owner, hash, &source.bytes)
            {
                run.header.phase = Phase::Failed;
                run.header.message = text_error(&e);
                me.finish(run, false);
                return;
            }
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
            let api = LicensedRequest {
                transport: me.session.as_ref(),
                allowed: me.license_allowed.as_ref(),
                reads: true,
            };
            let mut stopped = false;
            match domain::prepare_with(
                &api,
                query,
                &|| cancel.load(Ordering::Acquire),
                &mut progress,
            )
            .await
            {
                Ok(rows) => {
                    run.rows = rows.into_iter().map(Into::into).collect();
                    run.header.phase = if tool == Tool::Lookup || run.rows.is_empty() {
                        Phase::Finished
                    } else {
                        Phase::Review
                    };
                    run.header.message = if tool == Tool::Lookup {
                        "Đã tra cứu xong."
                    } else {
                        "Xem trước danh sách và chọn đúng hồ sơ trước khi ghi."
                    }
                    .into();
                }
                Err(e) => {
                    stopped = e.code == "cancelled" && cancel.load(Ordering::Acquire);
                    run.header.phase = Phase::Failed;
                    run.header.message = text_error(&e);
                }
            }
            run.update_counts();
            if tool == Tool::Lookup
                && let Err(e) = me.store.create_run(&run.header, &run.rows)
            {
                run.header.message = text_error(&e);
            }
            if tool == Tool::Lookup {
                me.emit_run_metric(&run, cancel.load(Ordering::Acquire));
            }
            me.finish(run, stopped);
        });
        Ok(())
    }
    pub fn stop(&self, id: &str) -> ApiResult<()> {
        {
            let mut s = self.state();
            self.owner(&s)?;
            let matches = s.active.as_ref().is_some_and(|active| {
                active.id == id
                    || s.file_queue
                        .as_ref()
                        .is_some_and(|queue| queue.shares_active(id, &active.id))
            });
            if !matches {
                return Err(bad("Lô này không chạy."));
            }
            Self::cancel_active(&mut s);
        }
        self.publish();
        Ok(())
    }

    fn cancel_active(state: &mut State) {
        if let Some(active) = &state.active {
            active.cancel.store(true, Ordering::Release);
            if let Some(run) = state.live.values_mut().find(|r| r.header.id == active.id) {
                run.header.message = "Đang dừng sau dòng hiện tại…".into();
            }
        }
    }

    pub fn choose(&self, id: &str, row_id: &str, choice: &str) -> ApiResult<()> {
        let mut s = self.state();
        Self::idle(&s)?;
        let owner = self.owner(&s)?;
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
        let tool = run.header.tool;
        if let Some(queue) = s.file_queue.as_mut().filter(|queue| queue.tool() == tool) {
            queue.save_selection(run.clone());
        }
        if s.file_queue.is_some() {
            self.persist_file_queue(&s, &owner);
        }
        s.live.insert(tool, run);
        s.note_review_change();
        drop(s);
        self.publish();
        Ok(())
    }
    fn set_row_skipped(&self, id: &str, row_id: &str, skip: bool) -> ApiResult<()> {
        let mut s = self.state();
        Self::idle(&s)?;
        let owner = self.owner(&s)?;
        let mut run = Self::live_by_id(&s, id)?;
        let tool = run.header.tool;
        if tool == Tool::Lookup
            || !matches!(
                run.header.phase,
                Phase::Review | Phase::Paused | Phase::Finished
            )
        {
            return Err(bad(
                "Chỉ có thể bỏ qua hoặc khôi phục dòng khi lô đang xem xét, tạm dừng hoặc đã xử lý xong.",
            ));
        }
        if s.file_queue
            .as_ref()
            .is_some_and(|queue| queue.tool() == tool && !queue.editable())
        {
            return Err(bad(
                "Chỉ có thể bỏ qua hoặc khôi phục dòng khi hàng đợi đang xem xét.",
            ));
        }
        let idx = run
            .rows
            .iter()
            .position(|row| {
                row.record.id == row_id
                    && if skip {
                        matches!(row.state, Mark::Ready | Mark::Choose)
                    } else {
                        row.state == Mark::Skipped && !row.record.candidates.is_empty()
                    }
            })
            .ok_or_else(|| {
                if skip {
                    bad("Chỉ có thể bỏ qua dòng sẵn sàng hoặc cần chọn phiếu.")
                } else {
                    bad("Chỉ có thể khôi phục dòng đã bỏ qua có phiếu đã đối chiếu.")
                }
            })?;
        let persisted = self.store.has_run(&run.header.owner, &run.header.id)?;
        let queued = s
            .file_queue
            .as_ref()
            .is_some_and(|queue| queue.tool() == tool);
        let (new_phase, new_message) = if skip {
            let mut phase = run.header.phase;
            let mut message = run.header.message.clone();
            run.rows[idx].state = Mark::Skipped;
            run.rows[idx].message = "Đã bỏ qua dòng này.".into();
            let probe = {
                let mut probe = run.clone();
                probe.update_counts();
                probe.header.count.remaining
            };
            if probe == 0 && !queued && persisted {
                phase = Phase::Finished;
                message = "Đã bỏ qua tất cả dòng còn chờ ghi.".into();
            } else if probe == 0 && !queued {
                message = "Đã bỏ qua tất cả dòng còn chờ ghi.".into();
            } else if probe == 0 {
                message = "Đã bỏ qua tất cả dòng còn chờ ghi của tệp này.".into();
            } else if !persisted && run.header.phase == Phase::Finished {
                phase = Phase::Review;
            }
            (phase, message)
        } else {
            let row = &mut run.rows[idx];
            row.state = if row.choice.is_some() || row.record.candidates.len() <= 1 {
                Mark::Ready
            } else {
                Mark::Choose
            };
            row.message = if row.state == Mark::Choose {
                "Chọn đúng phiếu trước khi ghi.".into()
            } else {
                "Đã khôi phục dòng.".into()
            };
            let phase = match run.header.phase {
                Phase::Finished => {
                    if persisted {
                        Phase::Paused
                    } else {
                        Phase::Review
                    }
                }
                _ => run.header.phase,
            };
            (phase, "Đã khôi phục dòng để xem lại trước khi ghi.".into())
        };
        run.header.phase = new_phase;
        run.header.message = new_message;
        run.update_counts();
        if persisted {
            self.store.update_row(&run.header, idx, &run.rows[idx])?;
            if is_draft(&run.header) {
                s.drafts.insert(tool, run.header.clone());
            } else {
                s.drafts.remove(&tool);
            }
        }
        if let Some(queue) = s.file_queue.as_mut().filter(|queue| queue.tool() == tool) {
            queue.save_selection(run.clone());
        }
        if s.file_queue.is_some() {
            self.persist_file_queue(&s, &owner);
        }
        s.live.insert(tool, run);
        drop(s);
        self.publish();
        Ok(())
    }
    pub fn skip_row(&self, id: &str, row_id: &str) -> ApiResult<()> {
        self.set_row_skipped(id, row_id, true)
    }
    pub fn restore_row(&self, id: &str, row_id: &str) -> ApiResult<()> {
        self.set_row_skipped(id, row_id, false)
    }
    fn verify_single_start(run: &StoredRun, confirm_refusal: bool) -> ApiResult<()> {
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
        for row in run.rows.iter().filter(|r| r.state == Mark::Ready) {
            if row.record.requires_refusal_confirmation && !confirm_refusal {
                return Err(bad("Cần xác nhận riêng các dòng Từ chối xét nghiệm."));
            }
            let selected = row
                .choice
                .as_deref()
                .or_else(|| row.record.candidates.first().map(|c| c.id.as_str()))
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
        Ok(())
    }

    pub fn start(self: &Arc<Self>, id: &str, confirm_refusal: bool) -> ApiResult<()> {
        if !(self.license_allowed)() {
            return Err(license_required());
        }
        let (run, cancel) = {
            let mut s = self.state();
            Self::idle(&s)?;
            self.owner(&s)?;
            let mut run = Self::live_by_id(&s, id)?;
            let tool = run.header.tool;
            if s.file_queue
                .as_ref()
                .is_some_and(|queue| queue.tool() == tool)
            {
                return Err(bad(
                    "Hãy xác nhận hoặc đóng hàng đợi của công cụ này trước.",
                ));
            }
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
            let mut ready = 0usize;
            for r in run.rows.iter().filter(|r| r.state == Mark::Ready) {
                if r.record.requires_refusal_confirmation && !confirm_refusal {
                    return Err(bad("Cần xác nhận riêng các dòng Từ chối xét nghiệm."));
                }
                if r.choice
                    .as_deref()
                    .or_else(|| r.record.candidates.first().map(|c| c.id.as_str()))
                    .is_none()
                {
                    return Err(bad("Thiếu thông tin phiếu."));
                }
                ready += 1;
            }
            if ready == 0 {
                return Err(bad("Không có dòng sẵn sàng để ghi."));
            }
            let contexts: Vec<_> = run
                .rows
                .iter()
                .enumerate()
                .map(|(index, row)| crate::duplicates::RowContext {
                    file: None,
                    index,
                    row,
                })
                .collect();
            let groups = crate::duplicates::find_duplicates(tool, &contexts, true, true);
            if !groups.is_empty() {
                return Err(bad(&crate::duplicates::duplicate_message(
                    &contexts, &groups, false,
                )));
            }
            Self::verify_single_start(&run, confirm_refusal)?;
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
            s.set_active(id.into(), &cancel);
            (run, cancel)
        };
        self.publish();
        let me = Arc::clone(self);
        tokio::spawn(async move { me.execute(run, cancel).await });
        Ok(())
    }
    async fn execute(self: Arc<Self>, run: StoredRun, cancel: Arc<AtomicBool>) {
        let (run, _, stopped) = self.execute_one(run, &cancel, false).await;
        self.emit_run_metric(&run, cancel.load(Ordering::Acquire));
        self.finish(run, stopped);
    }

    async fn execute_one(
        &self,
        mut run: StoredRun,
        cancel: &AtomicBool,
        stop_on_failure: bool,
    ) -> (StoredRun, bool, bool) {
        let mut last = std::time::Instant::now();
        let mut persist_problem = false;
        for i in 0..run.rows.len() {
            if cancel.load(Ordering::Acquire) {
                break;
            }
            if run.rows[i].state != Mark::Ready {
                continue;
            }
            if !(self.license_allowed)() {
                run.header.message = license_required().message;
                break;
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
            let api = LicensedRequest {
                transport: self.session.as_ref(),
                allowed: self.license_allowed.as_ref(),
                reads: false,
            };
            let result =
                domain::execute(&api, &run.rows[i].record, run.rows[i].choice.as_deref()).await;
            let row = &mut run.rows[i];
            match result {
                Ok(message) => {
                    row.state = Mark::Done;
                    row.message = message;
                }
                Err(error) => {
                    row.message = text_error(&error);
                    row.state = match error.code {
                        "signed-out" | "expired" | "auth-unavailable" | "cancelled" | "busy"
                        | "license-required" => Mark::Ready,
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
            if matches!(run.rows[i].state, Mark::Ready | Mark::Unknown)
                || (stop_on_failure && run.rows[i].state == Mark::Failed)
            {
                break;
            }
        }
        run.update_counts();
        run.header.phase = if run.header.count.remaining == 0 {
            Phase::Finished
        } else {
            Phase::Paused
        };
        let cancelled = cancel.load(Ordering::Acquire);
        if !persist_problem {
            if cancelled {
                run.header.message = "Đã lưu tiến độ và dừng sau dòng hiện tại.".into();
            } else if run.header.phase == Phase::Finished {
                run.header.message = "Đã xử lý xong lô. Kiểm tra các dòng cần lưu ý.".into();
            }
        }
        if let Err(e) = self.store.update_run(&run.header) {
            persist_problem = true;
            run.header.message = text_error(&e);
        }
        // Reload the durable header when a storage error leaves an in-flight marker behind.
        let saved = match self.store.load_run(&run.header.owner, &run.header.id) {
            Ok(Some(saved)) => saved.header,
            _ => {
                persist_problem = true;
                run.header.clone()
            }
        };
        {
            let mut s = self.state();
            if is_draft(&saved) {
                s.drafts.insert(saved.tool, saved);
            } else {
                s.drafts.remove(&saved.tool);
            }
        }
        let stopped = !persist_problem && cancelled && run.header.phase == Phase::Paused;
        (run, !persist_problem, stopped)
    }

    pub fn restore(&self, tool: Tool, id: Option<&str>, file: Option<&str>) -> ApiResult<()> {
        let mut s = self.state();
        Self::idle(&s)?;
        if s.file_queue
            .as_ref()
            .is_some_and(|queue| queue.tool() == tool)
        {
            return Err(bad(
                "Hãy đóng hàng đợi của công cụ này trước khi khôi phục lô.",
            ));
        }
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
        if s.file_queue
            .as_ref()
            .is_some_and(|queue| queue.tool() == tool)
        {
            return Err(bad("Hãy đóng hàng đợi của công cụ này trước khi đóng lô."));
        }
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
        let owner = self.owner(&s)?;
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
        let tool = run.header.tool;
        if is_draft(&run.header) {
            s.drafts.insert(tool, run.header.clone());
        } else {
            s.drafts.remove(&tool);
        }
        if let Some(queue) = s.file_queue.as_mut().filter(|queue| queue.tool() == tool) {
            queue.save_selection(run.clone());
        }
        if s.file_queue.is_some() {
            self.persist_file_queue(&s, &owner);
        }
        s.live.insert(tool, run);
        drop(s);
        self.publish();
        Ok(())
    }
    pub fn delete_history(&self, id: &str) -> ApiResult<()> {
        let mut s = self.state();
        Self::idle(&s)?;
        let owner = self.owner(&s)?;
        if s.active.as_ref().is_some_and(|active| active.id == id) {
            return Err(busy());
        }
        let queue_entry_busy = s.file_queue.as_ref().is_some_and(|queue| {
            queue.runs().any(|run| {
                run.header.id == id
                    && matches!(run.header.phase, Phase::Preparing | Phase::Running)
            })
        });
        if queue_entry_busy {
            return Err(bad("Không thể xóa lô đang chạy. Hãy dừng lô trước."));
        }
        if let Some(live) = s.live.values().find(|run| run.header.id == id) {
            if matches!(live.header.phase, Phase::Preparing | Phase::Running) {
                return Err(bad("Không thể xóa lô đang chạy. Hãy dừng lô trước."));
            }
            if live.header.owner != owner {
                return Err(signed_out());
            }
        }
        let removed = self.store.delete_run(&owner, id)?;
        let live_tool = s
            .live
            .values()
            .find(|run| run.header.id == id)
            .map(|run| run.header.tool);
        if !removed && live_tool.is_none() {
            return Err(bad("Không tìm thấy lô của tài khoản này."));
        }
        let mut close_queue = false;
        let mut next_live = None;
        if let Some(tool) = live_tool {
            s.live.remove(&tool);
            if let Some(queue) = s.file_queue.as_mut().filter(|queue| queue.tool() == tool) {
                queue.remove_run(id);
                if queue.is_empty() {
                    close_queue = true;
                } else {
                    next_live = queue.recovered_run().map(|run| (tool, run));
                }
            }
        } else if let Some(queue) = s.file_queue.as_mut() {
            if queue.remove_run(id) && queue.is_empty() {
                close_queue = true;
            }
        }
        if close_queue {
            s.file_queue = None;
            self.store.clear_file_queue(&owner)?;
        } else if s.file_queue.is_some() {
            self.persist_file_queue(&s, &owner);
        }
        if let Some((tool, run)) = next_live {
            s.live.insert(tool, run);
        }
        s.drafts.retain(|_, header| header.id != id);
        s.missing_sources.remove(id);
        drop(s);
        self.publish();
        Ok(())
    }
    /// Delete several local history runs. Active/running runs are refused before
    /// anything is removed so the operation is all-or-nothing for busy entries.
    pub fn delete_histories(&self, ids: Vec<String>) -> ApiResult<u64> {
        if ids.is_empty() || ids.len() > 500 {
            return Err(bad("Danh sách lô cần xóa không hợp lệ."));
        }
        let mut s = self.state();
        Self::idle(&s)?;
        let owner = self.owner(&s)?;
        let unique: Vec<String> = ids.into_iter().collect::<BTreeSet<_>>().into_iter().collect();
        let mut targets = 0u64;
        for id in &unique {
            if id.len() != 36 || Uuid::parse_str(id).is_err() {
                return Err(bad("Mã lô không hợp lệ."));
            }
            if s.active.as_ref().is_some_and(|active| active.id == *id) {
                return Err(busy());
            }
            let queue_busy = s.file_queue.as_ref().is_some_and(|queue| {
                queue.runs().any(|run| {
                    run.header.id == *id
                        && matches!(run.header.phase, Phase::Preparing | Phase::Running)
                })
            });
            if queue_busy {
                return Err(bad("Không thể xóa lô đang chạy. Hãy dừng lô trước."));
            }
            if let Some(live) = s.live.values().find(|run| run.header.id == *id) {
                if matches!(live.header.phase, Phase::Preparing | Phase::Running) {
                    return Err(bad("Không thể xóa lô đang chạy. Hãy dừng lô trước."));
                }
                if live.header.owner != owner {
                    return Err(signed_out());
                }
            }
            if self.store.has_run(&owner, id)?
                || s.live.values().any(|run| run.header.id == *id)
            {
                targets += 1;
            }
        }
        if targets as usize != unique.len() {
            return Err(bad("Không tìm thấy lô của tài khoản này."));
        }
        self.store.delete_runs(&owner, &unique)?;
        let mut affected_tools = BTreeSet::new();
        let mut close_queue = false;
        for id in &unique {
            let live_tool = s
                .live
                .values()
                .find(|run| run.header.id == *id)
                .map(|run| run.header.tool);
            if let Some(tool) = live_tool {
                affected_tools.insert(tool);
                s.live.remove(&tool);
                if let Some(queue) = s.file_queue.as_mut().filter(|queue| queue.tool() == tool) {
                    queue.remove_run(id);
                    if queue.is_empty() {
                        close_queue = true;
                    }
                }
            } else if let Some(queue) = s.file_queue.as_mut() {
                if queue.remove_run(id) {
                    affected_tools.insert(queue.tool());
                    if queue.is_empty() {
                        close_queue = true;
                    }
                }
            }
            s.drafts.retain(|_, header| header.id != *id);
            s.missing_sources.remove(id);
        }
        if close_queue {
            s.file_queue = None;
            self.store.clear_file_queue(&owner)?;
        } else {
            if s.file_queue.is_some() {
                self.persist_file_queue(&s, &owner);
            }
            for tool in affected_tools {
                if !s.live.contains_key(&tool)
                    && let Some(run) = s
                        .file_queue
                        .as_ref()
                        .filter(|queue| queue.tool() == tool)
                        .and_then(Queue::recovered_run)
                {
                    s.live.insert(tool, run);
                }
            }
        }
        drop(s);
        self.publish();
        Ok(targets)
    }
    /// Combined store + live history entries, filtered and ordered exactly like
    /// the paged view so offset/total never disagree with the rendered order.
    fn history_entries(&self, s: &State, owner: &str) -> ApiResult<Vec<HistoryInfo>> {
        let mut headers = self
            .store
            .list_runs(owner)?
            .into_iter()
            .map(|header| (header.id.clone(), header))
            .collect::<BTreeMap<_, _>>();
        for run in s.live.values() {
            if run.header.phase != Phase::Review {
                headers.insert(run.header.id.clone(), run.header.clone());
            }
        }
        let active_id = s.active.as_ref().map(|active| active.id.as_str());
        let mut entries = headers
            .into_values()
            .map(|header| {
                let active = active_id == Some(header.id.as_str());
                history_info(header, active)
            })
            .collect::<Vec<_>>();
        entries.sort_by(|a, b| {
            b.updated_at
                .cmp(&a.updated_at)
                .then_with(|| a.id.cmp(&b.id))
        });
        Ok(entries)
    }
    pub fn history_page(&self, query: HistoryQuery) -> ApiResult<HistoryPage> {
        let s = self.state();
        let owner = self.owner(&s)?;
        if query.limit == 0 || query.limit > 200 || query.offset > 1_000_000 || query.needle.len() > 256 {
            return Err(bad("Thông số lịch sử không hợp lệ."));
        }
        let needle = query.needle.trim().to_lowercase();
        let entries = self.history_entries(&s, &owner)?;
        let filtered = entries
            .into_iter()
            .filter(|entry| {
                query.tool.is_none_or(|tool| entry.tool == tool)
                    && query.phase.is_none_or(|phase| entry.phase == phase)
                    && (needle.is_empty()
                        || entry.source_name.to_lowercase().contains(&needle)
                        || entry.id.to_lowercase().contains(&needle))
            })
            .collect::<Vec<_>>();
        let total = filtered.len() as u64;
        let offset = query.offset as usize;
        let page = filtered
            .into_iter()
            .skip(offset)
            .take(query.limit as usize)
            .collect();
        Ok(HistoryPage {
            entries: page,
            total,
            offset: query.offset,
            limit: query.limit,
        })
    }

    pub fn history(&self) -> ApiResult<Vec<HistoryInfo>> {
        let s = self.state();
        let owner = self.owner(&s)?;
        self.history_entries(&s, &owner)
    }
    pub(crate) fn report(&self, id: &str) -> ApiResult<StoredRun> {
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

    /// Local usage statistics for the signed-in account's data center view.
    pub fn data_stats(&self) -> ApiResult<DataStats> {
        let owner = self.account_key()?;
        self.store.stats(&owner)
    }

    /// Anonymous telemetry preference. Opt-in by default; the send paths in
    /// licensing check it before any request leaves the machine.
    pub fn record_export(&self, format: &str, source_name: &str, row_count: usize) -> ApiResult<()> {
        let owner = self.account_key()?;
        self.store.record_export(&owner, format, source_name, row_count)
    }

    pub fn list_exports(&self) -> ApiResult<Vec<crate::models::ExportLog>> {
        let owner = self.account_key()?;
        self.store.list_exports(&owner)
    }

    pub fn telemetry_enabled(&self) -> ApiResult<bool> {
        self.store.telemetry_enabled()
    }

    pub fn set_telemetry_enabled(&self, enabled: bool) -> ApiResult<()> {
        self.store.set_telemetry_enabled(enabled)
    }

    /// Device-scoped offline license grace, bounded to 0 (disabled) or 24–72 hours.
    pub fn offline_grace_hours(&self) -> ApiResult<u64> {
        self.store.offline_grace_hours()
    }

    pub fn set_offline_grace_hours(&self, hours: u64) -> ApiResult<u64> {
        self.store.set_offline_grace_hours(hours)?;
        Ok(hours)
    }

    /// Whether signing out should remove this account's local history and snapshots.
    pub fn purge_on_logout(&self) -> ApiResult<bool> {
        let owner = self.account_key()?;
        self.store.purge_on_logout(&owner)
    }

    pub fn set_purge_on_logout(&self, enabled: bool) -> ApiResult<bool> {
        let s = self.state();
        Self::idle(&s)?;
        let owner = self.owner(&s)?;
        self.store.set_purge_on_logout(&owner, enabled)?;
        Ok(enabled)
    }

    /// Bulk local deletion. History also clears the in-memory queue, drafts and
    /// live views; All additionally removes this account's stored settings.
    pub fn purge_data(&self, kind: PurgeKind) -> ApiResult<PurgeResult> {
        let mut s = self.state();
        Self::idle(&s)?;
        let owner = self.owner(&s)?;
        let result = self.store.purge(&owner, kind)?;
        if matches!(kind, PurgeKind::History | PurgeKind::All) {
            s.live.clear();
            s.drafts.clear();
            s.files.clear();
            s.missing_sources.clear();
            s.file_queue = None;
        }
        drop(s);
        self.publish();
        Ok(result)
    }

    /// Per-account retention window in days; zero disables pruning. Applies
    /// immediately, then again at every sign-in.
    pub fn set_retention_days(&self, days: u64) -> ApiResult<RetentionResult> {
        let mut s = self.state();
        Self::idle(&s)?;
        let owner = self.owner(&s)?;
        self.store.set_retention_days(&owner, days)?;
        let result = if days == 0 {
            RetentionResult::default()
        } else {
            self.store.prune_retention(&owner, days)?
        };
        if !result.deleted_runs.is_empty() {
            let deleted: BTreeSet<&str> = result.deleted_runs.iter().map(String::as_str).collect();
            s.drafts.retain(|_, header| !deleted.contains(header.id.as_str()));
            s.live.retain(|_, run| !deleted.contains(run.header.id.as_str()));
            s.missing_sources.retain(|id| !deleted.contains(id.as_str()));
            if s.file_queue.is_some() {
                let mut emptied = false;
                if let Some(queue) = s.file_queue.as_mut() {
                    for id in &result.deleted_runs {
                        queue.remove_run(id);
                    }
                    emptied = queue.is_empty();
                }
                if emptied {
                    s.file_queue = None;
                    self.store.clear_file_queue(&owner)?;
                } else {
                    self.persist_file_queue(&s, &owner);
                }
            }
        }
        drop(s);
        self.publish();
        Ok(result)
    }

    /// Whole-file backup of the owner-bound encrypted records, sealed with the user's
    /// password. The destination is chosen in a native save dialog; a validated temp
    /// copy is encrypted and renamed into place only on success.
    pub fn backup_to(&self, destination: &Path, password: Option<&str>) -> ApiResult<()> {
        let s = self.state();
        self.owner(&s)?;
        self.store.backup(destination, password)
    }

    /// Replace only the signed-in account's records from a validated backup. The
    /// password is required for password-sealed backups and ignored for legacy
    /// plaintext ones. Device settings and other accounts are never touched; in-memory
    /// views are rebuilt from the restored data.
    pub fn restore_backup(&self, source: &Path, password: Option<&str>) -> ApiResult<RestoreResult> {
        let mut s = self.state();
        Self::idle(&s)?;
        let owner = self.owner(&s)?;
        let result = self.store.restore(source, &owner, password)?;
        self.reload_owner_records(&mut s, &owner)?;
        drop(s);
        self.publish();
        Ok(result)
    }

    /// Rebuild in-memory owner records (drafts, live run, queue) from the store.
    fn reload_owner_records(&self, s: &mut State, owner: &str) -> ApiResult<()> {
        let drafts: BTreeMap<Tool, RunHeader> = self
            .store
            .list_runs(owner)?
            .into_iter()
            .filter(is_draft)
            .map(|h| (h.tool, h))
            .collect();
        s.drafts = drafts;
        s.live.clear();
        s.files.clear();
        s.missing_sources.clear();
        s.file_queue = None;
        if let Some(queue) = self
            .store
            .load_file_queue::<Queue>(owner)
            .ok()
            .flatten()
            .and_then(|queue| queue.recover(&self.store, owner))
        {
            let tool = queue.tool();
            if let Some(run) = queue.recovered_run() {
                s.live.insert(tool, run);
            }
            s.file_queue = Some(queue);
        }
        Ok(())
    }
    #[cfg(feature = "desktop")]
    pub(crate) fn retry_csv(
        &self,
        owner: &str,
        id: &str,
    ) -> ApiResult<(Vec<u8>, String, usize)> {
        let run = self.report(id)?;
        if run.header.owner != owner || self.account_key()? != owner {
            return Err(ApiError::new("cancelled"));
        }
        let (bytes, row_count) = crate::retry_export::encode_with_count(&run, &self.store)?;
        Ok((bytes, run.header.source_name, row_count))
    }

    fn admin_detail_row<'a>(
        state: &'a State,
        owner: &str,
        job_id: &str,
        row_id: &str,
        candidate_id: &str,
    ) -> ApiResult<&'a domain::PreparedRow> {
        let missing = || bad("Hãy chọn đúng phiếu trong phần xem trước Chỉnh hành chính.");
        let run = state
            .live
            .get(&Tool::Workplace)
            .filter(|run| {
                run.header.tool == Tool::Workplace
                    && run.header.owner == owner
                    && run.header.id == job_id
                    && run.header.phase == Phase::Review
            })
            .ok_or_else(missing)?;
        let mut matches = run.rows.iter().filter(|row| row.record.id == row_id);
        let row = matches.next().ok_or_else(missing)?;
        let chosen = row
            .choice
            .as_deref()
            .or_else(|| match row.record.candidates.as_slice() {
                [only] => Some(only.id.as_str()),
                _ => None,
            });
        if matches.next().is_some()
            || row.state != Mark::Ready
            || chosen != Some(candidate_id)
            || !domain::admin_detail_candidate(&row.record, candidate_id)
        {
            return Err(missing());
        }
        Ok(&row.record)
    }

    pub async fn admin_details(
        &self,
        job_id: &str,
        row_id: &str,
        candidate_id: &str,
    ) -> ApiResult<domain::AdminDetails> {
        if !(self.license_allowed)() {
            return Err(license_required());
        }
        let _read = self.admin_read.try_lock().map_err(|_| busy())?;
        let (owner, epoch, row) = {
            let state = self.state();
            Self::idle(&state)?;
            let owner = self.owner(&state)?;
            let row = Self::admin_detail_row(&state, &owner, job_id, row_id, candidate_id)?.clone();
            (owner, self.account_epoch.load(Ordering::Acquire), row)
        };
        let check = || {
            if self.account_epoch.load(Ordering::Acquire) != epoch {
                return Err(ApiError::new("cancelled"));
            }
            if !(self.license_allowed)() {
                return Err(license_required());
            }
            Ok(())
        };
        let api = AdminReadRequest {
            transport: self.session.as_ref(),
            check: &check,
        };
        let outcome = domain::read_admin_details(&api, &row, candidate_id).await;
        let state = self.state();
        check()?;
        if Self::idle(&state).is_err()
            || self.owner(&state).as_ref().ok() != Some(&owner)
            || Self::admin_detail_row(&state, &owner, job_id, row_id, candidate_id).is_err()
        {
            return Err(ApiError::new("cancelled"));
        }
        let mut details = outcome?;
        let run = state
            .live
            .get(&Tool::Workplace)
            .ok_or_else(|| ApiError::new("cancelled"))?;
        let label = row
            .candidates
            .iter()
            .find(|c| c.id == candidate_id)
            .map(|c| c.label.as_str())
            .ok_or_else(|| ApiError::new("cancelled"))?;
        let saved = self.store.save_admin_snapshot(
            &owner,
            job_id,
            row_id,
            candidate_id,
            label,
            &run.header.source_name,
            &details,
        )?;
        details.saved_at = Some(saved.saved_at);
        Ok(details)
    }

    pub fn list_admin_snapshots(&self) -> ApiResult<Vec<AdminSnapshotInfo>> {
        let (owner, epoch) = {
            let state = self.state();
            (
                self.owner(&state)?,
                self.account_epoch.load(Ordering::Acquire),
            )
        };
        let items = self.store.list_admin_snapshots(&owner)?;
        let state = self.state();
        if self.account_epoch.load(Ordering::Acquire) != epoch
            || self.owner(&state).as_ref().ok() != Some(&owner)
        {
            return Err(ApiError::new("cancelled"));
        }
        Ok(items)
    }

    pub fn get_admin_snapshot(&self, id: &str) -> ApiResult<AdminSnapshot> {
        let state = self.state();
        let owner = self.owner(&state)?;
        self.store
            .load_admin_snapshot(&owner, id)?
            .ok_or_else(|| bad("Không tìm thấy bản đối chiếu của tài khoản này."))
    }

    pub fn delete_admin_snapshot(&self, id: &str) -> ApiResult<()> {
        let state = self.state();
        let owner = self.owner(&state)?;
        if !self.store.delete_admin_snapshot(&owner, id)? {
            return Err(bad("Không tìm thấy bản đối chiếu của tài khoản này."));
        }
        Ok(())
    }

    pub fn lookup_details(
        &self,
        job_id: &str,
        row_id: &str,
    ) -> ApiResult<crate::domain::LookupDetails> {
        use crate::domain::LookupDetails;
        let missing = || bad("Không tìm thấy chi tiết tra cứu của tài khoản này.");
        let state = self.state();
        let owner = self.owner(&state)?;
        let detail = |run: &StoredRun| -> ApiResult<LookupDetails> {
            if run.header.tool != Tool::Lookup || run.header.owner != owner {
                return Err(missing());
            }
            let record = run
                .rows
                .iter()
                .find(|row| row.record.id == row_id)
                .and_then(|row| row.record.lookup.as_ref())
                .filter(|record| record.has_details())
                .ok_or_else(missing)?;
            Ok(LookupDetails {
                fields: record.fields.clone(),
                omitted_fields: record.omitted_fields,
            })
        };
        if let Some(run) = state
            .live
            .get(&Tool::Lookup)
            .filter(|run| run.header.id == job_id)
        {
            return detail(run);
        }
        let run = self.store.load_run(&owner, job_id)?.ok_or_else(missing)?;
        detail(&run)
    }

    pub fn history_details(&self, id: &str) -> ApiResult<JobView> {
        Ok((&self.report(id)?).into())
    }
}

#[cfg(test)]
mod admin_detail_tests {
    use super::*;
    use serde_json::json;
    use std::{sync::atomic::AtomicUsize, time::Duration};
    use tokio::sync::Notify;

    const CCCD: &str = "001201012345";
    const OWNER: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const JOB: &str = "f8d495c5-b4bb-49d1-8d4c-cf115356502b";
    const ROW: &str = "f9d495c5-b4bb-49d1-8d4c-cf115356502b";
    const FIRST: &str = "m3:91:81";
    const SECOND: &str = "m3:92:82";

    #[derive(Default)]
    struct Offline {
        requests: AtomicUsize,
        hold: AtomicBool,
        reading: Notify,
        release: Notify,
    }

    #[async_trait]
    impl Medinet for Offline {
        async fn request(&self, spec: RequestSpec) -> ApiResult<serde_json::Value> {
            assert_eq!(
                spec.kind,
                RequestKind::Read,
                "details never dispatch a write"
            );
            assert!(spec.path.ends_with("/FormViewerDataByRecord"));
            assert_eq!(spec.query["record_id"], "81");
            self.requests.fetch_add(1, Ordering::Relaxed);
            self.reading.notify_one();
            if self.hold.load(Ordering::Acquire) {
                self.release.notified().await;
            }
            Ok(
                json!({"result":{"data":{"formData":[{"Id":777,"DinhDanhCaNhan":CCCD,"HoTen":"Hồ sơ giả"}]}}}),
            )
        }
    }

    #[async_trait]
    impl Auth for Offline {
        fn status(&self) -> SessionStatus {
            SessionStatus {
                state: "active".into(),
                account: Some("test-account".into()),
                expires_at: None,
                key: Some(OWNER.into()),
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

    fn controller(
        api: Arc<Offline>,
        licensed: Arc<AtomicBool>,
    ) -> (tempfile::TempDir, Arc<Controller>) {
        let base = tempfile::tempdir().unwrap();
        let jobs = Arc::new(Controller::new_with_license(
            api,
            Store::open(&base.path().join("jobs.sqlite3")).unwrap(),
            || {},
            move || licensed.load(Ordering::Acquire),
        ));
        let mut state = jobs.state();
        state.owner = Some(OWNER.into());
        let record: domain::PreparedRow = serde_json::from_value(json!({
            "id":ROW, "label":"Hồ sơ giả", "detail":"", "state":"ready", "message":"",
            "candidates":[{"id":FIRST,"label":"Phiếu giả"}],
            "operation":{"type":"workplace","workplace":2648},
            "targets":[{"sample":"m3","record_id":91,"form_id":81,"cd_id":"777", "name":"Hồ sơ giả",
                "date":"2025-06-07","cccd":CCCD}]
        }))
        .unwrap();
        state.live.insert(
            Tool::Workplace,
            StoredRun {
                header: RunHeader {
                    id: JOB.into(),
                    owner: OWNER.into(),
                    tool: Tool::Workplace,
                    source_name: "fixture".into(),
                    source_hash: None,
                    phase: Phase::Review,
                    updated_at: 0,
                    message: String::new(),
                    count: Counts::default(),
                },
                rows: vec![RunRow::from(record)],
            },
        );
        drop(state);
        (base, jobs)
    }

    #[tokio::test]
    async fn admin_details_requires_license_live_preview_owner_and_resolved_candidate() {
        let api = Arc::new(Offline::default());
        let licensed = Arc::new(AtomicBool::new(false));
        let (_base, jobs) = controller(api.clone(), licensed.clone());
        assert_eq!(
            jobs.admin_details(JOB, ROW, FIRST)
                .await
                .err()
                .unwrap()
                .code,
            "license-required"
        );
        licensed.store(true, Ordering::Release);
        assert!(jobs.admin_details("wrong", ROW, FIRST).await.is_err());
        assert!(jobs.admin_details(JOB, "wrong", FIRST).await.is_err());
        assert!(jobs.admin_details(JOB, ROW, SECOND).await.is_err());
        {
            let mut state = jobs.state();
            state.live.get_mut(&Tool::Workplace).unwrap().header.phase = Phase::Finished;
        }
        assert!(jobs.admin_details(JOB, ROW, FIRST).await.is_err());
        {
            let mut state = jobs.state();
            let run = state.live.get_mut(&Tool::Workplace).unwrap();
            run.header.phase = Phase::Review;
            run.header.owner = "not-owner".into();
        }
        assert!(jobs.admin_details(JOB, ROW, FIRST).await.is_err());
        {
            let mut state = jobs.state();
            let run = state.live.get_mut(&Tool::Workplace).unwrap();
            run.header.owner = OWNER.into();
            run.rows[0].record.candidates.push(domain::Candidate {
                id: SECOND.into(),
                label: "Phiếu khác".into(),
            });
        }
        assert!(jobs.admin_details(JOB, ROW, FIRST).await.is_err());
        assert_eq!(api.requests.load(Ordering::Acquire), 0);
        jobs.choose(JOB, ROW, FIRST).unwrap();
        assert!(jobs.admin_details(JOB, ROW, SECOND).await.is_err());
        let read = jobs.admin_details(JOB, ROW, FIRST).await.unwrap();
        assert_eq!(api.requests.load(Ordering::Acquire), 1);
        assert!(jobs.store.load_run(OWNER, JOB).unwrap().is_none());
        let items = jobs.list_admin_snapshots().unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(read.saved_at, Some(items[0].saved_at));
        let id = &items[0].id;
        assert!(
            !jobs
                .get_admin_snapshot(id)
                .unwrap()
                .details
                .groups
                .is_empty()
        );
        jobs.delete_admin_snapshot(id).unwrap();
        assert!(jobs.list_admin_snapshots().unwrap().is_empty());
        assert_eq!(api.requests.load(Ordering::Acquire), 1);
    }

    #[tokio::test]
    async fn admin_details_is_single_flight_and_discards_results_after_choice_or_session_change() {
        for replace_choice in [true, false] {
            let api = Arc::new(Offline::default());
            api.hold.store(true, Ordering::Release);
            let (_base, jobs) = controller(api.clone(), Arc::new(AtomicBool::new(true)));
            let calling = jobs.clone();
            let request = tokio::spawn(async move { calling.admin_details(JOB, ROW, FIRST).await });
            tokio::time::timeout(Duration::from_secs(3), api.reading.notified())
                .await
                .unwrap();
            assert_eq!(
                jobs.admin_details(JOB, ROW, FIRST)
                    .await
                    .err()
                    .unwrap()
                    .code,
                "busy"
            );
            if replace_choice {
                let mut state = jobs.state();
                let row = &mut state.live.get_mut(&Tool::Workplace).unwrap().rows[0];
                row.record.candidates.push(domain::Candidate {
                    id: SECOND.into(),
                    label: "Phiếu khác".into(),
                });
                row.choice = Some(SECOND.into());
            } else {
                // Same-account reauthentication keeps the same current row but changes the epoch.
                jobs.login("fixture-only", "fixture-only").await.unwrap();
            }
            api.release.notify_one();
            let outcome = tokio::time::timeout(Duration::from_secs(3), request)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(outcome.err().unwrap().code, "cancelled");
            assert_eq!(api.requests.load(Ordering::Acquire), 1);
            assert!(jobs.list_admin_snapshots().unwrap().is_empty());
        }
    }
}

#[cfg(all(test, feature = "desktop"))]
mod installer_tests {
    use super::*;

    #[test]
    fn install_waits_for_active_jobs_and_reservation_blocks_work_and_close() {
        let base = tempfile::tempdir().unwrap();
        let store = Store::open(&base.path().join("jobs.sqlite3")).unwrap();
        let session = Session::new(Uuid::new_v4().to_string()).unwrap();
        let jobs = Arc::new(Controller::new(Arc::new(session), store, || {}));
        jobs.state()
            .set_active("test-job".into(), &Arc::new(AtomicBool::new(false)));
        assert!(jobs.require_update_idle().is_err());
        assert!(jobs.reserve_install().is_err());
        jobs.state().active = None;
        let reservation = jobs.reserve_install().unwrap();
        assert!(Controller::idle(&jobs.state()).is_err());
        assert!(matches!(
            jobs.request_window_close(),
            CloseDisposition::InstallerOwnsShutdown
        ));
        drop(reservation);
        assert!(jobs.require_update_idle().is_ok());
        assert!(matches!(
            jobs.request_window_close(),
            CloseDisposition::Allow
        ));
        assert!(jobs.reserve_install().is_err());
    }
}
