use crate::domain::{Candidate, CandidateComparison, PreparedRow, RowState, Tool, Workplace};
use crate::medinet::SessionStatus;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    Preparing,
    Review,
    Running,
    Paused,
    Finished,
    Failed,
    Discarded,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mark {
    Ready,
    Choose,
    Skipped,
    Failed,
    Done,
    Working,
    Unknown,
}
impl From<RowState> for Mark {
    fn from(value: RowState) -> Self {
        match value {
            RowState::Ready => Self::Ready,
            RowState::Choose => Self::Choose,
            RowState::Skipped => Self::Skipped,
            RowState::Failed => Self::Failed,
            RowState::Done => Self::Done,
        }
    }
}
impl Mark {
    pub fn pending(self) -> bool {
        matches!(
            self,
            Self::Ready | Self::Choose | Self::Working | Self::Unknown
        )
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Ready => "Chờ ghi",
            Self::Choose => "Cần chọn",
            Self::Skipped => "Bỏ qua",
            Self::Failed => "Lỗi",
            Self::Done => "Hoàn tất",
            Self::Working => "Đang ghi",
            Self::Unknown => "Cần đối chiếu",
        }
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Counts {
    pub total: usize,
    pub done: usize,
    pub failed: usize,
    pub remaining: usize,
    pub unknown: usize,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunHeader {
    pub id: String,
    pub owner: String,
    pub tool: Tool,
    pub source_name: String,
    pub source_hash: Option<String>,
    pub phase: Phase,
    pub updated_at: i64,
    pub message: String,
    pub count: Counts,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunRow {
    pub record: PreparedRow,
    pub state: Mark,
    pub message: String,
    pub choice: Option<String>,
}
impl From<PreparedRow> for RunRow {
    fn from(record: PreparedRow) -> Self {
        Self {
            state: record.state.into(),
            message: record.message.clone(),
            record,
            choice: None,
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct StoredRun {
    pub header: RunHeader,
    pub rows: Vec<RunRow>,
}
impl StoredRun {
    pub fn update_counts(&mut self) {
        let mut count = Counts {
            total: self.rows.len(),
            ..Counts::default()
        };
        for row in &self.rows {
            count.done += usize::from(row.state == Mark::Done);
            count.failed += usize::from(row.state == Mark::Failed);
            count.remaining += usize::from(row.state.pending());
            count.unknown += usize::from(matches!(row.state, Mark::Working | Mark::Unknown));
        }
        self.header.count = count;
        self.header.updated_at = chrono::Utc::now().timestamp_millis();
    }
    pub fn recover(&mut self) {
        for row in &mut self.rows {
            if row.state == Mark::Working {
                row.state = Mark::Unknown;
                row.message =
                    "Lần chạy trước bị gián đoạn khi gửi dòng này. Đối chiếu trước khi tiếp tục."
                        .into();
            }
        }
        if self.header.phase == Phase::Running {
            self.header.phase = Phase::Paused;
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RowView {
    pub id: String,
    pub label: String,
    pub detail: String,
    pub state: Mark,
    pub message: String,
    pub candidates: Vec<Candidate>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub comparisons: Vec<CandidateComparison>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub duplicate_with: Vec<String>,
    pub has_lookup_details: bool,
    pub choice: Option<String>,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobView {
    pub id: String,
    pub tool: Tool,
    pub phase: Phase,
    pub rows: Vec<RowView>,
    pub completed: usize,
    pub total: usize,
    pub message: String,
    pub requires_refusal_confirmation: bool,
}
impl From<&StoredRun> for JobView {
    fn from(run: &StoredRun) -> Self {
        let h = &run.header;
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
        let duplicates = crate::duplicates::duplicate_markers(h.tool, &contexts, true, true);
        Self {
            id: h.id.clone(),
            tool: h.tool,
            phase: if h.phase == Phase::Discarded {
                Phase::Finished
            } else {
                h.phase
            },
            rows: run
                .rows
                .iter()
                .zip(duplicates)
                .map(|(r, duplicate_with)| RowView {
                    id: r.record.id.clone(),
                    label: r.record.label.clone(),
                    detail: r.record.detail.clone(),
                    state: r.state,
                    message: r.message.clone(),
                    candidates: r.record.candidates.clone(),
                    comparisons: r.record.comparisons.clone(),
                    duplicate_with,
                    has_lookup_details: h.tool == Tool::Lookup
                        && r.record
                            .lookup
                            .as_ref()
                            .is_some_and(crate::domain::LookupResult::has_details),
                    choice: r.choice.clone(),
                })
                .collect(),
            completed: run.rows.len().saturating_sub(h.count.remaining),
            total: run.rows.len(),
            message: h.message.clone(),
            requires_refusal_confirmation: run.rows.iter().any(|row| {
                row.record.requires_refusal_confirmation
                    && matches!(row.state, Mark::Ready | Mark::Choose)
            }),
        }
    }
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftInfo {
    pub tool: Tool,
    pub source_name: String,
    pub updated_at: i64,
    pub requires_file: bool,
    pub total: usize,
    pub remaining: usize,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryInfo {
    pub id: String,
    pub tool: Tool,
    pub source_name: String,
    pub updated_at: i64,
    pub phase: Phase,
    #[serde(flatten)]
    pub count: Counts,
    pub resumable: bool,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryPage {
    pub entries: Vec<HistoryInfo>,
    pub total: u64,
    pub offset: u64,
    pub limit: u64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportLog {
    pub id: String,
    pub format: String,
    pub source_name: String,
    pub exported_at: i64,
    pub row_count: u64,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HistoryQuery {
    #[serde(default)]
    pub offset: u64,
    #[serde(default)]
    pub limit: u64,
    #[serde(default)]
    pub needle: String,
    pub tool: Option<Tool>,
    pub phase: Option<Phase>,
}
/// Compact history entry. Supplemental form fields are not loaded with this list.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AdminSnapshotInfo {
    pub id: String,
    pub saved_at: i64,
    pub label: String,
    pub source_name: String,
}

/// Explicitly opened local copy of one verified administrative form.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdminSnapshot {
    #[serde(flatten)]
    pub info: AdminSnapshotInfo,
    pub details: crate::domain::AdminDetails,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub session: SessionStatus,
    pub jobs: BTreeMap<Tool, JobView>,
    pub drafts: BTreeMap<Tool, DraftInfo>,
    pub workplaces: Vec<Workplace>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_queue: Option<FileQueueView>,
    pub admin_extra_catalogs: AdminExtraCatalogs,
    pub intake_catalogs: IntakeCatalogs,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IntakeCatalogs {
    pub genders: Vec<crate::domain::Workplace>,
    pub subjects: Vec<crate::domain::Workplace>,
    pub locations: Vec<crate::domain::Workplace>,
    pub payments: Vec<crate::domain::Workplace>,
    pub methods: Vec<crate::domain::Workplace>,
    pub labs: Vec<crate::domain::Workplace>,
    pub provinces: Vec<crate::domain::Workplace>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdminExtraCatalogs {
    pub provinces: Vec<crate::domain::Workplace>,
    pub subjects: Vec<crate::domain::Workplace>,
    pub locations: Vec<crate::domain::Workplace>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileQueueView {
    pub tool: Tool,
    pub requires_refusal_confirmation: bool,
    pub phase: &'static str,
    pub entries: Vec<FileQueueEntry>,
    pub message: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileQueueEntry {
    pub id: String,
    pub name: String,
    pub phase: Phase,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PreviewInput {
    pub tool: Tool,
    pub from: String,
    pub to: String,
    pub list: Option<String>,
    pub file_id: Option<String>,
    pub sample: Option<String>,
    pub workplace: Option<u32>,
    pub exam_method: Option<u32>,
    pub payment: Option<u32>,
    pub admin_extra: Option<crate::domain::AdminExtra>,
    #[serde(default)]
    pub all: bool,
    #[serde(default)]
    pub refuse_blanks: bool,
}
#[derive(Clone, Serialize)]
pub struct PickedFile {
    pub id: String,
    pub name: String,
    pub size: usize,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{PreparedRow, Tool};
    use serde_json::json;
    use uuid::Uuid;

    fn row(state: Mark) -> RunRow {
        let record: PreparedRow = serde_json::from_value(json!({
            "id": Uuid::new_v4().to_string(), "label": "fixture", "detail": "fixture",
            "candidates": [], "state": "ready", "message": "fixture"
        })).unwrap();
        RunRow { state, message: "fixture".into(), record, choice: None }
    }

    #[test]
    fn recover_preserves_done_and_moves_interrupted_rows_to_unknown() {
        let mut run = StoredRun {
            header: RunHeader {
                id: Uuid::new_v4().to_string(), owner: "owner".into(), tool: Tool::Conclusion,
                source_name: "fixture.xlsx".into(), source_hash: None, phase: Phase::Running,
                updated_at: 0, message: "fixture".into(), count: Counts::default(),
            },
            rows: vec![row(Mark::Done), row(Mark::Working), row(Mark::Ready)],
        };
        run.recover();
        assert_eq!(run.rows[0].state, Mark::Done);
        assert_eq!(run.rows[1].state, Mark::Unknown);
        assert_eq!(run.rows[2].state, Mark::Ready);
        assert_eq!(run.header.phase, Phase::Paused);
        assert_eq!(run.rows.iter().filter(|r| r.state == Mark::Done).count(), 1);
    }
}
