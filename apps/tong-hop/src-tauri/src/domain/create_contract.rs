//! Provisional response contract for a future create operation.
//! Based on an existing SAVE success envelope, not a verified creation response.
//! This module does not construct requests or write to Medinet.

use chrono::NaiveDate;
use serde::Deserialize;
use serde_json::Value;

const FORM_PREFIX: &str = "/nav_group/kskdk_thongtinkham/app/main/dynamicform/viewer/KSKDK_TTHC/";
const MAX_LIST_PARAM: usize = 4096;

#[derive(Debug, PartialEq, Eq)]
pub enum CreateResponse {
    /// A response shaped like the provisional fixture. It does not establish that a new
    /// record was created. Production would also need an independent read-back.
    Candidate {
        form_id: u64,
        citizen_id: u64,
    },
    InvalidPhone,
    Unknown,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub struct CreationKey {
    citizen_id: u64,
    exam_day: NaiveDate,
    sample: String,
}

impl CreationKey {
    /// Use a verified Medinet citizen ID, not a guessed name or an exam form ID.
    /// `exam_day` is the selected local calendar day (Vietnam), not a UTC truncation.
    pub fn new(citizen_id: u64, exam_day: NaiveDate, sample: &str) -> Option<Self> {
        let sample = sample.trim();
        if citizen_id == 0
            || sample.is_empty()
            || sample.len() > 64
            || !sample
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
        {
            return None;
        }
        Some(Self {
            citizen_id,
            exam_day,
            sample: sample.to_ascii_lowercase(),
        })
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum DuplicateCheck {
    Duplicate,
    NoMatchingKey,
    Unverified,
}

/// `existing` must represent an authoritative, complete lookup for this request;
/// None means it failed, was incomplete or its scope was not verified.
/// A negative lookup isn't an atomic cross-client uniqueness guarantee.
pub fn check_duplicate(request: &CreationKey, existing: Option<&[CreationKey]>) -> DuplicateCheck {
    match existing {
        Some(keys) if keys.contains(request) => DuplicateCheck::Duplicate,
        Some(_) => DuplicateCheck::NoMatchingKey,
        None => DuplicateCheck::Unverified,
    }
}

#[derive(Deserialize)]
struct Link {
    #[serde(rename = "cdId")]
    citizen_id: u64,
    #[serde(rename = "phieukhamId")]
    form_id: u64,
    #[serde(rename = "MauKham")]
    sample: String,
}

/// Interpret the response locally. Ambiguous shapes are never treated as safe to replay.
pub fn inspect_response(response: &Value, expected_sample: &str) -> CreateResponse {
    let result = &response["result"];
    if response["success"].as_bool() == Some(true)
        && response["error"].is_null()
        && result["isSucceeded"].as_bool() == Some(false)
        && result["code"].as_str() == Some("ErrMsg")
        && result["message"].as_str() == Some("Số điện thoại không hợp lệ!")
        && result["data"].is_null()
        && result["value"].is_null()
        && result["listParam"].is_null()
    {
        return CreateResponse::InvalidPhone;
    }
    inspect_candidate(response, expected_sample).unwrap_or(CreateResponse::Unknown)
}

fn inspect_candidate(response: &Value, expected_sample: &str) -> Option<CreateResponse> {
    let result = &response["result"];
    if response["success"].as_bool() != Some(true)
        || response["unAuthorizedRequest"].as_bool() != Some(false)
        || !response["error"].is_null()
        || result["isSucceeded"].as_bool() != Some(true)
        || result["code"].as_str() != Some("SUCCESS")
        || expected_sample.is_empty()
    {
        return None;
    }
    let [row] = result["data"].as_array()?.as_slice() else {
        return None;
    };
    let form_id = row["Id"].as_u64().filter(|&id| id > 0)?;
    let path = result["value"].as_str()?.strip_prefix(FORM_PREFIX)?;
    if path != form_id.to_string() {
        return None;
    }
    let params = result["listParam"]
        .as_str()
        .filter(|s| s.len() <= MAX_LIST_PARAM)?;
    let [link] = serde_json::from_str::<[Link; 1]>(params).ok()?;
    if link.form_id != form_id || link.citizen_id == 0 || link.sample != expected_sample {
        return None;
    }
    Some(CreateResponse::Candidate {
        form_id,
        citizen_id: link.citizen_id,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fixture() -> Value {
        json!({"success": true, "error": null, "unAuthorizedRequest": false, "result": {
            "isSucceeded": true, "data": [{"Id": 101}], "code": "SUCCESS", "message": "Success",
            "value": format!("{FORM_PREFIX}101"),
            "listParam": "[{\"cdId\":202,\"phieukhamId\":101,\"MauKham\":\"mauphieudk\"}]"
        }})
    }

    #[test]
    fn duplicate_requires_all_three_values_and_a_failed_lookup_is_not_clear() {
        let date = NaiveDate::from_ymd_opt(2026, 1, 3).unwrap();
        let following = date.succ_opt().unwrap();
        let key = |citizen, day, sample| CreationKey::new(citizen, day, sample).unwrap();
        let requested = key(202, date, "mauphieudk");
        assert_eq!(
            check_duplicate(&requested, None),
            DuplicateCheck::Unverified
        );
        assert_eq!(
            check_duplicate(&requested, Some(&[key(202, date, " MAUPHIEUDK ")])),
            DuplicateCheck::Duplicate
        );
        assert_eq!(
            check_duplicate(
                &requested,
                Some(&[
                    key(203, date, "mauphieudk"),
                    key(202, following, "mauphieudk"),
                    key(202, date, "other")
                ])
            ),
            DuplicateCheck::NoMatchingKey
        );
        assert!(CreationKey::new(0, date, "mauphieudk").is_none());
    }

    #[test]
    fn provisional_shape_yields_only_a_candidate() {
        assert_eq!(
            inspect_response(&fixture(), "mauphieudk"),
            CreateResponse::Candidate {
                form_id: 101,
                citizen_id: 202
            }
        );
    }

    #[test]
    fn outer_success_does_not_override_the_phone_validation_failure() {
        let error = json!({"success": true, "error": null, "result": {
            "isSucceeded": false, "message": "Số điện thoại không hợp lệ!", "code": "ErrMsg",
            "data": null, "value": null, "listParam": null
        }});
        assert_eq!(
            inspect_response(&error, "mauphieudk"),
            CreateResponse::InvalidPhone
        );
        let mut unexpected = error;
        unexpected["result"]["data"] = json!([{"Id":101}]);
        assert_eq!(
            inspect_response(&unexpected, "mauphieudk"),
            CreateResponse::Unknown
        );
    }

    #[test]
    fn missing_or_conflicting_evidence_is_unknown() {
        for (field, value) in [
            (
                "listParam",
                json!("[{\"cdId\":202,\"phieukhamId\":102,\"MauKham\":\"mauphieudk\"}]"),
            ),
            ("value", json!("/wrong/101")),
            ("data", json!([{ "Id": 101 }, { "Id": 102 }])),
            ("listParam", Value::Null),
            ("isSucceeded", json!(false)),
        ] {
            let mut response = fixture();
            response["result"][field] = value;
            assert_eq!(
                inspect_response(&response, "mauphieudk"),
                CreateResponse::Unknown,
                "{field}"
            );
        }
        assert_eq!(
            inspect_response(&fixture(), "other-sample"),
            CreateResponse::Unknown
        );
    }
}
