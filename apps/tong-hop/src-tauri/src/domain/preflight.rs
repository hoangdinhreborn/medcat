//! File/list checks only. This module is intentionally independent of the Medinet gateway.
use super::{Input, Sample, Tool, bad_input, import};
use crate::medinet::ApiResult;
use serde::Serialize;
use std::collections::BTreeMap;

const MAX_ISSUES: usize = 500;
const MAX_LIST_BYTES: usize = 1_000_000;

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
enum Severity {
    Error,
    Warning,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
enum Source {
    File,
    List,
}

#[derive(Serialize)]
struct Issue {
    line: Option<usize>,
    severity: Severity,
    source: Source,
    message: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Preflight {
    pub(crate) valid: bool,
    total_rows: usize,
    valid_rows: usize,
    skipped_rows: usize,
    error_count: usize,
    warning_count: usize,
    issues_truncated: bool,
    issues: Vec<Issue>,
}

impl Default for Preflight {
    fn default() -> Self {
        Self {
            valid: true,
            total_rows: 0,
            valid_rows: 0,
            skipped_rows: 0,
            error_count: 0,
            warning_count: 0,
            issues_truncated: false,
            issues: Vec::new(),
        }
    }
}

impl Preflight {
    fn push(
        &mut self,
        source: Source,
        line: Option<usize>,
        severity: Severity,
        message: impl Into<String>,
    ) {
        match severity {
            Severity::Error => {
                self.error_count += 1;
                self.valid = false;
            }
            Severity::Warning => self.warning_count += 1,
        }
        if self.issues.len() >= MAX_ISSUES {
            self.issues_truncated = true;
            // If warnings filled the preview, still expose later errors that block a run.
            if matches!(severity, Severity::Error)
                && self.error_count <= MAX_ISSUES
                && let Some(index) = self
                    .issues
                    .iter()
                    .rposition(|issue| matches!(issue.severity, Severity::Warning))
            {
                self.issues.remove(index);
            } else {
                return;
            }
        }
        self.issues.push(Issue {
            line,
            severity,
            source,
            message: message.into(),
        });
    }

    pub(crate) fn is_valid(&self) -> bool {
        self.valid
    }

    pub(crate) fn require_valid(&self) -> ApiResult<()> {
        if self.is_valid() {
            Ok(())
        } else {
            Err(bad_input(
                "Dữ liệu chưa hợp lệ. Dùng Kiểm tra dữ liệu để xem và sửa các lỗi trước khi gọi Medinet.",
            ))
        }
    }
}

pub(crate) fn inspect(input: &Input) -> ApiResult<Preflight> {
    if let Some(extra) = &input.admin_extra {
        if input.tool != Tool::Workplace {
            return Err(super::bad_input("Tùy chọn hành chính chỉ dùng ở mục 04."));
        }
        extra.validate()?;
    }
    let mut checked = Preflight::default();
    match input.tool {
        Tool::Lookup => inspect_ids(input, &mut checked),
        Tool::Workplace => inspect_admin(input, &mut checked),
        Tool::Conclusion | Tool::Cls => inspect_exams(input, &mut checked),
    }
    Ok(checked)
}

fn inspect_admin(input: &Input, checked: &mut Preflight) {
    let report = import::admin_report(
        input.list.as_deref(),
        input.file.as_ref(),
        input.workplace,
        input.exam_method,
        input.payment,
        input
            .admin_extra
            .as_ref()
            .is_some_and(super::AdminExtra::any),
        |source, line, blocking, message| {
            checked.push(
                match source {
                    import::AdminSource::List => Source::List,
                    import::AdminSource::File => Source::File,
                },
                line,
                if blocking {
                    Severity::Error
                } else {
                    Severity::Warning
                },
                message,
            )
        },
    );
    checked.total_rows = report.total_rows;
    checked.valid_rows = report.valid_rows;
    checked.skipped_rows = report.skipped_rows;
}

fn inspect_ids(input: &Input, checked: &mut Preflight) {
    let mut seen = BTreeMap::<String, (Source, usize)>::new();
    let list = input.list.as_deref().unwrap_or_default();
    if list.len() > MAX_LIST_BYTES {
        checked.push(
            Source::List,
            None,
            Severity::Error,
            "Danh sách định danh quá dài.",
        );
    } else {
        for (index, text) in list.lines().enumerate() {
            for value in text
                .split(|ch: char| ch.is_whitespace() || matches!(ch, ',' | ';'))
                .filter(|value| !value.is_empty())
            {
                inspect_id(value, Source::List, index + 1, &mut seen, checked);
            }
        }
    }

    if let Some(file) = input.file.as_ref() {
        match import::get_table(file) {
            Ok(table) => {
                let header = import::identity_header(&table.rows);
                let (start, column) = if let Some((index, column, ambiguous)) = header {
                    if ambiguous {
                        checked.push(
                            Source::File,
                            Some(table.lines[index]),
                            Severity::Error,
                            "Có nhiều cột CCCD/CMND. Chỉ giữ một cột định danh.",
                        );
                    }
                    (index + 1, column)
                } else {
                    if let Some((index, first)) = table
                        .rows
                        .iter()
                        .enumerate()
                        .find(|(_, row)| row.iter().any(|cell| !cell.is_empty()))
                    {
                        if first
                            .first()
                            .and_then(|cell| import::identity(cell))
                            .is_some()
                        {
                            checked.push(
                                Source::File,
                                Some(table.lines[index]),
                                Severity::Warning,
                                "Không có hàng tiêu đề CCCD/CMND; ứng dụng đọc cột đầu tiên.",
                            );
                        } else {
                            checked.push(Source::File, Some(table.lines[index]), Severity::Error, "Cột định danh không được nhận diện. Dùng tiêu đề CCCD hoặc CMND, hoặc tải lại tệp mẫu.");
                        }
                    }
                    (0, 0)
                };
                for (index, row) in table.rows.iter().enumerate().skip(start) {
                    if row.iter().all(String::is_empty) {
                        continue;
                    }
                    inspect_id(
                        row.get(column).map_or("", String::as_str),
                        Source::File,
                        table.lines[index],
                        &mut seen,
                        checked,
                    );
                }
                if checked.total_rows == 0 && checked.valid {
                    checked.push(
                        Source::File,
                        None,
                        Severity::Error,
                        "Tệp chưa có dòng định danh.",
                    );
                }
            }
            Err(e) => checked.push(Source::File, None, Severity::Error, e.message),
        }
    }
    if checked.total_rows == 0 && checked.valid {
        checked.push(
            Source::List,
            None,
            Severity::Error,
            "Cần ít nhất một CCCD/CMND trong danh sách hoặc tệp.",
        );
    }
    if seen.len() > import::MAX_ROWS {
        checked.push(
            if input.file.is_some() {
                Source::File
            } else {
                Source::List
            },
            None,
            Severity::Error,
            "Mỗi lô chỉ được có tối đa 20.000 định danh khác nhau.",
        );
    }
}

fn inspect_id(
    value: &str,
    source: Source,
    line: usize,
    seen: &mut BTreeMap<String, (Source, usize)>,
    checked: &mut Preflight,
) {
    checked.total_rows += 1;
    let Some(id) = import::identity(value) else {
        checked.push(
            source,
            Some(line),
            Severity::Error,
            if value.is_empty() {
                "Thiếu CCCD/CMND."
            } else {
                "CCCD/CMND không hợp lệ; nhập 9–12 chữ số."
            },
        );
        return;
    };
    if let Some(&(first_source, first_line)) = seen.get(&id) {
        let location = match first_source {
            Source::File => "trong tệp",
            Source::List => "trong danh sách",
        };
        checked.skipped_rows += 1;
        checked.push(source, Some(line), Severity::Warning, format!("CCCD/CMND trùng với dòng {first_line} {location}; chỉ xử lý lần xuất hiện đầu tiên."));
    } else {
        seen.insert(id, (source, line));
        checked.valid_rows += 1;
    }
}

fn inspect_exams(input: &Input, checked: &mut Preflight) {
    let conclusion = input.tool == Tool::Conclusion;
    let today = import::today();
    let table = match import::exam_table(input.file.as_ref(), conclusion, today) {
        Ok(table) => table,
        Err(e) => {
            checked.push(Source::File, None, Severity::Error, e.message);
            return;
        }
    };
    checked.total_rows = table.rows.len();
    for label in table.ambiguous_columns {
        checked.push(
            Source::File,
            Some(table.header_line),
            Severity::Error,
            format!("Có nhiều cột {label}; chỉ giữ cột đúng."),
        );
    }
    if !conclusion && !table.rows[0].has_lab_columns {
        checked.push(
            Source::File,
            Some(table.header_line),
            Severity::Error,
            "Không nhận diện được cột kết quả xét nghiệm. Dùng tiêu đề cột từ tệp mẫu CLS.",
        );
    }
    let mut seen = BTreeMap::<&str, usize>::new();
    let mut no_id = BTreeMap::<(String, u32), usize>::new();
    for row in &table.rows {
        let errors_before = checked.error_count;
        let line = row.source_line;
        let file = Source::File;
        if row.invalid_id || (conclusion && row.cccd.is_none()) {
            let message = if row.invalid_id {
                "CCCD/CMND không hợp lệ; nhập 9–12 chữ số."
            } else {
                "Thiếu CCCD/CMND."
            };
            checked.push(file, Some(line), Severity::Error, message);
        }
        if let Some(id) = row.cccd.as_deref() {
            if let Some(&first) = seen.get(id) {
                checked.push(file, Some(line), Severity::Error, format!("Trùng CCCD/CMND với dòng {first}; gộp hoặc tách lô để tránh ghi một hồ sơ hai lần."));
            } else {
                seen.insert(id, line);
            }
        } else if !conclusion
            && !row.name.is_empty()
            && !row.invalid_name
            && let Some(age) = row.age
        {
            let name_and_age = (row.name.to_lowercase(), age);
            if let Some(&first) = no_id.get(&name_and_age) {
                checked.push(file, Some(line), Severity::Warning, format!("Trùng họ tên và tuổi với dòng {first}; bổ sung CCCD/CMND để tránh chọn nhầm hồ sơ."));
            } else {
                no_id.insert(name_and_age, line);
            }
        }
        if row.invalid_name {
            checked.push(
                file,
                Some(line),
                Severity::Error,
                "Ô Họ tên có công thức, lỗi hoặc vượt giới hạn; dán giá trị văn bản.",
            );
        }
        let requires_age = conclusion || row.cccd.is_none();
        if row.age.is_none() && requires_age {
            checked.push(
                file,
                Some(line),
                Severity::Error,
                "Thiếu hoặc sai tuổi/ngày sinh; nhập tuổi phù hợp hoặc ngày sinh hợp lệ.",
            );
        } else {
            if row.invalid_age {
                checked.push(
                    file,
                    Some(line),
                    Severity::Warning,
                    "Cột Tuổi không hợp lệ; kiểm tra lại hoặc để trống nếu dùng ngày sinh.",
                );
            }
            if row.invalid_birth {
                checked.push(
                    file,
                    Some(line),
                    Severity::Warning,
                    "Cột Ngày sinh không hợp lệ; kiểm tra lại hoặc để trống nếu dùng tuổi.",
                );
            }
        }
        let mut skipped = false;
        if conclusion {
            if row.age.is_some() && Sample::by_age(row.age).is_none() {
                checked.push(
                    file,
                    Some(line),
                    Severity::Error,
                    "Tuổi không thuộc nhóm hỗ trợ của mẫu KSK (6–120 tuổi).",
                );
            }
            if row.suggestion.is_none() {
                checked.push(
                    file,
                    Some(line),
                    Severity::Error,
                    "Thiếu hoặc sai Đề nghị; chọn tên đầy đủ hoặc dùng mã 1–4, 5172–5175.",
                );
            }
        } else {
            if row.cccd.is_none() && row.name.is_empty() {
                checked.push(
                    file,
                    Some(line),
                    Severity::Error,
                    "Thiếu cả CCCD/CMND và họ tên; cần thông tin để đối chiếu.",
                );
            }
            if !row.invalid_labs.is_empty() {
                checked.push(
                    file,
                    Some(line),
                    Severity::Error,
                    format!(
                        "Giá trị xét nghiệm không hợp lệ hoặc xung đột tại cột: {}.",
                        row.invalid_labs.join(", ")
                    ),
                );
            } else if row.has_lab_columns && row.labs.is_empty() && !input.refuse_blanks {
                checked.push(file, Some(line), Severity::Warning, "Không có kết quả xét nghiệm; dòng sẽ bị bỏ qua nếu không bật tùy chọn từ chối dòng trống.");
                skipped = true;
            } else if !row.labs.is_empty() && import::lab_wire(&row.labs, false).is_none() {
                checked.push(
                    file,
                    Some(line),
                    Severity::Error,
                    "Có giá trị xét nghiệm không hợp lệ; kiểm tra theo tệp mẫu CLS.",
                );
            }
        }
        if checked.error_count == errors_before {
            if skipped {
                checked.skipped_rows += 1;
            } else {
                checked.valid_rows += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::Upload;
    use serde_json::Value;

    fn input(tool: Tool, list: Option<&str>, csv: Option<&str>) -> Input {
        Input {
            tool,
            from: String::new(),
            to: String::new(),
            list: list.map(str::to_owned),
            file: csv.map(|csv| Upload {
                name: "kiem-tra.csv".into(),
                bytes: csv.as_bytes().to_vec(),
            }),
            sample: None,
            workplace: None,
            exam_method: None,
            payment: None,
            admin_extra: None,
            all: false,
            refuse_blanks: false,
        }
    }

    #[test]
    fn lookup_deduplicates_across_pasted_lines_and_file_and_reports_physical_lines() {
        let list = "000123456789\n\nnot-an-id\n";
        let csv = "CCCD\r\n\r\n123456789\r\n000123456790\r\n";
        let result = inspect(&input(Tool::Lookup, Some(list), Some(csv))).unwrap();
        assert_eq!(result.total_rows, 4);
        assert_eq!(result.valid_rows, 2);
        assert_eq!(result.skipped_rows, 1);
        assert_eq!((result.error_count, result.warning_count), (1, 1));
        let json = serde_json::to_value(&result).unwrap();
        assert_eq!(json["issues"][0]["source"], "list");
        assert_eq!(json["issues"][0]["line"], 3);
        assert_eq!(json["issues"][1]["source"], "file");
        assert_eq!(json["issues"][1]["line"], 3);
        assert!(!json.to_string().contains("000123456789"));
        assert!(!json.to_string().contains("not-an-id"));
        assert!(result.require_valid().is_err());
    }

    #[test]
    fn conclusion_flags_duplicates_recommendation_and_missing_cells() {
        let csv = "CCCD,Họ tên,Tuổi,Đề nghị\n000123456789,Người thử A,40,1\n\n000123456789,Người thử A,40,5\n,Người thử B,,2\n000123456792,Người thử C,44,5175\n";
        let result = inspect(&input(Tool::Conclusion, None, Some(csv))).unwrap();
        assert!(!result.valid);
        assert_eq!(
            (result.total_rows, result.valid_rows, result.error_count),
            (4, 2, 4)
        );
        let lines: Vec<_> = result.issues.iter().map(|issue| issue.line).collect();
        assert_eq!(lines, [Some(4), Some(4), Some(5), Some(5)]);
        let result = inspect(&input(
            Tool::Conclusion,
            None,
            Some("CCCD,Tuổi,Lời khuyên\n000123456789,40,1"),
        ))
        .unwrap();
        assert!(!result.valid);
        assert_eq!(result.error_count, 1);
        assert_eq!(result.issues[0].line, None);
    }

    #[test]
    fn cls_conflicts_and_duplicate_qualified_identifiers_block_but_name_age_warns() {
        let csv = "CCCD,Họ tên,Tuổi,NIT,GLU,GLU.MM\n,Người thử,40,NEG,6,6.0\n,Người thử,40,POS,,\n000123456789,Người khác,40,NEG,5,6\n000123456789,Người khác,40,n/a,,\n,Người thử khác,44,,,\n";
        let result = inspect(&input(Tool::Cls, None, Some(csv))).unwrap();
        assert_eq!(
            (result.total_rows, result.valid_rows, result.skipped_rows),
            (5, 2, 1)
        );
        assert_eq!((result.error_count, result.warning_count), (3, 2));
        let messages = result
            .issues
            .iter()
            .map(|issue| issue.message.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(messages.contains("Trùng họ tên và tuổi"));
        assert!(messages.contains("xung đột tại cột: glu/glu.mm"));
        assert!(messages.contains("xung đột tại cột: nit"));
        assert!(!messages.contains("Người thử"));
        let mut refusal = input(Tool::Cls, None, Some("Họ tên,Tuổi,NIT\nNgười thử,40,\n"));
        assert_eq!(inspect(&refusal).unwrap().skipped_rows, 1);
        refusal.refuse_blanks = true;
        assert_eq!(inspect(&refusal).unwrap().valid_rows, 1);
    }

    #[test]
    fn workplace_validation_works_before_options_and_nonnumeric_headers_are_visible() {
        let current = input(Tool::Workplace, None, Some("CCCD\n000123456789\n"));
        let result = inspect(&current).unwrap();
        assert!(result.valid);
        assert_eq!(result.valid_rows, 1);
        let broken = inspect(&input(
            Tool::Workplace,
            None,
            Some("Mã sai\n000123456789\n"),
        ))
        .unwrap();
        assert!(!broken.valid);
        assert!(
            broken.issues.iter().any(
                |issue| issue.message.contains("không được nhận diện") && issue.line == Some(1)
            )
        );
    }

    #[test]
    fn admin_preflight_uses_file_cells_not_pasted_choices_and_rejects_conflicts() {
        let csv = "CCCD,Hình thức khám,Hình thức chi trả\n000123456789,Khám phi địa giới,\n\n000123456790,,4041\n000123456791,,\n";
        let mut proposed = input(Tool::Workplace, Some("000123456792"), Some(csv));
        proposed.exam_method = Some(5083);
        proposed.payment = Some(4039);
        let result = inspect(&proposed).unwrap();
        assert_eq!(
            (result.valid, result.valid_rows, result.skipped_rows),
            (true, 3, 1)
        );
        let rows = import::admin_rows(
            proposed.list.as_deref(),
            proposed.file.as_ref(),
            None,
            proposed.exam_method,
            proposed.payment,
            false,
        )
        .unwrap();
        assert_eq!(
            rows.iter()
                .map(|row| (row.exam_method, row.payment))
                .collect::<Vec<_>>(),
            [
                (Some(5083), Some(4039)),
                (Some(5084), None),
                (None, Some(4041)),
                (None, None)
            ]
        );
        proposed.list = Some("000123456789".into());
        let conflict = inspect(&proposed).unwrap();
        let issues = serde_json::to_value(&conflict).unwrap();
        assert!(!conflict.valid);
        assert_eq!(issues["issues"][0]["source"], "file");
        assert_eq!(issues["issues"][0]["line"], 2);
        assert!(
            issues["issues"][0]["message"]
                .as_str()
                .unwrap()
                .contains("xung đột")
        );
        assert!(
            import::admin_rows(
                proposed.list.as_deref(),
                proposed.file.as_ref(),
                None,
                proposed.exam_method,
                proposed.payment,
                false,
            )
            .is_err()
        );
    }

    #[test]
    fn admin_preflight_reports_bad_nonempty_catalogs_and_ambiguous_headers() {
        let bad = input(
            Tool::Workplace,
            None,
            Some("CCCD,Hình thức khám,Hình thức chi trả\r\n\r\n000123456789,508,=4039\r\n"),
        );
        let bad = inspect(&bad).unwrap();
        assert_eq!((bad.valid, bad.error_count), (false, 2));
        assert!(bad.issues.iter().all(|issue| issue.line == Some(3)));
        let duplicate = input(
            Tool::Workplace,
            None,
            Some("CCCD,Hình thức khám,HinhThucKham\n000123456789,5083,5083\n"),
        );
        let duplicate = inspect(&duplicate).unwrap();
        assert_eq!((duplicate.valid, duplicate.error_count), (false, 1));
        assert_eq!(duplicate.issues[0].line, Some(1));
    }

    #[test]
    fn admin_legacy_and_identical_tuples_dedupe_without_global_file_fallback() {
        let csv = "CCCD\n000123456789\n000123456789\n";
        let legacy = input(Tool::Workplace, None, Some(csv));
        let workplace = crate::domain::workplaces()[0].id;
        let rows = import::admin_rows(
            None,
            legacy.file.as_ref(),
            Some(workplace),
            Some(5083),
            Some(4039),
            false,
        )
        .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(
            (rows[0].workplace, rows[0].exam_method, rows[0].payment),
            (Some(workplace), None, None)
        );
        assert!(
            import::admin_rows(
                None,
                legacy.file.as_ref(),
                None,
                Some(5083),
                Some(4039),
                false
            )
            .is_err()
        );
        let csv = "CCCD,Hình thức khám\n000123456789,Khám theo hợp đồng\n000123456789,5083\n";
        let same = input(Tool::Workplace, None, Some(csv));
        let report = inspect(&same).unwrap();
        assert_eq!(
            (report.valid, report.valid_rows, report.skipped_rows),
            (true, 1, 1)
        );
        assert_eq!(
            import::admin_rows(None, same.file.as_ref(), None, None, None, false)
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn report_is_bounded_and_json_counts_explain_truncation() {
        let invalid_list = "x ".repeat(MAX_ISSUES + 7);
        let result = inspect(&input(Tool::Lookup, Some(&invalid_list), None)).unwrap();
        let json: Value = serde_json::to_value(result).unwrap();
        assert_eq!(json["issues"].as_array().unwrap().len(), MAX_ISSUES);
        assert_eq!(json["errorCount"], MAX_ISSUES + 7);
        assert_eq!(json["issuesTruncated"], true);
        let mixed = format!("{}oops", "000123456789 ".repeat(MAX_ISSUES + 7));
        let result = inspect(&input(Tool::Lookup, Some(&mixed), None)).unwrap();
        assert_eq!(result.error_count, 1);
        assert!(matches!(
            result.issues.last().unwrap().severity,
            Severity::Error
        ));
    }
}
