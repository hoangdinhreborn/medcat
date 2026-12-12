mod pdf;
mod xlsx;

use crate::{
    domain::Tool,
    medinet::{ApiError, ApiResult},
    models::{RunRow, StoredRun},
};
use serde::Deserialize;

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

pub(super) struct Report {
    pub(super) title: &'static str,
    pub(super) date_range: String,
    pub(super) rows: Vec<[String; 6]>,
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
            Tool::Workplace => "medinet-noi-cong-tac",
        };
        format!("{prefix}.{}", self.extension())
    }
}

fn tool_title(tool: Tool) -> &'static str {
    match tool {
        Tool::Lookup => "Medinet — Tra cứu CCCD",
        Tool::Conclusion => "Medinet — Kết luận KSK",
        Tool::Cls => "Medinet — Cận lâm sàng",
        Tool::Workplace => "Medinet — Nơi công tác",
    }
}

fn selected(row: &RunRow) -> &str {
    row.choice
        .as_ref()
        .and_then(|id| row.record.candidates.iter().find(|c| &c.id == id))
        .or_else(|| (row.record.candidates.len() == 1).then(|| &row.record.candidates[0]))
        .map_or("", |c| c.label.as_str())
}

fn spreadsheet_row(row: &RunRow, index: usize, tool: Tool) -> Vec<String> {
    let label = row.record.label.as_str();
    let detail = row.record.detail.as_str();
    let state = row.state.label();
    let message = row.message.as_str();
    if tool == Tool::Lookup {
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
                message,
            ],
            None => [label, detail, "", "", "", "", "", "", state, message],
        };
        return fields.map(str::to_owned).into();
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
        row.message.clone(),
    ]
}

fn csv_cell(text: &str) -> String {
    if text.starts_with(['\t', '\r', '\n'])
        || text
            .trim_start()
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
    let mut writer = csv::Writer::from_writer(Vec::from("\u{feff}".as_bytes()));
    let error = || ApiError {
        code: "file",
        message: "Không tạo được CSV.".into(),
    };
    writer.write_record(headers).map_err(|_| error())?;
    for row in rows {
        writer
            .write_record(row.iter().map(|s| csv_cell(s)))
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
        });
    }
    let headers: &[&str] = if tool == Tool::Lookup {
        &LOOKUP_COLUMNS
    } else {
        &WORK_COLUMNS
    };
    let rows = run
        .rows
        .iter()
        .enumerate()
        .map(|(i, row)| spreadsheet_row(row, i + 1, tool));
    if matches!(format, Format::Xlsx) {
        return xlsx::encode(title, &metadata, headers, &rows.collect::<Vec<_>>());
    }
    let mut writer = csv::Writer::from_writer(Vec::from("\u{feff}".as_bytes()));
    let error = || ApiError {
        code: "file",
        message: "Không tạo được CSV.".into(),
    };
    writer.write_record(headers).map_err(|_| error())?;
    for row in rows {
        writer
            .write_record(row.iter().map(|s| csv_cell(s)))
            .map_err(|_| error())?;
    }
    writer.into_inner().map_err(|_| error())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{Counts, Mark, Phase, RunHeader};
    use calamine::{Reader, Xlsx};
    use serde_json::json;
    use std::io::Cursor;

    #[test]
    fn batch_export_routes_three_formats_and_preserves_lookup_columns() {
        let run = StoredRun {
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
        };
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
}
