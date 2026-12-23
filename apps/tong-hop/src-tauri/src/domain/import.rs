#[cfg(any(feature = "desktop", test))]
use super::Tool;
use super::{Upload, bad_input};
use crate::{intake::catalogs, medinet::ApiResult};
use calamine::{Data, Reader, Sheets, Xls, Xlsx};
use chrono::{Datelike, FixedOffset, NaiveDate, Utc};
use regex::Regex;
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, Cursor, Read},
    sync::LazyLock,
};
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

const MAX_FILE: usize = 24 * 1024 * 1024;
pub(super) const MAX_ROWS: usize = 20_000;
const MAX_COLUMNS: usize = 256;
const MAX_HEADER: usize = 20;
const NAMES: &[&str] = &[
    "ho ten",
    "ho va ten",
    "hoten",
    "ten benh nhan",
    "ho ten benh nhan",
    "ho ten nguoi kham",
    "kskdk_hovaten",
];
const IDS: &[&str] = &[
    "cccd",
    "dinh danh ca nhan",
    "dinh danh",
    "so dinh danh",
    "cmnd",
    "so cccd",
    "so cmnd",
    "dinh danh cong dan",
    "kskdk_dinhdanhcanhan",
];
const BIRTH: &[&str] = &["ngay sinh", "ngaysinh", "sinh ngay", "dob", "date of birth"];
const AGE: &[&str] = &["tuoi", "age"];
const SUGGESTION: &[&str] = &["denghi", "de nghi"];

static HTML: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]*>").unwrap());
static DATE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:(\d{4})[-/.](\d{1,2})[-/.](\d{1,2})|(\d{1,2})[-/.](\d{1,2})[-/.](\d{4}))(?:[T ]\d{2}:\d{2}(?::\d{2}(?:\.\d+)?)?(?:Z|[+-]\d{2}:?\d{2})?)?$").unwrap()
});
static PAREN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s*\([^()]*\)\s*").unwrap());
static DECIMAL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\+?(?:[0-9]+(?:[.,][0-9]+)?|[.,][0-9]+)$").unwrap());

pub(super) fn clean(s: &str) -> String {
    s.nfc()
        .filter_map(|ch| match ch {
            '\u{200b}'..='\u{200d}' | '\u{2060}' | '\u{feff}' => None,
            '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => Some(' '),
            c if c.is_control() || c.is_whitespace() => Some(' '),
            c => Some(c),
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub(crate) fn plain(s: &str) -> String {
    plain_unbounded(s).chars().take(250).collect()
}

pub(super) fn plain_unbounded(s: &str) -> String {
    let no_html = HTML.replace_all(s, "");
    clean(
        &no_html
            .replace("&nbsp;", " ")
            .replace("&#160;", " ")
            .replace("&amp;", "&")
            .replace("&lt;", "")
            .replace("&gt;", "")
            .replace("&#60;", "")
            .replace("&#62;", "")
            .replace("&quot;", "\"")
            .replace("&#39;", "'")
            .replace(['<', '>'], ""),
    )
}

pub(super) fn norm(s: &str) -> String {
    clean(s)
        .nfd()
        .filter(|ch| !is_combining_mark(*ch))
        .flat_map(|ch| {
            if matches!(ch, 'đ' | 'Đ') {
                'd'.to_lowercase()
            } else {
                ch.to_lowercase()
            }
        })
        .collect()
}

pub(crate) fn identity(s: &str) -> Option<String> {
    let s = clean(s);
    let s = s.strip_prefix(['\'', '’']).unwrap_or(&s);
    let s = s
        .rsplit_once('.')
        .filter(|(_, tail)| !tail.is_empty() && tail.bytes().all(|b| b == b'0'))
        .map(|(a, _)| a)
        .unwrap_or(s);
    if s.starts_with([' ', '.', '-']) || s.ends_with([' ', '.', '-']) || s.is_empty() {
        return None;
    }
    let mut digits = String::new();
    let mut separator = false;
    for b in s.bytes() {
        if b.is_ascii_digit() {
            digits.push(char::from(b));
            separator = false;
        } else if matches!(b, b' ' | b'.' | b'-') && !separator {
            separator = true;
        } else {
            return None;
        }
    }
    (9..=12)
        .contains(&digits.len())
        .then(|| format!("{:0>12}", digits))
}

pub(super) fn date(s: &str) -> Option<NaiveDate> {
    let capture = DATE.captures(s.trim())?;
    let get = |i| capture.get(i).map(|m: regex::Match<'_>| m.as_str());
    let (y, m, d) = match get(1) {
        Some(y) => (y, get(2)?, get(3)?),
        None => (get(6)?, get(5)?, get(4)?),
    };
    let year = y.parse().ok()?;
    if !(1900..=2100).contains(&year) {
        return None;
    }
    NaiveDate::from_ymd_opt(year, m.parse().ok()?, d.parse().ok()?)
}

fn birth_date(s: &str) -> Option<NaiveDate> {
    if let Some(parsed) = date(s) {
        return Some(parsed);
    }
    if s.len() == 4 {
        let year = s.parse().ok()?;
        return (1900..=2100)
            .contains(&year)
            .then(|| NaiveDate::from_ymd_opt(year, 7, 1))
            .flatten();
    }
    None
}

pub(super) fn today() -> NaiveDate {
    Utc::now()
        .with_timezone(&FixedOffset::east_opt(7 * 3600).unwrap())
        .date_naive()
}

pub(super) fn patient_age(age: &str, birth: &str, today: NaiveDate) -> Option<u32> {
    age_at(age, birth_date(birth), today)
}
fn parse_age(age: &str) -> Option<u32> {
    let age = norm(age);
    let age = age
        .strip_suffix(" tuoi")
        .or_else(|| age.strip_suffix(" years"))
        .or_else(|| age.strip_suffix(" year"))
        .unwrap_or(&age);
    age.parse::<u32>().ok().filter(|&age| age <= 120)
}
fn birth_age(birth: NaiveDate, today: NaiveDate) -> Option<u32> {
    let diff = today.year()
        - birth.year()
        - i32::from((today.month(), today.day()) < (birth.month(), birth.day()));
    (0..=120).contains(&diff).then_some(diff as u32)
}

fn age_at(age: &str, birth: Option<NaiveDate>, today: NaiveDate) -> Option<u32> {
    parse_age(age).or_else(|| birth.and_then(|date| birth_age(date, today)))
}

pub(crate) fn suggestion_label(id: u32) -> Option<&'static str> {
    Some(match id {
        5172 => "Bình thường, hẹn khám định kỳ lần sau",
        5173 => "Có yếu tố nguy cơ, cần theo dõi thêm",
        5174 => "Đã có bệnh mạn tính, tiếp tục điều trị theo phác đồ/toa cũ",
        5175 => "Chuyển tuyến, khám chuyên khoa",
        _ => return None,
    })
}
pub(crate) fn suggestion(s: &str) -> Option<u32> {
    let s = s.trim();
    if let Ok(number) = s.parse::<f64>() {
        return match number {
            n if (1.0..=4.0).contains(&n) && n.fract() == 0.0 => Some(5171 + n as u32),
            n if (5172.0..=5175.0).contains(&n) && n.fract() == 0.0 => Some(n as u32),
            _ => None,
        };
    }
    let label = norm(s);
    (5172..=5175).find(|&id| suggestion_label(id).is_some_and(|name| norm(name) == label))
}

#[cfg(test)]
#[test]
fn conclusion_suggestion_accepts_complete_labels_and_legacy_ids() {
    for id in 5172..=5175 {
        assert_eq!(suggestion(suggestion_label(id).unwrap()), Some(id));
        assert_eq!(suggestion(&(id - 5171).to_string()), Some(id));
        assert_eq!(suggestion(&id.to_string()), Some(id));
    }
    assert_eq!(suggestion("  CHUYEN TUYEN, KHAM CHUYEN KHOA "), Some(5175));
    assert_eq!(suggestion("Chuyển tuyến"), None);
    assert_eq!(suggestion(""), None);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Lab {
    Qual,
    Nit,
    Direct,
    NumberBox,
    Hct,
    TimesTen,
}
// Source-column names, API field order/type, and the historically documented unit conversions.
const LABS: &[(&[&str], &str, Lab)] = &[
    (&["pro"], "NuocTieu_Protein", Lab::Qual),
    (&["glu.nt"], "NuocTieu_Duong", Lab::Qual),
    (&["ket"], "NuocTieu_Cetonic", Lab::Qual),
    (&["bil"], "NuocTieu_Bilirubin", Lab::Qual),
    (&["uro"], "NuocTieu_Urobilinogen", Lab::Qual),
    (&["nit"], "NuocTieu_NiTrit", Lab::Nit),
    (&["ery"], "NuocTieu_HC", Lab::Qual),
    (&["leu"], "NuocTieu_BC", Lab::Qual),
    (&["ph"], "NuocTieu_pH", Lab::Direct),
    (&["sg"], "NuocTieu_TiTrong", Lab::Direct),
    (&["alt"], "SinhHoaMau_ALAT_GPT", Lab::NumberBox),
    (&["ast"], "SinhHoaMau_ASAT_GOT", Lab::NumberBox),
    (&["crea", "crea1"], "SinhHoaMau_Creatinin", Lab::NumberBox),
    (&["glu", "glu.mm"], "SinhHoaMau_DuongMau", Lab::NumberBox),
    (&["ure"], "SinhHoaMau_Ure", Lab::NumberBox),
    (&["plt"], "CongThucMau_SLTC", Lab::NumberBox),
    (&["lym#"], "SLBC_lympho", Lab::NumberBox),
    (&["mid#"], "SLBC_TrungTinh", Lab::NumberBox),
    (&["wbc"], "CongThucMau_SLBC", Lab::NumberBox),
    (&["rdw-cv"], "XNM_RDW", Lab::NumberBox),
    (&["mchc"], "XNM_MCHC", Lab::TimesTen),
    (&["mch"], "XNM_MCH", Lab::NumberBox),
    (&["mcv"], "XNM_MCV", Lab::NumberBox),
    (&["hct"], "XNM_Hematocrit", Lab::Hct),
    (&["hgb"], "XNM_HuyetSacTo", Lab::TimesTen),
    (&["rbc"], "CongThucMau_SLHC", Lab::NumberBox),
];

fn read_decimal(s: &str) -> Option<f64> {
    if !DECIMAL.is_match(s) {
        return None;
    }
    let number = s.replace(',', ".").parse::<f64>().ok()?;
    (number.is_finite() && number < 1e20).then_some(number)
}
fn parse_lab(s: &str, k: Lab, spreadsheet: bool) -> Option<Value> {
    let s = clean(&PAREN.replace_all(s, " "));
    let n = norm(&s);
    let negative = matches!(
        n.as_str(),
        "neg" | "negative" | "norm" | "normal" | "am tinh"
    );
    let positive = matches!(n.as_str(), "pos" | "positive" | "duong tinh");
    if k == Lab::Nit {
        return if negative {
            Some(json!(5120))
        } else if positive {
            Some(json!(5121))
        } else {
            None
        };
    }
    if k == Lab::Qual && negative {
        return Some(json!("Negative"));
    }
    if k == Lab::Qual && positive {
        return Some(json!(1));
    }
    let explicit_percent = s.strip_suffix('%').filter(|_| k == Lab::Hct);
    let numeric = read_decimal(explicit_percent.map(str::trim).unwrap_or(&s))?;
    // Calamine exposes the underlying Excel number, not its display format. A value such as
    // 0.4 can mean 40% formatted or 0.4 percent plain; don't guess how to scale it.
    if k == Lab::Hct && spreadsheet && explicit_percent.is_none() && (0.0..=1.0).contains(&numeric)
    {
        return None;
    }
    Some(match k {
        Lab::Hct => json!(((numeric * 100.0).round() / 10_000.0).to_string()),
        Lab::TimesTen => json!((numeric * 10.0).round().to_string()),
        Lab::NumberBox => json!(s),
        _ => json!(numeric),
    })
}
pub(super) fn lab_wire(
    values: &Map<String, Value>,
    numeric: bool,
) -> Option<Vec<(&'static str, Value)>> {
    let mut out = Vec::with_capacity(values.len());
    for &(_, key, kind) in LABS {
        let Some(value) = values.get(key) else {
            continue;
        };
        if kind == Lab::Nit {
            let display = match value.as_u64() {
                Some(5120) => "Âm Tính",
                Some(5121) => "Dương Tính",
                _ => return None,
            };
            out.push(("NuocTieu_NiTrit-Display", json!(display)));
        }
        let wire = if matches!(kind, Lab::Hct | Lab::NumberBox | Lab::TimesTen) {
            let measurement = read_decimal(value.as_str()?)?;
            if numeric {
                json!(measurement)
            } else {
                value.clone()
            }
        } else if kind == Lab::Qual && value.as_str() == Some("Negative") {
            value.clone()
        } else if value
            .as_f64()
            .is_some_and(|n| n.is_finite() && (0.0..1e20).contains(&n))
        {
            value.clone()
        } else {
            return None;
        };
        out.push((key, wire));
    }
    let allowed_count = out.len() - usize::from(values.contains_key("NuocTieu_NiTrit"));
    (allowed_count == values.len() && allowed_count != 0).then_some(out)
}

#[derive(Debug)]
pub(super) struct ExamRow {
    pub line: usize,
    pub source_line: usize,
    pub name: String,
    pub invalid_name: bool,
    pub invalid_age: bool,
    pub invalid_birth: bool,
    pub cccd: Option<String>,
    pub invalid_id: bool,
    pub age: Option<u32>,
    pub suggestion: Option<u32>,
    pub labs: Map<String, Value>,
    pub invalid_labs: Vec<String>,
    pub has_lab_columns: bool,
}

fn csv_delimiter(data: &str) -> u8 {
    // Try bounded record reads with CSV quoting semantics; at least one recognized header wins.
    [b',', b';', b'\t']
        .into_iter()
        .max_by_key(|delim| {
            let mut reader = csv::ReaderBuilder::new()
                .delimiter(*delim)
                .has_headers(false)
                .flexible(true)
                .from_reader(data.as_bytes());
            reader
                .records()
                .take(MAX_HEADER)
                .filter_map(Result::ok)
                .map(|row| {
                    let known = row
                        .iter()
                        .map(norm)
                        .filter(|s| {
                            [NAMES, IDS, BIRTH, AGE, SUGGESTION]
                                .iter()
                                .any(|a| a.contains(&s.as_str()))
                                || LABS.iter().any(|(a, _, _)| a.contains(&s.as_str()))
                        })
                        .count();
                    (known, row.len())
                })
                .max()
                .unwrap_or_default()
        })
        .unwrap_or(b',')
}

fn bounded_office_archive(bytes: &[u8]) -> ApiResult<()> {
    const MAX_ENTRIES: usize = 2048;
    const MAX_ARCHIVE: u64 = 48 * 1024 * 1024;
    const MAX_ENTRY: u64 = 24 * 1024 * 1024;
    let invalid = || bad_input("Gói Excel hỏng hoặc vượt quá giới hạn dung lượng giải nén.");
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| invalid())?;
    if archive.len() > MAX_ENTRIES {
        return Err(invalid());
    }
    let mut remaining = MAX_ARCHIVE;
    for i in 0..archive.len() {
        let mut file = archive.by_index(i).map_err(|_| invalid())?;
        let declared = file.size();
        let cap = MAX_ENTRY.min(remaining);
        if declared > cap {
            return Err(invalid());
        }
        // Enforce actual inflation bounds, not just ZIP metadata supplied by the file.
        let actual =
            io::copy(&mut (&mut file).take(cap + 1), &mut io::sink()).map_err(|_| invalid())?;
        if actual != declared || actual > cap {
            return Err(invalid());
        }
        remaining -= actual;
    }
    Ok(())
}

pub(super) struct SourceTable {
    pub(super) rows: Vec<Vec<String>>,
    pub(super) lines: Vec<usize>,
    excel: bool,
}

pub(super) fn get_table(upload: &Upload) -> ApiResult<SourceTable> {
    read_table(upload, false)
}

/// Read bounded intake rows with physical source locations and without evaluating formulas.
#[cfg_attr(not(any(feature = "desktop", test)), allow(dead_code))]
pub(crate) fn intake_rows(upload: &Upload) -> ApiResult<Vec<(usize, Vec<String>)>> {
    let table = read_table_for(upload, true, "Dữ liệu")?;
    Ok(table.lines.into_iter().zip(table.rows).collect())
}

fn read_table(upload: &Upload, preserve_text: bool) -> ApiResult<SourceTable> {
    read_table_for(upload, preserve_text, "Mẫu 4")
}

fn read_table_for(
    upload: &Upload,
    preserve_text: bool,
    preferred_sheet: &str,
) -> ApiResult<SourceTable> {
    let ext = upload
        .name
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .unwrap_or_default();
    if !matches!(ext.as_str(), "xlsx" | "xlsm" | "xls" | "csv")
        || upload.bytes.is_empty()
        || upload.bytes.len() > MAX_FILE
    {
        return Err(bad_input(
            "Chọn file XLSX, XLSM, XLS hoặc CSV (tối đa 24 MB).",
        ));
    }
    let malformed = || bad_input("Không đọc được bảng tính hoặc CSV UTF-8.");
    if ext == "csv" {
        let data = std::str::from_utf8(&upload.bytes)
            .map_err(|_| malformed())?
            .trim_start_matches('\u{feff}');
        let mut reader = csv::ReaderBuilder::new()
            .delimiter(csv_delimiter(data))
            .has_headers(false)
            .flexible(true)
            .from_reader(data.as_bytes());
        let mut rows = Vec::new();
        let mut lines = Vec::new();
        let mut offset = 0;
        let mut physical_line = 1;
        for (i, record) in reader.records().enumerate() {
            let record = record.map_err(|_| malformed())?;
            if i >= MAX_ROWS + MAX_HEADER || record.len() > MAX_COLUMNS {
                return Err(bad_input("Bảng CSV vượt quá số dòng hoặc cột cho phép."));
            }
            // csv::Position may point at an ignored empty record or at the LF of an
            // already-consumed CRLF. Count physical lines without changing the logical
            // row number used by already-persisted runs and retry exports.
            if let Some(position) = record.position() {
                let bytes = data.as_bytes();
                let start = position.byte() as usize;
                while let Some(&byte) = bytes.get(offset) {
                    if offset >= start && !matches!(byte, b'\r' | b'\n') {
                        break;
                    }
                    if byte == b'\r'
                        || (byte == b'\n' && (offset == 0 || bytes[offset - 1] != b'\r'))
                    {
                        physical_line += 1;
                    }
                    offset += 1;
                }
            }
            lines.push(physical_line);
            rows.push(
                record
                    .iter()
                    .map(|c| import_text(c, preserve_text))
                    .collect(),
            );
        }
        return Ok(SourceTable {
            rows,
            lines,
            excel: false,
        });
    }
    let reader = Cursor::new(upload.bytes.as_slice());
    let mut book = if ext == "xls" {
        Sheets::Xls(Xls::new(reader).map_err(|_| malformed())?)
    } else {
        bounded_office_archive(&upload.bytes)?;
        Sheets::Xlsx(Xlsx::new(reader).map_err(|_| malformed())?)
    };
    let names = book.sheet_names();
    let sheet = names
        .iter()
        .find(|name| name.as_str() == preferred_sheet)
        .or_else(|| names.first())
        .ok_or_else(malformed)?;
    let data = book.worksheet_range(sheet).map_err(|_| malformed())?;
    let formulas = book.worksheet_formula(sheet).map_err(|_| malformed())?;
    let bottom = [data.end(), formulas.end()]
        .into_iter()
        .flatten()
        .fold((0, 0), |(r, c), (nr, nc)| (r.max(nr), c.max(nc)));
    if bottom.0 as usize >= MAX_ROWS + MAX_HEADER || bottom.1 as usize >= MAX_COLUMNS {
        return Err(bad_input("Bảng Excel vượt quá số dòng hoặc cột cho phép."));
    }
    let cell = |value: &Data| -> String {
        match value {
            Data::Empty => String::new(),
            Data::Error(_) => "#CELL!".into(),
            Data::DateTime(dt) => dt.as_datetime().map_or_else(
                || "#CELL!".into(),
                |date| date.format("%d/%m/%Y").to_string(),
            ),
            Data::String(s) | Data::DateTimeIso(s) | Data::DurationIso(s) => {
                import_text(s, preserve_text)
            }
            Data::Int(v) => v.to_string(),
            Data::Float(v) => {
                if v.is_finite() {
                    v.to_string()
                } else {
                    "#CELL!".into()
                }
            }
            Data::Bool(v) => v.to_string(),
        }
    };
    let rows = (0..=bottom.0)
        .map(|r| {
            (0..=bottom.1)
                .map(|c| {
                    if formulas.get_value((r, c)).is_some_and(|f| !f.is_empty()) {
                        return "#CELL!".into();
                    }
                    data.get_value((r, c)).map(cell).unwrap_or_default()
                })
                .collect()
        })
        .collect();
    let lines = (1..=bottom.0 as usize + 1).collect();
    Ok(SourceTable {
        rows,
        lines,
        excel: true,
    })
}

fn import_text(value: &str, preserve_text: bool) -> String {
    if value.len() > 4096 {
        "#CELL!".into()
    } else if preserve_text {
        value.to_owned()
    } else {
        clean(value)
    }
}

fn has(headers: &[String], keys: &[&str]) -> Option<usize> {
    headers.iter().position(|s| keys.contains(&s.as_str()))
}
fn at(row: &[String], idx: Option<usize>) -> &str {
    idx.and_then(|i| row.get(i)).map_or("", String::as_str)
}

fn exam_header(table: &[Vec<String>], conclusion: bool) -> ApiResult<(usize, Vec<String>)> {
    table
        .iter()
        .take(MAX_HEADER)
        .enumerate()
        .find_map(|(idx, row)| {
            let h: Vec<String> = row.iter().map(|c| norm(c)).collect();
            (if conclusion {
                has(&h, IDS).is_some() && has(&h, SUGGESTION).is_some()
            } else {
                has(&h, NAMES).is_some()
            } && (has(&h, AGE).is_some() || has(&h, BIRTH).is_some()))
            .then_some((idx, h))
        })
        .ok_or_else(|| {
            bad_input(if conclusion {
                "Thiếu cột CCCD, Đề nghị hoặc Tuổi/Ngày sinh."
            } else {
                "Thiếu cột Họ tên hoặc Tuổi/Ngày sinh."
            })
        })
}

pub(super) struct ExamTable {
    pub(super) header_line: usize,
    pub(super) ambiguous_columns: Vec<&'static str>,
    pub(super) rows: Vec<ExamRow>,
}

pub(super) fn exams(
    upload: Option<&Upload>,
    conclusion: bool,
    today: NaiveDate,
) -> ApiResult<Vec<ExamRow>> {
    Ok(exam_table(upload, conclusion, today)?.rows)
}

pub(super) fn exam_table(
    upload: Option<&Upload>,
    conclusion: bool,
    today: NaiveDate,
) -> ApiResult<ExamTable> {
    let SourceTable {
        rows: table,
        lines,
        excel,
    } = get_table(upload.ok_or_else(|| bad_input("Chọn file Excel hoặc CSV trước."))?)?;
    let (start, header) = exam_header(&table, conclusion)?;
    let ambiguous_columns = [
        (IDS, "CCCD/CMND"),
        (NAMES, "Họ tên"),
        (BIRTH, "Ngày sinh"),
        (AGE, "Tuổi"),
        (SUGGESTION, "Đề nghị"),
    ]
    .into_iter()
    .filter_map(|(aliases, label)| {
        let used = conclusion || aliases != SUGGESTION;
        (used
            && header
                .iter()
                .filter(|value| aliases.contains(&value.as_str()))
                .count()
                > 1)
        .then_some(label)
    })
    .collect();
    let (id_col, name_col, birth_col, age_col, suggest_col) = (
        has(&header, IDS),
        has(&header, NAMES),
        has(&header, BIRTH),
        has(&header, AGE),
        has(&header, SUGGESTION),
    );
    let lab_columns: Vec<_> = if conclusion {
        Vec::new()
    } else {
        LABS.iter()
            .filter_map(|(aliases, key, kind)| {
                let hits: Vec<usize> = header
                    .iter()
                    .enumerate()
                    .filter_map(|(i, h)| aliases.contains(&h.as_str()).then_some(i))
                    .collect();
                (!hits.is_empty()).then_some((aliases, key, kind, hits))
            })
            .collect()
    };
    let mut imported = Vec::new();
    for (i, row) in table.iter().enumerate().skip(start + 1) {
        if row.iter().all(String::is_empty) {
            continue;
        }
        let raw_id = at(row, id_col);
        let cccd = identity(raw_id);
        let invalid_id = cccd.is_none() && !raw_id.is_empty();
        let mut labs = Map::new();
        let mut invalid_labs = Vec::new();
        for (aliases, key, kind, indexes) in &lab_columns {
            let mut parsed = indexes
                .iter()
                .filter_map(|j| row.get(*j))
                .filter(|s| !s.is_empty())
                .map(|s| parse_lab(s, **kind, excel));
            let Some(first) = parsed.next() else { continue };
            let matches = |v: Option<Value>| match (&first, &v) {
                (Some(Value::String(a)), Some(Value::String(b)))
                    if matches!(**kind, Lab::NumberBox | Lab::Hct | Lab::TimesTen) =>
                {
                    read_decimal(a) == read_decimal(b)
                }
                _ => first == v,
            };
            if first.is_none() || !parsed.all(matches) {
                invalid_labs.push(aliases.join("/"));
            } else if let Some(value) = first {
                labs.insert((**key).to_owned(), value);
            }
        }
        let raw_name = at(row, name_col);
        let raw_age = at(row, age_col);
        let raw_birth = at(row, birth_col);
        let age = parse_age(raw_age);
        let from_birth = birth_date(raw_birth).and_then(|date| birth_age(date, today));
        imported.push(ExamRow {
            line: i + 1,
            source_line: lines[i],
            name: plain(raw_name),
            invalid_name: raw_name == "#CELL!",
            invalid_age: !raw_age.is_empty() && age.is_none(),
            invalid_birth: !raw_birth.is_empty() && from_birth.is_none(),
            cccd,
            invalid_id,
            age: age.or(from_birth),
            suggestion: suggestion(at(row, suggest_col)),
            labs,
            invalid_labs,
            has_lab_columns: !lab_columns.is_empty(),
        });
    }
    if imported.is_empty() || imported.len() > MAX_ROWS {
        return Err(bad_input("File phải có từ 1 đến 20.000 dòng dữ liệu."));
    }
    Ok(ExamTable {
        header_line: lines[start],
        ambiguous_columns,
        rows: imported,
    })
}

pub(super) fn identity_header(rows: &[Vec<String>]) -> Option<(usize, usize, bool)> {
    rows.iter()
        .take(MAX_HEADER)
        .enumerate()
        .find_map(|(i, row)| {
            let hits: Vec<usize> = row
                .iter()
                .enumerate()
                .filter_map(|(j, value)| IDS.contains(&norm(value).as_str()).then_some(j))
                .collect();
            hits.first().map(|&col| (i, col, hits.len() > 1))
        })
}

#[cfg(any(feature = "desktop", test))]
pub(crate) struct RetryTable {
    pub(crate) header_index: usize,
    pub(crate) id_col: Option<usize>,
    pub(crate) name_col: Option<usize>,
    pub(crate) rows: Vec<Vec<String>>,
}

#[cfg(any(feature = "desktop", test))]
pub(crate) fn retry_table(upload: &Upload, tool: Tool) -> ApiResult<RetryTable> {
    // Raw text for correction files; the parser for a new run applies exactly the same
    // normalization used for these column matches.
    let SourceTable { rows, .. } = read_table(upload, true)?;
    let (header_index, id_col, name_col) = match tool {
        Tool::Conclusion | Tool::Cls => {
            let (index, header) = exam_header(&rows, tool == Tool::Conclusion)?;
            (index, has(&header, IDS), has(&header, NAMES))
        }
        Tool::Lookup | Tool::Workplace => {
            let (index, column, _) = identity_header(&rows)
                .ok_or_else(|| bad_input("File nguồn thiếu hàng tiêu đề CCCD/CMND."))?;
            (index, Some(column), None)
        }
    };
    Ok(RetryTable {
        header_index,
        id_col,
        name_col,
        rows,
    })
}

pub(crate) const ADMIN_HEADERS: &[&str] = &["CCCD", "Hình thức khám", "Hình thức chi trả"];
const ADMIN_METHOD_HEADERS: &[&str] = &[
    "hinh thuc kham",
    "hinh thuc kham suc khoe",
    "hinhthuckham",
    "hinhthucchitrakhamsk_chitiet",
];
const ADMIN_PAYMENT_HEADERS: &[&str] = &[
    "hinh thuc chi tra",
    "hinh thuc chi tra kham suc khoe",
    "hinh thuc chi tra kham sk",
    "hinhthucchitra",
    "hinhthucchitrakhamsk",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct AdminRow {
    pub(super) identity: String,
    pub(super) workplace: Option<u32>,
    pub(super) exam_method: Option<u32>,
    pub(super) payment: Option<u32>,
}

impl AdminRow {
    fn has_changes(&self) -> bool {
        self.workplace.is_some() || self.exam_method.is_some() || self.payment.is_some()
    }
}

#[derive(Clone, Copy)]
pub(super) enum AdminSource {
    List,
    File,
}

impl AdminSource {
    fn label(self) -> &'static str {
        match self {
            Self::List => "danh sách",
            Self::File => "tệp",
        }
    }
}

#[derive(Default)]
pub(super) struct AdminReport {
    pub(super) total_rows: usize,
    pub(super) valid_rows: usize,
    pub(super) skipped_rows: usize,
    errors: usize,
    rows: Vec<AdminRow>,
}

#[derive(Clone, Copy, Default)]
struct AdminColumns {
    method: Option<usize>,
    payment: Option<usize>,
}

fn admin_columns(header: &[String]) -> Result<AdminColumns, &'static str> {
    let unique = |aliases: &[&str], error| {
        let mut hits = header
            .iter()
            .enumerate()
            .filter(|(_, value)| aliases.contains(&value.as_str()))
            .map(|(i, _)| i);
        let column = hits.next();
        if hits.next().is_some() {
            Err(error)
        } else {
            Ok(column)
        }
    };
    Ok(AdminColumns {
        method: unique(
            ADMIN_METHOD_HEADERS,
            "Có nhiều cột Hình thức khám. Chỉ giữ một cột.",
        )?,
        payment: unique(
            ADMIN_PAYMENT_HEADERS,
            "Có nhiều cột Hình thức chi trả. Chỉ giữ một cột.",
        )?,
    })
}

fn admin_cell(raw: &str, resolve: impl FnOnce(&str) -> Option<u32>) -> Result<Option<u32>, ()> {
    let value = clean(raw);
    if value.is_empty() {
        return Ok(None);
    }
    if value.starts_with(['=', '+', '-', '@', '＝', '＋', '－', '＠']) {
        return Err(());
    }
    resolve(&value).map(Some).ok_or(())
}

fn admin_method_cell(raw: &str) -> Result<Option<u32>, ()> {
    admin_cell(raw, |value| {
        catalogs::resolve(value, catalogs::METHOD).map(|(id, _)| id)
    })
}

fn admin_payment_cell(raw: &str) -> Result<Option<u32>, ()> {
    admin_cell(raw, catalogs::admin_payment_input)
}

#[cfg(any(feature = "desktop", test))]
pub(crate) fn admin_file_values(
    header: &[String],
    row: &[String],
) -> ApiResult<(Option<u32>, Option<u32>)> {
    let normalized: Vec<_> = header.iter().map(|cell| norm(cell)).collect();
    let columns = admin_columns(&normalized).map_err(bad_input)?;
    let method = admin_method_cell(at(row, columns.method))
        .map_err(|()| bad_input("Hình thức khám không có trong danh mục."))?;
    let payment = admin_payment_cell(at(row, columns.payment))
        .map_err(|()| bad_input("Hình thức chi trả không có trong danh mục."))?;
    Ok((method, payment))
}

pub(super) fn admin_report(
    list: Option<&str>,
    file: Option<&Upload>,
    workplace: Option<u32>,
    exam_method: Option<u32>,
    payment: Option<u32>,
    has_extra: bool,
    mut issue: impl FnMut(AdminSource, Option<usize>, bool, String),
) -> AdminReport {
    let mut result = AdminReport::default();
    let mut errors = 0;
    let mut notify = |source: AdminSource, line, blocking, message: String| {
        errors += usize::from(blocking);
        issue(source, line, blocking, message);
    };
    let invalid = |id: Option<u32>, catalog: catalogs::Catalog| {
        id.is_some_and(|v| !catalog.iter().any(|&(id, _)| id == v))
    };
    if workplace.is_some_and(|id| super::workplace_name(id).is_none()) {
        notify(
            AdminSource::List,
            None,
            true,
            "Nơi công tác không hợp lệ.".into(),
        );
    }
    if invalid(exam_method, catalogs::METHOD) {
        notify(
            AdminSource::List,
            None,
            true,
            "Hình thức khám chung không có trong danh mục.".into(),
        );
    }
    let payment = payment.and_then(|id| match admin_payment_cell(&id.to_string()) {
        Ok(canonical) => canonical,
        Err(()) => {
            notify(
                AdminSource::List,
                None,
                true,
                "Hình thức chi trả chung không có trong danh mục.".into(),
            );
            None
        }
    });
    let mut seen = BTreeMap::<String, (AdminSource, usize, usize)>::new();
    let mut add_row = |result: &mut AdminReport,
                       notify: &mut _,
                       source: AdminSource,
                       line,
                       id: &str,
                       choices: (Result<Option<u32>, ()>, Result<Option<u32>, ()>),
                       structured| {
        add_admin_source_row(
            result, &mut seen, notify, source, line, id, workplace, choices, structured,
        );
    };
    let list = list.unwrap_or_default();
    if list.len() > 250_000 {
        notify(
            AdminSource::List,
            None,
            true,
            "Danh sách định danh quá dài.".into(),
        );
    } else {
        for (i, text) in list.lines().enumerate() {
            for id in text
                .split(|ch: char| ch.is_whitespace() || matches!(ch, ',' | ';'))
                .filter(|id| !id.is_empty())
            {
                add_row(
                    &mut result,
                    &mut notify,
                    AdminSource::List,
                    i + 1,
                    id,
                    (Ok(exam_method), Ok(payment)),
                    false,
                );
            }
        }
    }
    if let Some(file) = file {
        match get_table(file) {
            Err(e) => notify(AdminSource::File, None, true, e.message),
            Ok(table) => {
                let layout = match identity_header(&table.rows) {
                    Some((index, col, false)) => {
                        let normalized: Vec<_> =
                            table.rows[index].iter().map(|h| norm(h)).collect();
                        match admin_columns(&normalized) {
                            Ok(columns) => Some((index + 1, col, columns)),
                            Err(message) => {
                                notify(
                                    AdminSource::File,
                                    Some(table.lines[index]),
                                    true,
                                    message.into(),
                                );
                                None
                            }
                        }
                    }
                    Some((index, _, true)) => {
                        notify(
                            AdminSource::File,
                            Some(table.lines[index]),
                            true,
                            "Có nhiều cột CCCD/CMND. Chỉ giữ một cột định danh.".into(),
                        );
                        None
                    }
                    None => {
                        match table
                            .rows
                            .iter()
                            .position(|row| row.iter().any(|cell| !cell.is_empty()))
                        {
                            Some(index) if identity(at(&table.rows[index], Some(0))).is_some() => {
                                notify(AdminSource::File, Some(table.lines[index]), false, "Không có hàng tiêu đề CCCD/CMND; ứng dụng chỉ đọc cột đầu tiên.".into());
                                Some((0, 0, AdminColumns::default()))
                            }
                            Some(index) => {
                                notify(AdminSource::File, Some(table.lines[index]), true, "Cột định danh không được nhận diện. Dùng tiêu đề CCCD hoặc CMND, hoặc tải lại tệp mẫu.".into());
                                None
                            }
                            None => Some((0, 0, AdminColumns::default())),
                        }
                    }
                };
                if let Some((start, id, columns)) = layout {
                    let initial_count = result.total_rows;
                    let structured =
                        !has_extra && (columns.method.is_some() || columns.payment.is_some());
                    for (index, row) in table.rows.iter().enumerate().skip(start) {
                        if row.iter().all(String::is_empty) {
                            continue;
                        }
                        let method = admin_method_cell(at(row, columns.method));
                        let payer = admin_payment_cell(at(row, columns.payment));
                        add_row(
                            &mut result,
                            &mut notify,
                            AdminSource::File,
                            table.lines[index],
                            at(row, Some(id)),
                            (method, payer),
                            structured,
                        );
                    }
                    if result.total_rows == initial_count {
                        notify(
                            AdminSource::File,
                            None,
                            true,
                            "Tệp chưa có dòng định danh.".into(),
                        );
                    }
                }
            }
        }
    }
    if result.total_rows == 0 && file.is_none() && list.len() <= 250_000 {
        notify(
            AdminSource::List,
            None,
            true,
            "Cần ít nhất một CCCD/CMND trong danh sách hoặc tệp.".into(),
        );
    }
    if result.rows.len() > MAX_ROWS {
        notify(
            if file.is_some() {
                AdminSource::File
            } else {
                AdminSource::List
            },
            None,
            true,
            "Mỗi lô chỉ được có tối đa 20.000 định danh khác nhau.".into(),
        );
    }
    result.errors = errors;
    result
}

#[allow(clippy::too_many_arguments)]
fn add_admin_source_row(
    result: &mut AdminReport,
    seen: &mut BTreeMap<String, (AdminSource, usize, usize)>,
    notify: &mut impl FnMut(AdminSource, Option<usize>, bool, String),
    source: AdminSource,
    line: usize,
    raw_id: &str,
    workplace: Option<u32>,
    choices: (Result<Option<u32>, ()>, Result<Option<u32>, ()>),
    structured: bool,
) {
    result.total_rows += 1;
    let id = identity(raw_id);
    if id.is_none() {
        notify(
            source,
            Some(line),
            true,
            if raw_id.is_empty() {
                "Thiếu CCCD/CMND."
            } else {
                "CCCD/CMND không hợp lệ; nhập 9–12 chữ số."
            }
            .into(),
        );
    }
    if choices.0.is_err() {
        notify(
            source,
            Some(line),
            true,
            "Hình thức khám không có trong danh mục; dùng tên đầy đủ hoặc mã 5083, 5084, 5133."
                .into(),
        );
    }
    if choices.1.is_err() {
        notify(
            source,
            Some(line),
            true,
            "Hình thức chi trả không có trong danh mục; dùng tên đầy đủ hoặc mã 4039–4042, 5052–5054.".into(),
        );
    }
    let (Some(identity), Ok(exam_method), Ok(payment)) = (id, choices.0, choices.1) else {
        return;
    };
    let row = AdminRow {
        identity,
        workplace,
        exam_method,
        payment,
    };
    if let Some(&(old_source, old_line, index)) = seen.get(&row.identity) {
        let same = row == result.rows[index];
        if same {
            result.skipped_rows += 1;
        }
        let text = if same {
            "cùng giá trị thay đổi; chỉ dùng lần đầu."
        } else {
            "có giá trị thay đổi xung đột; không ghép các dòng."
        };
        notify(
            source,
            Some(line),
            !same,
            format!(
                "CCCD/CMND trùng dòng {old_line} trong {old_source}: {text}",
                old_source = old_source.label()
            ),
        );
        return;
    }
    if !row.has_changes() && structured {
        result.skipped_rows += 1;
        notify(
            source,
            Some(line),
            false,
            "Dòng không có mục cần đổi nếu không chọn Nơi công tác chung.".into(),
        );
    } else {
        // Source preflight can run before the user selects global options on the next step.
        result.valid_rows += 1;
    }
    seen.insert(row.identity.clone(), (source, line, result.rows.len()));
    result.rows.push(row);
}

pub(super) fn admin_rows(
    list: Option<&str>,
    file: Option<&Upload>,
    workplace: Option<u32>,
    exam_method: Option<u32>,
    payment: Option<u32>,
    has_extra: bool,
) -> ApiResult<Vec<AdminRow>> {
    let mut first_error = None;
    let report = admin_report(
        list,
        file,
        workplace,
        exam_method,
        payment,
        has_extra,
        |source, line, blocking, message| {
            if blocking && first_error.is_none() {
                first_error = Some(if let Some(line) = line {
                    format!("Dòng {line} trong {}: {message}", source.label())
                } else {
                    message
                });
            }
        },
    );
    if report.errors != 0 {
        return Err(bad_input(
            first_error
                .as_deref()
                .unwrap_or("Danh sách hành chính không hợp lệ."),
        ));
    }
    if !has_extra && !report.rows.iter().any(AdminRow::has_changes) {
        return Err(bad_input(
            "Không có mục cần đổi. Chọn Nơi công tác chung hoặc nhập Hình thức khám/chi trả theo nguồn.",
        ));
    }
    Ok(report.rows)
}

#[cfg(test)]
mod admin_input_tests {
    use super::*;

    #[test]
    fn admin_batch_canonicalizes_m4_aliases_and_keeps_blanks() {
        let file = Upload {
            name: "fixture.csv".into(),
            bytes: "CCCD,Hình thức khám,Hình thức chi trả\n000000000001,,5052\n000000000002,,5053\n000000000003,,5054\n000000000004,,4040\n000000000005,5084,\n".as_bytes().into(),
        };
        let rows = admin_rows(
            Some("000000000001"),
            Some(&file),
            None,
            None,
            Some(4039),
            false,
        )
        .unwrap();
        assert_eq!(rows.len(), 5, "duplicate aliases describe the same change");
        assert_eq!(
            rows.iter().map(|r| r.payment).collect::<Vec<_>>(),
            [Some(4039), Some(4041), Some(4042), Some(4040), None]
        );
        assert_eq!(rows[4].exam_method, Some(5084));
    }

    #[test]
    fn retry_projection_canonicalizes_the_same_m4_aliases() {
        let headers = ADMIN_HEADERS
            .iter()
            .map(|s| s.to_string())
            .collect::<Vec<_>>();
        let row = |payer: &str| vec!["000000000001".into(), "".into(), payer.into()];
        assert_eq!(
            admin_file_values(&headers, &row("5054")).unwrap(),
            (None, Some(4042))
        );
        assert_eq!(
            admin_file_values(&headers, &row("Nguồn khác")).unwrap(),
            (None, Some(4042))
        );
        assert_eq!(admin_file_values(&headers, &row("")).unwrap(), (None, None));
        assert!(admin_file_values(&headers, &row("=5054")).is_err());
    }
}

pub(super) fn identities(list: Option<&str>, file: Option<&Upload>) -> ApiResult<Vec<String>> {
    let list = list.unwrap_or_default();
    if list.len() > 250_000 {
        return Err(bad_input("Danh sách định danh quá dài."));
    }
    let mut found = Vec::new();
    let mut seen = BTreeSet::new();
    let mut add = |raw: &str| {
        if let Some(id) = identity(raw) {
            if seen.insert(id.clone()) {
                found.push(id);
            }
        }
    };
    for part in list.split(|ch: char| ch.is_whitespace() || matches!(ch, ',' | ';')) {
        add(part);
    }
    if let Some(file) = file {
        let rows = get_table(file)?.rows;
        let (start, index) = identity_header(&rows).map_or((0, 0), |(h, c, _)| (h + 1, c));
        for row in rows.iter().skip(start) {
            add(at(row, Some(index)));
        }
    }
    if found.is_empty() || found.len() > MAX_ROWS {
        return Err(bad_input("Cần 1–20.000 CCCD/CMND hợp lệ (9–12 chữ số)."));
    }
    Ok(found)
}
