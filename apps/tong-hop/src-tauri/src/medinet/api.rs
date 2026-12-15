use std::{collections::BTreeMap, fmt, io::Write, sync::Arc, time::Duration};

use async_trait::async_trait;
use reqwest::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, HeaderValue};
use serde_json::Value;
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
            if spec
                .query
                .get("StoreName")
                .is_some_and(|store| store == "KSKDK_TTHC_Set")
                && !spec
                    .query
                    .get("Id")
                    .and_then(|id| id.parse::<u64>().ok())
                    .is_some_and(|id| id > 0)
            {
                // Existing administrative updates are enabled; provisional creation is not.
                return Err(ApiError::new("invalid-input"));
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

    #[test]
    fn gateway_rejects_live_creation_but_preserves_existing_administrative_save() {
        let mut spec = RequestSpec {
            path: "/api/services/app/DRViewerUtility/ActionWithParamIdAndReturnOutput".into(),
            query: [
                ("Id".into(), "0".into()),
                ("StoreName".into(), "KSKDK_TTHC_Set".into()),
                ("dataSrcId".into(), "97".into()),
                ("labelactionId".into(), "1001278".into()),
            ]
            .into(),
            body: json!([]),
            kind: RequestKind::Write,
        };
        assert!(prepare(spec.clone()).is_err());
        spec.query.insert("Id".into(), "101".into());
        assert!(prepare(spec).is_ok());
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
