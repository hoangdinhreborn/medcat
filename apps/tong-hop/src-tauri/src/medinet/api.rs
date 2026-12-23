use std::{collections::BTreeMap, fmt, io::Write, sync::Arc, time::Duration};

use async_trait::async_trait;
use reqwest::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, HeaderValue};
use serde_json::{Value, json};
use url::Url;

use super::{ApiError, ApiResult};

pub(super) const ORIGIN: &str = "https://be-qlskcd.medinet.org.vn";
const SESSION_SITE: &str = "130";
pub(super) const AUTH_JSON: &str = "application/json";
pub(super) const READ_ACCEPT: &str = "application/json, text/plain, */*";
const WRITE_ACCEPT: &str = "text/plain, application/json, */*";
pub(super) const MAX_QUERY: usize = 12_000;
const MAX_PAYLOAD: usize = 2 * 1024 * 1024;
pub(super) const MAX_RESPONSE: usize = 32 * 1024 * 1024;
pub(super) const MAX_AUTH_RESPONSE: usize = 128 * 1024;
pub(super) const TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestKind {
    Read,
    Write,
}

#[derive(Clone, PartialEq)]
pub struct RequestSpec {
    pub path: String,
    pub query: BTreeMap<String, String>,
    pub body: Value,
    pub kind: RequestKind,
}

// Do not accidentally dump a request path, identifiers, or clinical payload in logs.
impl fmt::Debug for RequestSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RequestSpec")
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

#[async_trait]
pub trait Medinet: Send + Sync {
    async fn request(&self, spec: RequestSpec) -> ApiResult<Value>;
}

pub(super) fn endpoint_url(path: &str) -> ApiResult<Url> {
    Url::parse(&format!("{ORIGIN}{path}")).map_err(|_| ApiError::new("invalid-input"))
}

pub(super) struct Prepared {
    pub url: Url,
    pub kind: RequestKind,
    pub body: Vec<u8>,
}

pub(super) fn has_control(value: &str) -> bool {
    value.bytes().any(|byte| byte < b' ' || byte == 127)
}

fn subject_body(body: &Value) -> bool {
    let guid_field = |row: &Value, name: &str| {
        row["Varible"] == name
            && row["Value"]
                .as_str()
                .is_some_and(|id| id.len() == 36 && uuid::Uuid::parse_str(id).is_ok())
    };
    body.as_array().is_some_and(|rows| {
        (rows.len() == 2 || rows.len() == 3)
            && rows
                .iter()
                .all(|v| v.as_object().is_some_and(|obj| obj.len() == 2))
            && rows[0]["Varible"] == "MauKham"
            && match (rows[0]["Value"].as_str(), rows.len()) {
                (Some("mauphieudk"), 2) => guid_field(&rows[1], "KSKDK_TTHC_guid"),
                (Some("mauphieunct"), 3) => {
                    guid_field(&rows[1], "navguid") && guid_field(&rows[2], "KNCT_TTHC_guid")
                }
                _ => false,
            }
    })
}

/// The exact captured `mauphieudk` provisional-create `SAVE` body. Any drift in the
/// field set, the pinned constants, or the identity shapes is rejected, never guessed.
fn intake_create_body(body: &Value) -> bool {
    use std::collections::BTreeSet;
    const REQUIRED: &[&str] = &[
        "KSKDK_TTHC_guid",
        "MauKham",
        "AttachmentFile",
        "HinhThucChiTraKhamSK_ChiTiet-Display",
        "HinhThucChiTraKhamSK_ChiTiet",
        "HinhThucChiTraKhamSK",
        "DiaChiHienTai_XaPhuong_Display",
        "GioiTinh-Display",
        "Scan2IDDatafield",
        "DinhDanhCaNhan_2IDData",
        "DoiTuongKham_Display",
        "DoiTuongKham",
        "HinhThucChiTraKhamSK_Display",
        "TinhTrangThucHienXetNghiem-Display",
        "DiaChiHienTai_Tinh",
        "BHYT",
        "DoiTuong_M13",
        "CoCCCD",
        "NgayKham",
        "IsNguoiNuocNgoai",
        "__label_action_code",
        "TinhTrangThucHienXetNghiem",
        "NguonKhac_GhiRo",
        "NoiCongTac",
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
        "Id",
        "nav_selected_items",
        "labelactioncode",
        "formdata_parent",
    ];
    const OPTIONAL: &[&str] = &["DiaChiHienTai_Tinh_Display"];
    let Some(rows) = body.as_array() else {
        return false;
    };
    if rows.len() < REQUIRED.len() || rows.len() > REQUIRED.len() + OPTIONAL.len() {
        return false;
    }
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for row in rows {
        let Some(entry) = row.as_object() else {
            return false;
        };
        if entry.len() != 2
            || !entry.contains_key("Value")
            || !entry
                .get("Varible")
                .and_then(Value::as_str)
                .is_some_and(|key| REQUIRED.contains(&key) || OPTIONAL.contains(&key))
            || !seen.insert(entry["Varible"].as_str().unwrap_or_default())
        {
            return false;
        }
    }
    if !REQUIRED.iter().all(|key| seen.contains(key)) {
        return false;
    }
    let value =
        |key: &str| rows.iter().find(|row| row["Varible"] == key).map(|row| &row["Value"]);
    for (key, expected) in [
        ("MauKham", json!("mauphieudk")),
        ("labelactioncode", json!("SAVE")),
        ("__label_action_code", json!("CREATE_PHIEU,SAVE,BACK")),
        ("formdata_parent", json!("null")),
        ("CoCCCD", json!("264")),
        ("IsNguoiNuocNgoai", json!("0")),
        ("nav_selected_items", json!("{}")),
        ("AttachmentFile", json!(r#"{"upload":"","deleted":""}"#)),
        ("Id", Value::Null),
    ] {
        if value(key) != Some(&expected) {
            return false;
        }
    }
    let digits = |text: &str, len: usize| {
        text.len() == len && text.bytes().all(|b| b.is_ascii_digit())
    };
    if !value("KSKDK_TTHC_guid")
        .and_then(Value::as_str)
        .is_some_and(|guid| guid.len() == 36 && uuid::Uuid::parse_str(guid).is_ok())
    {
        return false;
    }
    let Some(civil_id) = value("DinhDanhCaNhan").and_then(Value::as_str) else {
        return false;
    };
    if !digits(civil_id, 12) || civil_id.bytes().all(|b| b == b'0') {
        return false;
    }
    if !value("SDT")
        .and_then(Value::as_str)
        .is_some_and(|phone| digits(phone, 10))
    {
        return false;
    }
    for key in ["NgayKham", "NgaySinh"] {
        let Some(date) = value(key).and_then(Value::as_str) else {
            return false;
        };
        let bytes = date.as_bytes();
        let shape = bytes.len() >= 10
            && (10..=64).contains(&bytes.len())
            && bytes.iter().enumerate().all(|(index, byte)| match index {
                4 | 7 => *byte == b'-',
                _ if index < 10 => byte.is_ascii_digit(),
                _ => !byte.is_ascii_control(),
            });
        if !shape {
            return false;
        }
    }
    true
}

pub(super) fn prepare(spec: RequestSpec) -> ApiResult<Prepared> {
    use RequestKind::{Read, Write};
    let (kind, keys): (_, &[&str]) = match spec.path.as_str() {
        "/api/services/app/DRViewer/PostDataWithDataOutput" => (
            Read,
            &["id", "SessionSiteId", "UrlPage", "ispopup", "istab"],
        ),
        "/api/services/app/FormViewer/FormViewerData"
            if spec.query.len() == 5
                && spec.query.get("form_id").is_some_and(|v| v == "1000092")
                && spec.query.get("UrlPage").is_some_and(|v| v == "/nav_group/kskdk_thongtinkham/app/main/dynamicform/viewer/KSKDK_TTHC?MauKham=mauphieudk")
                && spec.query.get("SessionSiteId").is_some_and(|v| v == SESSION_SITE)
                && ["ispopup", "istab"].iter().all(|k| spec.query.get(*k).is_some_and(|v| v == "false")) =>
            (Read, &["form_id", "SessionSiteId", "UrlPage", "ispopup", "istab"]),
        "/api/services/app/DRReportService/HF_ExecuteServiceWithParam"
            if spec.query.len() == 2
                && spec.query.get("serviceId").is_some_and(|v| v == "1000058" || (v == "1001360" && subject_body(&spec.body)))
                && spec.query.get("SessionSiteId").is_some_and(|v| v == SESSION_SITE) =>
            (Read, &["serviceId", "SessionSiteId"]),
        "/api/services/app/FormViewer/FormViewerDataByRecord" => (
            Read,
            &[
                "form_id",
                "record_id",
                "SessionSiteId",
                "UrlPage",
                "ispopup",
                "istab",
            ],
        ),
        "/api/services/app/DRViewerUtility/ActionWithParamIdAndReturnOutput" => {
            if spec.query.get("StoreName").is_some_and(|store| store.eq_ignore_ascii_case("KNCT_TTHC_Set")) {
                let valid_id = spec.query.get("Id").is_some_and(|id| !id.starts_with('0')
                    && id.bytes().all(|b| b.is_ascii_digit()) && id.parse::<u64>().is_ok_and(|n| (1..=9_007_199_254_740_991).contains(&n)));
                if !valid_id || !spec.query.get("StoreName").is_some_and(|v| v == "KNCT_TTHC_Set")
                    || !spec.query.get("dataSrcId").is_some_and(|v| v == "97")
                    || !spec.query.get("labelactionId").is_some_and(|v| v == "1001425") {
                    return Err(ApiError::new("invalid-input"));
                }
            }
            if spec.query.get("StoreName").is_some_and(|store| store == "KSKDK_TTHC_Set") {
                if spec.query.get("Id").is_some_and(|id| id == "0") {
                    // Provisional creation is enabled only for the single-row trial save:
                    // the exact captured query and body shape, nothing else.
                    if !spec.query.get("dataSrcId").is_some_and(|v| v == "97")
                        || !spec.query.get("labelactionId").is_some_and(|v| v == "1001278")
                        || !intake_create_body(&spec.body)
                    {
                        return Err(ApiError::new("invalid-input"));
                    }
                } else if !spec.query.get("Id").is_some_and(|id| {
                    // Existing administrative updates use a real record id; a
                    // single-digit id is never a valid update target.
                    !id.starts_with('0')
                        && id.bytes().all(|b| b.is_ascii_digit())
                        && id
                            .parse::<u64>()
                            .is_ok_and(|n| (2..=9_007_199_254_740_991).contains(&n))
                }) {
                    // Existing administrative updates stay enabled; other Ids are not.
                    return Err(ApiError::new("invalid-input"));
                }
            }
            (Write, &["Id", "StoreName", "dataSrcId", "labelactionId"])
        }
        "/api/services/app/FormViewer/FormToDataBaseUpdate" => (
            Write,
            &["form_id", "record_id", "UrlPage", "ispopup", "istab"],
        ),
        _ => return Err(ApiError::new("invalid-input")),
    };
    if spec.kind != kind {
        return Err(ApiError::new("invalid-input"));
    }
    let mut url = endpoint_url(&spec.path)?;
    for (name, value) in spec.query {
        if !keys.contains(&name.as_str())
            || value.encode_utf16().count() > MAX_QUERY
            || has_control(&value)
            || (name == "SessionSiteId" && value != SESSION_SITE)
        {
            return Err(ApiError::new("invalid-input"));
        }
        url.query_pairs_mut().append_pair(&name, &value);
    }
    if url.query().is_some_and(|query| query.len() + 1 > MAX_QUERY) {
        return Err(ApiError::new("size"));
    }
    Ok(Prepared {
        url,
        kind,
        body: json_body(&spec.body)?,
    })
}

#[cfg(test)]
mod intake_guard_tests {
    use super::*;
    use crate::intake::wire;
    use serde_json::json;

    #[test]
    fn gateway_subject_catalog_only_accepts_the_bound_read_descriptor() {
        let spec = RequestSpec {
            path: "/api/services/app/DRReportService/HF_ExecuteServiceWithParam".into(),
            query: [
                ("serviceId".into(), "1001360".into()),
                ("SessionSiteId".into(), SESSION_SITE.into()),
            ]
            .into(),
            body: json!([{"Varible":"MauKham","Value":"mauphieudk"},{"Varible":"KSKDK_TTHC_guid","Value":uuid::Uuid::new_v4().to_string()}]),
            kind: RequestKind::Read,
        };
        assert!(prepare(spec.clone()).is_ok());
        let mut invalid = spec.clone();
        invalid.kind = RequestKind::Write;
        assert!(prepare(invalid).is_err());
        let mut invalid = spec;
        invalid.body[0]["Value"] = json!("mauphieunct");
        assert!(prepare(invalid).is_err());
    }

    fn trial_spec() -> RequestSpec {
        let plan = wire::CreatePlan::build(
            wire::fixtures::blank(),
            wire::fixtures::fields(),
            Some(wire::fixtures::citizen()),
            Some(&[]),
        )
        .unwrap();
        let request = plan.request();
        RequestSpec {
            path: request.path.into(),
            query: request
                .query
                .iter()
                .map(|(key, value)| ((*key).to_owned(), value.clone()))
                .collect(),
            body: request.body.clone(),
            kind: RequestKind::Write,
        }
    }

    #[test]
    fn gateway_accepts_only_the_captured_provisional_create_request() {
        let spec = trial_spec();
        assert!(prepare(spec.clone()).is_ok(), "exact plan body must pass");
        let mut invalid = spec.clone();
        invalid.kind = RequestKind::Read;
        assert!(prepare(invalid).is_err());
        for (key, value) in [
            ("Id", "00".to_owned()),
            ("Id", "1".to_owned()),
            ("dataSrcId", "98".to_owned()),
            ("labelactionId", "1001425".to_owned()),
        ] {
            let mut invalid = spec.clone();
            invalid.query.insert(key.into(), value);
            assert!(prepare(invalid).is_err(), "query {key}");
        }
        for index in 0..spec.body.as_array().map_or(0, Vec::len) {
            let mut invalid = spec.clone();
            invalid.body[index]["Varible"] = json!("GiamSat");
            assert!(prepare(invalid).is_err(), "unknown Varible at {index}");
        }
        for (key, replacement) in [
            ("labelactioncode", json!("UPDATE")),
            ("MauKham", json!("mauphieunct")),
            ("CoCCCD", json!("265")),
            ("DinhDanhCaNhan", json!("0000000001")),
            ("SDT", json!("01234567890")),
            ("KSKDK_TTHC_guid", json!("not-a-guid")),
            ("NgayKham", json!("hanh-tinh")),
            ("Id", json!(101)),
        ] {
            let mut invalid = spec.clone();
            let position = invalid
                .body
                .as_array()
                .unwrap()
                .iter()
                .position(|row| row["Varible"] == key)
                .unwrap();
            invalid.body[position]["Value"] = replacement;
            assert!(prepare(invalid).is_err(), "mutated {key}");
        }
        let mut missing = spec.clone();
        let position = missing
            .body
            .as_array()
            .unwrap()
            .iter()
            .position(|row| row["Varible"] == "HoTen")
            .unwrap();
        missing.body.as_array_mut().unwrap().remove(position);
        assert!(prepare(missing).is_err(), "missing required field");
        let mut duplicate = spec.clone();
        let clone = duplicate.body.as_array().unwrap()[0].clone();
        duplicate.body.as_array_mut().unwrap().push(clone);
        assert!(prepare(duplicate).is_err(), "duplicated field");
        let mut existing = spec;
        existing
            .query
            .insert("Id".into(), "101".into())
            .unwrap_or_default();
        // The pre-existing administrative update path (Id > 0) stays open.
        assert!(prepare(existing).is_ok());
    }
}

pub(super) fn json_body(body: &Value) -> ApiResult<Vec<u8>> {
    #[derive(Default)]
    struct Bounded {
        bytes: Vec<u8>,
        exceeded: bool,
    }
    impl Write for Bounded {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            if bytes.len() > MAX_PAYLOAD - self.bytes.len() {
                self.exceeded = true;
                return Err(std::io::Error::other("body limit"));
            }
            self.bytes.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut bounded = Bounded::default();
    serde_json::to_writer(&mut bounded, body).map_err(|_| {
        ApiError::new(if bounded.exceeded {
            "size"
        } else {
            "invalid-input"
        })
    })?;
    Ok(bounded.bytes)
}

pub(super) struct WireRequest {
    pub url: Url,
    pub accept: &'static str,
    pub body: Option<Vec<u8>>,
    pub bearer: Option<String>,
    pub max_response: usize,
}

impl Prepared {
    pub fn wire(&self, bearer: &str) -> WireRequest {
        WireRequest {
            url: self.url.clone(),
            accept: if self.kind == RequestKind::Write {
                WRITE_ACCEPT
            } else {
                READ_ACCEPT
            },
            body: Some(self.body.clone()),
            bearer: Some(bearer.into()),
            max_response: MAX_RESPONSE,
        }
    }
}

pub(super) struct WireResponse {
    pub status: u16,
    pub body: Vec<u8>,
}

#[async_trait]
pub(super) trait Transport: Send + Sync {
    async fn send(&self, req: WireRequest) -> ApiResult<WireResponse>;
}

struct HttpsTransport(reqwest::Client);

pub(super) fn new_transport() -> ApiResult<Arc<dyn Transport>> {
    // The client and its in-memory cookie jar belong to one login generation only.
    let client = reqwest::Client::builder()
        .use_rustls_tls()
        .https_only(true)
        .cookie_store(true)
        .redirect(reqwest::redirect::Policy::none())
        .referer(false)
        .retry(reqwest::retry::never())
        .timeout(TIMEOUT)
        .build()
        .map_err(|_| ApiError::new("network"))?;
    Ok(Arc::new(HttpsTransport(client)))
}

fn transport_error(error: reqwest::Error) -> ApiError {
    ApiError::new(if error.is_timeout() {
        "timeout"
    } else {
        "network"
    })
}

#[async_trait]
impl Transport for HttpsTransport {
    async fn send(&self, req: WireRequest) -> ApiResult<WireResponse> {
        let mut request = self
            .0
            .post(req.url)
            .header(ACCEPT, req.accept)
            .header(CONTENT_TYPE, "application/json");
        if let Some(bearer) = req.bearer {
            let mut auth = HeaderValue::from_str(&format!("Bearer {bearer}"))
                .map_err(|_| ApiError::new("invalid-response"))?;
            auth.set_sensitive(true);
            request = request
                .header("SessionSiteId", SESSION_SITE)
                .header(AUTHORIZATION, auth);
        }
        if let Some(body) = req.body {
            request = request.body(body);
        }
        let mut response = request.send().await.map_err(transport_error)?;
        let status = response.status().as_u16();
        let mut body = Vec::new();
        if response.status().is_success() {
            if response
                .content_length()
                .is_some_and(|len| len > req.max_response as u64)
            {
                return Err(ApiError::new("size"));
            }
            while let Some(chunk) = response.chunk().await.map_err(transport_error)? {
                if chunk.len() > req.max_response - body.len() {
                    return Err(ApiError::new("size"));
                }
                body.extend_from_slice(&chunk);
            }
        }
        Ok(WireResponse { status, body })
    }
}

pub(super) fn decode(response: &WireResponse, limit: usize) -> ApiResult<Value> {
    if response.body.len() > limit {
        return Err(ApiError::new("size"));
    }
    serde_json::from_slice(&response.body).map_err(|_| ApiError::new("invalid-response"))
}

pub(super) fn reject_credentials(
    value: &Value,
    access: &str,
    refresh: Option<&str>,
) -> ApiResult<()> {
    const KEYS: [&str; 9] = [
        "accesstoken",
        "access_token",
        "encryptedaccesstoken",
        "refreshtoken",
        "refresh_token",
        "authorization",
        "password",
        "cookie",
        "set-cookie",
    ];
    let reflected = |text: &str| {
        [Some(access), refresh]
            .into_iter()
            .flatten()
            .any(|secret| text == secret || (secret.len() >= 16 && text.contains(secret)))
    };
    let mut pending = vec![value];
    while let Some(item) = pending.pop() {
        match item {
            Value::Object(record) => {
                for (key, value) in record {
                    if KEYS.iter().any(|known| key.eq_ignore_ascii_case(known)) || reflected(key) {
                        return Err(ApiError::new("invalid-response"));
                    }
                    pending.push(value);
                }
            }
            Value::Array(items) => pending.extend(items),
            Value::String(text) if reflected(text) => {
                return Err(ApiError::new("invalid-response"));
            }
            _ => {}
        }
    }
    Ok(())
}
