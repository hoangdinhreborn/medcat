mod pdf;
mod xlsx;

use crate::{
    domain::Tool,
    medinet::{ApiError, ApiResult},
    models::{RunRow, StoredRun},
};
use serde::Deserialize;
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
};

pub(super) const HEADERS: [&str; 6] = ["STT", "Mục", "Chi tiết", "Trạng thái", "Phiếu", "Ghi chú"];
const LOOKUP_COLUMNS: [&str; 10] = [
    "CCCD",
    "Mẫu",
    "Họ tên",
    "Ngày khám",
    "Mã bản ghi",
    "Mã phiếu",
    "Tình trạng",
    "Hình thức chi trả",
    "Kết quả xử lý",
    "Ghi chú",
];
const WORK_COLUMNS: [&str; 6] = [
    "Dòng",
    "Thông tin",
    "Hồ sơ",
    "Phiếu đã chọn",
    "Trạng thái",
    "Ghi chú",
];

pub(super) struct Report<'a> {
    pub(super) title: &'static str,
    pub(super) date_range: String,
    pub(super) rows: Vec<[String; 6]>,
    pub(super) lookup_details: Vec<(usize, &'a BTreeMap<String, String>)>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Format {
    Csv,
    Xlsx,
    Pdf,
}

impl Format {
    pub(crate) fn extension(self) -> &'static str {
        match self {
            Self::Csv => "csv",
            Self::Xlsx => "xlsx",
            Self::Pdf => "pdf",
        }
    }
    pub(crate) fn filter(self) -> &'static str {
        match self {
            Self::Csv => "CSV UTF-8",
            Self::Xlsx => "Bảng tính Excel",
            Self::Pdf => "Tài liệu PDF",
        }
    }
    pub(crate) fn filename(self, tool: Tool) -> String {
        let prefix = match tool {
            Tool::Lookup => "medinet-tra-cuu",
            Tool::Conclusion => "medinet-ket-luan",
            Tool::Cls => "medinet-cls",
            Tool::Workplace => "medcat-cap-nhat-hanh-chinh",
        };
        format!("{prefix}.{}", self.extension())
    }
}

fn tool_title(tool: Tool) -> &'static str {
    match tool {
        Tool::Lookup => "Medinet — Tra cứu CCCD",
        Tool::Conclusion => "Medinet — Kết luận KSK",
        Tool::Cls => "Medinet — Cận lâm sàng",
        Tool::Workplace => "MedCat — Cập nhật hành chính",
    }
}

fn selected(row: &RunRow) -> &str {
    row.choice
        .as_ref()
        .and_then(|id| row.record.candidates.iter().find(|c| &c.id == id))
        .or_else(|| (row.record.candidates.len() == 1).then(|| &row.record.candidates[0]))
        .map_or("", |c| c.label.as_str())
}

struct LookupColumn<'a> {
    key: &'a str,
    heading: String,
}

fn lookup_columns(rows: &[RunRow], format: Format) -> ApiResult<Vec<LookupColumn<'_>>> {
    let csv_overflow = || ApiError {
        code: "file",
        message: "Bảng tra cứu quá rộng cho một tệp CSV. Hãy chia danh sách thành các lô nhỏ hơn."
            .into(),
    };
    let mut keys = BTreeSet::new();
    for key in rows
        .iter()
        .filter_map(|row| row.record.lookup.as_ref())
        .flat_map(|record| record.fields.keys().map(String::as_str))
    {
        if !keys.insert(key) {
            continue;
        }
        let width = keys.len() + LOOKUP_COLUMNS.len();
        if matches!(format, Format::Xlsx) && width > xlsx::MAX_COLUMNS {
            return Err(xlsx::too_many_columns());
        }
        if matches!(format, Format::Csv)
            && (width > 4096 || width.saturating_mul(rows.len()) > 5_000_000)
        {
            return Err(csv_overflow());
        }
    }
    // Preserve exact server headings unless one duplicates a summary heading. Reserve all
    // original headings first so the collision label cannot shadow another real source key.
    let mut headings: BTreeSet<_> = LOOKUP_COLUMNS
        .iter()
        .copied()
        .chain(keys.iter().copied())
        .map(str::to_owned)
        .collect();
    Ok(keys
        .into_iter()
        .map(|key| {
            let mut heading = key.to_owned();
            if LOOKUP_COLUMNS.contains(&key) {
                heading = format!("Nguồn: {key}");
                let mut version = 2;
                while !headings.insert(heading.clone()) {
                    heading = format!("Nguồn: {key} ({version})");
                    version += 1;
                }
            }
            LookupColumn { key, heading }
        })
        .collect())
}

fn lookup_message(row: &RunRow) -> Cow<'_, str> {
    let omitted = row
        .record
        .lookup
        .as_ref()
        .map_or(0, |entry| entry.omitted_fields);
    if omitted == 0 {
        return Cow::Borrowed(&row.message);
    }
    let prefix = if row.message.is_empty() { "" } else { "\n" };
    Cow::Owned(format!(
        "{}{prefix}Có {omitted} trường nguồn không được lưu do giới hạn dữ liệu.",
        row.message
    ))
}

fn spreadsheet_row(
    row: &RunRow,
    index: usize,
    tool: Tool,
    lookup_columns: &[LookupColumn<'_>],
) -> Vec<String> {
    let label = row.record.label.as_str();
    let detail = row.record.detail.as_str();
    let state = row.state.label();
    let message = row.message.as_str();
    if tool == Tool::Lookup {
        let lookup_note = lookup_message(row);
        let fields = match &row.record.lookup {
            Some(x) => [
                x.cccd.as_str(),
                x.sample.as_str(),
                x.name.as_str(),
                x.date.as_str(),
                x.record_id.as_str(),
                x.form_id.as_str(),
                x.status_text.as_str(),
                x.payment.as_str(),
                state,
                lookup_note.as_ref(),
            ],
            None => [label, detail, "", "", "", "", "", "", state, message],
        };
        return fields
            .into_iter()
            .map(str::to_owned)
            .chain(lookup_columns.iter().map(|column| {
                row.record
                    .lookup
                    .as_ref()
                    .and_then(|record| record.fields.get(column.key))
                    .cloned()
                    .unwrap_or_default()
            }))
            .collect();
    }
    vec![
        index.to_string(),
        label.into(),
        detail.into(),
        selected(row).into(),
        state.into(),
        message.into(),
    ]
}

fn pdf_row(row: &RunRow, index: usize, tool: Tool) -> [String; 6] {
    let (item, detail, form) =
        if let Some(x) = row.record.lookup.as_ref().filter(|_| tool == Tool::Lookup) {
            let details = [
                ("Mẫu", &x.sample),
                ("Ngày khám", &x.date),
                ("Tình trạng", &x.status_text),
                ("Chi trả", &x.payment),
            ]
            .into_iter()
            .filter(|(_, value)| !value.is_empty())
            .map(|(label, value)| format!("{label}: {value}"))
            .collect::<Vec<_>>()
            .join("\n");
            let item = [x.cccd.as_str(), x.name.as_str()]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("\n");
            let form = [("Bản ghi", &x.record_id), ("Phiếu", &x.form_id)]
                .into_iter()
                .filter(|(_, value)| !value.is_empty())
                .map(|(label, value)| format!("{label}: {value}"))
                .collect::<Vec<_>>()
                .join("\n");
            (item, details, form)
        } else {
            (
                row.record.label.clone(),
                row.record.detail.clone(),
                selected(row).to_owned(),
            )
        };
    [
        index.to_string(),
        item,
        detail,
        row.state.label().into(),
        form,
        if tool == Tool::Lookup {
            lookup_message(row).into_owned()
        } else {
            row.message.clone()
        },
    ]
}

fn csv_cell(text: &str) -> String {
    if text.starts_with(['\t', '\r', '\n'])
        || text
            .trim_start_matches(|ch: char| {
                ch.is_whitespace() || ch.is_ascii_control() || ch == '\u{feff}'
            })
            .starts_with(['=', '+', '-', '@', '＝', '＋', '－', '＠'])
    {
        format!("'{text}")
    } else {
        text.into()
    }
}

pub(crate) fn encode_tabular(
    title: &str,
    note: &str,
    headers: &[&str],
    rows: &[Vec<String>],
    format: Format,
) -> ApiResult<Vec<u8>> {
    if rows.is_empty() || rows.iter().any(|row| row.len() != headers.len()) {
        return Err(ApiError::new("invalid-input"));
    }
    if matches!(format, Format::Xlsx) {
        return xlsx::encode(title, note, headers, rows);
    }
    if matches!(format, Format::Pdf) {
        return Err(ApiError::new("invalid-input"));
    }
    encode_csv(headers, rows.iter())
}

fn encode_csv(
    headers: &[&str],
    rows: impl IntoIterator<Item = impl AsRef<[String]>>,
) -> ApiResult<Vec<u8>> {
    let mut writer = csv::Writer::from_writer(Vec::from("\u{feff}".as_bytes()));
    let error = || ApiError {
        code: "file",
        message: "Không tạo được CSV.".into(),
    };
    // Server column names, not just values, can otherwise be interpreted as formulas.
    writer
        .write_record(headers.iter().map(|s| csv_cell(s)))
        .map_err(|_| error())?;
    for row in rows {
        writer
            .write_record(row.as_ref().iter().map(|s| csv_cell(s)))
            .map_err(|_| error())?;
    }
    writer.into_inner().map_err(|_| error())
}

pub(crate) fn encode(run: &StoredRun, format: Format) -> ApiResult<Vec<u8>> {
    let tool = run.header.tool;
    if run.rows.is_empty() {
        return Err(ApiError::new("invalid-input"));
    }
    let title = tool_title(tool);
    let metadata = chrono::DateTime::from_timestamp_millis(run.header.updated_at)
        .map(|utc| {
            format!(
                "Cập nhật lô: {}",
                utc.with_timezone(&chrono::Local).format("%d/%m/%Y %H:%M")
            )
        })
        .unwrap_or_default();
    if matches!(format, Format::Pdf) {
        return pdf::encode(&Report {
            title,
            date_range: metadata,
            rows: run
                .rows
                .iter()
                .enumerate()
                .map(|(i, row)| pdf_row(row, i + 1, tool))
                .collect(),
            lookup_details: if tool == Tool::Lookup {
                run.rows
                    .iter()
                    .enumerate()
                    .filter_map(|(i, row)| {
                        let fields = &row.record.lookup.as_ref()?.fields;
                        (!fields.is_empty()).then_some((i + 1, fields))
                    })
                    .collect()
            } else {
                Vec::new()
            },
        });
    }
    let (base_headers, columns) = if tool == Tool::Lookup {
        (
            LOOKUP_COLUMNS.as_slice(),
            lookup_columns(&run.rows, format)?,
        )
    } else {
        (WORK_COLUMNS.as_slice(), Vec::new())
    };
    let headers: Vec<_> = base_headers
        .iter()
        .copied()
        .chain(columns.iter().map(|column| column.heading.as_str()))
        .collect();
    let rows = run
        .rows
        .iter()
        .enumerate()
        .map(|(i, row)| spreadsheet_row(row, i + 1, tool, &columns));
    if matches!(format, Format::Xlsx) {
        return xlsx::encode_rows(title, &metadata, &headers, rows);
    }
    encode_csv(&headers, rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{Counts, Mark, Phase, RunHeader};
    use calamine::{Reader, Xlsx};
    use serde_json::json;
    use std::io::Cursor;

    fn lookup_run() -> StoredRun {
        StoredRun {
            header: RunHeader {
                id: "fixture".into(), owner: "fixture".into(), tool: Tool::Lookup,
                source_name: "fixture.csv".into(), source_hash: None, phase: Phase::Finished,
                updated_at: 1_775_000_000_000, message: String::new(), count: Counts::default(),
            },
            rows: vec![RunRow {
                record: serde_json::from_value(json!({
                    "id":"fixture-row", "label":"Hồ sơ giả lập", "detail":"Dòng 2",
                    "candidates":[], "state":"done", "message":"",
                    "lookup":{"cccd":"000000000001","sample":"M3","name":"Tên giả lập","date":"12/12/2026",
                        "recordId":"demo-1","formId":"demo-2","status":"unknown","statusText":"Thử nghiệm","payment":"Tự chi trả"}
                })).unwrap(),
                state: Mark::Done, message: "=1+1".into(), choice: None,
            }],
        }
    }

    #[test]
    fn batch_export_routes_three_formats_and_preserves_lookup_columns() {
        let run = lookup_run();
        for (format, name) in [
            (Format::Csv, "csv"),
            (Format::Xlsx, "xlsx"),
            (Format::Pdf, "pdf"),
        ] {
            assert!(format.filename(Tool::Lookup).ends_with(name));
            assert!(!format.filter().is_empty());
            let bytes = encode(&run, format).unwrap();
            match format {
                Format::Csv => {
                    let text = String::from_utf8(bytes).unwrap();
                    assert!(text.starts_with("\u{feff}CCCD,"));
                    assert!(text.contains("000000000001,M3,Tên giả lập,12/12/2026"));
                    assert!(text.contains("'=1+1"));
                }
                Format::Xlsx => {
                    let mut book: Xlsx<_> =
                        calamine::open_workbook_from_rs(Cursor::new(bytes)).unwrap();
                    let data = book.worksheet_range_at(0).unwrap().unwrap();
                    assert_eq!(data.get((2, 0)).unwrap().to_string(), "CCCD");
                    assert_eq!(data.get((3, 0)).unwrap().to_string(), "000000000001");
                    assert_eq!(data.get((3, 9)).unwrap().to_string(), "=1+1");
                }
                Format::Pdf => assert!(bytes.starts_with(b"%PDF-")),
            }
        }
    }

    #[test]
    fn lookup_source_union_preserves_null_column_missing_values_and_formula_safety() {
        let mut run = lookup_run();
        run.rows.push(run.rows[0].clone());
        let first = run.rows[0].record.lookup.as_mut().unwrap();
        first.fields = [
            ("=HEADER".to_owned(), "=SUM(1,2)".to_owned()),
            ("CCCD".to_owned(), "000000000001".to_owned()),
            ("MaHoSo".to_owned(), "".to_owned()),
            ("Nguồn: CCCD".to_owned(), "Trùng tên cột".to_owned()),
        ]
        .into();
        first.omitted_fields = 2;
        run.rows[1].record.lookup.as_mut().unwrap().fields = [
            ("MaHoSo".to_owned(), "0000042".to_owned()),
            ("ZCuoi".to_owned(), "Giá trị ô cuối".to_owned()),
        ]
        .into();
        let csv = encode(&run, Format::Csv).unwrap();
        let mut reader = csv::Reader::from_reader(csv.as_slice());
        let header = reader.headers().unwrap().clone();
        assert_eq!(
            header.iter().skip(10).collect::<Vec<_>>(),
            [
                "'=HEADER",
                "Nguồn: CCCD (2)",
                "MaHoSo",
                "Nguồn: CCCD",
                "ZCuoi"
            ]
        );
        let csv_rows = reader.records().collect::<Result<Vec<_>, _>>().unwrap();
        assert_eq!(&csv_rows[0][10], "'=SUM(1,2)");
        assert_eq!(&csv_rows[0][12], "");
        assert_eq!(&csv_rows[0][14], "");
        assert!(csv_rows[0][9].contains("2 trường"));
        assert_eq!(&csv_rows[1][10], "");
        assert_eq!(&csv_rows[1][12], "0000042");
        assert_eq!(&csv_rows[1][14], "Giá trị ô cuối");

        let bytes = encode(&run, Format::Xlsx).unwrap();
        let mut xlsx = Xlsx::new(Cursor::new(bytes)).unwrap();
        let cells = xlsx.worksheet_range_at(0).unwrap().unwrap();
        let expected = [
            "=HEADER",
            "Nguồn: CCCD (2)",
            "MaHoSo",
            "Nguồn: CCCD",
            "ZCuoi",
        ];
        for (offset, value) in expected.iter().enumerate() {
            assert_eq!(cells.get((2, offset + 10)).unwrap().to_string(), *value);
        }
        assert_eq!(cells.get((3, 10)).unwrap().to_string(), "=SUM(1,2)");
        assert_eq!(cells.get((3, 12)), Some(&calamine::Data::Empty));
        assert_eq!(cells.get((4, 12)).unwrap().to_string(), "0000042");
        assert!(xlsx.worksheet_formula("Kết quả").unwrap().is_empty());
    }
}
