use super::{Upload, bad_input};
use crate::medinet::ApiResult;
use calamine::{Data, Reader, Sheets, Xls, Xlsx};
use chrono::{Datelike, FixedOffset, NaiveDate, Utc};
use regex::Regex;
use serde_json::{Map, Value, json};
use std::{
    collections::BTreeSet,
    io::{self, Cursor, Read},
    sync::LazyLock,
};
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

const MAX_FILE: usize = 15 * 1024 * 1024;
const MAX_ROWS: usize = 5000;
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

pub(super) fn plain(s: &str) -> String {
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
    .chars()
    .take(250)
    .collect()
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

pub(super) fn identity(s: &str) -> Option<String> {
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
fn age_at(age: &str, birth: Option<NaiveDate>, today: NaiveDate) -> Option<u32> {
    let age = norm(age);
    let age = age
        .strip_suffix(" tuoi")
        .or_else(|| age.strip_suffix(" years"))
        .or_else(|| age.strip_suffix(" year"))
        .unwrap_or(&age);
    if let Ok(age) = age.parse::<u32>() {
        if age <= 120 {
            return Some(age);
        }
    }
    let birth = birth?;
    let diff = today.year()
        - birth.year()
        - i32::from((today.month(), today.day()) < (birth.month(), birth.day()));
    (0..=120).contains(&diff).then_some(diff as u32)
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
fn suggestion(s: &str) -> Option<u32> {
    let code = match s.parse::<f64>().ok()? {
        n if (1.0..=4.0).contains(&n) && n.fract() == 0.0 => 5171 + n as u32,
        n if (5172.0..=5175.0).contains(&n) && n.fract() == 0.0 => n as u32,
        _ => return None,
    };
    Some(code)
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
    pub name: String,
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

fn get_table(upload: &Upload) -> ApiResult<(Vec<Vec<String>>, bool)> {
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
            "Chọn file XLSX, XLSM, XLS hoặc CSV (tối đa 15 MB).",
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
        for (i, record) in reader.records().enumerate() {
            let record = record.map_err(|_| malformed())?;
            if i >= MAX_ROWS + MAX_HEADER || record.len() > MAX_COLUMNS {
                return Err(bad_input("Bảng CSV vượt quá số dòng hoặc cột cho phép."));
            }
            rows.push(
                record
                    .iter()
                    .map(|c| {
                        if c.len() > 4096 {
                            "#CELL!".into()
                        } else {
                            clean(c)
                        }
                    })
                    .collect(),
            );
        }
        return Ok((rows, false));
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
        .find(|name| name.as_str() == "Mẫu 4")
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
                if s.len() > 4096 {
                    "#CELL!".into()
                } else {
                    clean(s)
                }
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
    Ok((rows, true))
}

fn has(headers: &[String], keys: &[&str]) -> Option<usize> {
    headers.iter().position(|s| keys.contains(&s.as_str()))
}
fn at(row: &[String], idx: Option<usize>) -> &str {
    idx.and_then(|i| row.get(i)).map_or("", String::as_str)
}

pub(super) fn exams(
    upload: Option<&Upload>,
    conclusion: bool,
    today: NaiveDate,
) -> ApiResult<Vec<ExamRow>> {
    let (table, excel) =
        get_table(upload.ok_or_else(|| bad_input("Chọn file Excel hoặc CSV trước."))?)?;
    let (start, header) = table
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
        })?;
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
        imported.push(ExamRow {
            line: i + 1,
            name: plain(at(row, name_col)),
            cccd,
            invalid_id,
            age: age_at(at(row, age_col), birth_date(at(row, birth_col)), today),
            suggestion: suggestion(at(row, suggest_col)),
            labs,
            invalid_labs,
            has_lab_columns: !lab_columns.is_empty(),
        });
    }
    if imported.is_empty() || imported.len() > MAX_ROWS {
        return Err(bad_input("File phải có từ 1 đến 5.000 dòng dữ liệu."));
    }
    Ok(imported)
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
        let (rows, _) = get_table(file)?;
        let h = rows
            .iter()
            .take(MAX_HEADER)
            .enumerate()
            .find_map(|(i, row)| {
                has(&row.iter().map(|c| norm(c)).collect::<Vec<_>>(), IDS).map(|col| (i, col))
            });
        let (start, index) = h.map_or((0, 0), |(h, c)| (h + 1, c));
        for row in rows.iter().skip(start) {
            add(at(row, Some(index)));
        }
    }
    if found.is_empty() || found.len() > MAX_ROWS {
        return Err(bad_input("Cần 1–5.000 CCCD/CMND hợp lệ (9–12 chữ số)."));
    }
    Ok(found)
}
