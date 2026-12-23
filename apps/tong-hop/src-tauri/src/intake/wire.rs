//! Pure wire descriptions for the provisional `mauphieudk` intake flow.
//!
//! These values have no client, authorization, dispatch, or success-confirmation method.
//! `SAVE` with Id=0 was observed rejecting invalid input; a true create response and
//! independent read-back still need verification before any production dispatch.
//! The single-row trial save (`intake::trial_save`) is the only caller allowed to
//! dispatch this provisional write, and it confirms the result by reading it back.

use std::num::{NonZeroU32, NonZeroU64};

use chrono::{NaiveDate, NaiveDateTime};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::domain::create_contract::{
    CreateResponse, CreationKey, DuplicateCheck, check_duplicate, inspect_response,
};

const SAMPLE: &str = "mauphieudk";
const CREATE_PATH: &str = "/api/services/app/DRViewerUtility/ActionWithParamIdAndReturnOutput";
const CATALOG_PATH: &str = "/api/services/app/DRReportService/HF_ExecuteServiceWithParam";
const BLANK_PATH: &str = "/api/services/app/FormViewer/FormViewerData";
const BLANK_PAGE: &str =
    "/nav_group/kskdk_thongtinkham/app/main/dynamicform/viewer/KSKDK_TTHC?MauKham=mauphieudk";
const GUID_FIELD: &str = "KSKDK_TTHC_guid";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WireError {
    NotBlankForm,
    InvalidGuid,
    InvalidField(&'static str),
    Duplicate,
    DuplicateLookupUnverified,
    InvalidCatalogParent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DescriptorMode {
    ReadOnly,
    ProvisionalWrite,
}

// Deliberately no Debug or serialization on the full descriptor: its body can carry PHI.
pub struct OfflineRequest {
    pub method: &'static str,
    pub path: &'static str,
    pub query: Vec<(&'static str, String)>,
    pub body: Value,
    pub mode: DescriptorMode,
}

/// Fixed read-only request for the observed site context. The caller generates the fresh
/// GUID and passes that same GUID and site to `BlankFormContext::from_response`.
pub fn blank_request(guid: Uuid) -> OfflineRequest {
    OfflineRequest {
        method: "POST",
        path: BLANK_PATH,
        query: [
            ("form_id", "1000092"),
            ("SessionSiteId", "130"),
            ("UrlPage", BLANK_PAGE),
            ("ispopup", "false"),
            ("istab", "false"),
        ]
        .map(|(key, value)| (key, value.to_owned()))
        .into(),
        body: json!([
            field("MauKham", SAMPLE),
            field(GUID_FIELD, guid.to_string()),
            field("formdata_parent", "null"),
            field("DataFlowData", ""),
        ]),
        mode: DescriptorMode::ReadOnly,
    }
}

pub struct BlankFormContext {
    guid: Uuid,
    session_site_id: NonZeroU32,
}

impl BlankFormContext {
    /// `guid` and `session_site_id` must come from the same authorized blank-form read.
    /// This pure parser verifies the returned shape; it cannot attest to provenance or freshness.
    pub fn from_response(
        guid: Uuid,
        session_site_id: NonZeroU32,
        response: &Value,
    ) -> Result<Self, WireError> {
        if guid.get_version_num() != 4 || guid.get_variant() != uuid::Variant::RFC4122 {
            return Err(WireError::InvalidGuid);
        }
        let result = &response["result"];
        let data = &result["data"];
        if response["success"].as_bool() != Some(true)
            || response["unAuthorizedRequest"].as_bool() != Some(false)
            || !response["error"].is_null()
            || result["isSucceeded"].as_bool() != Some(true)
            || data["id"].as_u64() != Some(1000092)
            || data["code"].as_str() != Some("KSKDK_TTHC")
            || data["datasourceId"].as_u64() != Some(97)
            || data["storeSetData"].as_str() != Some("KSKDK_TTHC_Set")
        {
            return Err(WireError::NotBlankForm);
        }
        let Some([row]) = data["formData"].as_array().map(Vec::as_slice) else {
            return Err(WireError::NotBlankForm);
        };
        if row.get("Id") != Some(&Value::Null)
            || [
                "cdId",
                "phieukhamId",
                "recordid",
                "record_id",
                "DinhDanhCaNhan",
            ]
            .into_iter()
            .any(|key| row.get(key).is_some_and(|v| !v.is_null()))
            || row
                .get("MauKham")
                .is_some_and(|v| v.as_str() != Some(SAMPLE))
            || row.get(GUID_FIELD).is_some_and(|v| {
                v.as_str().and_then(|value| Uuid::parse_str(value).ok()) != Some(guid)
            })
        {
            return Err(WireError::NotBlankForm);
        }
        Ok(Self {
            guid,
            session_site_id,
        })
    }
}

pub struct Choice {
    pub id: NonZeroU32,
    pub label: String,
}

/// Optional values default to null or, for unobserved optional selectors, are omitted.
/// `province_display` is separate because the web capture can send a representation
/// different from the catalog label. Do not invent a placeholder for a real address.
#[derive(Default)]
pub struct OptionalFields {
    pub province_display: Option<String>,
    pub insurance_number: Option<String>,
    pub other_payment_source: Option<String>,
    pub workplace: Option<NonZeroU32>,
    pub occupation: Option<String>,
    pub occupation_id: Option<NonZeroU32>,
    pub issued_at: Option<String>,
    pub issued_on: Option<NaiveDate>,
    pub unaccented_name: Option<String>,
}

/// For the observed domestic CCCD form only. Dropdown values should be backed by the
/// authorized catalogs; the caller also verifies that the ward belongs to the province.
pub struct IntakeFields {
    pub civil_id: String,
    pub full_name: String,
    pub birth_date: NaiveDate,
    pub exam_at: NaiveDateTime,
    pub gender: Choice,
    pub population: Choice,
    pub exam_location: Choice,
    pub payer: Choice,
    pub exam_method: Choice,
    pub testing: Choice,
    pub phone: String,
    pub address: String,
    pub province: Choice,
    pub ward: Choice,
    pub optional: OptionalFields,
}

pub struct CreatePlan {
    request: OfflineRequest,
    verified_citizen_id: Option<NonZeroU64>,
}

impl CreatePlan {
    /// `existing` must be an authoritative and complete lookup for the same verified
    /// citizen, calendar date in Vietnam and exam sample. `None` never means clear.
    /// `verified_citizen_id` is `None` only when that lookup authoritatively found no
    /// existing record, in which case the server assigns the citizen id on creation
    /// and the caller confirms it by read-back. Passing this gate is not an atomic
    /// server-side uniqueness guarantee.
    pub fn build(
        blank: BlankFormContext,
        fields: IntakeFields,
        verified_citizen_id: Option<NonZeroU64>,
        existing: Option<&[CreationKey]>,
    ) -> Result<Self, WireError> {
        validate_fields(&fields)?;
        match (verified_citizen_id, existing) {
            (Some(citizen), Some(keys)) => {
                let key = CreationKey::new(citizen.get(), fields.exam_at.date(), SAMPLE)
                    .ok_or(WireError::DuplicateLookupUnverified)?;
                match check_duplicate(&key, Some(keys)) {
                    DuplicateCheck::Duplicate => return Err(WireError::Duplicate),
                    DuplicateCheck::Unverified => return Err(WireError::DuplicateLookupUnverified),
                    DuplicateCheck::NoMatchingKey => {}
                }
            }
            (None, Some(keys)) if keys.is_empty() => {}
            _ => return Err(WireError::DuplicateLookupUnverified),
        }
        Ok(Self {
            request: OfflineRequest {
                method: "POST",
                path: CREATE_PATH,
                query: [
                    ("Id", "0"),
                    ("StoreName", "KSKDK_TTHC_Set"),
                    ("dataSrcId", "97"),
                    ("labelactionId", "1001278"),
                ]
                .map(|(key, value)| (key, value.to_owned()))
                .into(),
                body: save_body(blank, fields),
                mode: DescriptorMode::ProvisionalWrite,
            },
            verified_citizen_id,
        })
    }

    pub fn request(&self) -> &OfflineRequest {
        &self.request
    }

    /// A matching fixture produces a Candidate, never success. Validate the target and
    /// perform a separate authoritative read-back before considering actual creation confirmed.
    pub fn inspect_response(&self, response: &Value) -> CreateResponse {
        if response["unAuthorizedRequest"].as_bool() != Some(false) {
            return CreateResponse::Unknown;
        }
        match inspect_response(response, SAMPLE) {
            CreateResponse::Candidate { citizen_id, .. }
                if self
                    .verified_citizen_id
                    .is_some_and(|expected| citizen_id != expected.get()) =>
            {
                CreateResponse::Unknown
            }
            outcome => outcome,
        }
    }
}

fn printable(value: &str, max: usize) -> bool {
    !value.trim().is_empty() && value.len() <= max && !value.chars().any(char::is_control)
}

fn digits(value: &str, len: usize) -> bool {
    value.len() == len && value.bytes().all(|b| b.is_ascii_digit())
}

fn validate_fields(f: &IntakeFields) -> Result<(), WireError> {
    if !digits(&f.civil_id, 12) {
        return Err(WireError::InvalidField("DinhDanhCaNhan"));
    }
    // Only validate the observed text shape here; backend mobile rules are not inferred.
    if !digits(&f.phone, 10) {
        return Err(WireError::InvalidField("SDT"));
    }
    if f.birth_date > f.exam_at.date() {
        return Err(WireError::InvalidField("NgaySinh"));
    }
    for (key, value, max) in [
        ("HoTen", &f.full_name, 256),
        ("DiaChiHienTai", &f.address, 512),
    ] {
        if !printable(value, max) {
            return Err(WireError::InvalidField(key));
        }
    }
    for (key, choice) in [
        ("GioiTinh", &f.gender),
        ("DoiTuong_M13", &f.population),
        ("DoiTuongKham", &f.exam_location),
        ("HinhThucChiTraKhamSK", &f.payer),
        ("HinhThucChiTraKhamSK_ChiTiet", &f.exam_method),
        ("TinhTrangThucHienXetNghiem", &f.testing),
        ("DiaChiHienTai_Tinh", &f.province),
        ("DiaChiHienTai_XaPhuong", &f.ward),
    ] {
        if !printable(&choice.label, 512) {
            return Err(WireError::InvalidField(key));
        }
    }
    for (key, value) in [
        (
            "DiaChiHienTai_Tinh_Display",
            f.optional.province_display.as_deref(),
        ),
        ("BHYT", f.optional.insurance_number.as_deref()),
        (
            "NguonKhac_GhiRo",
            f.optional.other_payment_source.as_deref(),
        ),
        ("NgheNghiep", f.optional.occupation.as_deref()),
        ("NoiCap", f.optional.issued_at.as_deref()),
        ("HoTenKhongDau", f.optional.unaccented_name.as_deref()),
    ] {
        if value.is_some_and(|value| !printable(value, 512)) {
            return Err(WireError::InvalidField(key));
        }
    }
    Ok(())
}

fn field(key: &'static str, value: impl Into<Value>) -> Value {
    json!({"Varible": key, "Value": value.into()})
}

fn day_as_timestamp(date: NaiveDate) -> String {
    date.format("%Y-%m-%dT00:00:00").to_string()
}

fn optional_number(value: Option<NonZeroU32>) -> Value {
    json!(value.map(|id| id.to_string()))
}

fn save_body(blank: BlankFormContext, f: IntakeFields) -> Value {
    let o = f.optional;
    let mut body = vec![
        field(GUID_FIELD, blank.guid.to_string()),
        field("MauKham", SAMPLE),
        field("AttachmentFile", r#"{"upload":"","deleted":""}"#),
        field("HinhThucChiTraKhamSK_ChiTiet-Display", f.exam_method.label),
        field("HinhThucChiTraKhamSK_ChiTiet", f.exam_method.id.to_string()),
        field("HinhThucChiTraKhamSK", f.payer.id.to_string()),
        field("DiaChiHienTai_XaPhuong_Display", f.ward.label),
        field("GioiTinh-Display", f.gender.label),
        field("Scan2IDDatafield", Value::Null),
        field("DinhDanhCaNhan_2IDData", Value::Null),
        field("DoiTuongKham_Display", f.exam_location.label),
        field("DoiTuongKham", f.exam_location.id.to_string()),
        field("HinhThucChiTraKhamSK_Display", f.payer.label),
        field("TinhTrangThucHienXetNghiem-Display", f.testing.label),
    ];
    if let Some(display) = o.province_display {
        body.push(field("DiaChiHienTai_Tinh_Display", display));
    }
    body.extend([
        field("DiaChiHienTai_Tinh", f.province.id.to_string()),
        field("BHYT", json!(o.insurance_number)),
        field("DoiTuong_M13", f.population.id.to_string()),
        field("CoCCCD", "264"),
        field(
            "NgayKham",
            f.exam_at.format("%Y-%m-%dT%H:%M:%S%.f").to_string(),
        ),
        field("IsNguoiNuocNgoai", "0"),
        field("__label_action_code", "CREATE_PHIEU,SAVE,BACK"),
        field("TinhTrangThucHienXetNghiem", f.testing.id.to_string()),
        field("NguonKhac_GhiRo", json!(o.other_payment_source)),
        field("NoiCongTac", optional_number(o.workplace)),
        field("DiaChiHienTai_XaPhuong", f.ward.id.to_string()),
        field("DiaChiHienTai", f.address),
        field("SDT", f.phone),
        field("NgheNghiep", json!(o.occupation)),
        field("NgheNghiepId", optional_number(o.occupation_id)),
        field("NoiCap", json!(o.issued_at)),
        field("NgayCap", json!(o.issued_on.map(day_as_timestamp))),
        field("DinhDanhCaNhan", f.civil_id),
        field("GioiTinh", f.gender.id.to_string()),
        field("NgaySinh", day_as_timestamp(f.birth_date)),
        field("HoTenKhongDau", json!(o.unaccented_name)),
        field("HoTen", f.full_name),
        field("Id", Value::Null),
        field("nav_selected_items", "{}"),
        field("labelactioncode", "SAVE"),
        field("formdata_parent", "null"),
    ]);
    Value::Array(body)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Catalog {
    Population,
    ExamLocation,
    Payer,
    ExamMethod,
    Provinces,
    Wards,
    Testing,
    Gender,
}

impl Catalog {
    /// Describes a POST that only reads a fixed catalog. In the observed ward request,
    /// only the province parameter used lowercase keys and an integer value.
    pub fn request(
        self,
        blank: &BlankFormContext,
        province: Option<NonZeroU32>,
    ) -> Result<OfflineRequest, WireError> {
        let (service, record_placeholders) = match self {
            Self::Population => ("1001360", false),
            Self::ExamLocation => ("1000198", false),
            Self::Payer => ("1000190", false),
            Self::ExamMethod => ("1000265", true),
            Self::Provinces => ("1001337", false),
            Self::Wards => ("1000058", false),
            Self::Testing => ("1001537", true),
            Self::Gender => ("1000056", true),
        };
        let mut body = vec![
            field("MauKham", SAMPLE),
            field(GUID_FIELD, blank.guid.to_string()),
        ];
        match (self, province) {
            (Self::Wards, Some(parent)) => {
                body.push(json!({"varible":"DiaChiHienTai_Tinh", "value":parent.get()}))
            }
            (Self::Wards, None) | (_, Some(_)) => return Err(WireError::InvalidCatalogParent),
            (_, None) => {}
        }
        if record_placeholders {
            body.extend([
                json!({"Varible":"record_id"}),
                json!({"Varible":"recordid"}),
            ]);
        }
        Ok(OfflineRequest {
            method: "POST",
            path: CATALOG_PATH,
            query: vec![
                ("serviceId", service.into()),
                ("SessionSiteId", blank.session_site_id.to_string()),
            ],
            body: Value::Array(body),
            mode: DescriptorMode::ReadOnly,
        })
    }
}

/// Shared synthetic fixtures so gateway-level tests exercise the exact request
/// `CreatePlan` produces instead of a hand-copied body.
#[cfg(test)]
pub(crate) mod fixtures {
    use super::*;

    pub(crate) fn guid() -> Uuid {
        Uuid::parse_str("1eb23b23-daff-4a12-9314-93dadef001aa").unwrap()
    }
    pub(crate) fn site() -> NonZeroU32 {
        NonZeroU32::new(11).unwrap()
    }
    pub(crate) fn citizen() -> NonZeroU64 {
        NonZeroU64::new(202).unwrap()
    }
    pub(crate) fn blank_response() -> Value {
        json!({"success":true,"unAuthorizedRequest":false,"error":null,
            "result":{"isSucceeded":true,"data":{"id":1000092,"code":"KSKDK_TTHC","datasourceId":97,
                "storeSetData":"KSKDK_TTHC_Set","formData":[{"Id":null,"DinhDanhCaNhan":null}]}}})
    }
    pub(crate) fn blank() -> BlankFormContext {
        BlankFormContext::from_response(guid(), site(), &blank_response()).unwrap()
    }
    pub(crate) fn fields() -> IntakeFields {
        let choice = |id, name: &str| Choice {
            id: NonZeroU32::new(id).unwrap(),
            label: name.into(),
        };
        IntakeFields {
            civil_id: "000000000001".into(),
            full_name: "NGƯỜI GIẢ LẬP".into(),
            birth_date: NaiveDate::from_ymd_opt(1999, 1, 1).unwrap(),
            exam_at: NaiveDate::from_ymd_opt(2026, 1, 2)
                .unwrap()
                .and_hms_milli_opt(14, 3, 1, 110)
                .unwrap(),
            gender: choice(262, "Nữ"),
            population: choice(1, "Sinh viên, học viên"),
            exam_location: choice(4052, "Cơ sở khám chữa bệnh"),
            payer: choice(4041, "Người dân tự chi trả"),
            exam_method: choice(5133, "Tự thực hiện"),
            testing: choice(5350, "Đồng ý xét nghiệm"),
            phone: "0000000000".into(),
            address: "ĐỊA CHỈ GIẢ LẬP".into(),
            province: choice(1, "Tỉnh giả lập"),
            ward: choice(2, "Xã giả lập"),
            optional: Default::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::{blank, blank_response, citizen, fields, guid, site};
    use super::*;

    fn value<'a>(req: &'a OfflineRequest, key: &str) -> Option<&'a Value> {
        req.body
            .as_array()?
            .iter()
            .find(|row| row["Varible"].as_str() == Some(key))?
            .get("Value")
    }

    #[test]
    fn descriptor_uses_only_blank_record_metadata_and_observed_types() {
        let plan = CreatePlan::build(blank(), fields(), Some(citizen()), Some(&[])).unwrap();
        let req = plan.request();
        assert_eq!(req.method, "POST");
        assert_eq!(req.path, CREATE_PATH);
        assert_eq!(req.mode, DescriptorMode::ProvisionalWrite);
        assert_eq!(
            req.query
                .iter()
                .map(|(k, v)| (*k, v.as_str()))
                .collect::<Vec<_>>(),
            [
                ("Id", "0"),
                ("StoreName", "KSKDK_TTHC_Set"),
                ("dataSrcId", "97"),
                ("labelactionId", "1001278")
            ]
        );
        for (key, expected) in [
            (GUID_FIELD, json!(guid().to_string())),
            ("Id", Value::Null),
            ("labelactioncode", json!("SAVE")),
            ("DinhDanhCaNhan", json!("000000000001")),
            ("formdata_parent", json!("null")),
            ("DiaChiHienTai_XaPhuong", json!("2")),
            ("NgayKham", json!("2026-01-02T14:03:01.110")),
            ("NgaySinh", json!("1999-01-01T00:00:00")),
            ("NoiCongTac", Value::Null),
            ("BHYT", Value::Null),
        ] {
            assert_eq!(value(req, key), Some(&expected), "{key}");
        }
        for key in [
            "cdId",
            "phieukhamId",
            "recordid",
            "record_id",
            "navguid",
            "DiaChiHienTai_Tinh_Display",
        ] {
            assert_eq!(value(req, key), None, "{key}");
        }
    }

    #[test]
    fn blocks_nonblank_duplicate_and_unverified_inputs() {
        for id in [json!(321), json!("321")] {
            let mut response = blank_response();
            response["result"]["data"]["formData"][0]["Id"] = id;
            assert_eq!(
                BlankFormContext::from_response(guid(), site(), &response).err(),
                Some(WireError::NotBlankForm)
            );
        }
        assert_eq!(
            BlankFormContext::from_response(Uuid::nil(), site(), &blank_response()).err(),
            Some(WireError::InvalidGuid)
        );
        let existing =
            [CreationKey::new(citizen().get(), fields().exam_at.date(), SAMPLE).unwrap()];
        assert_eq!(
            CreatePlan::build(blank(), fields(), Some(citizen()), Some(&existing)).err(),
            Some(WireError::Duplicate)
        );
        assert_eq!(
            CreatePlan::build(blank(), fields(), Some(citizen()), None).err(),
            Some(WireError::DuplicateLookupUnverified)
        );
        // A new citizen with no existing mauphieudk record has no citizen id yet; the
        // server assigns one and the caller confirms it by read-back.
        assert!(CreatePlan::build(blank(), fields(), None, Some(&[])).is_ok());
        assert_eq!(
            CreatePlan::build(blank(), fields(), None, Some(&existing)).err(),
            Some(WireError::DuplicateLookupUnverified)
        );
        let mut invalid = fields();
        invalid.civil_id = "000 000000001".into();
        assert_eq!(
            CreatePlan::build(blank(), invalid, Some(citizen()), Some(&[])).err(),
            Some(WireError::InvalidField("DinhDanhCaNhan"))
        );
    }

    #[test]
    fn blank_form_request_uses_fixed_read_only_route_and_fresh_input_guid() {
        let req = blank_request(guid());
        assert_eq!(req.mode, DescriptorMode::ReadOnly);
        assert_eq!(req.path, BLANK_PATH);
        assert_eq!(
            req.query
                .iter()
                .map(|(k, v)| (*k, v.as_str()))
                .collect::<Vec<_>>(),
            [
                ("form_id", "1000092"),
                ("SessionSiteId", "130"),
                ("UrlPage", BLANK_PAGE),
                ("ispopup", "false"),
                ("istab", "false")
            ]
        );
        assert_eq!(value(&req, GUID_FIELD), Some(&json!(guid().to_string())));
        assert_eq!(value(&req, "formdata_parent"), Some(&json!("null")));
        assert_eq!(value(&req, "DataFlowData"), Some(&json!("")));
    }

    #[test]
    fn catalogs_are_fixed_and_encode_only_the_observed_parent() {
        for (catalog, id, placeholders) in [
            (Catalog::Population, "1001360", false),
            (Catalog::ExamLocation, "1000198", false),
            (Catalog::Payer, "1000190", false),
            (Catalog::ExamMethod, "1000265", true),
            (Catalog::Provinces, "1001337", false),
            (Catalog::Wards, "1000058", false),
            (Catalog::Testing, "1001537", true),
            (Catalog::Gender, "1000056", true),
        ] {
            let parent = (catalog == Catalog::Wards).then(|| NonZeroU32::new(5).unwrap());
            let req = catalog.request(&blank(), parent).unwrap();
            assert_eq!(req.mode, DescriptorMode::ReadOnly);
            assert_eq!(req.path, CATALOG_PATH);
            assert_eq!(
                req.query,
                vec![
                    ("serviceId", id.to_owned()),
                    ("SessionSiteId", "11".to_owned())
                ]
            );
            assert_eq!(req.body[0], json!({"Varible":"MauKham","Value":SAMPLE}));
            assert_eq!(
                req.body[1],
                json!({"Varible":GUID_FIELD,"Value":guid().to_string()})
            );
            if parent.is_some() {
                assert_eq!(
                    req.body[2],
                    json!({"varible":"DiaChiHienTai_Tinh","value":5})
                );
            }
            if placeholders {
                assert_eq!(req.body[2], json!({"Varible":"record_id"}));
                assert_eq!(req.body[3], json!({"Varible":"recordid"}));
            }
        }
        assert_eq!(
            Catalog::Wards.request(&blank(), None).err(),
            Some(WireError::InvalidCatalogParent)
        );
        assert_eq!(
            Catalog::Provinces
                .request(&blank(), NonZeroU32::new(5))
                .err(),
            Some(WireError::InvalidCatalogParent)
        );
    }

    #[test]
    fn provisional_response_stays_candidate_and_is_bound_to_verified_citizen() {
        let plan = CreatePlan::build(blank(), fields(), Some(citizen()), Some(&[])).unwrap();
        let mut response = json!({"success":true,"error":null,"unAuthorizedRequest":false,"result":{
            "isSucceeded":true,"data":[{"Id":101}],"code":"SUCCESS",
            "value":"/nav_group/kskdk_thongtinkham/app/main/dynamicform/viewer/KSKDK_TTHC/101",
            "listParam":"[{\"cdId\":202,\"phieukhamId\":101,\"MauKham\":\"mauphieudk\"}]"}});
        assert_eq!(
            plan.inspect_response(&response),
            CreateResponse::Candidate {
                form_id: 101,
                citizen_id: 202
            }
        );
        response["result"]["listParam"] =
            json!("[{\"cdId\":203,\"phieukhamId\":101,\"MauKham\":\"mauphieudk\"}]");
        assert_eq!(plan.inspect_response(&response), CreateResponse::Unknown);
    }
}
