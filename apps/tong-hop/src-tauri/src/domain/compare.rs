//! Read-only projection of business fields from the existing, matched report row.
//! Never retain an entire remote form, and never infer a missing value from a different phiếu.
use super::{
    Operation, Sample, Target, exam_method_name,
    import::{lab_wire, norm, plain, suggestion_label},
    payment_name, workplace_name,
};
use crate::intake::catalogs::{Catalog, METHOD, PAYMENT, PAYMENT_M4, resolve};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

// Keep the preview payload bounded even when a report returns many matching phiếu.
pub(super) const MAX_COMPARISONS_PER_ROW: usize = 32;
const MAX_CURRENT_BYTES: usize = 180;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CandidateComparison {
    pub candidate_id: String,
    pub changes: Vec<FieldChange>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FieldChange {
    pub field: String,
    /// None means the (read-only) report did not establish a current value.
    pub before: Option<String>,
    /// None is reserved for fields explicitly cleared by the requested operation.
    pub after: Option<String>,
}

impl CandidateComparison {
    pub(super) fn merge_same_target(&mut self, other: &Self) {
        // The same item can occur twice in a report. Conflicting observations are unknown, not last-write-wins.
        for (change, other) in self.changes.iter_mut().zip(&other.changes) {
            if change.before != other.before {
                change.before = None;
            }
        }
    }
}

fn observed(value: &Value) -> Option<String> {
    let text = match value {
        Value::String(text) if text.len() <= 512 => plain(text),
        Value::Number(number) => number.to_string(),
        _ => return None,
    };
    (!text.is_empty() && text.len() <= MAX_CURRENT_BYTES && text != "[object Object]")
        .then_some(text)
}

fn consistent_observation(
    raw: &Map<String, Value>,
    fields: &[&str],
    parse: impl Fn(&str) -> Option<String>,
) -> Option<String> {
    let mut checked: Option<String> = None;
    for key in fields {
        let Some(value) = raw.get(*key) else { continue };
        if value.is_null() || value.as_str().is_some_and(|s| s.trim().is_empty()) {
            continue;
        }
        let resolved = parse(&observed(value)?)?;
        if checked
            .as_ref()
            .is_some_and(|previous| previous != &resolved)
        {
            return None;
        }
        checked = Some(resolved);
    }
    checked
}

fn suggestion(text: &str) -> Option<String> {
    if let Ok(id) = text.parse::<u32>() {
        return suggestion_label(id).map(str::to_owned);
    }
    (5172..=5175)
        .filter_map(suggestion_label)
        .find(|label| norm(label) == norm(text))
        .map(str::to_owned)
}

fn refusal_status(text: &str) -> Option<String> {
    let label = match norm(text).as_str() {
        "5350" | "dong y xet nghiem" => "Đồng ý xét nghiệm",
        "5351" | "su dung ket qua xet nghiem san co" => "Sử dụng kết quả xét nghiệm sẵn có",
        "5352" | "tu choi xet nghiem" => "Từ chối xét nghiệm",
        _ => return None,
    };
    Some(label.into())
}

fn workplace_current(raw: &Map<String, Value>) -> Option<String> {
    // Do not infer this from the reporting filter or an unrelated name-of-organization field.
    let codes = ["NoiCongTac"];
    let id = consistent_observation(raw, &codes, |text| {
        text.parse::<u32>()
            .ok()
            .filter(|&id| id > 0)
            .map(|id| id.to_string())
    });
    if id.is_none()
        && codes.iter().any(|&key| {
            raw.get(key)
                .is_some_and(|v| !v.is_null() && !v.as_str().is_some_and(|s| s.trim().is_empty()))
        })
    {
        return None;
    }
    let displays = ["NoiCongTac_Display", "NoiCongTac-Display"];
    let display = consistent_observation(raw, &displays, |text| Some(text.into()));
    if display.is_none()
        && displays.iter().any(|&key| {
            raw.get(key)
                .is_some_and(|v| !v.is_null() && !v.as_str().is_some_and(|s| s.trim().is_empty()))
        })
    {
        return None;
    }
    if let Some(expected) = id
        .as_deref()
        .and_then(|id| id.parse().ok())
        .and_then(workplace_name)
    {
        if display
            .as_ref()
            .is_some_and(|actual| norm(actual) != norm(expected))
        {
            return None;
        }
        return Some(expected.into());
    }
    display.or_else(|| id.map(|id| format!("Mã {id}")))
}

fn lab_label(key: &str) -> Option<&'static str> {
    Some(match key {
        "NuocTieu_Protein" => "PRO",
        "NuocTieu_Duong" => "GLU.NT",
        "NuocTieu_Cetonic" => "KET",
        "NuocTieu_Bilirubin" => "BIL",
        "NuocTieu_Urobilinogen" => "URO",
        "NuocTieu_NiTrit" => "NIT",
        "NuocTieu_HC" => "ERY",
        "NuocTieu_BC" => "LEU",
        "NuocTieu_pH" => "pH",
        "NuocTieu_TiTrong" => "SG",
        "SinhHoaMau_ALAT_GPT" => "ALT",
        "SinhHoaMau_ASAT_GOT" => "AST",
        "SinhHoaMau_Creatinin" => "CREA",
        "SinhHoaMau_DuongMau" => "GLU",
        "SinhHoaMau_Ure" => "URE",
        "CongThucMau_SLTC" => "PLT",
        "SLBC_lympho" => "LYM#",
        "SLBC_TrungTinh" => "MID#",
        "CongThucMau_SLBC" => "WBC",
        "XNM_RDW" => "RDW-CV",
        "XNM_MCHC" => "MCHC (giá trị Medinet)",
        "XNM_MCH" => "MCH",
        "XNM_MCV" => "MCV",
        "XNM_Hematocrit" => "HCT (%)",
        "XNM_HuyetSacTo" => "HGB (giá trị Medinet)",
        "CongThucMau_SLHC" => "RBC",
        _ => return None,
    })
}

fn decimal(value: &str) -> Option<f64> {
    value
        .replace(',', ".")
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && (0.0..1e20).contains(v))
}

fn lab_value(key: &str, value: &str) -> Option<String> {
    if key == "NuocTieu_NiTrit" {
        return Some(
            match norm(value).as_str() {
                "5120" | "am tinh" | "neg" | "negative" => "Âm tính",
                "5121" | "duong tinh" | "pos" | "positive" => "Dương tính",
                _ => return None,
            }
            .into(),
        );
    }
    if key == "XNM_Hematocrit" {
        let percent = if let Some(label) = value.strip_suffix('%') {
            decimal(label.trim())?
        } else {
            // The saved HCT field is a fraction. Do not assume a unit for out-of-range report values.
            let fraction = decimal(value)?;
            if fraction > 1.0 {
                return None;
            }
            (fraction * 10_000.0).round() / 100.0
        };
        return (percent <= 100.0).then(|| format!("{percent}%"));
    }
    if matches!(
        key,
        "NuocTieu_Protein"
            | "NuocTieu_Duong"
            | "NuocTieu_Cetonic"
            | "NuocTieu_Bilirubin"
            | "NuocTieu_Urobilinogen"
            | "NuocTieu_HC"
            | "NuocTieu_BC"
    ) && matches!(norm(value).as_str(), "am tinh" | "negative" | "neg")
    {
        return Some("Âm tính".into());
    }
    decimal(value).map(|v| v.to_string())
}

fn lab_current(raw: &Map<String, Value>, key: &str) -> Option<String> {
    if key == "NuocTieu_NiTrit" {
        consistent_observation(
            raw,
            &[key, "NuocTieu_NiTrit-Display", "NuocTieu_NiTrit_Display"],
            |s| lab_value(key, s),
        )
    } else {
        consistent_observation(raw, &[key], |s| lab_value(key, s))
    }
}

fn change(field: &str, before: Option<String>, after: String) -> FieldChange {
    FieldChange {
        field: field.into(),
        before,
        after: Some(after),
    }
}

fn billing_current(raw: &Map<String, Value>, keys: &[&str], catalog: Catalog) -> Option<String> {
    consistent_observation(raw, keys, |value| {
        resolve(value, catalog).map(|(_, label)| label.into())
    })
}

pub(super) fn project(
    raw: &Map<String, Value>,
    target: &Target,
    operation: &Operation,
) -> CandidateComparison {
    let changes: Vec<_> = match operation {
        Operation::Conclusion { suggestion: next } => suggestion_label(*next)
            .map(|label| {
                change(
                    "Đề nghị",
                    consistent_observation(
                        raw,
                        &["DeNghi", "DeNghi_Display", "DeNghi-Display"],
                        suggestion,
                    ),
                    label.into(),
                )
            })
            .into_iter()
            .collect(),
        Operation::Workplace {
            workplace,
            exam_method,
            payment,
            ..
        } => [
            workplace
                .and_then(workplace_name)
                .map(|name| change("Nơi công tác", workplace_current(raw), name.into())),
            exam_method.and_then(exam_method_name).map(|name| {
                change(
                    "Hình thức khám",
                    billing_current(
                        raw,
                        &[
                            "HinhThucChiTraKhamSK_ChiTiet",
                            "HinhThucChiTraKhamSK_ChiTiet-Display",
                            "HinhThucChiTraKhamSK_ChiTiet_Display",
                            "HinhThucKham",
                            "HinhThucKham_Display",
                        ],
                        METHOD,
                    ),
                    name.into(),
                )
            }),
            payment.and_then(payment_name).map(|name| {
                change(
                    "Hình thức chi trả",
                    billing_current(
                        raw,
                        &[
                            "HinhThucChiTraKhamSK",
                            "HinhThucChiTraKhamSK_Display",
                            "HinhThucChiTraKhamSK-Display",
                            "HinhThucChiTra",
                            "HinhThucChiTra_Display",
                        ],
                        if target.sample == Sample::M4 {
                            PAYMENT_M4
                        } else {
                            PAYMENT
                        },
                    ),
                    name.into(),
                )
            }),
        ]
        .into_iter()
        .flatten()
        .collect(),
        // The adapter sets only the test status. Possible server-side removal of CLS cannot be enumerated from this report.
        Operation::Refuse => vec![change(
            "Tình trạng xét nghiệm",
            consistent_observation(
                raw,
                &[
                    "TinhTrangThucHienXetNghiem",
                    "TinhTrangThucHienXetNghiem-Display",
                    "TinhTrangThucHienXetNghiem_Display",
                ],
                refusal_status,
            ),
            "Từ chối xét nghiệm".into(),
        )],
        Operation::Cls { fields } => lab_wire(fields, target.sample == Sample::M4)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(key, value)| {
                let label = lab_label(key)?;
                // The saved value comes from the same allowlist and conversion used by the write adapter.
                let next =
                    observed(&value).and_then(|text| lab_value(key, &text).or(Some(text)))?;
                Some(change(label, lab_current(raw, key), next))
            })
            .collect(),
    };
    CandidateComparison {
        candidate_id: target.key(),
        changes,
    }
}
