//! Offline input for a draft in the single supported `mauphieudk` form.
//! Catalog choices remain text until the owner validates them against captured or trusted data.

use crate::{
    domain::{Upload, import::intake_rows},
    medinet::{ApiError, ApiResult},
};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use unicode_normalization::UnicodeNormalization;

pub(crate) const HEADERS: [&str; 14] = [
    "CCCD",
    "Họ tên",
    "Ngày sinh",
    "Giới tính",
    "Số điện thoại",
    "Địa chỉ",
    "Tỉnh/Thành",
    "Xã/Phường",
    "Ngày khám",
    "Đối tượng",
    "Địa điểm khám",
    "Chi trả",
    "Hình thức khám",
    "Tình trạng xét nghiệm",
];
const MAX_ROWS: usize = 20_000;
const MAX_ISSUES: usize = 500;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct IntakeRow {
    pub(super) line: usize,
    pub(super) cccd: String,
    pub(super) full_name: String,
    pub(super) birth_date: String,
    pub(super) gender: String,
    pub(super) phone: String,
    pub(super) address: String,
    pub(super) province: String,
    pub(super) ward: String,
    pub(super) exam_date: String,
    pub(super) subject: String,
    pub(super) location: String,
    pub(super) payment: String,
    pub(super) exam_method: String,
    pub(super) lab_status: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct IntakeIssue {
    pub(super) line: usize,
    pub(super) message: String,
}

/// Manually typed input for a single row. Same fields and validation as one
/// spreadsheet row so the manual form cannot bypass any local rule.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ManualRow {
    pub(crate) cccd: String,
    pub(crate) full_name: String,
    pub(crate) birth_date: String,
    pub(crate) gender: String,
    pub(crate) phone: String,
    pub(crate) address: String,
    pub(crate) province: String,
    pub(crate) ward: String,
    pub(crate) exam_date: String,
    pub(crate) subject: String,
    pub(crate) location: String,
    pub(crate) payment: String,
    pub(crate) exam_method: String,
    pub(crate) lab_status: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct IntakeImport {
    pub(super) rows: Vec<IntakeRow>,
    pub(super) issues: Vec<IntakeIssue>,
    pub(super) error_count: usize,
    pub(super) total_rows: usize,
}

impl IntakeImport {
    fn error(&mut self, line: usize, message: String) {
        self.error_count += 1;
        if self.issues.len() < MAX_ISSUES {
            self.issues.push(IntakeIssue { line, message });
        }
    }
}

fn input_error(message: impl Into<String>) -> ApiError {
    ApiError {
        code: "invalid-input",
        message: message.into(),
    }
}

fn header_key(s: &str) -> String {
    s.trim().nfc().flat_map(char::to_lowercase).collect()
}

fn header_map(header: &[String]) -> ApiResult<[usize; HEADERS.len()]> {
    let keys: Vec<_> = header.iter().map(|s| header_key(s)).collect();
    let mut result = [0; HEADERS.len()];
    let mut missing = Vec::new();
    for (position, field) in HEADERS.iter().enumerate() {
        let key = header_key(field);
        let mut matches = keys.iter().enumerate().filter(|(_, value)| **value == key);
        let Some((index, _)) = matches.next() else {
            missing.push(*field);
            continue;
        };
        if matches.next().is_some() {
            return Err(input_error(format!(
                "Cột {field} xuất hiện nhiều lần trong hàng tiêu đề."
            )));
        }
        result[position] = index;
    }
    if !missing.is_empty() {
        return Err(input_error(format!(
            "Thiếu cột: {}. Hãy dùng đúng hàng tiêu đề của tệp mẫu.",
            missing.join(", ")
        )));
    }
    Ok(result)
}

fn date_value(value: &str) -> Option<NaiveDate> {
    let bytes = value.as_bytes();
    let (format, separators) = match bytes {
        [_, _, b'/', _, _, b'/', _, _, _, _] => ("%d/%m/%Y", [2, 5]),
        [_, _, _, _, b'-', _, _, b'-', _, _] => ("%Y-%m-%d", [4, 7]),
        _ => return None,
    };
    if bytes
        .iter()
        .enumerate()
        .any(|(i, b)| !separators.contains(&i) && !b.is_ascii_digit())
    {
        return None;
    }
    let date = NaiveDate::parse_from_str(value, format).ok()?;
    (date >= NaiveDate::from_ymd_opt(1900, 1, 1)? && date <= NaiveDate::from_ymd_opt(2100, 12, 31)?)
        .then_some(date)
}

fn ascii_digits(s: &str, size: usize) -> bool {
    s.len() == size && s.bytes().all(|byte| byte.is_ascii_digit())
}

fn read_row(
    source: &[String],
    columns: &[usize; HEADERS.len()],
    line: usize,
    report: &mut IntakeImport,
) -> Option<IntakeRow> {
    let mut normalized = columns.map(|i| {
        source
            .get(i)
            .map_or_else(String::new, |value| value.trim().nfc().collect())
    });
    let errors_before = report.error_count;
    for (index, value) in normalized.iter().enumerate() {
        let name = HEADERS[index];
        let message = if value.is_empty() {
            Some(format!("Thiếu {name}."))
        } else if value == "#CELL!"
            || value.starts_with(['=', '+', '-', '@', '＝', '＋', '－', '＠'])
        {
            Some(format!(
                "Ô {name} có công thức hoặc giá trị không đọc được; hãy dán giá trị văn bản."
            ))
        } else if value.chars().any(|c| {
            c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        }) {
            Some(format!(
                "Ô {name} chứa ký tự điều khiển; hãy nhập văn bản một dòng."
            ))
        } else if value.chars().count() > 255 {
            Some(format!("Ô {name} dài hơn 255 ký tự."))
        } else {
            match index {
                0 if !ascii_digits(value, 12) || value.bytes().all(|b| b == b'0') => Some("CCCD phải có đúng 12 chữ số. Hãy giữ cột ở dạng văn bản.".into()),
                1 if !value.chars().any(char::is_alphabetic) => Some("Họ tên phải có ít nhất một chữ cái.".into()),
                2 | 8 if date_value(value).is_none() => Some(format!("{name} không hợp lệ. Dùng dd/mm/yyyy hoặc yyyy-mm-dd.")),
                4 if !ascii_digits(value, 10) || !value.starts_with('0') => Some("Số điện thoại phải có 10 chữ số và bắt đầu bằng 0 trong bản nháp này. Hãy giữ cột ở dạng văn bản.".into()),
                _ => None,
            }
        };
        if let Some(message) = message {
            report.error(line, message);
        }
    }
    if errors_before != report.error_count {
        return None;
    }
    let birth = date_value(&normalized[2])?;
    let exam = date_value(&normalized[8])?;
    if birth > exam {
        report.error(line, "Ngày sinh không được sau ngày khám.".into());
        return None;
    }
    normalized[2] = birth.format("%Y-%m-%d").to_string();
    normalized[8] = exam.format("%Y-%m-%d").to_string();
    let [
        cccd,
        full_name,
        birth_date,
        gender,
        phone,
        address,
        province,
        ward,
        exam_date,
        subject,
        location,
        payment,
        exam_method,
        lab_status,
    ] = normalized;
    Some(IntakeRow {
        line,
        cccd,
        full_name,
        birth_date,
        gender,
        phone,
        address,
        province,
        ward,
        exam_date,
        subject,
        location,
        payment,
        exam_method,
        lab_status,
    })
}

/// Validate and normalize a manually typed row using the exact same rules as a
/// spreadsheet row. Returns all readable messages instead of stopping at the first.
pub(super) fn manual_row(input: ManualRow) -> Result<IntakeRow, Vec<String>> {
    let cells = [
        input.cccd,
        input.full_name,
        input.birth_date,
        input.gender,
        input.phone,
        input.address,
        input.province,
        input.ward,
        input.exam_date,
        input.subject,
        input.location,
        input.payment,
        input.exam_method,
        input.lab_status,
    ]
    .map(|value| value.trim().to_owned());
    let columns: [usize; HEADERS.len()] = std::array::from_fn(|index| index);
    let mut report = IntakeImport {
        rows: Vec::new(),
        issues: Vec::new(),
        error_count: 0,
        total_rows: 1,
    };
    match read_row(&cells, &columns, 1, &mut report) {
        Some(row) if report.error_count == 0 => Ok(row),
        _ => Err(report.issues.into_iter().map(|issue| issue.message).collect()),
    }
}

pub(super) fn inspect(upload: &Upload) -> ApiResult<IntakeImport> {
    let source = intake_rows(upload)?;
    let mut nonempty = source
        .into_iter()
        .filter(|(_, cells)| cells.iter().any(|value| !value.trim().is_empty()));
    let (_, header) = nonempty
        .next()
        .ok_or_else(|| input_error("Tệp chưa có hàng tiêu đề."))?;
    let columns = header_map(&header)?;
    let mut report = IntakeImport {
        rows: Vec::new(),
        issues: Vec::new(),
        error_count: 0,
        total_rows: 0,
    };
    // For this single sample, duplicates share a normalized CCCD and calendar date.
    // Include malformed rows when their identity/date are still parseable, so fixing another cell
    // cannot silently reintroduce a duplicate. Remove every row of a repeated pair from the preview.
    let mut seen = BTreeMap::<(String, NaiveDate), (usize, bool)>::new();
    for (line, cells) in nonempty {
        report.total_rows += 1;
        if report.total_rows > MAX_ROWS {
            return Err(input_error(
                "Tệp tạo phiếu chỉ hỗ trợ tối đa 20.000 dòng dữ liệu.",
            ));
        }
        let id = cells.get(columns[0]).map_or("", |s| s.trim());
        let exam = cells.get(columns[8]).and_then(|s| date_value(s.trim()));
        if let Some(exam) = exam
            && ascii_digits(id, 12)
            && id.bytes().any(|b| b != b'0')
        {
            if let Some((first, already_reported)) = seen.get_mut(&(id.to_owned(), exam)) {
                let duplicates = "Trùng CCCD và ngày khám trong tệp này";
                if !*already_reported {
                    report.error(*first, format!("{duplicates} với dòng {line}."));
                    *already_reported = true;
                }
                report.error(line, format!("{duplicates} với dòng {first}."));
            } else {
                seen.insert((id.to_owned(), exam), (line, false));
            }
        }
        if let Some(row) = read_row(&cells, &columns, line, &mut report) {
            report.rows.push(row);
        }
    }
    if report.total_rows == 0 {
        return Err(input_error("Tệp chưa có dòng dữ liệu dưới hàng tiêu đề."));
    }
    report.rows.retain(|row| {
        !date_value(&row.exam_date)
            .and_then(|exam| seen.get(&(row.cccd.clone(), exam)))
            .is_some_and(|(_, duplicate)| *duplicate)
    });
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};
    use zip::{ZipWriter, write::SimpleFileOptions};

    const GOOD: &str = "000000000123,Hồ Sơ Thử,03/01/1980,Nữ,0000000001,Địa chỉ giả lập,50,9,03/01/2026,1,4052,4041,5133,5350";
    const GOOD_ISO: &str = "000000000123,Hồ Sơ Thử,1980-01-03,Nữ,0000000001,Địa chỉ giả lập,50,9,2026-01-03,1,4052,4041,5133,5350";

    fn csv(content: String) -> Upload {
        Upload {
            name: "mau-gia.csv".into(),
            bytes: content.into_bytes(),
        }
    }

    #[test]
    fn good_csv_preserves_identifiers_and_normalizes_dates() {
        let report = inspect(&csv(format!(
            "\u{feff}{}\r\n\r\n{GOOD}\r\n",
            HEADERS.join(",")
        )))
        .unwrap();
        assert_eq!((report.error_count, report.total_rows), (0, 1));
        let row = &report.rows[0];
        assert_eq!(row.line, 3);
        assert_eq!(row.cccd, "000000000123");
        assert_eq!(row.phone, "0000000001");
        assert_eq!(row.birth_date, "1980-01-03");
        assert_eq!(row.exam_date, "2026-01-03");
        assert_eq!(row.gender, "Nữ");
        assert_eq!(row.lab_status, "5350");
    }

    #[test]
    fn same_id_and_day_is_blocked_even_if_one_row_has_other_errors() {
        let wrong = GOOD_ISO.replace("0000000001,", "=1+1,");
        let another_day = GOOD_ISO.replace("2026-01-03", "2026-01-04");
        let report = inspect(&csv(format!(
            "{}\n{GOOD}\n\n{wrong}\n{another_day}",
            HEADERS.join(",")
        )))
        .unwrap();
        assert_eq!((report.error_count, report.total_rows), (3, 3));
        assert_eq!(
            report.rows.iter().map(|row| row.line).collect::<Vec<_>>(),
            [5]
        );
        assert_eq!(
            report
                .issues
                .iter()
                .map(|issue| issue.line)
                .collect::<Vec<_>>(),
            [2, 4, 4]
        );
        assert!(report.issues.iter().all(
            |issue| !issue.message.contains("000000000123") && !issue.message.contains("=1+1")
        ));
    }

    #[test]
    fn invalid_dates_blank_status_and_header_errors_fail_closed() {
        let no_status = GOOD.rsplit_once(',').unwrap().0;
        let bad_date = GOOD.replace("03/01/1980", "31/02/1980");
        let date_order = GOOD.replace("03/01/1980", "04/01/2026");
        let report = inspect(&csv(format!(
            "{}\n{no_status}\n{bad_date}\n{date_order}",
            HEADERS.join(",")
        )))
        .unwrap();
        assert!(report.rows.is_empty());
        assert!(
            report
                .issues
                .iter()
                .any(|issue| issue.message.contains("Thiếu Tình trạng"))
        );
        assert!(
            report
                .issues
                .iter()
                .any(|issue| issue.message.contains("Ngày sinh không hợp lệ"))
        );
        assert!(
            report
                .issues
                .iter()
                .any(|issue| issue.message.contains("Ngày sinh không được sau"))
        );
        let duplicate = csv(format!("{},CCCD\n{GOOD}\n", HEADERS.join(",")));
        let missing = csv(format!("{}\n{GOOD}\n", HEADERS[..13].join(",")));
        assert!(
            inspect(&duplicate)
                .err()
                .unwrap()
                .message
                .contains("nhiều lần")
        );
        assert!(
            inspect(&missing)
                .err()
                .unwrap()
                .message
                .contains("Thiếu cột")
        );
    }

    #[test]
    fn xlsx_formula_is_not_read_as_its_cached_valid_phone() {
        let cells = |values: &[&str], line: usize| -> String {
            values
                .iter()
                .enumerate()
                .map(|(i, value)| {
                    let col = char::from(b'A' + u8::try_from(i).unwrap());
                    if line == 2 && col == 'E' {
                        return format!(
                            r#"<c r="E2" t="str"><f>TEXT(1,"0000000000")</f><v>{value}</v></c>"#
                        );
                    }
                    format!(r#"<c r="{col}{line}" t="inlineStr"><is><t>{value}</t></is></c>"#)
                })
                .collect()
        };
        let rows: Vec<_> = GOOD.split(',').collect();
        let sheet = format!(
            r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1">{}</row><row r="2">{}</row></sheetData></worksheet>"#,
            cells(&HEADERS, 1),
            cells(&rows, 2)
        );
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, text) in [
            (
                "[Content_Types].xml",
                r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/></Types>"#,
            ),
            (
                "xl/workbook.xml",
                r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Dữ liệu" sheetId="1" r:id="rId1"/></sheets></workbook>"#,
            ),
            (
                "xl/_rels/workbook.xml.rels",
                r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#,
            ),
            ("xl/worksheets/sheet1.xml", &sheet),
        ] {
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        let report = inspect(&Upload {
            name: "mau-gia.xlsx".into(),
            bytes: zip.finish().unwrap().into_inner(),
        })
        .unwrap();
        assert!(report.rows.is_empty());
        assert_eq!(report.issues[0].line, 2);
        assert!(report.issues[0].message.contains("công thức"));
    }

    #[test]
    fn supports_more_than_ten_thousand_rows_and_enforces_twenty_thousand_limit() {
        let build = |count: usize| {
            let mut text = format!("{}\n", HEADERS.join(","));
            for n in 1..=count {
                text.push_str(&format!(
                    "{n:012},Hồ Sơ Thử,03/01/1980,Nữ,0000000001,Địa chỉ giả lập,50,9,03/01/2026,1,4052,4041,5133,5350\n"
                ));
            }
            csv(text)
        };
        let report = inspect(&build(10_001)).unwrap();
        assert_eq!(
            (report.error_count, report.total_rows, report.rows.len()),
            (0, 10_001, 10_001)
        );
        let error = inspect(&build(20_001)).err().unwrap();
        assert!(error.message.contains("20.000"), "{}", error.message);
    }

    fn manual() -> ManualRow {
        ManualRow {
            cccd: "000000000123".into(),
            full_name: "Hồ Sơ Thử".into(),
            birth_date: "03/01/1980".into(),
            gender: "Nữ".into(),
            phone: "0000000001".into(),
            address: "Địa chỉ giả lập".into(),
            province: "50".into(),
            ward: "9".into(),
            exam_date: "03/01/2026".into(),
            subject: "1".into(),
            location: "4052".into(),
            payment: "4041".into(),
            exam_method: "5133".into(),
            lab_status: "5350".into(),
        }
    }

    #[test]
    fn manual_row_uses_the_same_validation_and_normalization_as_a_file_row() {
        let row = manual_row(manual()).unwrap();
        assert_eq!(row.line, 1);
        assert_eq!(row.birth_date, "1980-01-03");
        assert_eq!(row.exam_date, "2026-01-03");
        assert_eq!(row.cccd, "000000000123");
        // Missing/blank cells are reported, not silently accepted.
        let mut blank = manual();
        blank.phone = " ".into();
        let errors = manual_row(blank).err().unwrap();
        assert!(errors.iter().any(|message| message.contains("Số điện thoại")));
        // The same bad-date rule as a spreadsheet row.
        let mut bad = manual();
        bad.exam_date = "31/02/2026".into();
        assert!(manual_row(bad).err().unwrap().iter().any(|message| message.contains("Ngày khám")));
    }
}
