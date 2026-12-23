mod adapter;
mod compare;
pub use compare::{CandidateComparison, FieldChange};
pub mod create_contract;
pub(crate) mod import;
pub(crate) mod preflight;
#[cfg(test)]
mod tests;

use crate::medinet::{ApiError, ApiResult, Medinet};
use adapter::Search;
#[cfg(any(feature = "desktop", test))]
#[cfg_attr(not(feature = "desktop"), allow(dead_code))]
pub(crate) use adapter::intake_existing;
use chrono::NaiveDate;
pub(crate) use import::suggestion_label;
use import::{ExamRow, date, exams, identities, lab_wire, norm, today};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tool {
    Lookup,
    Conclusion,
    Cls,
    Workplace,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Input {
    pub tool: Tool,
    pub from: String,
    pub to: String,
    pub list: Option<String>,
    pub file: Option<Upload>,
    pub sample: Option<String>,
    pub workplace: Option<u32>,
    pub exam_method: Option<u32>,
    pub payment: Option<u32>,
    pub admin_extra: Option<AdminExtra>,
    #[serde(default)]
    pub all: bool,
    #[serde(default, alias = "refuse_blanks")]
    pub refuse_blanks: bool,
}
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AdminExtra {
    pub ward: Option<AdminWard>,
    pub exam_date: Option<String>,
    /// Stable UI catalogue key, never a Medinet wire ID. Resolve its name against the live form catalogue.
    pub subject: Option<u32>,
    pub location: Option<u32>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AdminWard {
    pub province_id: u32,
    pub ward_id: u32,
}

impl AdminExtra {
    fn any(&self) -> bool {
        self.ward.is_some()
            || self.exam_date.is_some()
            || self.subject.is_some()
            || self.location.is_some()
    }

    fn validate(&self) -> ApiResult<()> {
        use crate::intake::catalogs::{LOCATION, PROVINCES};
        if self
            .ward
            .as_ref()
            .is_some_and(|w| w.ward_id == 0 || catalog_label(PROVINCES, w.province_id).is_none())
        {
            return Err(bad_input("Tỉnh/thành hoặc mã phường/xã không hợp lệ."));
        }
        if self.exam_date.as_deref().is_some_and(|s| {
            s.len() != 10
                || NaiveDate::parse_from_str(s, "%Y-%m-%d")
                    .ok()
                    .is_none_or(|date| {
                        date.format("%Y-%m-%d").to_string() != s || s.starts_with("0000")
                    })
        }) {
            return Err(bad_input("Ngày khám không hợp lệ."));
        }
        if self
            .subject
            .is_some_and(|id| admin_subject_label(id).is_none())
            || self
                .location
                .is_some_and(|id| catalog_label(LOCATION, id).is_none())
        {
            return Err(bad_input(
                "Đối tượng hoặc địa điểm khám ngoài danh mục đã biết.",
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Deserialize)]
pub struct Upload {
    pub name: String,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candidate {
    pub id: String,
    pub label: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RowState {
    Ready,
    Choose,
    Skipped,
    Failed,
    Done,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LookupStatus {
    Complete,
    Incomplete,
    Unknown,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LookupResult {
    pub cccd: String,
    pub sample: String,
    pub name: String,
    pub date: String,
    pub record_id: String,
    pub form_id: String,
    pub status: LookupStatus,
    pub status_text: String,
    pub payment: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fields: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub omitted_fields: usize,
}

fn is_zero(value: &usize) -> bool {
    *value == 0
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LookupDetails {
    pub fields: BTreeMap<String, String>,
    pub omitted_fields: usize,
}

/// Verified administrative fields, separate from the checkpoint and export models.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdminDetails {
    pub groups: Vec<AdminDetailGroup>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved_at: Option<i64>,
}

#[derive(Serialize, Deserialize)]
pub struct AdminDetailGroup {
    pub title: String,
    pub fields: Vec<AdminDetailField>,
}

#[derive(Serialize, Deserialize)]
pub struct AdminDetailField {
    pub label: String,
    pub value: Option<String>,
}

impl LookupResult {
    pub fn has_details(&self) -> bool {
        !self.fields.is_empty() || self.omitted_fields > 0
    }
}

/// Internal checkpoint row. Send a separate allowlisted view to the renderer, not this entire struct.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreparedRow {
    pub id: String,
    pub label: String,
    pub detail: String,
    pub candidates: Vec<Candidate>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub comparisons: Vec<CandidateComparison>,
    pub state: RowState,
    pub message: String,
    #[serde(default)]
    pub requires_refusal_confirmation: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lookup: Option<LookupResult>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    operation: Option<Operation>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    targets: Vec<Target>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Sample {
    M2,
    M3,
    M4,
}
impl Sample {
    const ALL: [Sample; 3] = [Self::M2, Self::M3, Self::M4];
    fn parse(s: &str) -> Option<Self> {
        match s {
            "m2" => Some(Self::M2),
            "m3" => Some(Self::M3),
            "m4" => Some(Self::M4),
            _ => None,
        }
    }
    fn upper(self) -> &'static str {
        match self {
            Self::M2 => "M2",
            Self::M3 => "M3",
            Self::M4 => "M4",
        }
    }
    fn lower(self) -> &'static str {
        match self {
            Self::M2 => "m2",
            Self::M3 => "m3",
            Self::M4 => "m4",
        }
    }
    fn by_age(age: Option<u32>) -> Option<Self> {
        match age? {
            6..=17 => Some(Self::M2),
            18..=59 => Some(Self::M3),
            60..=120 => Some(Self::M4),
            _ => None,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum Operation {
    Conclusion {
        suggestion: u32,
    },
    Cls {
        fields: Map<String, Value>,
    },
    Refuse,
    Workplace {
        workplace: Option<u32>,
        #[serde(default)]
        exam_method: Option<u32>,
        #[serde(default)]
        payment: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        extra: Option<AdminExtra>,
    },
}

#[derive(Clone, Serialize, Deserialize)]
struct Target {
    sample: Sample,
    record_id: u64,
    form_id: u64,
    cd_id: Option<String>,
    name: String,
    date: String,
    male: Option<bool>,
    cccd: Option<String>,
    age: Option<u32>,
}
impl Target {
    fn key(&self) -> String {
        format!(
            "{}:{}:{}",
            self.sample.lower(),
            self.record_id,
            self.form_id
        )
    }
    fn label(&self, conclusion: bool) -> String {
        let fields = [
            self.name.clone(),
            self.sample.upper().into(),
            self.date.clone(),
            format!("Phiếu #{}", self.form_id),
            if self.form_id != self.record_id {
                if conclusion {
                    format!("Mục ghi #{}", self.record_id)
                } else {
                    format!("Mã #{}", self.record_id)
                }
            } else {
                String::new()
            },
            self.age
                .map(|age| format!("{age} tuổi"))
                .unwrap_or_default(),
        ];
        fields
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ")
    }
    fn valid_for(&self, op: &Operation) -> bool {
        let id = |n| n > 0 && n <= 9_007_199_254_740_991;
        let cd = self.cd_id.as_deref().is_some_and(|s| {
            s.parse::<u64>().is_ok_and(id)
                && s.bytes().all(|b| b.is_ascii_digit())
                && !s.starts_with('0')
                || s.len() == 36 && Uuid::parse_str(s).is_ok()
        });
        if !id(self.record_id) || !id(self.form_id) || self.cd_id.is_some() && !cd {
            return false;
        }
        match op {
            Operation::Conclusion { .. } => cd,
            Operation::Cls { .. } => self.sample != Sample::M2 && self.male.is_some() && cd,
            Operation::Refuse => {
                self.sample != Sample::M2
                    && (cd || self.cccd.as_deref().and_then(import::identity).is_some())
            }
            Operation::Workplace { .. } => {
                let identity = self.cccd.as_deref().and_then(import::identity).is_some();
                if self.sample == Sample::M4 {
                    cd && self
                        .cd_id
                        .as_deref()
                        .is_some_and(|s| s.bytes().all(|b| b.is_ascii_digit()))
                        && identity
                } else {
                    cd || identity
                }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Workplace {
    pub id: u32,
    pub name: String,
}
const WORKPLACES: &[(u32, &str)] = &[
    (2648, "ĐH Nguyễn Tất Thành"),
    (16223, "TRƯỜNG ĐẠI HỌC LUẬT TP.HCM"),
];
fn workplace_name(id: u32) -> Option<&'static str> {
    WORKPLACES
        .iter()
        .find(|(n, _)| *n == id)
        .map(|(_, name)| *name)
}
fn catalog_label(catalog: crate::intake::catalogs::Catalog, id: u32) -> Option<&'static str> {
    catalog
        .iter()
        .find_map(|&(value, label)| (value == id).then_some(label))
}
fn exam_method_name(id: u32) -> Option<&'static str> {
    catalog_label(crate::intake::catalogs::METHOD, id)
}
fn payment_name(id: u32) -> Option<&'static str> {
    catalog_label(crate::intake::catalogs::PAYMENT, id)
}

#[derive(Clone, Copy)]
struct AdminEdits {
    workplace: Option<(u32, &'static str)>,
    exam_method: Option<(u32, &'static str)>,
    payment: Option<(u32, &'static str)>,
}
impl AdminEdits {
    fn any(self) -> bool {
        self.workplace.is_some() || self.billing()
    }
    fn billing(self) -> bool {
        self.exam_method.is_some() || self.payment.is_some()
    }
}

fn admin_edits(
    sample: Sample,
    workplace: Option<u32>,
    exam_method: Option<u32>,
    payment: Option<u32>,
) -> ApiResult<AdminEdits> {
    let resolve = |id: Option<u32>, label: fn(u32) -> Option<&'static str>, error| {
        id.map(|id| {
            label(id)
                .map(|name| (id, name))
                .ok_or_else(|| bad_input(error))
        })
        .transpose()
    };
    Ok(AdminEdits {
        workplace: resolve(workplace, workplace_name, "Nơi công tác không hợp lệ.")?,
        exam_method: resolve(
            exam_method,
            exam_method_name,
            "Hình thức khám không hợp lệ.",
        )?,
        payment: resolve(payment, payment_name, "Hình thức chi trả không hợp lệ.")?
            .map(|(id, name)| match sample {
                Sample::M4 => crate::intake::catalogs::resolve(
                    name,
                    crate::intake::catalogs::PAYMENT_M4,
                )
                .ok_or_else(|| {
                    bad_input(
                        "Mẫu 4 không có lựa chọn Người sử dụng lao động chi trả; chưa ghi phiếu.",
                    )
                }),
                _ => Ok((id, name)),
            })
            .transpose()?,
    })
}

#[cfg(any(feature = "desktop", test))]
impl PreparedRow {
    pub(crate) fn admin_file_values(&self) -> Option<(Option<u32>, Option<u32>)> {
        match &self.operation {
            Some(Operation::Workplace {
                exam_method,
                payment,
                extra,
                ..
            }) if extra.as_ref().is_none_or(|extra| !extra.any()) => Some((*exam_method, *payment)),
            _ => None,
        }
    }
}

fn admin_subject_label(key: u32) -> Option<&'static str> {
    use crate::intake::catalogs::{SUBJECT, SUBJECT_M4};
    catalog_label(SUBJECT, key).or_else(|| catalog_label(SUBJECT_M4, key))
}

pub fn admin_extra_catalogs() -> crate::models::AdminExtraCatalogs {
    use crate::intake::catalogs::{Catalog, LOCATION, PROVINCES, SUBJECT, SUBJECT_M4};
    let list = |items: Catalog| -> Vec<Workplace> {
        items
            .iter()
            .map(|&(id, name)| Workplace {
                id,
                name: name.into(),
            })
            .collect()
    };
    crate::models::AdminExtraCatalogs {
        provinces: list(PROVINCES),
        subjects: list(SUBJECT)
            .into_iter()
            .chain(
                list(SUBJECT_M4)
                    .into_iter()
                    .filter(|item: &Workplace| !SUBJECT.iter().any(|(_, name)| *name == item.name)),
            )
            .collect(),
        locations: list(LOCATION),
    }
}

pub fn workplaces() -> Vec<Workplace> {
    WORKPLACES
        .iter()
        .map(|(id, name)| Workplace {
            id: *id,
            name: (*name).into(),
        })
        .collect()
}

fn api_error(code: &'static str, message: &str) -> ApiError {
    ApiError {
        code,
        message: message.into(),
    }
}
fn bad_input(message: &str) -> ApiError {
    api_error("invalid-input", message)
}
fn auth_failure(error: &ApiError) -> bool {
    matches!(
        error.code,
        "signed-out"
            | "busy"
            | "cancelled"
            | "expired"
            | "login-rejected"
            | "auth-unavailable"
            | "license-required"
    )
}
fn check_cancel(cancelled: &(dyn Fn() -> bool + Sync)) -> ApiResult<()> {
    if cancelled() {
        Err(api_error("cancelled", "Đã dừng chuẩn bị."))
    } else {
        Ok(())
    }
}

fn base(
    label: impl Into<String>,
    detail: impl Into<String>,
    state: RowState,
    message: impl Into<String>,
) -> PreparedRow {
    PreparedRow {
        id: Uuid::new_v4().to_string(),
        label: label.into(),
        detail: detail.into(),
        candidates: vec![],
        comparisons: vec![],
        state,
        message: message.into(),
        requires_refusal_confirmation: false,
        lookup: None,
        operation: None,
        targets: vec![],
    }
}
struct Matched {
    target: Target,
    comparison: CandidateComparison,
}
impl Matched {
    fn from_report(
        raw: &Map<String, Value>,
        sample: Sample,
        today: NaiveDate,
        operation: &Operation,
    ) -> ApiResult<Self> {
        let target = adapter::target(raw, sample, today).ok_or_else(invalid_target)?;
        let comparison = compare::project(raw, &target, operation);
        Ok(Self { target, comparison })
    }
}

fn ready(
    label: String,
    detail: String,
    operation: Operation,
    matched: Vec<Matched>,
    manual: bool,
) -> PreparedRow {
    let conclusion = matches!(operation, Operation::Conclusion { .. });
    let refuse = matches!(operation, Operation::Refuse);
    let choose = manual || matched.len() > 1;
    let mut comparisons = Vec::new();
    let targets = matched
        .into_iter()
        .map(|matched| {
            if comparisons.len() < compare::MAX_COMPARISONS_PER_ROW
                && !matched.comparison.changes.is_empty()
            {
                comparisons.push(matched.comparison);
            }
            matched.target
        })
        .collect::<Vec<_>>();
    let candidates = targets
        .iter()
        .map(|t| Candidate {
            id: t.key(),
            label: t.label(conclusion),
        })
        .collect::<Vec<_>>();
    let (state, message) = if choose {
        (RowState::Choose, "Chọn đúng phiếu trước khi ghi.".into())
    } else {
        (
            RowState::Ready,
            format!(
                "Sẵn sàng · {}",
                candidates.first().map(|c| c.label.as_str()).unwrap_or("")
            ),
        )
    };
    PreparedRow {
        operation: Some(operation),
        targets,
        candidates,
        comparisons,
        requires_refusal_confirmation: refuse,
        ..base(label, detail, state, message)
    }
}

fn range(input: &Input) -> ApiResult<Option<String>> {
    if input.tool == Tool::Lookup && input.from.trim().is_empty() && input.to.trim().is_empty() {
        return Ok(None);
    }
    let invalid = || bad_input("Khoảng ngày không hợp lệ.");
    let from = date(&input.from).ok_or_else(invalid)?;
    let to = date(&input.to).ok_or_else(invalid)?;
    if from > to {
        return Err(invalid());
    }
    Ok(Some(format!(
        "{} - {}",
        from.format("%d/%m/%Y"),
        to.format("%d/%m/%Y")
    )))
}

#[derive(Clone, Copy)]
enum Mode {
    All,
    Auto,
    Fixed(Sample),
}
fn mode(input: &Input) -> ApiResult<Mode> {
    let n = norm(input.sample.as_deref().unwrap_or("")).replace(' ', "");
    let q = Sample::parse(&n);
    match (input.tool, n.as_str(), q) {
        (Tool::Lookup, "", _) => Ok(Mode::Fixed(Sample::M3)),
        (Tool::Lookup, "all", _) => Ok(Mode::All),
        (Tool::Lookup | Tool::Conclusion, _, Some(sample)) => Ok(Mode::Fixed(sample)),
        (Tool::Cls, _, Some(sample @ (Sample::M3 | Sample::M4))) => Ok(Mode::Fixed(sample)),
        (Tool::Cls | Tool::Conclusion, "auto" | "", _) | (Tool::Workplace, _, _) => Ok(Mode::Auto),
        _ => Err(bad_input("Mẫu phiếu không hợp lệ.")),
    }
}

fn distinct(mut matched: Vec<Matched>) -> ApiResult<Vec<Matched>> {
    matched.sort_by(|a, b| {
        let a = &a.target;
        let b = &b.target;
        b.record_id
            .cmp(&a.record_id)
            .then_with(|| b.form_id.cmp(&a.form_id))
            .then(a.sample.cmp(&b.sample))
    });
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    let mut out = Vec::<Matched>::new();
    for item in matched {
        let target = &item.target;
        let key = target.key();
        if let Some(&i) = seen.get(&key) {
            let existing = &mut out[i];
            if target.cd_id != existing.target.cd_id
                || target.cccd != existing.target.cccd
                || target.male != existing.target.male
            {
                return Err(api_error(
                    "read-rejected",
                    "Medinet trả về thông tin không nhất quán cho một phiếu.",
                ));
            }
            existing.comparison.merge_same_target(&item.comparison);
        } else {
            seen.insert(key, out.len());
            out.push(item);
        }
    }
    Ok(out)
}
fn invalid_target() -> ApiError {
    api_error(
        "read-rejected",
        "Medinet không cung cấp mã phiếu hoặc dữ liệu đối chiếu hợp lệ; chưa ghi.",
    )
}

struct Collector<'a> {
    rows: Vec<PreparedRow>,
    cancelled: &'a (dyn Fn() -> bool + Sync),
    on_row: &'a mut (dyn FnMut(&PreparedRow) + Send),
}
impl Collector<'_> {
    fn push(&mut self, row: PreparedRow) -> ApiResult<()> {
        check_cancel(self.cancelled)?;
        (self.on_row)(&row);
        self.rows.push(row);
        Ok(())
    }
    fn read_failure(&mut self, error: ApiError, label: String, detail: String) -> ApiResult<()> {
        if auth_failure(&error) {
            return Err(error);
        }
        self.push(base(
            label,
            detail,
            RowState::Failed,
            "Không thể đọc hoặc xác minh báo cáo Medinet; chưa ghi.",
        ))
    }
}

pub async fn prepare(api: &dyn Medinet, input: Input) -> ApiResult<Vec<PreparedRow>> {
    prepare_with(api, input, &|| false, &mut |_| {}).await
}

pub async fn prepare_with(
    api: &dyn Medinet,
    input: Input,
    is_cancelled: &(dyn Fn() -> bool + Sync),
    on_row: &mut (dyn FnMut(&PreparedRow) + Send),
) -> ApiResult<Vec<PreparedRow>> {
    check_cancel(is_cancelled)?;
    let range = range(&input)?;
    let mode = mode(&input)?;
    let today = today();
    let search = Search {
        api,
        range: range.as_deref(),
        workplace: input.tool == Tool::Workplace,
        cancelled: is_cancelled,
    };
    let mut out = Collector {
        rows: vec![],
        cancelled: is_cancelled,
        on_row,
    };
    match input.tool {
        Tool::Workplace => {
            let rows = import::admin_rows(
                input.list.as_deref(),
                input.file.as_ref(),
                input.workplace,
                input.exam_method,
                input.payment,
                input.admin_extra.as_ref().is_some_and(AdminExtra::any),
            )?;
            drop(input.file);
            for row in rows {
                check_cancel(is_cancelled)?;
                prepare_workplace(
                    &search,
                    &mut out,
                    &row,
                    input.admin_extra.as_ref().filter(|extra| extra.any()),
                    input.all,
                    today,
                )
                .await?;
            }
        }
        Tool::Lookup => {
            let ids = identities(input.list.as_deref(), input.file.as_ref())?;
            drop(input.file);
            for id in ids {
                let wanted = match mode {
                    Mode::Fixed(sample) if !input.all => vec![sample],
                    _ => Sample::ALL.to_vec(),
                };
                for sample in wanted {
                    match search.records(sample, Some(&id), None).await {
                        Ok(raw) => {
                            let mut matched = raw
                                .iter()
                                .filter(|r| adapter::exact_id(r, &id))
                                .map(|r| adapter::lookup(r, &id, sample, today))
                                .collect::<Vec<_>>();
                            matched.sort_by_key(|r| {
                                std::cmp::Reverse(r.record_id.parse::<u64>().unwrap_or_default())
                            });
                            if matched.is_empty() {
                                out.push(base(
                                    &id,
                                    sample.upper(),
                                    RowState::Done,
                                    "Không tìm thấy phiếu khớp định danh.",
                                ))?;
                            }
                            for lookup in matched {
                                let label = [id.as_str(), &lookup.name]
                                    .into_iter()
                                    .filter(|s| !s.is_empty())
                                    .collect::<Vec<_>>()
                                    .join(" · ");
                                let form = (!lookup.form_id.is_empty())
                                    .then(|| format!("Phiếu #{}", lookup.form_id))
                                    .unwrap_or_default();
                                let detail = [
                                    sample.upper(),
                                    lookup.date.as_str(),
                                    form.as_str(),
                                    lookup.payment.as_str(),
                                ]
                                .into_iter()
                                .filter(|s| !s.is_empty())
                                .collect::<Vec<_>>()
                                .join(" · ");
                                let row = base(label, detail, RowState::Done, &lookup.status_text);
                                out.push(PreparedRow {
                                    lookup: Some(lookup),
                                    ..row
                                })?;
                            }
                        }
                        Err(e) => out.read_failure(e, id.clone(), sample.upper().into())?,
                    }
                }
            }
        }
        Tool::Conclusion | Tool::Cls => {
            let conclusion = input.tool == Tool::Conclusion;
            let entries = exams(input.file.as_ref(), conclusion, today)?;
            drop(input.file);
            for entry in entries {
                check_cancel(is_cancelled)?;
                prepare_exam(
                    &search,
                    &mut out,
                    entry,
                    conclusion,
                    mode,
                    input.refuse_blanks,
                    today,
                )
                .await?;
            }
        }
    }
    check_cancel(is_cancelled)?;
    Ok(out.rows)
}

async fn prepare_workplace(
    search: &Search<'_>,
    out: &mut Collector<'_>,
    row: &import::AdminRow,
    extra: Option<&AdminExtra>,
    all: bool,
    today: NaiveDate,
) -> ApiResult<()> {
    let id = &row.identity;
    let op = Operation::Workplace {
        workplace: row.workplace,
        exam_method: row.exam_method,
        payment: row.payment,
        extra: extra.cloned(),
    };
    if let Some(extra) = extra {
        extra.validate()?;
    }
    let edits = admin_edits(Sample::M3, row.workplace, row.exam_method, row.payment)?;
    if !edits.any() && extra.is_none() {
        return out.push(base(
            id,
            "Giữ nguyên",
            RowState::Skipped,
            "Không có mục cần thay đổi; chưa tra cứu hoặc lưu phiếu.",
        ));
    }
    let detail = [
        edits.workplace.map(|(_, v)| format!("Nơi công tác: {v}")),
        edits
            .exam_method
            .map(|(_, v)| format!("Hình thức khám: {v}")),
        edits
            .payment
            .map(|(_, v)| format!("Hình thức chi trả: {v}")),
        extra
            .and_then(|e| e.ward.as_ref())
            .map(|w| format!("Phường/xã: mã {} · tỉnh mã {}", w.ward_id, w.province_id)),
        extra
            .and_then(|e| e.exam_date.as_ref())
            .map(|d| format!("Ngày khám: {d}")),
        extra
            .and_then(|e| e.subject)
            .and_then(admin_subject_label)
            .map(|v| format!("Đối tượng khám: {v}")),
        extra
            .and_then(|e| e.location)
            .and_then(|id| catalog_label(crate::intake::catalogs::LOCATION, id))
            .map(|v| format!("Địa điểm khám: {v}")),
        Some(
            if all {
                "Tất cả phiếu"
            } else {
                "Phiếu mới nhất"
            }
            .into(),
        ),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ");
    let fetched = async {
        let mut candidates = vec![];
        for sample in Sample::ALL {
            for raw in search.records(sample, Some(id), None).await? {
                if adapter::exact_id(&raw, id) {
                    candidates.push(Matched::from_report(&raw, sample, today, &op)?);
                }
            }
        }
        distinct(candidates)
    }
    .await;
    let matches = match fetched {
        Ok(targets) if !targets.is_empty() => targets,
        Ok(_) => {
            return out.push(base(
                id,
                detail,
                RowState::Skipped,
                "Không tìm thấy phiếu khớp định danh.",
            ));
        }
        Err(e) => return out.read_failure(e, id.into(), detail),
    };
    let mut forms = BTreeMap::new();
    for matched in &matches {
        let target = &matched.target;
        let key = (target.sample.exam(), target.form_id);
        if let Some(previous) = forms.insert(key, &target.cd_id) {
            if previous != &target.cd_id {
                return out.read_failure(invalid_target(), id.into(), detail);
            }
        }
    }
    let mut seen = BTreeSet::new();
    for mut matched in matches.into_iter().take(if all { usize::MAX } else { 1 }) {
        let target = &matched.target;
        if !seen.insert((target.sample.exam(), target.form_id)) {
            continue;
        }
        let label = format!(
            "{id} · {} · Phiếu #{}",
            target.sample.upper(),
            target.form_id
        );
        if target.sample == Sample::M4
            && extra
                .is_some_and(|e| e.ward.is_some() || e.exam_date.is_some() || e.location.is_some())
        {
            out.push(base(
                label,
                &detail,
                RowState::Skipped,
                "Mẫu 4 chưa hỗ trợ đổi phường/xã, ngày khám hoặc địa điểm khám theo lô; giữ nguyên cả phiếu.",
            ))?;
            continue;
        }
        if let Err(error) = admin_edits(target.sample, row.workplace, row.exam_method, row.payment)
        {
            out.push(base(label, &detail, RowState::Skipped, error.message))?;
            continue;
        }
        if !target.valid_for(&op) {
            out.push(base(
                label,
                &detail,
                RowState::Failed,
                "Thiếu mã mục tiêu đã xác minh; chưa ghi.",
            ))?;
            continue;
        }
        if let Some(extra) = extra {
            check_cancel(out.cancelled)?;
            let edits = admin_edits(target.sample, row.workplace, row.exam_method, row.payment)?;
            match adapter::preview_admin_extra(search.api, target, edits, extra).await {
                Ok(changes) => matched.comparison.changes.extend(changes),
                Err(error) if error.code == "subject-not-offered" => {
                    out.push(base(label, &detail, RowState::Skipped, error.message))?;
                    continue;
                }
                Err(error) => {
                    out.read_failure(error, label, detail.clone())?;
                    continue;
                }
            }
        }
        out.push(ready(
            label,
            detail.clone(),
            op.clone(),
            vec![matched],
            false,
        ))?;
    }
    Ok(())
}

async fn match_cls(
    search: &Search<'_>,
    sample: Sample,
    entry: &ExamRow,
    operation: &Operation,
    today: NaiveDate,
) -> ApiResult<(Vec<Matched>, bool, &'static str)> {
    let targets = |r: Vec<Map<String, Value>>, id: &str| {
        r.iter()
            .filter(|r| adapter::exact_id(r, id))
            .map(|r| Matched::from_report(r, sample, today, operation))
            .collect::<ApiResult<Vec<_>>>()
    };
    if let Some(id) = entry.cccd.as_deref() {
        if !entry.name.is_empty() {
            let matched = targets(
                search.records(sample, Some(id), Some(&entry.name)).await?,
                id,
            )?;
            if !matched.is_empty() {
                return Ok((matched, false, "Khớp định danh"));
            }
        }
        let matched = targets(search.records(sample, Some(id), None).await?, id)?;
        if !matched.is_empty() {
            return Ok((matched, false, "Khớp định danh"));
        }
    }
    let Some(age) = entry.age.filter(|_| !entry.name.is_empty()) else {
        return Ok((vec![], false, "Cần định danh hoặc họ tên và tuổi phù hợp"));
    };
    let exact_name = entry.name.to_lowercase();
    let mut matches = vec![];
    for raw in search.records(sample, None, Some(&entry.name)).await? {
        if adapter::name(&raw).to_lowercase() != exact_name
            || entry
                .cccd
                .as_deref()
                .is_some_and(|id| adapter::id_conflict(&raw, id))
        {
            continue;
        }
        let matched = Matched::from_report(&raw, sample, today, operation)?;
        if matched.target.age.is_some_and(|a| a.abs_diff(age) <= 1) {
            matches.push(matched);
        }
    }
    let manual = entry.cccd.is_some();
    Ok((
        matches,
        manual,
        if manual {
            "Đối chiếu thủ công: khớp họ tên và tuổi, chưa xác nhận định danh"
        } else {
            "Khớp họ tên và tuổi (±1)"
        },
    ))
}

async fn prepare_exam(
    search: &Search<'_>,
    out: &mut Collector<'_>,
    mut entry: ExamRow,
    conclusion: bool,
    mode: Mode,
    refuse_blanks: bool,
    today: NaiveDate,
) -> ApiResult<()> {
    let line = format!("Dòng {}", entry.line);
    let label = match (entry.name.is_empty(), entry.cccd.as_deref()) {
        (false, Some(id)) => format!("{} · {id}", entry.name),
        (false, None) => entry.name.clone(),
        (true, Some(id)) => id.into(),
        (true, None) => line.clone(),
    };
    let skipped = |msg: &str| base(&label, &line, RowState::Skipped, msg);
    if entry.invalid_id {
        return out.push(skipped("Định danh không hợp lệ."));
    }
    let (sample, operation, preview) = if conclusion {
        let sample =
            Sample::by_age(entry.age).filter(|actual| !matches!(mode,Mode::Fixed(s) if s!=*actual));
        let (Some(sample), Some(suggestion), Some(_)) =
            (sample, entry.suggestion, entry.cccd.as_deref())
        else {
            return out.push(skipped(
                "Cần định danh, tuổi đúng mẫu và đề nghị hợp lệ theo tên hoặc mã.",
            ));
        };
        let Some(label) = suggestion_label(suggestion) else {
            return out.push(skipped("Đề nghị không hợp lệ."));
        };
        (
            sample,
            Operation::Conclusion { suggestion },
            format!("Đề nghị {suggestion} · {label}"),
        )
    } else {
        let sample = match mode {
            Mode::Fixed(Sample::M4) if entry.age.is_none_or(|age| age < 60) => {
                return out.push(skipped("M4 yêu cầu tuổi từ 60."));
            }
            Mode::Fixed(s) => s,
            _ => {
                if entry.age.is_some_and(|age| age >= 60) {
                    Sample::M4
                } else {
                    Sample::M3
                }
            }
        };
        if entry.cccd.is_none() && (entry.name.is_empty() || entry.age.is_none()) {
            return out.push(skipped("Cần định danh hoặc họ tên và tuổi để đối chiếu."));
        }
        if !entry.invalid_labs.is_empty() {
            return out.push(skipped(&format!(
                "Chỉ số không hợp lệ hoặc xung đột: {}.",
                entry.invalid_labs.join(", ")
            )));
        }
        if entry.labs.is_empty() {
            if !refuse_blanks || !entry.has_lab_columns {
                return out.push(skipped(if entry.has_lab_columns {
                    "Không có kết quả xét nghiệm; chưa bật từ chối dòng trống."
                } else {
                    "Không xác định được cột xét nghiệm; không coi là dòng từ chối."
                }));
            }
            (
                sample,
                Operation::Refuse,
                "Từ chối xét nghiệm (5352) · Có thể xóa CLS cũ".into(),
            )
        } else {
            let n = entry.labs.len();
            if lab_wire(&entry.labs, sample == Sample::M4).is_none() {
                return out.push(skipped("Có chỉ số xét nghiệm không hợp lệ."));
            }
            (
                sample,
                Operation::Cls {
                    fields: std::mem::take(&mut entry.labs),
                },
                format!("Ghi CLS · {n} chỉ số từ file"),
            )
        }
    };
    let detail = format!("{line} · {} · {preview}", sample.upper());
    let found = async {
        let (targets, manual, via) = if conclusion {
            let id = entry.cccd.as_deref().ok_or_else(invalid_target)?;
            let targets = search
                .records(sample, Some(id), None)
                .await?
                .iter()
                .filter(|r| adapter::exact_id(r, id))
                .map(|r| Matched::from_report(r, sample, today, &operation))
                .collect::<ApiResult<Vec<_>>>()?;
            (targets, false, "Khớp định danh")
        } else {
            match_cls(search, sample, &entry, &operation, today).await?
        };
        Ok((distinct(targets)?, manual, via))
    }
    .await;
    match found {
        Ok((targets, _, _)) if targets.is_empty() => out.push(base(
            label,
            detail,
            RowState::Skipped,
            "Không tìm thấy phiếu khớp.",
        )),
        Ok((targets, _, _)) if targets.iter().any(|t| !t.target.valid_for(&operation)) => {
            out.push(base(
                label,
                detail,
                RowState::Failed,
                "Không xác minh được mã hồ sơ, phiếu hoặc dữ liệu cần để ghi.",
            ))
        }
        Ok((targets, manual, via)) => out.push(ready(
            label,
            format!("{detail} · {via}"),
            operation,
            targets,
            manual,
        )),
        Err(err) => out.read_failure(err, label, detail),
    }
}

/// Execute one reviewed row. The host must enforce batch and refusal confirmation before calling this function.
/// Write delivery errors are never retried here; the caller must treat unknown outcomes as terminal pending review.
fn detail_target<'a>(row: &'a PreparedRow, candidate_id: &str) -> Option<&'a Target> {
    let operation = row.operation.as_ref()?;
    if !matches!(operation, Operation::Workplace { .. })
        || !row
            .candidates
            .iter()
            .any(|candidate| candidate.id == candidate_id)
    {
        return None;
    }
    let mut targets = row
        .targets
        .iter()
        .filter(|target| target.key() == candidate_id);
    let target = targets.next()?;
    (targets.next().is_none() && target.valid_for(operation)).then_some(target)
}

/// Check both the shared exam identity and the actual write route where needed.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum QueueWriteKey {
    Exam(bool, u64),
    AdministrativeForm(bool, u64),
}

pub(crate) fn queue_write_keys(
    tool: Tool,
    row: &PreparedRow,
    candidate_id: &str,
) -> Option<[Option<QueueWriteKey>; 2]> {
    let operation = row.operation.as_ref()?;
    if !matches!(
        (tool, operation),
        (Tool::Workplace, Operation::Workplace { .. })
            | (Tool::Conclusion, Operation::Conclusion { .. })
            | (Tool::Cls, Operation::Cls { .. } | Operation::Refuse)
    ) || !row
        .candidates
        .iter()
        .any(|candidate| candidate.id == candidate_id)
    {
        return None;
    }
    let mut matches = row
        .targets
        .iter()
        .filter(|target| target.key() == candidate_id);
    let target = matches.next()?;
    if matches.next().is_some() || !target.valid_for(operation) {
        return None;
    }
    let m4 = target.sample == Sample::M4;
    // Refusal writes to the legacy administrative route, even on an M4 exam.
    let secondary = match operation {
        Operation::Workplace { .. } => Some(QueueWriteKey::AdministrativeForm(m4, target.form_id)),
        Operation::Refuse => Some(QueueWriteKey::AdministrativeForm(false, target.form_id)),
        _ => None,
    };
    Some([Some(QueueWriteKey::Exam(m4, target.record_id)), secondary])
}

pub(crate) fn admin_detail_candidate(row: &PreparedRow, candidate_id: &str) -> bool {
    detail_target(row, candidate_id).is_some()
}

pub(crate) async fn read_admin_details(
    api: &dyn Medinet,
    row: &PreparedRow,
    candidate_id: &str,
) -> ApiResult<AdminDetails> {
    let target = detail_target(row, candidate_id).ok_or_else(|| {
        api_error(
            "invalid-input",
            "Phiếu không thuộc dòng hành chính đã chọn.",
        )
    })?;
    adapter::read_admin_details(api, target).await
}

pub async fn execute(
    api: &dyn Medinet,
    row: &PreparedRow,
    choice: Option<&str>,
) -> ApiResult<String> {
    let invalid = || bad_input("Hãy chọn đúng phiếu trong danh sách đã kiểm tra.");
    if !matches!(row.state, RowState::Ready | RowState::Choose) {
        return Err(invalid());
    }
    let op = row.operation.as_ref().ok_or_else(invalid)?;
    if matches!(op, Operation::Refuse) && !row.requires_refusal_confirmation {
        return Err(invalid());
    }
    let selected = choice
        .or_else(|| {
            (row.state == RowState::Ready && row.targets.len() == 1 && row.candidates.len() == 1)
                .then(|| row.candidates[0].id.as_str())
        })
        .ok_or_else(invalid)?;
    if !row.candidates.iter().any(|c| c.id == selected) {
        return Err(invalid());
    }
    let mut targets = row.targets.iter().filter(|t| t.key() == selected);
    let target = targets
        .next()
        .filter(|t| t.valid_for(op))
        .ok_or_else(invalid)?;
    if targets.next().is_some() {
        return Err(invalid());
    }
    let request = match op {
        Operation::Conclusion { suggestion } => adapter::conclusion(
            target,
            target.cd_id.as_deref().ok_or_else(invalid)?,
            *suggestion,
        )?,
        Operation::Cls { fields } => adapter::cls(
            target,
            target.cd_id.as_deref().ok_or_else(invalid)?,
            target.male.ok_or_else(invalid)?,
            fields,
        )?,
        Operation::Refuse => adapter::tthc(api, target).await?,
        Operation::Workplace {
            workplace,
            exam_method,
            payment,
            extra,
        } => {
            let edits = admin_edits(target.sample, *workplace, *exam_method, *payment)?;
            if let Some(extra) = extra.as_ref().filter(|extra| extra.any()) {
                return adapter::save_admin_extra(api, target, edits, extra).await;
            }
            return adapter::save_admin(
                api,
                target,
                admin_edits(target.sample, *workplace, *exam_method, *payment)?,
            )
            .await;
        }
    };
    adapter::require_saved(&api.request(request).await?)?;
    Ok(if matches!(op, Operation::Refuse) {
        "Đã lưu từ chối xét nghiệm (5352)."
    } else {
        "Đã lưu."
    }
    .into())
}
