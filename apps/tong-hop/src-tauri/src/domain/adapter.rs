#[cfg(any(feature = "desktop", test))]
use super::create_contract::CreationKey;
use super::import::{clean, date, identity, lab_wire, norm, patient_age, plain, suggestion_label};
#[cfg(any(feature = "desktop", test))]
use super::import::today;
use super::{
    AdminDetailField, AdminDetailGroup, AdminDetails, AdminEdits, LookupResult, LookupStatus,
    Sample, Target, api_error, auth_failure,
};
use crate::medinet::{ApiResult, Medinet, RequestKind, RequestSpec};
use chrono::NaiveDate;
use regex::Regex;
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
};
use uuid::Uuid;

pub(super) const REPORT: &str = "/api/services/app/DRViewer/PostDataWithDataOutput";
pub(super) const LEGACY: &str =
    "/api/services/app/DRViewerUtility/ActionWithParamIdAndReturnOutput";
pub(super) const FORM_WRITE: &str = "/api/services/app/FormViewer/FormToDataBaseUpdate";
pub(super) const FORM_READ: &str = "/api/services/app/FormViewer/FormViewerDataByRecord";
const NAV: &str = "/nav_group/kskdk_NguoiCaoTuoi/app/main/dynamicform/viewer";
const TTHC_NAV: &str = "/nav_group/kskdk_thongtinkham/app/main/dynamicform/viewer/KSKDK_TTHC";
const SITE: &str = "130";
const ACTION: &str = "CREATE_PHIEU,SAVE,BACK";
const ATTACHMENT: &str = r#"{"upload":"","deleted":""}"#;
const ID_KEYS: &[&str] = &["KSKDK_DinhDanhCaNhan", "DinhDanhCaNhan", "CCCD", "CMND"];
const RECORD_KEYS: &[&str] = &["Id", "id", "ID", "recordId", "recordid"];
const FORM_KEYS: &[&str] = &[
    "phieukhamId",
    "PhieuKhamId",
    "PHIEUKHAMID",
    "KSKDK_PhieuKhamId",
];
const CD_KEYS: &[&str] = &[
    "cdId",
    "CdId",
    "CDID",
    "cdID",
    "KSKDK_CdId",
    "KSKDK_CDID",
    "KSKDK_cdId",
];
const NAME_KEYS: &[&str] = &["HoTen", "KSKDK_HoVaTen", "hoTen", "TenBenhNhan"];
const DATE_KEYS: &[&str] = &[
    "NgayKham",
    "KSKDK_NgayKham",
    "ngayKham",
    "NgayTao",
    "CreationTime",
];
const BIRTH_KEYS: &[&str] = &[
    "NgaySinh",
    "KSKDK_NgaySinh",
    "ngaySinh",
    "NgaySinh_Display",
    "NgaySinhStr",
    "BirthDate",
];
const AGE_KEYS: &[&str] = &["Tuoi", "Age", "KSKDK_Tuoi", "tuoi", "age"];
const STATUS_KEYS: &[&str] = &[
    "HoanTat",
    "KSKDK_HoanTat",
    "hoanTat",
    "HoanTat_Display",
    "HoanTat-Display",
    "TrangThai",
    "TrangThaiHoanTat",
    "TinhTrang",
];
const PAY_DISPLAY_KEYS: &[&str] = &[
    "HinhThucChiTraKhamSK_Display",
    "HinhThucChiTraKhamSK-Display",
    "HinhThucChiTra_Display",
    "HinhThucChiTraKhamSK_ChiTiet_Display",
];
const PAY_KEYS: &[&str] = &[
    "HinhThucChiTraKhamSK",
    "HinhThucChiTra",
    "HinhThucChiTraKhamSK_ChiTiet",
];

impl Sample {
    fn report(self) -> (u32, &'static str) {
        match self {
            Self::M2 => (1002123, "KSKDK_DanhSach_KSK_M12"),
            Self::M3 => (1002176, "KSKDK_DanhSach_KSK_M13"),
            Self::M4 => (1002181, "KSKDK_DanhSach_KSK_NguoiCaoTuoi_Report"),
        }
    }
    pub(super) fn exam(self) -> &'static str {
        if self == Self::M4 {
            "mauphieunct"
        } else {
            "mauphieudk"
        }
    }
}

fn q(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(key, val)| (key.to_string(), val.to_string()))
        .collect()
}
fn pairs(iter: impl IntoIterator<Item = (&'static str, Value)>) -> Value {
    Value::Array(
        iter.into_iter()
            .map(|(k, v)| json!({"Varible":k,"Value":v}))
            .collect(),
    )
}
fn guid() -> Value {
    json!(Uuid::new_v4().to_string())
}

fn scalar(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(clean(s)),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}
fn field<'a>(value: &'a Map<String, Value>, keys: &[&str]) -> Option<&'a Value> {
    keys.iter()
        .filter_map(|key| value.get(*key))
        .find(|v| scalar(v).is_some_and(|s| !s.is_empty()))
}
fn field_string(value: &Map<String, Value>, keys: &[&str]) -> String {
    field(value, keys).and_then(scalar).unwrap_or_default()
}
fn id_values(raw: &Map<String, Value>) -> BTreeSet<String> {
    raw.iter()
        .filter(|(k, _)| {
            let key = norm(k).replace(' ', "");
            ID_KEYS.contains(&k.as_str())
                || ["dinhdanh", "cccd", "cmnd"]
                    .into_iter()
                    .any(|s| key.contains(s))
        })
        .filter_map(|(_, v)| scalar(v).and_then(|s| identity(&plain(&s))))
        .collect()
}
pub(super) fn exact_id(raw: &Map<String, Value>, id: &str) -> bool {
    let seen = id_values(raw);
    seen.len() == 1 && seen.contains(id)
}
pub(super) fn id_conflict(raw: &Map<String, Value>, id: &str) -> bool {
    let seen = id_values(raw);
    !seen.is_empty() && !(seen.len() == 1 && seen.contains(id))
}
pub(super) fn name(raw: &Map<String, Value>) -> String {
    plain(&field_string(raw, NAME_KEYS))
}
fn safe_number(s: &str) -> Option<u64> {
    if s.starts_with('0') || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    // IDs come from the JSON/JS API: refuse numbers outside its exactly representable range.
    s.parse::<u64>()
        .ok()
        .filter(|&n| n > 0 && n <= 9_007_199_254_740_991)
}
fn safe_cd(s: &str) -> Option<String> {
    if safe_number(s).is_some() || (s.len() == 36 && Uuid::parse_str(s).is_ok()) {
        Some(s.into())
    } else {
        None
    }
}
fn equal_aliases<T: PartialEq>(
    raw: &Map<String, Value>,
    keys: &[&str],
    parse: impl Fn(&str) -> Option<T>,
) -> Option<Option<T>> {
    let mut unique = None;
    for key in keys {
        let Some(value) = raw.get(*key) else { continue };
        if value.is_null() {
            continue;
        }
        let input = scalar(value)?;
        if input.is_empty() {
            continue;
        }
        let v = parse(&input)?;
        if unique.as_ref().is_some_and(|s| s != &v) {
            return None;
        }
        unique = Some(v);
    }
    Some(unique)
}
pub(super) fn target(raw: &Map<String, Value>, sample: Sample, today: NaiveDate) -> Option<Target> {
    let record_id = equal_aliases(raw, RECORD_KEYS, safe_number)??;
    let form_id = equal_aliases(raw, FORM_KEYS, safe_number)?.unwrap_or(record_id);
    let cd_id = equal_aliases(raw, CD_KEYS, safe_cd)?;
    let d = plain(&field_string(raw, DATE_KEYS));
    let date = date(&d)
        .map(|d| d.format("%d/%m/%Y").to_string())
        .unwrap_or(d);
    let presentation = norm(&plain(&field_string(
        raw,
        &[
            "GioiTinh",
            "GioiTinh_Display",
            "GioiTinh-Display",
            "KSKDK_GioiTinh",
            "KSKDK_GioiTinh_Display",
        ],
    )));
    let male = match presentation.split_whitespace().next() {
        Some("nam" | "263") => Some(true),
        Some("nu" | "264") => Some(false),
        _ => None,
    };
    let age = patient_age(
        &field_string(raw, AGE_KEYS),
        &plain(&field_string(raw, BIRTH_KEYS)),
        today,
    );
    let ids = id_values(raw);
    let cccd = if ids.len() == 1 {
        ids.into_iter().next()
    } else {
        None
    };
    Some(Target {
        sample,
        record_id,
        form_id,
        cd_id,
        name: name(raw),
        date,
        male,
        cccd,
        age,
    })
}

static INCOMPLETE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(chua|cho|pending|incomplete)\b|not\s+(yet|complete)").unwrap()
});
static FLAG_INCOMPLETE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:text|badge|label)-(?:danger|warning|red)|(?:color|background(?:-color)?)\s*:\s*(?:red|orange|#ff0000|#f00|#dc3545|#e74c3c|#d9534f|#f0ad4e)").unwrap()
});
static COMPLETE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)hoan\s*tat|complete|done|da\s*(kham|xong)|success").unwrap());
static FLAG_COMPLETE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:text|badge|label)-(?:success|green)|label-(?:primary|info)|(?:color|background(?:-color)?)\s*:\s*(?:green|#00ff00|#0f0|#28a745|#2ecc71|#5cb85c|#00a65a|#3c8dbc)").unwrap()
});
fn completion(raw: &Map<String, Value>) -> (LookupStatus, String) {
    let value = field(raw, STATUS_KEYS).or_else(|| {
        raw.iter()
            .find(|(k, v)| norm(k).contains("hoantat") && scalar(v).is_some_and(|s| !s.is_empty()))
            .map(|(_, v)| v)
    });
    let wire = value.and_then(scalar).unwrap_or_default();
    let label = plain(&wire);
    let ascii = norm(&label);
    let boolean = value
        .and_then(|v| v.as_bool().or_else(|| v.as_f64().map(|n| n != 0.0)))
        .or(match ascii.as_str() {
            "true" | "1" => Some(true),
            "false" | "0" => Some(false),
            _ => None,
        });
    let status = if boolean == Some(false)
        || INCOMPLETE.is_match(&ascii)
        || FLAG_INCOMPLETE.is_match(&wire)
    {
        LookupStatus::Incomplete
    } else if boolean == Some(true) || COMPLETE.is_match(&ascii) || FLAG_COMPLETE.is_match(&wire) {
        LookupStatus::Complete
    } else {
        LookupStatus::Unknown
    };
    let status_text = if label.is_empty() || boolean.is_some() {
        match status {
            LookupStatus::Complete => "Hoàn tất".into(),
            LookupStatus::Incomplete => "Chưa hoàn tất".into(),
            LookupStatus::Unknown => "Không rõ trạng thái".into(),
        }
    } else {
        label
    };
    (status, status_text)
}
const MAX_LOOKUP_FIELDS: usize = 128;
const MAX_LOOKUP_TEXT: usize = 1024;
const MAX_LOOKUP_DETAIL_BYTES: usize = 12 * 1024;

fn lookup_fields(raw: &Map<String, Value>) -> (BTreeMap<String, String>, usize) {
    let mut fields = BTreeMap::new();
    let mut omitted = 0;
    let mut bytes = 0;
    for (key, value) in raw {
        // Only flat report columns, never embedded objects, report actions, credentials or attachments.
        if !key.chars().next().is_some_and(char::is_alphanumeric)
            || !key.chars().all(|c| {
                c.is_alphanumeric() || matches!(c, '_' | '-' | ' ' | '.' | '/' | '(' | ')' | ':')
            })
        {
            continue;
        }
        if key.len() > 96 {
            omitted += usize::from(!value.is_object() && !value.is_array());
            continue;
        }
        let canonical: String = norm(key)
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .collect();
        if [
            "token",
            "authorization",
            "credential",
            "password",
            "secret",
            "cookie",
            "session",
            "apikey",
            "privatekey",
            "bearer",
            "attachment",
            "fileupload",
            "fingerprint",
            "avatar",
            "scan2id",
            "2iddata",
            "navguid",
            "formdata",
            "reportparam",
            "rowversion",
            "traceid",
        ]
        .iter()
        .any(|s| canonical.contains(s))
        {
            continue;
        }
        let text = match value {
            Value::Null => String::new(),
            Value::String(s) => {
                let s = s.trim();
                if s.len() > 4096
                    || s.encode_utf16().take(MAX_LOOKUP_TEXT + 1).count() > MAX_LOOKUP_TEXT
                {
                    omitted += 1;
                    continue;
                }
                let lower = s.to_ascii_lowercase();
                if lower.starts_with("bearer ") || lower.starts_with("data:") {
                    continue;
                }
                if s.starts_with(['{', '['])
                    && serde_json::from_str::<Value>(s).is_ok_and(|v| v.is_array() || v.is_object())
                {
                    continue;
                }
                // A Medinet display column can contain markup. Keep its visible words, not the attributes.
                static DISPLAY_MARKUP: LazyLock<Regex> =
                    LazyLock::new(|| Regex::new(r"</?[A-Za-z][^>]*>").unwrap());
                if DISPLAY_MARKUP.is_match(s) {
                    super::import::plain_unbounded(s)
                } else {
                    clean(s)
                }
            }
            Value::Number(v) => v.to_string(),
            Value::Bool(v) => v.to_string(),
            Value::Array(_) | Value::Object(_) => continue,
        };
        let size = key.len() + text.len();
        if fields.len() == MAX_LOOKUP_FIELDS || size > MAX_LOOKUP_DETAIL_BYTES - bytes {
            omitted += 1;
            continue;
        }
        bytes += size;
        fields.insert(key.clone(), text);
    }
    (fields, omitted)
}

pub(super) fn lookup(
    raw: &Map<String, Value>,
    id: &str,
    sample: Sample,
    today: NaiveDate,
) -> LookupResult {
    let t = target(raw, sample, today);
    let (status, status_text) = completion(raw);
    let status_text = if field(raw, STATUS_KEYS).is_some() {
        status_text
    } else {
        String::new()
    };
    let (fields, omitted_fields) = lookup_fields(raw);
    let mut payment = plain(&field_string(raw, PAY_DISPLAY_KEYS));
    if payment.is_empty() {
        let val = plain(&field_string(raw, PAY_KEYS));
        payment = match val.as_str() {
            "4039" => "Ngân sách TP hỗ trợ".into(),
            "5083" => "Khám theo hợp đồng".into(),
            _ => val,
        };
    }
    LookupResult {
        cccd: id.into(),
        sample: sample.upper().into(),
        name: name(raw),
        date: t.as_ref().map(|t| t.date.clone()).unwrap_or_default(),
        record_id: t
            .as_ref()
            .map(|t| t.record_id.to_string())
            .unwrap_or_default(),
        form_id: t
            .as_ref()
            .map(|t| t.form_id.to_string())
            .unwrap_or_default(),
        status,
        status_text,
        payment,
        fields,
        omitted_fields,
    }
}

fn rejected(resp: &Value) -> bool {
    resp == &Value::Bool(false)
        || resp.get("result") == Some(&Value::Bool(false))
        || [Some(resp), resp.get("result")]
            .into_iter()
            .flatten()
            .any(|v| {
                v.get("success") == Some(&Value::Bool(false))
                    || v.get("isSucceeded") == Some(&Value::Bool(false))
                    || v.get("error").is_some_and(|e| {
                        !matches!(e, Value::Null | Value::Bool(false)) && e.as_str() != Some("")
                    })
            })
}
fn unauthorized(resp: &Value) -> bool {
    [Some(resp), resp.get("result")]
        .into_iter()
        .flatten()
        .any(|v| v.get("unAuthorizedRequest") == Some(&Value::Bool(true)))
}
fn read_check(resp: &Value) -> ApiResult<()> {
    if unauthorized(resp) {
        Err(api_error("expired", "Phiên Medinet đã hết hạn."))
    } else if rejected(resp) {
        Err(api_error("read-rejected", "Medinet từ chối truy vấn."))
    } else {
        Ok(())
    }
}
pub(super) fn require_saved(resp: &Value) -> ApiResult<()> {
    if unauthorized(resp) {
        return Err(api_error(
            "write-unknown",
            "Không xác nhận được kết quả ghi. Kiểm tra hồ sơ trước khi làm tiếp.",
        ));
    }
    if rejected(resp) {
        return Err(api_error("write-rejected", "Medinet từ chối lưu."));
    }
    let success = |v: &Value| {
        v.get("isSucceeded") == Some(&Value::Bool(true))
            || v.get("success") == Some(&Value::Bool(true))
    };
    if success(resp)
        || resp.get("result").is_some_and(|v| {
            success(v)
                || v == &Value::Bool(true)
                || (v.as_object().is_some_and(|o| !o.is_empty())
                    && v.get("data").is_some_and(|d| !d.is_null()))
        })
    {
        return Ok(());
    }
    Err(api_error(
        "write-unknown",
        "Phản hồi không xác nhận kết quả ghi. Kiểm tra hồ sơ trước khi làm tiếp.",
    ))
}

pub(super) struct Search<'a> {
    pub api: &'a dyn Medinet,
    pub range: Option<&'a str>,
    pub workplace: bool,
    pub cancelled: &'a (dyn Fn() -> bool + Sync),
}
impl Search<'_> {
    pub async fn records(
        &self,
        sample: Sample,
        cccd: Option<&str>,
        name: Option<&str>,
    ) -> ApiResult<Vec<Map<String, Value>>> {
        let (report, viewer) = sample.report();
        let mut all = Vec::new();
        for page in 1..=20 {
            super::check_cancel(self.cancelled)?;
            let id = report.to_string();
            let page_url = format!("/app/main/dynamicreport/report/viewer-utility/{viewer}");
            let query = q(&[
                ("id", &id),
                ("SessionSiteId", SITE),
                ("UrlPage", &page_url),
                ("ispopup", "false"),
                ("istab", "false"),
            ]);
            let mut payload = vec![
                ("CurrentSiteId", json!("2")),
                ("KSKDK_HoVaTen", json!(name)),
                ("KSKDK_DinhDanhCaNhan", json!(cccd)),
                ("NgayTao", json!(self.range)),
            ];
            payload.extend(
                [
                    "ChatLuongDuLieu",
                    "DoiTuongKham",
                    "HinhThucChiTra",
                    "HinhThucKham",
                    "KSKDK_DonViKham",
                    "KSKDK_GioiTinh",
                    "KSKDK_PhuongXa",
                    "HoanTat",
                ]
                .map(|k| (k, Value::Null)),
            );
            if !self.workplace {
                payload.push(("KSKDK_NoiLamViecHocTap", Value::Null));
            }
            payload.extend([
                ("ReportId", json!(report)),
                ("PageSize", json!(50)),
                ("PageNumber", json!(page)),
                ("PageDefaultFilter", Value::Null),
            ]);
            let resp = self
                .api
                .request(RequestSpec {
                    kind: RequestKind::Read,
                    path: REPORT.into(),
                    query,
                    body: pairs(payload),
                })
                .await?;
            super::check_cancel(self.cancelled)?;
            read_check(&resp)?;
            let result = resp.get("result").unwrap_or(&Value::Null);
            let records = [
                result.get("data"),
                result.get("items"),
                result.get("records"),
                Some(result),
                resp.get("data"),
            ]
            .into_iter()
            .flatten()
            .find_map(Value::as_array)
            .ok_or_else(|| api_error("read-rejected", "Báo cáo Medinet không hợp lệ."))?;
            for item in records {
                all.push(
                    item.as_object()
                        .ok_or_else(|| api_error("read-rejected", "Báo cáo Medinet không hợp lệ."))?
                        .clone(),
                );
            }
            let total = result
                .get("totalCount")
                .or_else(|| resp.get("totalCount"))
                .and_then(Value::as_u64);
            if total.map_or(records.len() < 50, |n| all.len() as u64 >= n) {
                return Ok(all);
            }
            if records.is_empty() {
                break;
            }
        }
        Err(api_error(
            "read-rejected",
            "Không đọc đủ phiếu, hãy thu hẹp khoảng ngày.",
        ))
    }
}

/// Authoritative lookup for the single-row `mauphieudk` trial save: every exam record
/// Medinet reports for this CCCD across the two `mauphieudk` reports (M2 and M3 by
/// age), reduced to the verified citizen ID and the per-day creation keys. `None`
/// means the citizen has no `mauphieudk` record yet. A lookup that cannot be fully
/// parsed is an error, never an implicit "no duplicates".
#[cfg(any(feature = "desktop", test))]
#[cfg_attr(not(feature = "desktop"), allow(dead_code))]
pub(crate) async fn intake_existing(
    api: &dyn Medinet,
    cccd: &str,
) -> ApiResult<Option<(u64, Vec<CreationKey>)>> {
    let cancelled = || false;
    let search = Search {
        api,
        range: None,
        workplace: false,
        cancelled: &cancelled,
    };
    let unverified = || {
        api_error(
            "read-rejected",
            "Không xác minh được đầy đủ danh sách phiếu hiện có của người này; chưa gửi.",
        )
    };
    let today = today();
    let mut citizen: Option<u64> = None;
    let mut keys: Vec<CreationKey> = Vec::new();
    let mut seen = 0usize;
    for sample in [Sample::M2, Sample::M3] {
        for raw in search.records(sample, Some(cccd), None).await? {
            seen += 1;
            let target = target(&raw, sample, today).ok_or_else(unverified)?;
            let cd = target
                .cd_id
                .as_deref()
                .and_then(|cd| {
                    cd.parse::<u64>()
                        .ok()
                        .filter(|id| *id > 0 && *id <= 9_007_199_254_740_991)
                })
                .ok_or_else(unverified)?;
            if citizen.is_some_and(|known| known != cd) {
                return Err(unverified());
            }
            citizen = Some(cd);
            let day = NaiveDate::parse_from_str(&target.date, "%d/%m/%Y")
                .map_err(|_| unverified())?;
            let key = CreationKey::new(cd, day, target.sample.exam()).ok_or_else(unverified)?;
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
    }
    if seen == 0 {
        return Ok(None);
    }
    let citizen = citizen.ok_or_else(unverified)?;
    Ok(Some((citizen, keys)))
}

fn form_query(
    form_id: &str,
    record_id: u64,
    prefix: &str,
    cd: &str,
    sample: Sample,
) -> BTreeMap<String, String> {
    let id = record_id.to_string();
    let page = format!(
        "{prefix}/{id}?cdId={cd}&phieukhamId={id}&MauKham={}",
        sample.exam()
    );
    q(&[
        ("form_id", form_id),
        ("record_id", &id),
        ("UrlPage", &page),
        ("ispopup", "false"),
        ("istab", "false"),
    ])
}
fn legacy_query(id: u64, store: &str, action: &str, source: &str) -> BTreeMap<String, String> {
    q(&[
        ("Id", &id.to_string()),
        ("StoreName", store),
        ("dataSrcId", source),
        ("labelactionId", action),
    ])
}

pub(super) fn conclusion(t: &Target, cd: &str, de_nghi: u32) -> ApiResult<RequestSpec> {
    let id = t.record_id;
    let values = [
        ("KetLuan_DeNghi", Value::Null),
        ("DeNghi", json!(de_nghi.to_string())),
        (
            "DeNghi_Display",
            json!(
                suggestion_label(de_nghi)
                    .ok_or_else(|| super::bad_input("Đề nghị không hợp lệ."))?
            ),
        ),
        ("cdId", json!(cd)),
        ("phieukhamId", json!(id.to_string())),
        ("MauKham", json!(t.sample.exam())),
        ("recordid", json!(id)),
        ("AttachmentFile", json!(ATTACHMENT)),
        ("formdata_parent", json!("null")),
    ];
    let (path, query, body) = if t.sample == Sample::M4 {
        let body = values
            .into_iter()
            .chain([
                ("KNCT_TTHC_guid", guid()),
                ("KNCT_KetLuanKham_guid", guid()),
            ])
            .map(|(k, v)| (k.into(), v))
            .collect();
        (
            FORM_WRITE,
            form_query(
                "1000159",
                id,
                &format!("{NAV}/KNCT_KetLuanKham"),
                cd,
                t.sample,
            ),
            Value::Object(body),
        )
    } else {
        let body = pairs(values.into_iter().chain([
            ("KSKDK_TTHC_guid", guid()),
            ("KSKDK_KetLuanKham_guid", guid()),
            ("__label_action_code", json!(ACTION)),
            ("NguonKhac_GhiRo", Value::Null),
            ("HinhThucChiTraKhamSK", Value::Null),
            (
                "nav_selected_items",
                json!(r#"{"kskdk_phieukham":["KSKDK_KetLuanKham"]}"#),
            ),
            ("labelactioncode", json!("SAVE")),
        ]));
        (
            LEGACY,
            legacy_query(id, "KSKDK_KetLuanKham_Set", "1001294", "96"),
            body,
        )
    };
    Ok(RequestSpec {
        path: path.into(),
        query,
        kind: RequestKind::Write,
        body,
    })
}

pub(super) fn cls(
    t: &Target,
    cd: &str,
    male: bool,
    fields: &Map<String, Value>,
) -> ApiResult<RequestSpec> {
    let modern = t.sample == Sample::M4;
    let labs = lab_wire(fields, modern)
        .ok_or_else(|| super::bad_input("Giá trị xét nghiệm không hợp lệ."))?;
    let shared = [
        ("cdId", json!(cd)),
        ("phieukhamId", json!(t.form_id.to_string())),
        ("MauKham", json!(t.sample.exam())),
        ("AttachmentFile", json!(ATTACHMENT)),
        ("__label_action_code", json!(ACTION)),
        ("formdata_parent", json!("null")),
    ];
    let (path, query, body) = if modern {
        // The form requires its routing metadata. Omit unreported lab, imaging, and scoring values instead of inventing/clearing them.
        let body = shared
            .into_iter()
            .chain(labs)
            .chain([
                ("IsNamGioi", json!(u8::from(male))),
                ("KNCT_TTHC_guid", guid()),
                ("KNCT_PhieuCLS_CanLamSang_guid", guid()),
            ])
            .map(|(k, v)| (k.into(), v))
            .collect();
        (
            FORM_WRITE,
            form_query(
                "1000293",
                t.form_id,
                &format!("{NAV}/KNCT_PhieuCLS_CanLamSang"),
                cd,
                t.sample,
            ),
            Value::Object(body),
        )
    } else {
        let mut body = vec![json!({"Varible":"recordid"})];
        if let Value::Array(params) = pairs(shared.into_iter().chain(labs).chain([
            ("KSKDK_Phieu_CanLamSang_guid", guid()),
            ("KSKDK_TTHC_guid", guid()),
            ("LoaiKham_Display", json!("Khám Định Kỳ")),
            ("IsNamGioi", json!(if male { "1" } else { "0" })),
            ("LoaiKham", json!("5152")),
            ("nav_selected_items", json!("{}")),
            ("labelactioncode", json!("SAVE")),
        ])) {
            body.extend(params);
        }
        (
            LEGACY,
            legacy_query(t.record_id, "KSKDK_Phieu_CanLamSang_Set", "1001380", "96"),
            Value::Array(body),
        )
    };
    Ok(RequestSpec {
        path: path.into(),
        query,
        kind: RequestKind::Write,
        body,
    })
}

fn old_display(key: &str, value: Option<&Value>) -> Value {
    let Some(v) = value.and_then(scalar).filter(|v| !v.is_empty()) else {
        return Value::Null;
    };
    json!(match (key, v.as_str()) {
        ("HinhThucChiTraKhamSK_ChiTiet", "5083") => "Khám Theo Hợp Đồng",
        ("HinhThucChiTraKhamSK", "4039") => "Ngân sách thành phố hỗ trợ ",
        ("GioiTinh", "263") => "Nam",
        ("GioiTinh", "264") => "Nữ",
        ("TinhTrangThucHienXetNghiem", "5350") => "Đồng ý xét nghiệm",
        ("TinhTrangThucHienXetNghiem", "5351") => "Sử dụng kết quả xét nghiệm sẵn có",
        ("TinhTrangThucHienXetNghiem", "5352") => "Từ chối xét nghiệm",
        _ => "[object Object]",
    })
}
fn safe_key(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 150
        && s.chars()
            .all(|ch| ch.is_alphanumeric() || matches!(ch, '_' | '-'))
        && !matches!(
            s.to_ascii_lowercase().as_str(),
            "__proto__" | "constructor" | "prototype"
        )
}
fn safe_json(v: &Value, depth: u8) -> bool {
    if depth > 20 {
        return false;
    }
    match v {
        Value::Array(children) => children.iter().all(|v| safe_json(v, depth + 1)),
        Value::Object(entries) => entries.iter().all(|(k, v)| {
            !matches!(
                k.to_ascii_lowercase().as_str(),
                "__proto__" | "constructor" | "prototype"
            ) && safe_json(v, depth + 1)
        }),
        _ => true,
    }
}

const PAY_FIELD: &str = "HinhThucChiTraKhamSK";
const METHOD_FIELD: &str = "HinhThucChiTraKhamSK_ChiTiet";
const PAY_DISPLAYS: &[&str] = &[
    "HinhThucChiTraKhamSK_Display",
    "HinhThucChiTraKhamSK-Display",
];
const METHOD_DISPLAYS: &[&str] = &[
    "HinhThucChiTraKhamSK_ChiTiet-Display",
    "HinhThucChiTraKhamSK_ChiTiet_Display",
];

struct VerifiedTthc {
    form: Map<String, Value>,
    real_cd: String,
    guid: Value,
}

fn tthc_rejected() -> crate::medinet::ApiError {
    api_error(
        "write-rejected",
        "Không xác minh được đúng phiếu TTHC; chưa ghi thay đổi.",
    )
}

async fn verified_tthc(api: &dyn Medinet, t: &Target) -> ApiResult<VerifiedTthc> {
    let citizen = t.cd_id.clone().unwrap_or_else(|| t.record_id.to_string());
    let id = t.form_id.to_string();
    let mut query = form_query("1000092", t.form_id, TTHC_NAV, &citizen, t.sample);
    query.insert("SessionSiteId".into(), SITE.into());
    let fail = tthc_rejected;
    let fresh_guid = guid();
    let response = api
        .request(RequestSpec {
            path: FORM_READ.into(),
            query,
            kind: RequestKind::Read,
            body: pairs([
                ("cdId", json!(citizen)),
                ("phieukhamId", json!(id)),
                ("MauKham", json!(t.sample.exam())),
                ("KSKDK_TTHC_guid", fresh_guid.clone()),
                ("DataFlowData", json!("")),
            ]),
        })
        .await
        .map_err(|e| if auth_failure(&e) { e } else { fail() })?;
    read_check(&response).map_err(|e| if auth_failure(&e) { e } else { fail() })?;
    let forms = response
        .pointer("/result/data/formData")
        .and_then(Value::as_array)
        .filter(|v| v.len() == 1)
        .ok_or_else(fail)?;
    let form = forms[0]
        .as_object()
        .filter(|v| v.len() >= 2)
        .ok_or_else(fail)?;
    let real_cd = equal_aliases(form, &["Id", "id", "ID"], safe_cd)
        .flatten()
        .ok_or_else(fail)?;
    let explicit_cd = equal_aliases(form, CD_KEYS, safe_cd).ok_or_else(fail)?;
    let explicit_form = equal_aliases(form, FORM_KEYS, safe_number).ok_or_else(fail)?;
    let pre_match = if let Some(cd) = &t.cd_id {
        cd.eq_ignore_ascii_case(&real_cd)
    } else {
        t.cccd.as_deref().is_some_and(|id| exact_id(form, id))
    };
    if !pre_match
        || explicit_cd.is_some_and(|v| !v.eq_ignore_ascii_case(&real_cd))
        || explicit_form.is_some_and(|id| id != t.form_id)
        || t.cccd.as_deref().is_some_and(|id| id_conflict(form, id))
    {
        return Err(fail());
    }
    Ok(VerifiedTthc {
        form: form.clone(),
        real_cd,
        guid: fresh_guid,
    })
}

pub(super) async fn tthc(api: &dyn Medinet, t: &Target) -> ApiResult<RequestSpec> {
    build_tthc(t, &verified_tthc(api, t).await?, None, vec![])
}

fn build_tthc(
    t: &Target,
    view: &VerifiedTthc,
    edits: Option<AdminEdits>,
    extra: Vec<(&'static str, Value)>,
) -> ApiResult<RequestSpec> {
    let form = &view.form;
    let real_cd = &view.real_cd;
    let id = t.form_id.to_string();
    let fail = tthc_rejected;
    let attach = form
        .get("AttachmentFile")
        .filter(|v| !v.is_null())
        .cloned()
        .unwrap_or_else(|| json!(ATTACHMENT));
    if !safe_json(&attach, 0) {
        return Err(fail());
    }
    let meta = [
        ("KSKDK_TTHC_guid", view.guid.clone()),
        (
            "navguid",
            json!(Uuid::new_v4().to_string().to_ascii_uppercase()),
        ),
        ("MauKham", json!(t.sample.exam())),
        ("phieukhamId", json!(id)),
        ("cdId", json!(real_cd)),
        ("AttachmentFile", attach),
    ];
    let tail = [
        ("__label_action_code", json!(ACTION)),
        ("Id", json!(real_cd)),
        ("nav_selected_items", json!("{}")),
        ("labelactioncode", json!("SAVE")),
        ("formdata_parent", json!("null")),
    ];
    let mut override_fields = if let Some(edits) = edits {
        let mut fields = vec![];
        if let Some((work, name)) = edits.workplace {
            fields.extend([
                ("NoiCongTac", json!(work)),
                ("NoiCongTac_Display", json!(name)),
            ]);
        }
        if let Some((code, name)) = edits.exam_method {
            fields.extend([
                (METHOD_FIELD, json!(code.to_string())),
                (METHOD_DISPLAYS[0], json!(name)),
            ]);
        }
        if let Some((code, name)) = edits.payment {
            fields.extend([
                (PAY_FIELD, json!(code.to_string())),
                (PAY_DISPLAYS[0], json!(name)),
            ]);
        }
        fields
    } else {
        vec![
            ("TinhTrangThucHienXetNghiem", json!("5352")),
            (
                "TinhTrangThucHienXetNghiem-Display",
                json!("Từ chối xét nghiệm"),
            ),
        ]
    };
    if !extra.is_empty() {
        override_fields.push(("recordid", json!(t.form_id)));
    }
    override_fields.extend(extra);
    let mut reserved: BTreeSet<_> = meta
        .iter()
        .chain(&tail)
        .chain(&override_fields)
        .map(|(k, _)| k.to_ascii_lowercase())
        .collect();
    reserved.extend(
        RECORD_KEYS
            .iter()
            .chain(FORM_KEYS)
            .chain(CD_KEYS)
            .map(|k| k.to_ascii_lowercase()),
    );
    if let Some(edits) = edits {
        if edits.workplace.is_some() {
            reserved.insert("noicongtac-display".into());
        }
        if edits.exam_method.is_some() {
            reserved.extend(METHOD_DISPLAYS.iter().map(|v| v.to_ascii_lowercase()));
        }
        if edits.payment.is_some() {
            reserved.extend(PAY_DISPLAYS.iter().map(|v| v.to_ascii_lowercase()));
        }
    } else {
        reserved.insert("tinhtrangthuchienxetnghiem_display".into());
    }
    let mut preserved = Map::new();
    for (key, value) in form {
        if reserved.contains(&key.to_ascii_lowercase()) {
            continue;
        }
        if !safe_key(key) || !safe_json(value, 0) {
            return Err(fail());
        }
        preserved.insert(key.clone(), value.clone());
    }
    let displays = [
        (
            "HinhThucChiTraKhamSK_ChiTiet-Display",
            "HinhThucChiTraKhamSK_ChiTiet",
        ),
        ("HinhThucChiTraKhamSK_Display", "HinhThucChiTraKhamSK"),
        ("GioiTinh-Display", "GioiTinh"),
    ];
    for (display, key) in displays {
        if edits.is_some_and(AdminEdits::billing) && matches!(key, PAY_FIELD | METHOD_FIELD) {
            // Leave an untouched label as-is, including absence. Requested labels are supplied separately.
            continue;
        }
        if !reserved.contains(&display.to_ascii_lowercase()) {
            preserved
                .entry(display)
                .or_insert_with(|| old_display(key, form.get(key)));
        }
    }
    for display in ["DiaChiHienTai_Tinh_Display", "DoiTuongKham_Display"] {
        if !reserved.contains(&display.to_ascii_lowercase()) {
            preserved.entry(display).or_insert(json!("[object Object]"));
        }
    }
    if edits.is_some() {
        preserved
            .entry("TinhTrangThucHienXetNghiem-Display")
            .or_insert_with(|| {
                old_display(
                    "TinhTrangThucHienXetNghiem",
                    form.get("TinhTrangThucHienXetNghiem"),
                )
            });
    }
    let body = Value::Array(
        meta.into_iter()
            .map(|(k, v)| (k.into(), v))
            .chain(preserved)
            .chain(
                tail.into_iter()
                    .chain(override_fields.drain(..))
                    .map(|(k, v)| (k.into(), v)),
            )
            .map(|(key, v): (String, Value)| json!({"Varible":key,"Value":v}))
            .collect(),
    );
    Ok(RequestSpec {
        path: LEGACY.into(),
        query: legacy_query(t.form_id, "KSKDK_TTHC_Set", "1001278", "97"),
        kind: RequestKind::Write,
        body,
    })
}

fn known_current_id(form: &Map<String, Value>, key: &str) -> Option<Option<u32>> {
    let mut aliases = form.iter().filter(|(k, _)| k.eq_ignore_ascii_case(key));
    let (spelling, value) = aliases.next()?;
    if spelling != key || aliases.next().is_some() {
        return None;
    }
    match value {
        Value::Null => Some(None),
        Value::String(s) if s.trim().is_empty() => Some(None),
        value => scalar(value)?
            .parse::<u32>()
            .ok()
            .filter(|id| *id > 0)
            .map(Some),
    }
}

const M4_TTHC_FORM: &str = "1000156";
const M4_TTHC_STORE: &str = "KNCT_TTHC_Set";
const M4_TTHC_GUID: &str = "KNCT_TTHC_guid";
const M4_ADMIN_FIELDS: &[&str] = &[
    "TinhTrangThucHienXetNghiem-Display",
    "TinhTrangThucHienXetNghiem_Display",
    "HinhThucChiTraKhamSK_Display",
    "HinhThucChiTraKhamSK-Display",
    "HinhThucChiTraKhamSK_ChiTiet-Display",
    "HinhThucChiTraKhamSK_ChiTiet_Display",
    "DiaChiHienTai_Tinh_Display",
    "DanTocId_Display",
    "GioiTinh-Display",
    "GioiTinh_Display",
    "DoiTuongKham_Display",
    "CoCCCD",
    "DiaChiHienTai_Tinh",
    "DoiTuongKham",
    "TheBHYT",
    "TinhTrangThucHienXetNghiem",
    "NguonKhac_GhiRo",
    METHOD_FIELD,
    PAY_FIELD,
    "DoiTuong_M13",
    "LyDoKham",
    "YeuToNhomMauId",
    "NhomMauId",
    "NoiCongTac_XaPhuong",
    "DanTocId",
    "NgayKham",
    "LyDoKhamSK",
    "NgayBatDauLam",
    "NoiCongTac",
    "NoiCongTac_Display",
    "NoiCongTac-Display",
    "DiaChiHienTai_XaPhuong",
    "DiaChiHienTai",
    "SDT",
    "NgheNghiep",
    "NgheNghiepId",
    "NoiCap",
    "NgayCap",
    "DinhDanhCaNhan",
    "GioiTinh",
    "NgaySinh",
    "HoTenKhongDau",
    "HoTen",
];

struct VerifiedM4Tthc {
    form: Map<String, Value>,
    citizen: u64,
    guid: Value,
    nav_guid: Value,
}

fn m4_success(resp: &Value) -> bool {
    resp.get("success").and_then(Value::as_bool) == Some(true)
        && resp.get("unAuthorizedRequest").and_then(Value::as_bool) == Some(false)
        && resp.pointer("/result/isSucceeded").and_then(Value::as_bool) == Some(true)
        && !rejected(resp)
        && !unauthorized(resp)
}

async fn verified_m4_tthc(api: &dyn Medinet, target: &Target) -> ApiResult<VerifiedM4Tthc> {
    let fail = tthc_rejected;
    let citizen = target.cd_id.as_deref().ok_or_else(fail)?;
    let cd = safe_number(citizen).ok_or_else(fail)?;
    let cccd = target
        .cccd
        .as_deref()
        .filter(|&id| identity(id).as_deref() == Some(id))
        .ok_or_else(fail)?;
    let form_id = target.form_id.to_string();
    if target.sample != Sample::M4 || safe_number(&form_id).is_none() || target.form_id == cd {
        return Err(fail());
    }
    let form_guid = guid();
    let nav_guid = json!(Uuid::new_v4().to_string().to_ascii_uppercase());
    let mut query = form_query(
        M4_TTHC_FORM,
        target.form_id,
        &format!("{NAV}/KNCT_TTHC"),
        citizen,
        target.sample,
    );
    query.insert("SessionSiteId".into(), SITE.into());
    let response = api
        .request(RequestSpec {
            path: FORM_READ.into(),
            query,
            kind: RequestKind::Read,
            body: pairs([
                ("cdId", json!(citizen)),
                ("phieukhamId", json!(form_id)),
                ("recordid", json!(target.form_id)),
                ("MauKham", json!(target.sample.exam())),
                ("navguid", nav_guid.clone()),
                (M4_TTHC_GUID, form_guid.clone()),
            ]),
        })
        .await
        .map_err(|e| if auth_failure(&e) { e } else { fail() })?;
    read_check(&response).map_err(|e| if auth_failure(&e) { e } else { fail() })?;
    if !m4_success(&response) {
        return Err(fail());
    }
    let data = response
        .pointer("/result/data")
        .and_then(Value::as_object)
        .ok_or_else(fail)?;
    if data.get("id").and_then(Value::as_u64) != Some(1000156)
        || data.get("code").and_then(Value::as_str) != Some("KNCT_TTHC")
        || data.get("datasourceId").and_then(Value::as_u64) != Some(97)
        || data.get("readDatasourceId").and_then(Value::as_u64) != Some(97)
        || data.get("storeSetData").and_then(Value::as_str) != Some(M4_TTHC_STORE)
    {
        return Err(fail());
    }
    let forms = data
        .get("formData")
        .and_then(Value::as_array)
        .filter(|rows| rows.len() == 1)
        .ok_or_else(fail)?;
    let form = forms[0].as_object().ok_or_else(fail)?;
    let explicit_cd = equal_aliases(form, CD_KEYS, safe_number).ok_or_else(fail)?;
    let explicit_form = equal_aliases(form, FORM_KEYS, safe_number).ok_or_else(fail)?;
    let explicit_record = equal_aliases(form, RECORD_KEYS, safe_number).ok_or_else(fail)?;
    if form.get("DinhDanhCaNhan").and_then(Value::as_str) != Some(cccd)
        || !exact_id(form, cccd)
        || explicit_cd.is_some_and(|id| id != cd)
        || explicit_form.is_some_and(|id| id != target.form_id)
        || explicit_record.is_some_and(|id| id != target.form_id)
    {
        return Err(fail());
    }
    Ok(VerifiedM4Tthc {
        form: form.clone(),
        citizen: cd,
        guid: form_guid,
        nav_guid,
    })
}

fn admin_detail_unverified() -> crate::medinet::ApiError {
    api_error(
        "form-unverified",
        "Không xác minh được đúng phiếu hành chính để hiển thị chi tiết.",
    )
}

fn legacy_detail_identity(
    target: &Target,
    verified: &VerifiedTthc,
    expected_cccd: &str,
) -> ApiResult<Option<String>> {
    let form = &verified.form;
    let mut saw_identity = false;
    for (key, value) in form {
        if !ID_KEYS.iter().any(|alias| key.eq_ignore_ascii_case(alias)) || value.is_null() {
            continue;
        }
        let value = scalar(value).ok_or_else(admin_detail_unverified)?;
        if value.is_empty() {
            continue;
        }
        // A present value must be the exact canonical identifier, not a masked, malformed,
        // or prefix match, even when the legacy write proof can rely on the citizen ID.
        if value != expected_cccd {
            return Err(admin_detail_unverified());
        }
        saw_identity = true;
    }
    if saw_identity && exact_id(form, expected_cccd) {
        return Ok(Some(expected_cccd.into()));
    }
    // Older forms may omit CCCD entirely. In that case use *both* report-bound
    // citizen identity and an explicit form ID, never the requested URL alone.
    if !saw_identity
        && target
            .cd_id
            .as_deref()
            .is_some_and(|cd| cd.eq_ignore_ascii_case(&verified.real_cd))
        && equal_aliases(form, FORM_KEYS, safe_number) == Some(Some(target.form_id))
    {
        return Ok(None);
    }
    Err(admin_detail_unverified())
}

fn detail_value(form: &Map<String, Value>, keys: &[&str]) -> Option<String> {
    static TOKEN_VALUE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)\bbearer\s+\S+|\beyJ[A-Za-z0-9_-]{4,}\.[A-Za-z0-9_-]{4,}\.[A-Za-z0-9_-]{4,}",
        )
        .unwrap()
    });
    keys.iter()
        .filter_map(|key| form.get(*key))
        .find_map(|raw| {
            let value = match raw {
                Value::String(s) if s.len() <= 2048 && !TOKEN_VALUE.is_match(s) => plain(s),
                Value::Number(n) => n.to_string(),
                _ => return None,
            };
            if value.is_empty()
                || value.starts_with(['{', '['])
                || matches!(
                    value.to_ascii_lowercase().as_str(),
                    "null" | "undefined" | "nan"
                )
                || TOKEN_VALUE.is_match(&value)
            {
                return None;
            }
            Some(value)
        })
}

fn detail_named_id(value: String) -> String {
    if value.bytes().all(|byte| byte.is_ascii_digit()) {
        format!("Mã {value}")
    } else {
        value
    }
}

fn detail_catalog(
    form: &Map<String, Value>,
    key: &str,
    display_keys: &[&str],
    catalog: crate::intake::catalogs::Catalog,
) -> Option<String> {
    let raw = detail_value(form, &[key]);
    if let Some(id) = raw.as_ref().and_then(|raw| raw.parse::<u32>().ok())
        && let Some((_, label)) = catalog.iter().find(|(code, _)| *code == id)
    {
        return Some((*label).into());
    }
    detail_value(form, display_keys)
        .or(raw)
        .map(detail_named_id)
}

fn admin_detail_view(
    form: &Map<String, Value>,
    sample: Sample,
    cccd: Option<String>,
) -> AdminDetails {
    use crate::intake::catalogs;
    let value = |keys: &[&str]| detail_value(form, keys);
    let formatted_date = |key| {
        value(&[key])
            .and_then(|value| date(&value))
            .map(|date| date.format("%d/%m/%Y").to_string())
    };
    let field = |label: &str, value| AdminDetailField {
        label: label.into(),
        value,
    };
    let group = |title: &str, fields| AdminDetailGroup {
        title: title.into(),
        fields,
    };
    let payment = if sample == Sample::M4 {
        catalogs::PAYMENT_M4
    } else {
        catalogs::PAYMENT
    };
    let workplace = value(&["NoiCongTac"]).and_then(|text| {
        if let Ok(id) = text.parse() {
            Some(super::workplace_name(id).map_or_else(|| detail_named_id(text), str::to_owned))
        } else {
            Some(text)
        }
    });
    let named = |keys: &[&str]| value(keys).map(detail_named_id);
    let insurance = form
        .get("TheBHYT")
        .and_then(Value::as_bool)
        .map(|has_card| if has_card { "Có" } else { "Không" }.to_owned())
        .or_else(|| value(&["TheBHYT"]));
    AdminDetails {
        saved_at: None,
        groups: vec![
            group(
                "Định danh",
                vec![
                    field("Họ và tên", value(&["HoTen"])),
                    field("CCCD/CMND", cccd),
                    field("Ngày sinh", formatted_date("NgaySinh")),
                    field(
                        "Giới tính",
                        detail_catalog(
                            form,
                            "GioiTinh",
                            &["GioiTinh-Display", "GioiTinh_Display"],
                            &[(263, "Nam"), (264, "Nữ")],
                        ),
                    ),
                    field("Dân tộc", named(&["DanTocId_Display", "DanTocId"])),
                    field("Ngày cấp CCCD/CMND", formatted_date("NgayCap")),
                    field("Nơi cấp CCCD/CMND", value(&["NoiCap"])),
                ],
            ),
            group("Liên hệ", vec![field("Số điện thoại", value(&["SDT"]))]),
            group(
                "Nơi ở và công tác",
                vec![
                    field("Địa chỉ hiện tại", value(&["DiaChiHienTai"])),
                    field(
                        "Tỉnh/thành hiện tại",
                        detail_catalog(
                            form,
                            "DiaChiHienTai_Tinh",
                            &["DiaChiHienTai_Tinh_Display"],
                            catalogs::PROVINCES,
                        ),
                    ),
                    field(
                        "Xã/phường hiện tại",
                        named(&["DiaChiHienTai_XaPhuong_Display", "DiaChiHienTai_XaPhuong"]),
                    ),
                    field(
                        "Nơi công tác",
                        value(&["NoiCongTac_Display", "NoiCongTac-Display"]).or(workplace),
                    ),
                    field(
                        "Xã/phường nơi công tác",
                        named(&["NoiCongTac_XaPhuong_Display", "NoiCongTac_XaPhuong"]),
                    ),
                    field("Nghề nghiệp", named(&["NgheNghiep", "NgheNghiepId"])),
                    field("Ngày bắt đầu làm", formatted_date("NgayBatDauLam")),
                ],
            ),
            group(
                "Khám, chi trả và BHYT",
                vec![
                    field("Ngày khám", formatted_date("NgayKham")),
                    field(
                        "Đối tượng khám",
                        detail_catalog(
                            form,
                            "DoiTuong_M13",
                            &["DoiTuong_M13_Display", "DoiTuong_M13-Display"],
                            if sample == Sample::M4 {
                                catalogs::SUBJECT_M4
                            } else {
                                &[]
                            },
                        ),
                    ),
                    field(
                        "Địa điểm khám",
                        named(&[
                            "DoiTuongKham_Display",
                            "DoiTuongKham-Display",
                            "DoiTuongKham",
                        ]),
                    ),
                    field("Lý do khám", value(&["LyDoKham", "LyDoKhamSK"])),
                    field(
                        "Hình thức khám",
                        detail_catalog(form, METHOD_FIELD, METHOD_DISPLAYS, catalogs::METHOD),
                    ),
                    field(
                        "Hình thức chi trả",
                        detail_catalog(form, PAY_FIELD, PAY_DISPLAYS, payment),
                    ),
                    field("Nguồn khác — ghi rõ", value(&["NguonKhac_GhiRo"])),
                    field("Thẻ BHYT", insurance),
                    field(
                        "Tình trạng xét nghiệm",
                        detail_catalog(
                            form,
                            "TinhTrangThucHienXetNghiem",
                            &[
                                "TinhTrangThucHienXetNghiem-Display",
                                "TinhTrangThucHienXetNghiem_Display",
                            ],
                            catalogs::LAB,
                        ),
                    ),
                ],
            ),
        ],
    }
}

pub(super) async fn read_admin_details(
    api: &dyn Medinet,
    target: &Target,
) -> ApiResult<AdminDetails> {
    let expected_cccd = target
        .cccd
        .as_deref()
        .filter(|&id| identity(id).as_deref() == Some(id))
        .ok_or_else(admin_detail_unverified)?;
    let read_error = |error: crate::medinet::ApiError| {
        if auth_failure(&error) {
            error
        } else {
            admin_detail_unverified()
        }
    };
    if target.sample == Sample::M4 {
        let verified = verified_m4_tthc(api, target).await.map_err(read_error)?;
        return Ok(admin_detail_view(
            &verified.form,
            target.sample,
            Some(expected_cccd.into()),
        ));
    }
    let verified = verified_tthc(api, target).await.map_err(read_error)?;
    let cccd = legacy_detail_identity(target, &verified, expected_cccd)?;
    Ok(admin_detail_view(&verified.form, target.sample, cccd))
}

fn m4_wire_value(value: &Value) -> Option<Value> {
    match value {
        Value::Number(n) => Some(json!(n.to_string())),
        Value::Bool(b) => Some(json!(b.to_string())),
        Value::Null | Value::String(_) => Some(value.clone()),
        Value::Array(_) | Value::Object(_) => None,
    }
}

fn m4_payment_display(id: u32) -> Option<&'static str> {
    Some(match id {
        5052 => "Ngân sách thành phố hỗ trợ ",
        5053 => "Người dân tự chi trả",
        5054 => "Nguồn khác",
        _ => return None,
    })
}

fn build_m4_admin(
    target: &Target,
    view: &VerifiedM4Tthc,
    edits: AdminEdits,
    subject: Option<u32>,
) -> ApiResult<RequestSpec> {
    let fail = tthc_rejected;
    let mut fields = BTreeMap::new();
    for &key in M4_ADMIN_FIELDS {
        if let Some(value) = view.form.get(key) {
            fields.insert(key, m4_wire_value(value).ok_or_else(fail)?);
        }
    }
    let fill_displays = [
        (
            "TinhTrangThucHienXetNghiem-Display",
            "TinhTrangThucHienXetNghiem",
        ),
        ("HinhThucChiTraKhamSK_Display", PAY_FIELD),
        ("GioiTinh-Display", "GioiTinh"),
        ("DiaChiHienTai_Tinh_Display", "DiaChiHienTai_Tinh"),
        ("DanTocId_Display", "DanTocId"),
        ("DoiTuongKham_Display", "DoiTuongKham"),
    ];
    for (display, key) in fill_displays {
        let Some(Some(id)) = known_current_id(&view.form, key) else {
            continue;
        };
        let label = match key {
            PAY_FIELD => m4_payment_display(id),
            "GioiTinh" => match id {
                262 => Some("Nữ"),
                263 => Some("Nam"),
                _ => None,
            },
            "TinhTrangThucHienXetNghiem" => match id {
                5350 => Some("Đồng ý xét nghiệm"),
                5351 => Some("Sử dụng kết quả xét nghiệm sẵn có"),
                5352 => Some("Từ chối xét nghiệm"),
                _ => None,
            },
            _ => Some("[object Object]"),
        };
        if let Some(label) = label {
            fields.entry(display).or_insert_with(|| json!(label));
        }
    }
    if let Some((id, name)) = edits.workplace {
        fields.insert("NoiCongTac", json!(id.to_string()));
        // M4 did not always include a display slot for workplace.
        for key in ["NoiCongTac_Display", "NoiCongTac-Display"] {
            if let Some(value) = fields.get_mut(key) {
                *value = json!(name);
            }
        }
    }
    if let Some((id, name)) = edits.exam_method {
        if !matches!(id, 5083 | 5084 | 5133) {
            return Err(fail());
        }
        fields.insert(METHOD_FIELD, json!(id.to_string()));
        for key in METHOD_DISPLAYS {
            if let Some(value) = fields.get_mut(key) {
                *value = json!(name);
            }
        }
    }
    if let Some((id, _)) = edits.payment {
        let name = m4_payment_display(id).ok_or_else(fail)?;
        fields.insert(PAY_FIELD, json!(id.to_string()));
        fields.remove(PAY_DISPLAYS[1]);
        fields.insert(PAY_DISPLAYS[0], json!(name));
    }
    if let Some(id) = subject {
        fields.insert("DoiTuong_M13", json!(id.to_string()));
    }
    let attachment = match view.form.get("AttachmentFile") {
        None => json!(ATTACHMENT),
        Some(value @ (Value::Null | Value::String(_))) => value.clone(),
        Some(_) => return Err(fail()),
    };
    let body = pairs(
        [
            (M4_TTHC_GUID, view.guid.clone()),
            ("navguid", view.nav_guid.clone()),
            ("MauKham", json!("mauphieunct")),
            ("phieukhamId", json!(target.form_id.to_string())),
            ("cdId", json!(view.citizen.to_string())),
            ("AttachmentFile", attachment),
        ]
        .into_iter()
        .chain(fields)
        .chain([
            ("nav_selected_items", json!("{}")),
            ("labelactioncode", json!("SAVE")),
            ("formdata_parent", json!("null")),
        ]),
    );
    Ok(RequestSpec {
        path: LEGACY.into(),
        query: legacy_query(target.form_id, M4_TTHC_STORE, "1001425", "97"),
        kind: RequestKind::Write,
        body,
    })
}

async fn m4_subject(
    api: &dyn Medinet,
    view: &VerifiedM4Tthc,
    label: &str,
) -> ApiResult<(Option<u32>, u32)> {
    let before = known_current_id(&view.form, "DoiTuong_M13").ok_or_else(|| api_error("read-rejected", "Không xác minh được Đối tượng khám hiện tại trên phiếu M4. Không ghi đè trường có nhiều giá trị."))?;
    let response = api
        .request(RequestSpec {
            path: "/api/services/app/DRReportService/HF_ExecuteServiceWithParam".into(),
            query: q(&[("serviceId", "1001360"), ("SessionSiteId", SITE)]),
            body: pairs([
                ("MauKham", json!("mauphieunct")),
                ("navguid", view.nav_guid.clone()),
                (M4_TTHC_GUID, view.guid.clone()),
            ]),
            kind: RequestKind::Read,
        })
        .await?;
    let id = crate::intake::subject_from_catalog(&response, label)?;
    Ok((before, id))
}

async fn save_m4_admin(
    api: &dyn Medinet,
    target: &Target,
    edits: AdminEdits,
    subject: Option<&str>,
) -> ApiResult<String> {
    let view = verified_m4_tthc(api, target).await?;
    let subject = match subject {
        Some(label) => Some(m4_subject(api, &view, label).await?),
        None => None,
    };
    let subject_id = subject.map(|(_, id)| id);
    let guard = || {
        api_error(
            "write-rejected",
            "Không đọc được cả Hình thức khám và Hình thức chi trả từ phiếu M4; chưa ghi để tránh đổi mục cần giữ nguyên.",
        )
    };
    let method = known_current_id(&view.form, METHOD_FIELD).ok_or_else(guard)?;
    let payment = known_current_id(&view.form, PAY_FIELD).ok_or_else(guard)?;
    let desired_method = edits.exam_method.map(|(id, _)| id).or(method);
    let desired_payment = edits.payment.map(|(id, _)| id).or(payment);
    if desired_method == method
        && desired_payment == payment
        && edits.workplace.is_none()
        && subject.is_none_or(|(before, id)| before == Some(id))
    {
        return Ok("Phiếu đã có đúng lựa chọn; không gửi lệnh lưu.".into());
    }
    if desired_payment == Some(5054)
        && desired_payment != payment
        && !view
            .form
            .get("NguonKhac_GhiRo")
            .and_then(Value::as_str)
            .is_some_and(|text| !plain(text).is_empty())
    {
        return Err(api_error(
            "write-rejected",
            "Phiếu chưa ghi rõ nội dung Nguồn khác; chưa đổi hình thức chi trả.",
        ));
    }
    let unknown = || {
        api_error(
            "write-unknown",
            "Medinet đã nhận lệnh lưu nhưng kết quả Mẫu 4 chưa xác minh được. Hãy đối chiếu phiếu; không tự gửi lại.",
        )
    };
    let response = api
        .request(build_m4_admin(target, &view, edits, subject_id)?)
        .await?;
    require_saved(&response)?;
    let rows = response
        .pointer("/result/data")
        .and_then(Value::as_array)
        .filter(|rows| rows.len() == 1)
        .ok_or_else(unknown)?;
    if !m4_success(&response)
        || rows[0].get("Id").and_then(Value::as_u64) != Some(target.form_id)
        || rows[0].get("cdId").and_then(Value::as_u64) != Some(view.citizen)
    {
        return Err(unknown());
    }
    let after = verified_m4_tthc(api, target).await.map_err(|_| unknown())?;
    if subject_id.is_some_and(|id| known_current_id(&after.form, "DoiTuong_M13") != Some(Some(id)))
        || known_current_id(&after.form, METHOD_FIELD) != Some(desired_method)
        || known_current_id(&after.form, PAY_FIELD) != Some(desired_payment)
        || edits
            .workplace
            .is_some_and(|(id, _)| known_current_id(&after.form, "NoiCongTac") != Some(Some(id)))
    {
        return Err(unknown());
    }
    Ok("Đã lưu và đối chiếu lại trên Medinet.".into())
}

struct AdminExtraPlan {
    fields: Vec<(&'static str, Value)>,
    ids: Vec<(&'static str, Option<u32>)>,
    expected_date: Option<NaiveDate>,
}

fn local_midnight(form: &Map<String, Value>) -> Option<NaiveDate> {
    form.get("NgayKham")
        .and_then(Value::as_str)
        .and_then(|s| s.strip_suffix("T00:00:00"))
        .and_then(|day| NaiveDate::parse_from_str(day, "%Y-%m-%d").ok())
}

async fn admin_extra_plan(
    api: &dyn Medinet,
    target: &Target,
    view: &VerifiedTthc,
    edits: AdminEdits,
    extra: &super::AdminExtra,
) -> ApiResult<AdminExtraPlan> {
    let reject = || {
        api_error(
            "write-rejected",
            "Dữ liệu trên phiếu không xác minh được hoặc chưa hỗ trợ kiểu giá trị này; chưa ghi.",
        )
    };
    extra.validate()?;
    // The supplied existing-record save evidence is for mauphieudk only.
    if target.sample == Sample::M4 {
        return Err(reject());
    }
    let mut fields = vec![];
    let mut ids = vec![];
    for (key, edit) in [
        (METHOD_FIELD, edits.exam_method),
        (PAY_FIELD, edits.payment),
        ("NoiCongTac", edits.workplace),
    ] {
        if key == "NoiCongTac" && edit.is_none() {
            continue;
        }
        let current = known_current_id(&view.form, key).ok_or_else(reject)?;
        let desired = edit.map(|(id, _)| id).or(current);
        if key == PAY_FIELD
            && desired == Some(4042)
            && desired != current
            && !view
                .form
                .get("NguonKhac_GhiRo")
                .and_then(Value::as_str)
                .is_some_and(|text| !plain(text).is_empty())
        {
            return Err(reject());
        }
        ids.push((key, desired));
    }
    if let Some(ward) = &extra.ward {
        if known_current_id(&view.form, "DiaChiHienTai_Tinh") != Some(Some(ward.province_id))
            || known_current_id(&view.form, "DiaChiHienTai_XaPhuong").is_none()
        {
            return Err(reject());
        }
        let label = crate::intake::verified_ward_label(api, ward.province_id, ward.ward_id).await?;
        fields.extend([
            ("DiaChiHienTai_XaPhuong", json!(ward.ward_id.to_string())),
            ("DiaChiHienTai_XaPhuong_Display", json!(label)),
        ]);
        ids.extend([
            ("DiaChiHienTai_Tinh", Some(ward.province_id)),
            ("DiaChiHienTai_XaPhuong", Some(ward.ward_id)),
        ]);
    }
    if let Some(subject) = extra.subject {
        // The verified contract represents one subject. Never replace a multi-value/unknown field.
        if known_current_id(&view.form, "DoiTuong_M13").is_none() {
            return Err(reject());
        }
        let label = super::admin_subject_label(subject).ok_or_else(reject)?;
        let wire_id = crate::intake::resolve_legacy_subject(api, label).await?;
        fields.push(("DoiTuong_M13", json!(wire_id.to_string())));
        ids.push(("DoiTuong_M13", Some(wire_id)));
    }
    if let Some(location) = extra.location {
        if known_current_id(&view.form, "DoiTuongKham").is_none() {
            return Err(reject());
        }
        let label =
            super::catalog_label(crate::intake::catalogs::LOCATION, location).ok_or_else(reject)?;
        fields.extend([
            ("DoiTuongKham", json!(location.to_string())),
            ("DoiTuongKham_Display", json!(label)),
        ]);
        ids.push(("DoiTuongKham", Some(location)));
    }
    let expected_date = if let Some(day) = &extra.exam_date {
        local_midnight(&view.form).ok_or_else(reject)?;
        fields.push(("NgayKham", json!(format!("{day}T00:00:00"))));
        Some(NaiveDate::parse_from_str(day, "%Y-%m-%d").map_err(|_| reject())?)
    } else {
        None
    };
    Ok(AdminExtraPlan {
        fields,
        ids,
        expected_date,
    })
}

fn m4_subject_label(extra: &super::AdminExtra) -> ApiResult<&'static str> {
    extra.validate()?;
    if extra.ward.is_some() || extra.exam_date.is_some() || extra.location.is_some() {
        return Err(tthc_rejected());
    }
    extra
        .subject
        .and_then(super::admin_subject_label)
        .ok_or_else(tthc_rejected)
}

pub(super) async fn preview_admin_extra(
    api: &dyn Medinet,
    target: &Target,
    edits: AdminEdits,
    extra: &super::AdminExtra,
) -> ApiResult<Vec<super::FieldChange>> {
    if target.sample == Sample::M4 {
        let label = m4_subject_label(extra)?;
        let view = verified_m4_tthc(api, target).await?;
        m4_subject(api, &view, label).await?;
        return Ok(vec![super::FieldChange {
            field: "Đối tượng khám".into(),
            before: detail_catalog(
                &view.form,
                "DoiTuong_M13",
                &["DoiTuong_M13_Display", "DoiTuong_M13-Display"],
                crate::intake::catalogs::SUBJECT_M4,
            ),
            after: Some(label.into()),
        }]);
    }
    let view = verified_tthc(api, target).await?;
    let plan = admin_extra_plan(api, target, &view, edits, extra).await?;
    let mut changes = vec![];
    for (key, display, label) in [
        (
            "DiaChiHienTai_XaPhuong",
            "DiaChiHienTai_XaPhuong_Display",
            "Phường/xã hiện tại",
        ),
        ("NgayKham", "NgayKham", "Ngày khám"),
        ("DoiTuong_M13", "DoiTuong_M13", "Đối tượng khám"),
        ("DoiTuongKham", "DoiTuongKham_Display", "Địa điểm khám"),
    ] {
        if let Some((_, after)) = plan.fields.iter().find(|(k, _)| *k == display) {
            let before = detail_value(&view.form, &[display, key]);
            let after = after.as_str().map(|text| {
                if key == "DoiTuong_M13" {
                    extra
                        .subject
                        .and_then(super::admin_subject_label)
                        .unwrap_or(text)
                        .to_owned()
                } else {
                    text.to_owned()
                }
            });
            changes.push(super::FieldChange {
                field: label.into(),
                before,
                after,
            });
        }
    }
    Ok(changes)
}

pub(super) async fn save_admin_extra(
    api: &dyn Medinet,
    target: &Target,
    edits: AdminEdits,
    extra: &super::AdminExtra,
) -> ApiResult<String> {
    if target.sample == Sample::M4 {
        return save_m4_admin(api, target, edits, Some(m4_subject_label(extra)?)).await;
    }
    let unknown = || {
        api_error(
            "write-unknown",
            "Chưa xác minh được kết quả lưu thông tin hành chính. Hãy đối chiếu phiếu; không tự gửi lại.",
        )
    };
    let view = verified_tthc(api, target).await?;
    let AdminExtraPlan {
        fields,
        ids,
        expected_date,
    } = admin_extra_plan(api, target, &view, edits, extra).await?;
    if ids
        .iter()
        .all(|(key, id)| known_current_id(&view.form, key) == Some(*id))
        && expected_date.is_none_or(|day| local_midnight(&view.form) == Some(day))
    {
        return Ok("Phiếu đã có đúng lựa chọn; không gửi lệnh lưu.".into());
    }
    let response = api
        .request(build_tthc(target, &view, Some(edits), fields)?)
        .await?;
    require_saved(&response)?;
    if response.get("success").and_then(Value::as_bool) != Some(true)
        || response
            .pointer("/result/isSucceeded")
            .and_then(Value::as_bool)
            != Some(true)
        || response.get("unAuthorizedRequest").and_then(Value::as_bool) != Some(false)
        || !response["error"].is_null()
        || response
            .pointer("/result/data")
            .and_then(Value::as_array)
            .filter(|rows| rows.len() == 1)
            .and_then(|rows| rows[0].get("Id"))
            .and_then(Value::as_u64)
            != Some(target.form_id)
    {
        return Err(unknown());
    }
    let after = verified_tthc(api, target).await.map_err(|_| unknown())?;
    if ids
        .iter()
        .any(|(key, id)| known_current_id(&after.form, key) != Some(*id))
        || expected_date.is_some_and(|day| local_midnight(&after.form) != Some(day))
    {
        return Err(unknown());
    }
    Ok("Đã lưu và đối chiếu lại trên Medinet.".into())
}

pub(super) async fn save_admin(
    api: &dyn Medinet,
    target: &Target,
    edits: AdminEdits,
) -> ApiResult<String> {
    if !edits.any() {
        return Err(tthc_rejected());
    }
    if target.sample == Sample::M4 {
        return save_m4_admin(api, target, edits, None).await;
    }
    let view = verified_tthc(api, target).await?;
    if !edits.billing() {
        require_saved(
            &api.request(build_tthc(target, &view, Some(edits), vec![])?)
                .await?,
        )?;
        return Ok("Đã lưu.".into());
    }
    let guard = || {
        api_error(
            "write-rejected",
            "Không đọc được cả Hình thức khám và Hình thức chi trả từ phiếu; chưa ghi để tránh đổi mục cần giữ nguyên.",
        )
    };
    let method = known_current_id(&view.form, METHOD_FIELD).ok_or_else(guard)?;
    let payment = known_current_id(&view.form, PAY_FIELD).ok_or_else(guard)?;
    let desired_method = edits.exam_method.map(|(id, _)| id).or(method);
    let desired_payment = edits.payment.map(|(id, _)| id).or(payment);
    if desired_method == method && desired_payment == payment && edits.workplace.is_none() {
        return Ok("Phiếu đã có đúng lựa chọn; không gửi lệnh lưu.".into());
    }
    if desired_payment == Some(4042)
        && desired_payment != payment
        && !view
            .form
            .get("NguonKhac_GhiRo")
            .and_then(Value::as_str)
            .is_some_and(|text| !plain(text).is_empty())
    {
        return Err(api_error(
            "write-rejected",
            "Phiếu chưa ghi rõ nội dung Nguồn khác; chưa đổi hình thức chi trả.",
        ));
    }
    require_saved(
        &api.request(build_tthc(target, &view, Some(edits), vec![])?)
            .await?,
    )?;
    let unknown = || {
        api_error(
            "write-unknown",
            "Medinet đã nhận lệnh lưu nhưng kết quả đọc lại chưa khớp. Hãy đối chiếu cả Hình thức khám và Chi trả; không tự gửi lại.",
        )
    };
    let after = verified_tthc(api, target).await.map_err(|_| unknown())?;
    if known_current_id(&after.form, METHOD_FIELD) != Some(desired_method)
        || known_current_id(&after.form, PAY_FIELD) != Some(desired_payment)
        || edits
            .workplace
            .is_some_and(|(id, _)| known_current_id(&after.form, "NoiCongTac") != Some(Some(id)))
    {
        return Err(unknown());
    }
    Ok("Đã lưu và đối chiếu lại trên Medinet.".into())
}
