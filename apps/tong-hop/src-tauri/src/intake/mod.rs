//! Preparation only: no Medinet write operation is exposed from this module.
#![cfg_attr(not(any(feature = "desktop", test)), allow(dead_code))]
pub(crate) mod catalogs;
mod import;
pub mod wire;

use crate::domain::Upload;
use crate::medinet::ApiError;
use crate::medinet::ApiResult;
use import::{IntakeImport, IntakeRow};
use serde::Serialize;
use std::collections::BTreeMap;

pub(crate) use import::HEADERS;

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
pub(crate) fn export(upload: &Upload, format: crate::export::Format) -> ApiResult<Vec<u8>> {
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
    crate::export::encode_tabular(
        "Medinet — Kiểm tra bản nháp tạo phiếu",
        "Chưa ghi dữ liệu lên Medinet",
        &headers,
        &rows,
        format,
    )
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
        let csv = export(&upload(), crate::export::Format::Csv).unwrap();
        let text = String::from_utf8(csv).unwrap();
        assert!(text.contains("000000000123"));
        assert!(text.contains("chưa tạo phiếu"));
        let xlsx = export(&upload(), crate::export::Format::Xlsx).unwrap();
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
}
