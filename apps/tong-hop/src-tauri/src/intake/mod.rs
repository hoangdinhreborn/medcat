//! Draft preparation plus the single-row trial save. The only Medinet write exposed
//! here is a deliberate, user-confirmed `SAVE` for one chosen line; its result is
//! reported as created only after an independent read-back confirms the phiếu.
#![cfg_attr(not(any(feature = "desktop", test)), allow(dead_code))]
pub(crate) mod catalogs;
mod import;
pub mod wire;

#[cfg(any(feature = "desktop", test))]
use crate::domain::create_contract::{
    CreateResponse, CreationKey, DuplicateCheck, check_duplicate,
};
#[cfg(any(feature = "desktop", test))]
use crate::domain::intake_existing;
use crate::domain::Upload;
#[cfg(any(feature = "desktop", test))]
use crate::medinet::{RequestKind, RequestSpec};
use crate::medinet::{ApiError, ApiResult};
#[cfg(any(feature = "desktop", test))]
use chrono::{Datelike, NaiveDate};
use import::{IntakeImport, IntakeRow};
use serde::Serialize;
use std::collections::BTreeMap;

pub(crate) use import::HEADERS;
#[cfg(feature = "desktop")]
pub(crate) use import::ManualRow;

/// Catalog choices exposed to the UI for the manual single-form entry. These are
/// the same static catalogs used to validate spreadsheet rows and manual input.
pub(crate) fn ui_catalogs() -> crate::models::IntakeCatalogs {
    use catalogs::*;
    use crate::domain::Workplace;
    let list = |items: Catalog| -> Vec<Workplace> {
        items
            .iter()
            .map(|&(id, name)| Workplace {
                id,
                name: name.into(),
            })
            .collect()
    };
    crate::models::IntakeCatalogs {
        genders: list(GENDER),
        subjects: list(SUBJECT),
        locations: list(LOCATION),
        payments: list(PAYMENT),
        methods: list(METHOD),
        labs: list(LAB),
        provinces: list(PROVINCES),
    }
}

pub(crate) fn template_catalog_notes() -> impl Iterator<Item = String> {
    use catalogs::*;
    [
        ("Giới tính", GENDER),
        ("Đối tượng", SUBJECT),
        ("Địa điểm khám", LOCATION),
        ("Chi trả", PAYMENT),
        ("Hình thức khám", METHOD),
        ("Tình trạng xét nghiệm", LAB),
        ("Tỉnh/Thành", PROVINCES),
    ]
    .into_iter()
    .flat_map(|(field, options)| {
        options
            .iter()
            .map(move |(id, name)| format!("{field} · {id}: {name}"))
    })
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Notice {
    line: usize,
    message: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RowView {
    line: usize,
    identity: String,
    name: String,
    exam_date: String,
    province: String,
    ward: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Preview {
    total_rows: usize,
    valid_rows: usize,
    error_count: usize,
    rows: Vec<RowView>,
    issues: Vec<Notice>,
    truncated: bool,
}

struct Prepared {
    imported: IntakeImport,
    catalog_errors: BTreeMap<usize, Vec<&'static str>>,
}

fn checks(row: &IntakeRow) -> Vec<&'static str> {
    use catalogs::*;
    [
        (&row.gender, GENDER, "Giới tính không nằm trong danh mục."),
        (
            &row.province,
            PROVINCES,
            "Tỉnh/Thành không nằm trong danh mục Medinet.",
        ),
        (&row.subject, SUBJECT, "Đối tượng không nằm trong danh mục."),
        (
            &row.location,
            LOCATION,
            "Địa điểm khám không nằm trong danh mục.",
        ),
        (&row.payment, PAYMENT, "Chi trả không nằm trong danh mục."),
        (
            &row.exam_method,
            METHOD,
            "Hình thức khám không nằm trong danh mục.",
        ),
        (
            &row.lab_status,
            LAB,
            "Tình trạng xét nghiệm không nằm trong danh mục.",
        ),
    ]
    .into_iter()
    .filter_map(|(value, catalog, message)| resolve(value, catalog).is_none().then_some(message))
    .collect()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AddressCheck {
    pub(crate) verified_rows: usize,
    pub(crate) rejected_rows: usize,
    issues: Vec<Notice>,
}

async fn read_intake(
    api: &dyn crate::medinet::Medinet,
    request: wire::OfflineRequest,
) -> ApiResult<serde_json::Value> {
    use crate::medinet::{RequestKind, RequestSpec};
    if request.mode != wire::DescriptorMode::ReadOnly || request.method != "POST" {
        return Err(ApiError::new("permission"));
    }
    api.request(RequestSpec {
        path: request.path.into(),
        query: request
            .query
            .into_iter()
            .map(|(k, v)| (k.into(), v))
            .collect(),
        body: request.body,
        kind: RequestKind::Read,
    })
    .await
}

#[cfg(any(feature = "desktop", test))]
pub(crate) async fn verify_addresses(
    api: &dyn crate::medinet::Medinet,
    upload: Upload,
) -> ApiResult<AddressCheck> {
    let fail = || {
        ApiError { code: "file", message: "Chưa xác minh được địa chỉ từ danh mục Medinet. Không có hồ sơ nào được gửi để tạo phiếu.".into() }
    };
    let batch = tokio::task::spawn_blocking(move || prepare(&upload))
        .await
        .map_err(|_| fail())??;
    let mut provinces = BTreeMap::<u32, Vec<_>>::new();
    for row in batch.imported.rows {
        if !batch.catalog_errors.contains_key(&row.line)
            && let Some((province, _)) = catalogs::resolve(&row.province, catalogs::PROVINCES)
        {
            provinces
                .entry(province)
                .or_default()
                .push((row.line, row.ward));
        }
    }
    if provinces.is_empty() || provinces.len() > 10 {
        return Err(ApiError {
            code: "invalid-input",
            message: "Cần có dòng hợp lệ và không quá 10 tỉnh mỗi lần đối chiếu địa chỉ.".into(),
        });
    }
    let guid = uuid::Uuid::new_v4();
    let result = async {
        let blank = read_intake(api, wire::blank_request(guid)).await?;
        let context = wire::BlankFormContext::from_response(
            guid,
            std::num::NonZeroU32::new(130).unwrap(),
            &blank,
        )
        .map_err(|_| fail())?;
        let mut checked = AddressCheck {
            verified_rows: 0,
            rejected_rows: 0,
            issues: vec![],
        };
        for (province, rows) in provinces {
            let request = wire::Catalog::Wards
                .request(&context, std::num::NonZeroU32::new(province))
                .map_err(|_| fail())?;
            let response = read_intake(api, request).await?;
            let catalog = ward_entries(&response).ok_or_else(fail)?;
            for (line, value) in rows {
                if ward_matches(&catalog, &value) {
                    checked.verified_rows += 1;
                } else {
                    checked.rejected_rows += 1;
                    if checked.issues.len() < 100 {
                        checked.issues.push(Notice {
                            line,
                            message: "Không tìm được đúng một Xã/Phường thuộc Tỉnh/Thành này."
                                .into(),
                        });
                    }
                }
            }
        }
        checked.issues.sort_by_key(|issue| issue.line);
        Ok(checked)
    };
    tokio::time::timeout(std::time::Duration::from_secs(45), result)
        .await
        .map_err(|_| fail())?
}

pub(crate) async fn verified_ward_label(
    api: &dyn crate::medinet::Medinet,
    province: u32,
    ward: u32,
) -> ApiResult<String> {
    legacy_ward_catalog(api, province)
        .await?
        .remove(&ward)
        .ok_or_else(|| ApiError {
            code: "write-rejected",
            message: "Không xác minh được mã phường/xã thuộc tỉnh/thành của phiếu; chưa ghi."
                .into(),
        })
}

pub(crate) async fn legacy_ward_catalog(
    api: &dyn crate::medinet::Medinet,
    province: u32,
) -> ApiResult<BTreeMap<u32, String>> {
    use std::num::NonZeroU32;
    let province = NonZeroU32::new(province)
        .filter(|id| {
            catalogs::PROVINCES
                .iter()
                .any(|&(known, _)| known == id.get())
        })
        .ok_or_else(|| ApiError::new("invalid-input"))?;
    let fail = || ApiError {
        code: "read-rejected",
        message: "Không tải được danh mục phường/xã của tỉnh/thành này từ Medinet.".into(),
    };
    let guid = uuid::Uuid::new_v4();
    let blank = read_intake(api, wire::blank_request(guid)).await?;
    let context =
        wire::BlankFormContext::from_response(guid, NonZeroU32::new(130).unwrap(), &blank)
            .map_err(|_| fail())?;
    let request = wire::Catalog::Wards
        .request(&context, Some(province))
        .map_err(|_| fail())?;
    let response = read_intake(api, request).await?;
    ward_entries(&response).ok_or_else(fail)
}

pub(crate) async fn resolve_legacy_subject(
    api: &dyn crate::medinet::Medinet,
    label: &str,
) -> ApiResult<u32> {
    let fail = || ApiError {
        code: "read-rejected",
        message: "Không xác minh được đúng một mã cho Đối tượng khám đã chọn; chưa ghi.".into(),
    };
    let guid = uuid::Uuid::new_v4();
    let blank = read_intake(api, wire::blank_request(guid)).await?;
    let context = wire::BlankFormContext::from_response(
        guid,
        std::num::NonZeroU32::new(130).unwrap(),
        &blank,
    )
    .map_err(|_| fail())?;
    let request = wire::Catalog::Population
        .request(&context, None)
        .map_err(|_| fail())?;
    subject_from_catalog(&read_intake(api, request).await?, label)
}

pub(crate) fn subject_from_catalog(response: &serde_json::Value, label: &str) -> ApiResult<u32> {
    let fail = || ApiError {
        code: "read-rejected",
        message: "Không xác minh được đúng một mã cho Đối tượng khám đã chọn; chưa ghi.".into(),
    };
    let list = ward_entries(response).ok_or_else(fail)?;
    // Match a name from a trusted UI catalogue, never reuse its numeric selection key as a wire ID.
    // Case and spacing are ignored; accents and punctuation remain significant.
    let normalized = |s: &str| {
        s.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    };
    let expected = normalized(label);
    let mut matches = list
        .into_iter()
        .filter(|(_, name)| normalized(name) == expected);
    let (id, _) = matches.next().ok_or_else(|| ApiError {
        code: "subject-not-offered",
        message: "Danh mục của biểu mẫu này không có Đối tượng khám đã chọn; giữ nguyên phiếu."
            .into(),
    })?;
    if matches.next().is_some() {
        return Err(fail());
    }
    Ok(id)
}

fn ward_entries(response: &serde_json::Value) -> Option<BTreeMap<u32, String>> {
    let result = &response["result"];
    if response["success"].as_bool() != Some(true)
        || result["isSucceeded"].as_bool() != Some(true)
        || !response["error"].is_null()
        || response["unAuthorizedRequest"].as_bool() != Some(false)
    {
        return None;
    }
    let list = result["data"].as_array()?;
    if list.is_empty() || list.len() > 1000 {
        return None;
    }
    let mut entries = BTreeMap::new();
    for item in list {
        let id = u32::try_from(item["Id"].as_u64()?)
            .ok()
            .filter(|id| *id > 0)?;
        let label = item["Name"].as_str()?.trim();
        if label.is_empty() || label.len() > 200 || entries.insert(id, label.to_owned()).is_some() {
            return None;
        }
    }
    Some(entries)
}

#[cfg(any(feature = "desktop", test))]
fn ward_matches(entries: &BTreeMap<u32, String>, raw: &str) -> bool {
    if let Ok(id) = raw.trim().parse::<u32>() {
        return entries.contains_key(&id);
    }
    let name = catalogs::key(raw);
    entries
        .values()
        .filter(|value| catalogs::key(value) == name)
        .take(2)
        .count()
        == 1
}

/// Result of the one-line trial save. `created` is only reported after the phiếu was
/// read back and matched; every ambiguous outcome stays `unknown` so nobody replays a
/// write on the assumption that it failed.
#[cfg_attr(not(feature = "desktop"), allow(dead_code))]
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TrialSaveReport {
    pub(crate) status: &'static str,
    pub(crate) line: usize,
    pub(crate) form_id: Option<u64>,
    pub(crate) citizen_id: Option<u64>,
    pub(crate) message: String,
}

#[cfg(any(feature = "desktop", test))]
#[cfg_attr(not(feature = "desktop"), allow(dead_code))]
fn trial_error(message: &str) -> ApiError {
    ApiError {
        code: "invalid-input",
        message: message.into(),
    }
}

#[cfg_attr(not(feature = "desktop"), allow(dead_code))]
fn scalar_text(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::String(text) => Some(text.trim().to_string()),
        serde_json::Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

/// Read the phiếu the server claims to have created and confirm it belongs to the same
/// citizen and CCCD. Any missing or conflicting evidence is a failure.
#[cfg(any(feature = "desktop", test))]
#[cfg_attr(not(feature = "desktop"), allow(dead_code))]
async fn confirm_created(
    api: &dyn crate::medinet::Medinet,
    form_id: u64,
    citizen_id: u64,
    cccd: &str,
) -> ApiResult<()> {
    let fail = || ApiError {
        code: "read-rejected",
        message: "Chưa đọc lại xác nhận được phiếu vừa tạo.".into(),
    };
    let id = form_id.to_string();
    let cd = citizen_id.to_string();
    let page = format!(
        "/nav_group/kskdk_thongtinkham/app/main/dynamicform/viewer/KSKDK_TTHC/{id}?cdId={cd}&phieukhamId={id}&MauKham=mauphieudk"
    );
    let query = [
        ("form_id", "1000092"),
        ("record_id", id.as_str()),
        ("SessionSiteId", "130"),
        ("UrlPage", page.as_str()),
        ("ispopup", "false"),
        ("istab", "false"),
    ]
    .into_iter()
    .map(|(key, value)| (key.to_owned(), value.to_owned()))
    .collect();
    let response = api
        .request(RequestSpec {
            path: "/api/services/app/FormViewer/FormViewerDataByRecord".into(),
            query,
            body: serde_json::json!([
                {"Varible": "cdId", "Value": cd.clone()},
                {"Varible": "phieukhamId", "Value": id.clone()},
                {"Varible": "MauKham", "Value": "mauphieudk"},
                {"Varible": "KSKDK_TTHC_guid", "Value": uuid::Uuid::new_v4().to_string()},
                {"Varible": "DataFlowData", "Value": ""},
            ]),
            kind: RequestKind::Read,
        })
        .await?;
    if response["unAuthorizedRequest"].as_bool() == Some(true) {
        return Err(fail());
    }
    let forms = response
        .pointer("/result/data/formData")
        .and_then(serde_json::Value::as_array)
        .filter(|rows| rows.len() == 1)
        .ok_or_else(fail)?;
    let form = forms[0].as_object().ok_or_else(fail)?;
    if form.get("Id").and_then(scalar_text).as_deref() != Some(cd.as_str()) {
        return Err(fail());
    }
    let identities: Vec<String> = ["DinhDanhCaNhan", "KSKDK_DinhDanhCaNhan", "CCCD"]
        .into_iter()
        .filter_map(|key| {
            form.get(key)
                .and_then(scalar_text)
                .filter(|text| !text.is_empty())
        })
        .collect();
    let unique: std::collections::BTreeSet<&str> =
        identities.iter().map(String::as_str).collect();
    if unique.len() != 1 || !unique.contains(cccd) {
        return Err(fail());
    }
    if form
        .get("MauKham")
        .and_then(scalar_text)
        .is_some_and(|value| value != "mauphieudk")
        || form
            .get("phieukhamId")
            .and_then(scalar_text)
            .is_some_and(|value| value != id)
        || form
            .get("cdId")
            .and_then(scalar_text)
            .is_some_and(|value| value != cd)
    {
        return Err(fail());
    }
    Ok(())
}

/// Resolve one draft line into the wire shape and dispatch a single confirmed `SAVE`.
/// Nothing here retries: an ambiguous response is reported as such and left for the
/// operator to reconcile on Medinet.
#[cfg(any(feature = "desktop", test))]
#[cfg_attr(not(feature = "desktop"), allow(dead_code))]
pub(crate) async fn trial_save(
    api: &dyn crate::medinet::Medinet,
    upload: Upload,
    line: usize,
) -> ApiResult<TrialSaveReport> {
    let batch = tokio::task::spawn_blocking(move || prepare(&upload))
        .await
        .map_err(|_| ApiError::new("invalid-response"))??;
    let Some(row) = batch.imported.rows.iter().find(|row| row.line == line) else {
        return Err(trial_error(
            "Không tìm thấy dòng này trong tệp; hãy chọn lại dòng để gửi thử.",
        ));
    };
    if batch.catalog_errors.contains_key(&line) {
        return Err(trial_error(
            "Dòng này chưa khớp danh mục; chưa gửi thử. Hãy sửa các lỗi được liệt kê trước.",
        ));
    }
    trial_save_row(api, row.clone(), line).await
}

/// Single-row trial save from a manually typed form. It uses the same validation
/// as a spreadsheet row, then the same confirmed `SAVE` and read-back.
#[cfg(any(feature = "desktop", test))]
#[cfg_attr(not(feature = "desktop"), allow(dead_code))]
pub(crate) async fn trial_save_manual(
    api: &dyn crate::medinet::Medinet,
    input: import::ManualRow,
) -> ApiResult<TrialSaveReport> {
    let row = tokio::task::spawn_blocking(move || import::manual_row(input))
        .await
        .map_err(|_| ApiError::new("invalid-response"))?;
    let row = match row {
        Ok(row) => row,
        Err(messages) => {
            return Err(ApiError {
                code: "invalid-input",
                message: messages.join(" "),
            });
        }
    };
    let catalog_errors = checks(&row);
    if !catalog_errors.is_empty() {
        return Err(ApiError {
            code: "invalid-input",
            message: catalog_errors.join(" "),
        });
    }
    trial_save_row(api, row, 1).await
}

#[cfg(any(feature = "desktop", test))]
#[cfg_attr(not(feature = "desktop"), allow(dead_code))]
async fn trial_save_row(
    api: &dyn crate::medinet::Medinet,
    row: IntakeRow,
    line: usize,
) -> ApiResult<TrialSaveReport> {
    let birth = NaiveDate::parse_from_str(&row.birth_date, "%Y-%m-%d")
        .map_err(|_| trial_error("Ngày sinh của dòng này không đọc được."))?;
    let exam = NaiveDate::parse_from_str(&row.exam_date, "%Y-%m-%d")
        .map_err(|_| trial_error("Ngày khám của dòng này không đọc được."))?;
    let age =
        exam.year() - birth.year() - i32::from((exam.month(), exam.day()) < (birth.month(), birth.day()));
    if !(6..=59).contains(&age) {
        return Err(trial_error(
            "Người này ngoài độ tuổi của mẫu phiếu mauphieudk (6–59 tuổi); chưa gửi thử.",
        ));
    }
    let choice = |catalog: catalogs::Catalog, raw: &str| -> Option<wire::Choice> {
        catalogs::resolve(raw, catalog).and_then(|(id, label)| {
            std::num::NonZeroU32::new(id).map(|id| wire::Choice {
                id,
                label: label.into(),
            })
        })
    };
    let gender = choice(catalogs::GENDER, &row.gender)
        .ok_or_else(|| trial_error("Giới tính của dòng này không xác định được."))?;
    let location = choice(catalogs::LOCATION, &row.location)
        .ok_or_else(|| trial_error("Địa điểm khám của dòng này không xác định được."))?;
    let payer = choice(catalogs::PAYMENT, &row.payment)
        .ok_or_else(|| trial_error("Hình thức chi trả của dòng này không xác định được."))?;
    let method = choice(catalogs::METHOD, &row.exam_method)
        .ok_or_else(|| trial_error("Hình thức khám của dòng này không xác định được."))?;
    let testing = choice(catalogs::LAB, &row.lab_status)
        .ok_or_else(|| trial_error("Tình trạng xét nghiệm của dòng này không xác định được."))?;
    let province = choice(catalogs::PROVINCES, &row.province)
        .ok_or_else(|| trial_error("Tỉnh/thành của dòng này không xác định được."))?;
    let (_, subject_label) = catalogs::resolve(&row.subject, catalogs::SUBJECT)
        .ok_or_else(|| trial_error("Đối tượng khám của dòng này không xác định được."))?;
    let subject_id = resolve_legacy_subject(api, subject_label).await?;
    let population = wire::Choice {
        id: std::num::NonZeroU32::new(subject_id)
            .ok_or_else(|| trial_error("Mã Đối tượng khám từ Medinet không hợp lệ."))?,
        label: subject_label.into(),
    };
    let wards = legacy_ward_catalog(api, province.id.get()).await?;
    let ward = {
        let raw = row.ward.trim();
        let found: Option<(u32, String)> = if let Ok(id) = raw.parse::<u32>() {
            wards.get(&id).map(|label| (id, label.clone()))
        } else {
            let name = catalogs::key(raw);
            let hits: Vec<(&u32, &String)> = wards
                .iter()
                .filter(|(_, label)| catalogs::key(label) == name)
                .collect();
            if hits.len() == 1 {
                Some((*hits[0].0, hits[0].1.clone()))
            } else {
                None
            }
        };
        found
            .and_then(|(id, label)| {
                std::num::NonZeroU32::new(id).map(|id| wire::Choice { id, label })
            })
            .ok_or_else(|| {
                trial_error(
                    "Không xác minh được đúng một xã/phường thuộc tỉnh/thành của dòng này; chưa gửi thử.",
                )
            })?
    };
    // A citizen without any existing `mauphieudk` record is allowed: the server
    // assigns the citizen id on creation, and the read-back below confirms it.
    let existing = intake_existing(api, &row.cccd).await?;
    let (citizen, keys): (Option<std::num::NonZeroU64>, Vec<CreationKey>) = match existing {
        Some((citizen_id, keys)) => {
            let Some(citizen) = std::num::NonZeroU64::new(citizen_id) else {
                return Err(trial_error("Mã hồ sơ công dân từ Medinet không hợp lệ."));
            };
            if let Some(key) = CreationKey::new(citizen_id, exam, "mauphieudk")
                && check_duplicate(&key, Some(&keys)) == DuplicateCheck::Duplicate
            {
                return Ok(TrialSaveReport {
                    status: "duplicate",
                    line,
                    form_id: None,
                    citizen_id: Some(citizen_id),
                    message: "Medinet đã có phiếu mauphieudk của CCCD này trong ngày khám của dòng này; không gửi lại.".into(),
                });
            }
            (Some(citizen), keys)
        }
        None => (None, Vec::new()),
    };
    let citizen_id = citizen.map(|id| id.get());
    let guid = uuid::Uuid::new_v4();
    let blank = read_intake(api, wire::blank_request(guid)).await?;
    let context = wire::BlankFormContext::from_response(
        guid,
        std::num::NonZeroU32::new(130).unwrap(),
        &blank,
    )
    .map_err(|_| {
        trial_error("Không đọc được biểu mẫu trống của phiếu từ Medinet; chưa gửi thử.")
    })?;
    let fields = wire::IntakeFields {
        civil_id: row.cccd.clone(),
        full_name: row.full_name.clone(),
        birth_date: birth,
        exam_at: exam
            .and_time(chrono::Local::now().naive_local().time()),
        gender,
        population,
        exam_location: location,
        payer,
        exam_method: method,
        testing,
        phone: row.phone.clone(),
        address: row.address.clone(),
        province,
        ward,
        optional: Default::default(),
    };
    let plan = match wire::CreatePlan::build(context, fields, citizen, Some(&keys)) {
        Ok(plan) => plan,
        Err(wire::WireError::Duplicate) => {
            return Ok(TrialSaveReport {
                status: "duplicate",
                line,
                form_id: None,
                citizen_id,
                message: "Medinet đã có phiếu mauphieudk của CCCD này trong ngày khám của dòng này; không gửi lại.".into(),
            });
        }
        Err(_) => {
            return Err(trial_error(
                "Dữ liệu dòng này chưa hợp lệ để gửi thử (trường hoặc tra cứu chưa xác minh được).",
            ));
        }
    };
    let request = plan.request();
    let response = api
        .request(RequestSpec {
            path: request.path.into(),
            query: request
                .query
                .iter()
                .map(|(key, value)| ((*key).to_owned(), value.clone()))
                .collect(),
            body: request.body.clone(),
            kind: RequestKind::Write,
        })
        .await?;
    match plan.inspect_response(&response) {
        CreateResponse::Candidate {
            form_id,
            citizen_id: confirmed,
        } => {
            let result = if confirm_created(api, form_id, confirmed, &row.cccd).await.is_ok() {
                TrialSaveReport {
                    status: "created",
                    line,
                    form_id: Some(form_id),
                    citizen_id: Some(confirmed),
                    message: format!(
                        "Đã tạo phiếu mã {form_id} trên Medinet và đọc lại xác nhận đúng CCCD. Hãy kiểm tra phiếu {form_id} trước khi gửi hàng loạt."
                    ),
                }
            } else {
                TrialSaveReport {
                    status: "unknown",
                    line,
                    form_id: Some(form_id),
                    citizen_id: Some(confirmed),
                    message: format!(
                        "Medinet trả về mã phiếu {form_id} nhưng chưa đọc lại xác nhận được phiếu này. Hãy mở phiếu {form_id} trên Medinet để đối chiếu thủ công trước khi gửi tiếp."
                    ),
                }
            };
            Ok(result)
        }
        CreateResponse::InvalidPhone => {
            Ok(TrialSaveReport {
                status: "rejected",
                line,
                form_id: None,
                citizen_id,
                message: "Medinet từ chối tạo phiếu: số điện thoại không hợp lệ. Chưa có phiếu nào được tạo cho dòng này.".into(),
            })
        }
        CreateResponse::Unknown => {
            Ok(TrialSaveReport {
                status: "unknown",
                line,
                form_id: None,
                citizen_id,
                message: "Phản hồi của Medinet không xác định được kết quả tạo phiếu. Hãy đối chiếu trên Medinet bằng CCCD của dòng này trước khi gửi tiếp.".into(),
            })
        }
    }
}

fn prepare(upload: &Upload) -> ApiResult<Prepared> {
    let imported = import::inspect(upload)?;
    let catalog_errors = imported
        .rows
        .iter()
        .filter_map(|row| {
            let messages = checks(row);
            (!messages.is_empty()).then_some((row.line, messages))
        })
        .collect();
    Ok(Prepared {
        imported,
        catalog_errors,
    })
}

fn date_display(iso: &str) -> String {
    chrono::NaiveDate::parse_from_str(iso, "%Y-%m-%d")
        .map_or_else(|_| iso.into(), |date| date.format("%d/%m/%Y").to_string())
}

pub(crate) fn preview(upload: &Upload) -> ApiResult<Preview> {
    let batch = prepare(upload)?;
    let error_count =
        batch.imported.error_count + batch.catalog_errors.values().map(Vec::len).sum::<usize>();
    let valid: Vec<_> = batch
        .imported
        .rows
        .iter()
        .filter(|row| !batch.catalog_errors.contains_key(&row.line))
        .collect();
    let mut issues: Vec<_> = batch
        .imported
        .issues
        .into_iter()
        .map(|issue| Notice {
            line: issue.line,
            message: issue.message,
        })
        .collect();
    issues.extend(batch.catalog_errors.iter().flat_map(|(&line, messages)| {
        messages.iter().map(move |&message| Notice {
            line,
            message: message.into(),
        })
    }));
    issues.sort_by_key(|issue| issue.line);
    let truncated = valid.len() > 100 || issues.len() > 200 || error_count > issues.len();
    issues.truncate(200);
    Ok(Preview {
        total_rows: batch.imported.total_rows,
        valid_rows: valid.len(),
        error_count,
        truncated,
        issues,
        rows: valid
            .into_iter()
            .take(100)
            .map(|row| RowView {
                line: row.line,
                identity: row.cccd.clone(),
                name: row.full_name.clone(),
                exam_date: date_display(&row.exam_date),
                province: catalogs::resolve(&row.province, catalogs::PROVINCES)
                    .map_or_else(|| row.province.clone(), |(_, label)| label.into()),
                ward: row.ward.clone(),
            })
            .collect(),
    })
}

#[cfg(any(feature = "desktop", test))]
pub(crate) fn export(
    upload: &Upload,
    format: crate::export::Format,
) -> ApiResult<(Vec<u8>, usize)> {
    let batch = prepare(upload)?;
    let mut headers = vec!["Dòng nguồn"];
    headers.extend(HEADERS);
    headers.extend(["Kết quả kiểm tra", "Ghi chú"]);
    let mut rows = BTreeMap::<usize, Vec<String>>::new();
    for row in batch.imported.rows {
        let catalog_errors = batch.catalog_errors.get(&row.line);
        rows.insert(
            row.line,
            vec![
                row.line.to_string(),
                row.cccd,
                row.full_name,
                date_display(&row.birth_date),
                row.gender,
                row.phone,
                row.address,
                row.province,
                row.ward,
                date_display(&row.exam_date),
                row.subject,
                row.location,
                row.payment,
                row.exam_method,
                row.lab_status,
                if catalog_errors.is_some() {
                    "Lỗi danh mục".into()
                } else {
                    "Hợp lệ cục bộ; chưa tạo phiếu".into()
                },
                catalog_errors.map_or_else(
                    || "Chưa xác minh xã/phường và trùng phiếu trên Medinet.".into(),
                    |items| items.join(" "),
                ),
            ],
        );
    }
    for issue in batch.imported.issues {
        let line = rows.entry(issue.line).or_insert_with(|| {
            let mut cells = vec![String::new(); headers.len()];
            cells[0] = issue.line.to_string();
            cells
        });
        line[headers.len() - 2] = "Lỗi dữ liệu".into();
        if !line[headers.len() - 1].is_empty() {
            line[headers.len() - 1].push(' ');
        }
        line[headers.len() - 1].push_str(&issue.message);
    }
    let rows: Vec<_> = rows.into_values().collect();
    if rows.is_empty() {
        return Err(ApiError::new("invalid-input"));
    }
    let row_count = rows.len();
    crate::export::encode_tabular(
        "Medinet — Kiểm tra bản nháp tạo phiếu",
        "Chưa ghi dữ liệu lên Medinet",
        &headers,
        &rows,
        format,
    )
    .map(|bytes| (bytes, row_count))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::medinet::{Medinet, RequestKind, RequestSpec};
    use async_trait::async_trait;
    use calamine::{Reader, Xlsx};
    use serde_json::{Value, json};

    fn upload() -> Upload {
        Upload { name: "ban-nhap.csv".into(), bytes: format!("{}\n000000000123,TÊN GIẢ,01/01/2000,262,0000000000,ĐỊA CHỈ GIẢ,5,351,12/12/2026,1,4052,4041,5133,5350\n", HEADERS.join(",")).into_bytes() }
    }

    #[test]
    fn excel_template_and_local_reports_share_the_input_schema() {
        let bytes = crate::templates::workbook(crate::templates::TemplateKind::Create).unwrap();
        let mut workbook = Xlsx::new(std::io::Cursor::new(bytes)).unwrap();
        assert_eq!(
            workbook.worksheet_range_at(0).unwrap().unwrap().get_size(),
            (1, HEADERS.len())
        );
        assert!(
            workbook
                .worksheet_range("Hướng dẫn")
                .unwrap()
                .rows()
                .flatten()
                .any(|value| value.to_string().contains("5352: Từ chối xét nghiệm"))
        );
        let preview = preview(&upload()).unwrap();
        assert_eq!(preview.valid_rows, 1);
        let csv = export(&upload(), crate::export::Format::Csv).unwrap().0;
        let text = String::from_utf8(csv).unwrap();
        assert!(text.contains("000000000123"));
        assert!(text.contains("chưa tạo phiếu"));
        let xlsx = export(&upload(), crate::export::Format::Xlsx).unwrap().0;
        let mut workbook = Xlsx::new(std::io::Cursor::new(xlsx)).unwrap();
        assert_eq!(
            workbook
                .worksheet_range_at(0)
                .unwrap()
                .unwrap()
                .get((3, 1))
                .unwrap()
                .to_string(),
            "000000000123"
        );
    }

    struct WardFixture;
    #[async_trait]
    impl Medinet for WardFixture {
        async fn request(&self, spec: RequestSpec) -> ApiResult<Value> {
            assert_eq!(spec.kind, RequestKind::Read);
            let body = spec.body.to_string();
            for value in ["000000000123", "0000000000", "ĐỊA CHỈ GIẢ", "TÊN GIẢ"] {
                assert!(!body.contains(value));
            }
            if spec.path.ends_with("/FormViewerData") {
                assert_eq!(spec.query["form_id"], "1000092");
                return Ok(
                    json!({"success":true,"unAuthorizedRequest":false,"error":null,"result":{"isSucceeded":true,"data":{
                        "id":1000092,"code":"KSKDK_TTHC","datasourceId":97,"storeSetData":"KSKDK_TTHC_Set","formData":[{"Id":null}]
                    }}}),
                );
            }
            assert_eq!(spec.query["serviceId"], "1000058");
            assert_eq!(
                spec.body[2],
                json!({"varible":"DiaChiHienTai_Tinh","value":5})
            );
            Ok(
                json!({"success":true,"error":null,"unAuthorizedRequest":false,"result":{"isSucceeded":true,"data":[{"Id":351,"Name":"Xã thử nghiệm"}]}}),
            )
        }
    }

    #[tokio::test]
    async fn admin_catalog_returns_labels_and_rejects_unknown_parents() {
        let entries = legacy_ward_catalog(&WardFixture, 5).await.unwrap();
        assert_eq!(entries.get(&351).map(String::as_str), Some("Xã thử nghiệm"));
        assert_eq!(
            legacy_ward_catalog(&WardFixture, 0).await.unwrap_err().code,
            "invalid-input"
        );
        assert_eq!(
            verified_ward_label(&WardFixture, 5, 9999)
                .await
                .unwrap_err()
                .code,
            "write-rejected"
        );
    }

    #[tokio::test]
    async fn address_check_sends_only_read_only_catalog_information() {
        let report = verify_addresses(&WardFixture, upload()).await.unwrap();
        assert_eq!(report.verified_rows, 1);
        assert_eq!(report.rejected_rows, 0);
        let entries = BTreeMap::from([(1, "xa thu".into()), (2, "xa thu".into())]);
        assert!(!ward_matches(&entries, "Xã thử"));
        assert!(ward_matches(&entries, "2"));
    }

    /// Single-row trial save for a citizen who has no `mauphieudk` record yet: the
    /// lookup finds nothing, the server assigns the citizen id, and read-back confirms.
    struct NewCitizenFixture {
        writes: std::sync::Mutex<Vec<RequestSpec>>,
        confirm: std::sync::Mutex<bool>,
    }

    #[async_trait]
    impl Medinet for NewCitizenFixture {
        async fn request(&self, spec: RequestSpec) -> ApiResult<Value> {
            if spec.path == "/api/services/app/DRViewer/PostDataWithDataOutput" {
                // The report search for existing mauphieudk records: none found.
                return Ok(json!({"success":true,"result":{"isSucceeded":true,"data":[]}}));
            }
            if spec.path.ends_with("/FormViewerData") {
                return Ok(json!({"success":true,"unAuthorizedRequest":false,"error":null,"result":{"isSucceeded":true,"data":{
                    "id":1000092,"code":"KSKDK_TTHC","datasourceId":97,"storeSetData":"KSKDK_TTHC_Set",
                    "formData":[{"Id":null,"DinhDanhCaNhan":null,"MauKham":"mauphieudk"}]
                }}}));
            }
            if spec.path.ends_with("/HF_ExecuteServiceWithParam") {
                let service = spec.query["serviceId"].as_str();
                if service == "1001360" {
                    return Ok(json!({"success":true,"unAuthorizedRequest":false,"error":null,"result":{"isSucceeded":true,"data":[{"Id":7,"Name":"Người lao động phi chính thức"}]}}));
                }
                assert_eq!(service, "1000058");
                assert_eq!(spec.body[2], json!({"varible":"DiaChiHienTai_Tinh","value":5}));
                return Ok(json!({"success":true,"unAuthorizedRequest":false,"error":null,"result":{"isSucceeded":true,"data":[{"Id":351,"Name":"Xã thử nghiệm"}]}}));
            }
            if spec.path.ends_with("/FormViewerDataByRecord") {
                if !*self.confirm.lock().unwrap() {
                    return Ok(json!({"success":true,"unAuthorizedRequest":false,"error":null,"result":{"isSucceeded":true,"data":{"formData":[{"Id":202,"DinhDanhCaNhan":"000000000123"}]}}}));
                }
                return Ok(json!({"success":true,"unAuthorizedRequest":false,"error":null,"result":{"isSucceeded":true,"data":{"formData":[{"Id":202,"DinhDanhCaNhan":"000000000123","MauKham":"mauphieudk","phieukhamId":"404","cdId":"202"}]}}}));
            }
            if spec.path.ends_with("/ActionWithParamIdAndReturnOutput") {
                self.writes.lock().unwrap().push(spec);
                return Ok(json!({"success":true,"error":null,"unAuthorizedRequest":false,"result":{
                    "isSucceeded":true,"data":[{"Id":404}],"code":"SUCCESS",
                    "value":"/nav_group/kskdk_thongtinkham/app/main/dynamicform/viewer/KSKDK_TTHC/404",
                    "listParam":"[{\"cdId\":202,\"phieukhamId\":404,\"MauKham\":\"mauphieudk\"}]"
                }}));
            }
            panic!("unexpected endpoint {}", spec.path);
        }
    }

    #[tokio::test]
    async fn trial_save_allows_a_new_citizen_and_confirms_the_created_record() {
        let fixture = NewCitizenFixture {
            writes: std::sync::Mutex::new(Vec::new()),
            confirm: std::sync::Mutex::new(false),
        };
        let report = trial_save_manual(&fixture, import::ManualRow {
            cccd: "000000000123".into(),
            full_name: "Tên Giả".into(),
            birth_date: "01/01/2000".into(),
            gender: "262".into(),
            phone: "0000000000".into(),
            address: "Địa chỉ giả".into(),
            province: "5".into(),
            ward: "351".into(),
            exam_date: "12/12/2026".into(),
            subject: "3".into(),
            location: "4052".into(),
            payment: "4041".into(),
            exam_method: "5133".into(),
            lab_status: "5350".into(),
        })
        .await
        .unwrap();
        assert_eq!(report.status, "created");
        assert_eq!(report.form_id, Some(404));
        assert_eq!(report.citizen_id, Some(202));
        assert_eq!(fixture.writes.lock().unwrap().len(), 1, "only one SAVE");
        let save = &fixture.writes.lock().unwrap()[0];
        assert_eq!(save.query["Id"], "0");
        assert_eq!(save.query["StoreName"], "KSKDK_TTHC_Set");
        assert_eq!(save.query["labelactionId"], "1001278");
    }
}
