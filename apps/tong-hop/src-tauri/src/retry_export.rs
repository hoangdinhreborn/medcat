//! Editable, offline retry export. A report is never used to reconstruct clinical input.
//! Writing tools must prove each row's source and must not replay any mixed-status group.

use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, Write},
};

use crate::{
    domain::{
        Tool, Upload,
        import::{RetryTable, admin_file_values, identity, plain, retry_table},
    },
    medinet::{ApiError, ApiResult},
    models::{Mark, Phase, RunRow, StoredRun},
    store::Store,
};

const MAX_CSV: usize = 12 * 1024 * 1024;

fn unavailable(message: &str) -> ApiError {
    ApiError {
        code: "retry-unavailable",
        message: message.into(),
    }
}

fn unmapped() -> ApiError {
    unavailable(
        "Không xác minh được dòng lỗi trong tệp nguồn gốc. Hãy đối chiếu lô và tạo tệp xử lý lại thủ công.",
    )
}

fn mixed() -> ApiError {
    unavailable(
        "Có hồ sơ lỗi trùng người hoặc định danh với dòng không phải lỗi chắc chắn. Không thể xuất để tránh ghi lại nhầm phiếu. Hãy đối chiếu lô trước.",
    )
}

/// Only the protected source copy referenced by this authenticated run may be read.
/// Lookup is the sole exception: a list entered by hand has no file or clinical values.
#[cfg(test)]
pub(crate) fn encode(run: &StoredRun, store: &Store) -> ApiResult<Vec<u8>> {
    encode_with_count(run, store).map(|(bytes, _)| bytes)
}

pub(crate) fn encode_with_count(run: &StoredRun, store: &Store) -> ApiResult<(Vec<u8>, usize)> {
    if matches!(run.header.phase, Phase::Preparing | Phase::Running) {
        return Err(unavailable(
            "Hãy đợi lô dừng hoặc hoàn tất trước khi xuất dòng lỗi.",
        ));
    }
    if !run.rows.iter().any(|row| row.state == Mark::Failed) {
        return Err(unavailable("Lô không có dòng lỗi chắc chắn để xuất."));
    }
    let tool = run.header.tool;
    let Some(hash) = &run.header.source_hash else {
        if tool != Tool::Lookup {
            return Err(unavailable(
                "Lô ghi này không có tệp nguồn gốc để xác minh các dòng lỗi.",
            ));
        }
        let ids = failed_identity_groups(tool, &run.rows)?;
        let count = ids.len();
        let headers = ["CCCD".to_owned()];
        return write_csv(&headers, ids.into_iter().map(|id| vec![id]))
            .map(|bytes| (bytes, count));
    };
    let bytes = store.load_source(&run.header.owner, hash)?.ok_or_else(|| {
        unavailable(
            "Bản sao tệp nguồn gốc không còn hoặc không xác minh được; không thể xuất dòng lỗi.",
        )
    })?;
    let table = retry_table(
        &Upload {
            name: run.header.source_name.clone(),
            bytes,
        },
        tool,
    )
    .map_err(|_| {
        unavailable("Không thể đọc lại cấu trúc tệp nguồn gốc để xuất dòng lỗi an toàn.")
    })?;
    from_table_count(tool, &run.rows, table)
}

#[cfg(test)]
fn from_table(tool: Tool, rows: &[RunRow], table: RetryTable) -> ApiResult<Vec<u8>> {
    from_table_count(tool, rows, table).map(|(bytes, _)| bytes)
}

fn from_table_count(tool: Tool, rows: &[RunRow], table: RetryTable) -> ApiResult<(Vec<u8>, usize)> {
    let selected = match tool {
        Tool::Lookup | Tool::Workplace => identity_lines(tool, rows, &table)?,
        Tool::Conclusion | Tool::Cls => exam_lines(tool, rows, &table)?,
    };
    let count = selected.len();
    let headers = table.rows.get(table.header_index).ok_or_else(unmapped)?;
    if headers.is_empty() || selected.is_empty() {
        return Err(unmapped());
    }
    let source_rows = || selected.iter().map(|&idx| &table.rows[idx]);
    let probe = Upload {
        name: "dong-loi.csv".into(),
        bytes: write_csv(headers, source_rows().map(Vec::as_slice))?,
    };
    // Prove the generated CSV will be read with the same column selection before it
    // becomes a new input; e.g. an ambiguous delimiter must never shift the CCCD column.
    let reimported = retry_table(&probe, tool).map_err(|_| unmapped())?;
    if reimported.header_index != 0
        || reimported.id_col != table.id_col
        || reimported.name_col != table.name_col
        || !reimported
            .rows
            .iter()
            .eq(std::iter::once(headers).chain(source_rows()))
    {
        return Err(unmapped());
    }
    Ok((probe.bytes, count))
}

fn exact_record_identity(value: &str) -> ApiResult<String> {
    let raw = value.split_once(" · ").map_or(value, |(id, _)| id);
    identity(raw).filter(|id| id == raw).ok_or_else(unmapped)
}

fn failed_identity_groups(tool: Tool, rows: &[RunRow]) -> ApiResult<BTreeSet<String>> {
    let mut failed = BTreeSet::new();
    let mut unsafe_ids = BTreeSet::new();
    for row in rows {
        if row.state == Mark::Failed {
            failed.insert(exact_record_identity(&row.record.label)?);
        } else if tool == Tool::Workplace {
            unsafe_ids.insert(exact_record_identity(&row.record.label)?);
        }
    }
    // Lookup may produce both failed and successful results for the same ID across forms.
    // Its retry only reads. Workplace targets are writes: a CSV cannot name a specific form.
    if !failed.is_disjoint(&unsafe_ids) {
        return Err(mixed());
    }
    Ok(failed)
}

fn identity_lines(tool: Tool, rows: &[RunRow], table: &RetryTable) -> ApiResult<BTreeSet<usize>> {
    let failed = failed_identity_groups(tool, rows)?;
    let col = table.id_col.ok_or_else(unmapped)?;
    let mut mapped = BTreeMap::new();
    for (idx, source) in table.rows.iter().enumerate().skip(table.header_index + 1) {
        if let Some(id) = source.get(col).and_then(|cell| identity(cell))
            && failed.contains(&id)
        {
            if mapped.contains_key(&id) {
                return Err(unavailable(
                    "Có nhiều dòng nguồn cùng định danh; không thể xác định chính xác dòng cần xuất.",
                ));
            }
            mapped.insert(id, idx);
        }
    }
    if mapped.len() != failed.len() {
        return Err(unmapped());
    }
    if tool == Tool::Workplace {
        let header = table.rows.get(table.header_index).ok_or_else(unmapped)?;
        for row in rows.iter().filter(|row| row.state == Mark::Failed) {
            let id = exact_record_identity(&row.record.label)?;
            let index = mapped.get(&id).ok_or_else(unmapped)?;
            let file_values =
                admin_file_values(header, &table.rows[*index]).map_err(|_| unmapped())?;
            let planned = row.record.admin_file_values();
            if (file_values != (None, None) || planned.is_some_and(|values| values != (None, None)))
                && planned != Some(file_values)
            {
                // An old run might not have consumed the new columns. A pasted row may also
                // have used values that are not present in the file. Never infer the request.
                return Err(unavailable(
                    "Không xác minh được hình thức khám/chi trả từ dòng nguồn gốc. Hãy đối chiếu và tạo tệp xử lý lại thủ công.",
                ));
            }
        }
    }
    Ok(mapped.into_values().collect())
}

fn source_index(detail: &str, table: &RetryTable) -> ApiResult<usize> {
    let detail = detail.strip_prefix("Dòng ").ok_or_else(unmapped)?;
    let n = detail.split_once(" · ").map_or(detail, |(n, _)| n);
    if n.is_empty() || n.starts_with('0') || !n.bytes().all(|b| b.is_ascii_digit()) {
        return Err(unmapped());
    }
    n.parse::<usize>()
        .ok()
        .and_then(|n| n.checked_sub(1))
        .filter(|&idx| idx > table.header_index && idx < table.rows.len())
        .ok_or_else(unmapped)
}

fn source_keys(table: &RetryTable, row: &[String]) -> (String, Option<String>) {
    let name = table
        .name_col
        .and_then(|i| row.get(i))
        .map_or_else(String::new, |s| plain(s));
    let id = table
        .id_col
        .and_then(|i| row.get(i))
        .and_then(|s| identity(s));
    (name, id)
}

fn exam_label(index: usize, name: &str, id: Option<&str>) -> String {
    match (name.is_empty(), id) {
        (false, Some(id)) => format!("{name} · {id}"),
        (false, None) => name.into(),
        (true, Some(id)) => id.into(),
        (true, None) => format!("Dòng {}", index + 1),
    }
}

fn exam_lines(tool: Tool, rows: &[RunRow], table: &RetryTable) -> ApiResult<BTreeSet<usize>> {
    let mut seen = BTreeSet::new();
    let mut selected = BTreeSet::new();
    for row in rows {
        let idx = source_index(&row.record.detail, table)?;
        let (name, id) = source_keys(table, &table.rows[idx]);
        if row.record.label != exam_label(idx, &name, id.as_deref()) || !seen.insert(idx) {
            return Err(unmapped());
        }
        if row.state == Mark::Failed {
            if id.is_none() && (tool != Tool::Cls || name.is_empty()) {
                return Err(unmapped());
            }
            selected.insert(idx);
        }
    }
    let mut unsafe_ids = BTreeSet::new();
    let mut unsafe_names = BTreeSet::new();
    for (idx, source) in table.rows.iter().enumerate().skip(table.header_index + 1) {
        // Unvisited source lines are unsafe too: the original preview may have stopped early.
        if !selected.contains(&idx) {
            let (name, id) = source_keys(table, source);
            unsafe_ids.extend(id);
            if tool == Tool::Cls && !name.is_empty() {
                unsafe_names.insert(name.to_lowercase());
            }
        }
    }
    for &idx in &selected {
        let (name, id) = source_keys(table, &table.rows[idx]);
        if id.as_ref().is_some_and(|id| unsafe_ids.contains(id))
            || (tool == Tool::Cls && unsafe_names.contains(&name.to_lowercase()))
        {
            return Err(mixed());
        }
    }
    Ok(selected)
}

/// Quoting a CSV field is not sufficient to stop spreadsheet formula evaluation. Reject
/// a dangerous field instead of adding characters that would change the original input.
fn safe_cell(cell: &str) -> bool {
    if cell.starts_with(['\t', '\r', '\n'])
        || cell
            .chars()
            .any(|ch| ch.is_control() && !matches!(ch, '\r' | '\n' | '\t'))
    {
        return false;
    }
    let text = cell.trim_start_matches(|ch: char| {
        ch.is_whitespace()
            || matches!(ch,
            '\u{00ad}' | '\u{034f}' | '\u{061c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' |
            '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
    });
    text.trim_end() != "#CELL!" && !text.starts_with(['=', '+', '-', '@', '＝', '＋', '－', '＠'])
}

struct BoundedCsv(Vec<u8>);

impl Write for BoundedCsv {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > MAX_CSV.saturating_sub(self.0.len()) {
            return Err(io::Error::other("retry CSV exceeds source size limit"));
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn write_csv<S: AsRef<[String]>>(
    headers: &[String],
    rows: impl Iterator<Item = S>,
) -> ApiResult<Vec<u8>> {
    let mut writer = csv::WriterBuilder::new()
        .flexible(true)
        .quote_style(csv::QuoteStyle::Always)
        .terminator(csv::Terminator::CRLF)
        .from_writer(BoundedCsv("\u{feff}".as_bytes().to_vec()));
    let size_error = || unavailable("Không tạo được CSV dòng lỗi hoặc kích thước vượt 12 MB.");
    let mut add = |fields: &[String]| {
        if fields.iter().any(|cell| !safe_cell(cell)) {
            return Err(unavailable(
                "Dòng lỗi hoặc tiêu đề nguồn chứa công thức, ô lỗi hoặc dữ liệu có thể kích hoạt công thức trong bảng tính. Hãy sửa tệp nguồn thủ công.",
            ));
        }
        writer.write_record(fields).map_err(|_| size_error())
    };
    add(headers)?;
    for row in rows {
        add(row.as_ref())?;
    }
    writer
        .into_inner()
        .map(|buf| buf.0)
        .map_err(|_| size_error())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::RunHeader;
    use serde_json::json;
    use sha2::{Digest, Sha256};

    const AAA: &str = "000000000001";
    const BBB: &str = "000000000002";
    const CCC: &str = "000000000003";

    fn row(label: &str, detail: &str, state: Mark) -> RunRow {
        RunRow {
            record: serde_json::from_value(json!({"id":"fixture", "label":label,
                "detail":detail, "candidates":[], "state":"failed", "message":""}))
            .unwrap(),
            state,
            message: String::new(),
            choice: None,
        }
    }

    fn retained_run(tool: Tool, src: &Upload, rows: Vec<RunRow>) -> StoredRun {
        StoredRun {
            header: RunHeader {
                id: uuid::Uuid::new_v4().to_string(),
                owner: "a".repeat(64),
                tool,
                source_name: src.name.clone(),
                source_hash: Some(hash(&src.bytes)),
                phase: Phase::Finished,
                updated_at: 0,
                message: String::new(),
                count: Default::default(),
            },
            rows,
        }
    }

    fn upload(data: &str) -> Upload {
        Upload {
            name: "input.csv".into(),
            bytes: data.as_bytes().to_vec(),
        }
    }
    fn hash(data: &[u8]) -> String {
        format!("{:x}", Sha256::digest(data))
    }

    fn csv(bytes: &[u8]) -> Vec<Vec<String>> {
        assert!(bytes.starts_with(&[0xef, 0xbb, 0xbf]));
        csv::ReaderBuilder::new()
            .has_headers(false)
            .flexible(true)
            .from_reader(bytes)
            .records()
            .map(|r| r.unwrap().iter().map(str::to_owned).collect())
            .collect()
    }

    #[test]
    fn preserves_original_csv_header_cells_and_legacy_logical_line_index() {
        let src = upload(&format!(
            "Bản tổng hợp\nCCCD;Họ tên;Tuổi;Đề nghị;Ghi chú\n{AAA};A;40;2;đã lưu\n\n{BBB}; B ;45;3;\" hai\ndòng \"\n{CCC};C;40;4;đang chờ\n"
        ));
        let rows = [
            row(&format!("A · {AAA}"), "Dòng 3 · M3", Mark::Done),
            row(&format!("B · {BBB}"), "Dòng 4 · M3", Mark::Failed),
            row(&format!("C · {CCC}"), "Dòng 5 · M3", Mark::Unknown),
        ];
        let bytes = from_table(
            Tool::Conclusion,
            &rows,
            retry_table(&src, Tool::Conclusion).unwrap(),
        )
        .unwrap();
        assert_eq!(
            csv(&bytes),
            [
                vec!["CCCD", "Họ tên", "Tuổi", "Đề nghị", "Ghi chú"],
                vec![BBB, " B ", "45", "3", " hai\ndòng "]
            ]
        );
    }

    #[test]
    fn blocks_legacy_ambiguous_mapping_and_exam_mixed_or_unvisited_lines() {
        let src = upload(&format!(
            "CCCD,Họ tên,Tuổi,Đề nghị\n{AAA},A,40,2\n{AAA},A,45,3\n"
        ));
        for other in [
            Mark::Done,
            Mark::Working,
            Mark::Ready,
            Mark::Choose,
            Mark::Unknown,
            Mark::Skipped,
        ] {
            let rows = [
                row(&format!("A · {AAA}"), "Dòng 2 · M3", Mark::Failed),
                row(&format!("A · {AAA}"), "Dòng 3 · M3", other),
            ];
            assert!(
                from_table(
                    Tool::Conclusion,
                    &rows,
                    retry_table(&src, Tool::Conclusion).unwrap()
                )
                .unwrap_err()
                .message
                .contains("trùng")
            );
        }
        let unvisited = [row(&format!("A · {AAA}"), "Dòng 2 · M3", Mark::Failed)];
        assert!(
            from_table(
                Tool::Conclusion,
                &unvisited,
                retry_table(&src, Tool::Conclusion).unwrap()
            )
            .unwrap_err()
            .message
            .contains("trùng")
        );
        let invalid = [row(&format!("A · {BBB}"), "Dòng 2 · M3", Mark::Failed)];
        assert!(
            from_table(
                Tool::Conclusion,
                &invalid,
                retry_table(&src, Tool::Conclusion).unwrap()
            )
            .unwrap_err()
            .message
            .contains("Không xác minh")
        );
    }

    #[test]
    fn cls_names_without_shared_cccd_are_conservatively_grouped() {
        let src = upload(&format!(
            "CCCD,Họ tên,Tuổi,HGB\n{AAA},Tên vừa hợp lệ,40,15\n,TÊN VỪA HỢP LỆ,41,16\n"
        ));
        let rows = [
            row(
                &format!("Tên vừa hợp lệ · {AAA}"),
                "Dòng 2 · M3",
                Mark::Done,
            ),
            row("TÊN VỪA HỢP LỆ", "Dòng 3 · M3", Mark::Failed),
        ];
        assert!(
            from_table(Tool::Cls, &rows, retry_table(&src, Tool::Cls).unwrap())
                .unwrap_err()
                .message
                .contains("trùng")
        );
    }

    #[test]
    fn workplace_retry_preserves_exact_file_fields_but_rejects_unproven_override() {
        let src = upload(&format!(
            "CCCD,Hình thức khám,Hình thức chi trả\n{AAA},Khám theo hợp đồng,\n"
        ));
        let old_row = row(AAA, "Đã đọc phiếu", Mark::Failed);
        assert!(
            from_table(
                Tool::Workplace,
                &[old_row],
                retry_table(&src, Tool::Workplace).unwrap()
            )
            .unwrap_err()
            .message
            .contains("Không xác minh")
        );
        let mut expanded = row(AAA, "Đã đọc phiếu", Mark::Failed);
        let mut record = serde_json::to_value(&expanded.record).unwrap();
        record["operation"] =
            json!({"type":"workplace", "workplace":null,"exam_method":5083,"payment":null});
        expanded.record = serde_json::from_value(record).unwrap();
        assert_eq!(
            from_table(
                Tool::Workplace,
                &[expanded],
                retry_table(&src, Tool::Workplace).unwrap()
            )
            .map(|bytes| csv(&bytes))
            .unwrap(),
            [
                vec!["CCCD", "Hình thức khám", "Hình thức chi trả"],
                vec![AAA, "Khám theo hợp đồng", ""]
            ]
        );
    }

    #[test]
    fn workplace_all_failed_targets_are_deduped_but_mixed_targets_cannot_be_retried() {
        let src = upload(&format!(
            "CCCD,Ghi chú\n{AAA},  giữ nguyên  \n{BBB},không xuất\n"
        ));
        let mut rows = [
            row(
                &format!("{AAA} · M3 · Phiếu #1"),
                "Đơn vị · Tất cả phiếu",
                Mark::Failed,
            ),
            row(
                &format!("{AAA} · M4 · Phiếu #2"),
                "Đơn vị · Tất cả phiếu",
                Mark::Failed,
            ),
            row(
                &format!("{BBB} · M4 · Phiếu #3"),
                "Đơn vị · Tất cả phiếu",
                Mark::Done,
            ),
        ];
        let bytes = from_table(
            Tool::Workplace,
            &rows,
            retry_table(&src, Tool::Workplace).unwrap(),
        )
        .unwrap();
        assert_eq!(
            csv(&bytes),
            [vec!["CCCD", "Ghi chú"], vec![AAA, "  giữ nguyên  "]]
        );
        for other in [Mark::Done, Mark::Ready, Mark::Unknown, Mark::Skipped] {
            rows[1].state = other;
            assert!(
                from_table(
                    Tool::Workplace,
                    &rows,
                    retry_table(&src, Tool::Workplace).unwrap()
                )
                .unwrap_err()
                .message
                .contains("trùng")
            );
        }
        // A lookup repeats reads, not a mutation, so the same ID can be exported safely once.
        let bytes = from_table(
            Tool::Lookup,
            &rows,
            retry_table(&src, Tool::Lookup).unwrap(),
        )
        .unwrap();
        assert_eq!(csv(&bytes)[1], vec![AAA, "  giữ nguyên  "]);
    }

    #[test]
    fn workbook_uses_imported_sheet_cells_but_never_cached_formula_values() {
        use std::io::{Cursor, Read};
        let original =
            crate::templates::workbook(crate::templates::TemplateKind::Conclusion).unwrap();
        let mut input = zip::ZipArchive::new(Cursor::new(original)).unwrap();
        let mut output = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for i in 0..input.len() {
            let mut part = input.by_index(i).unwrap();
            output
                .start_file(part.name(), zip::write::SimpleFileOptions::default())
                .unwrap();
            if part.name() == "xl/worksheets/sheet1.xml" {
                let mut xml = String::new();
                part.read_to_string(&mut xml).unwrap();
                let rows = format!(
                    r#"
                    <row r="2"><c r="A2" t="inlineStr"><is><t>{AAA}</t></is></c><c r="B2" t="inlineStr"><is><t xml:space="preserve"> A  </t></is></c><c r="D2"><v>40</v></c><c r="E2"><v>2</v></c></row>
                    <row r="3"><c r="A3" t="inlineStr"><is><t>{BBB}</t></is></c><c r="B3" t="inlineStr"><is><t>B</t></is></c><c r="D3"><v>40</v></c><c r="E3"><f>1+1</f><v>2</v></c></row>"#
                );
                let xml = xml.replace("</sheetData>", &format!("{rows}</sheetData>"));
                output.write_all(xml.as_bytes()).unwrap();
            } else {
                io::copy(&mut part, &mut output).unwrap();
            }
        }
        let src = Upload {
            name: "fixture.xlsx".into(),
            bytes: output.finish().unwrap().into_inner(),
        };
        let mut rows = [
            row(&format!("A · {AAA}"), "Dòng 2 · M3", Mark::Failed),
            row(&format!("B · {BBB}"), "Dòng 3 · M3", Mark::Skipped),
        ];
        let bytes = from_table(
            Tool::Conclusion,
            &rows,
            retry_table(&src, Tool::Conclusion).unwrap(),
        )
        .unwrap();
        assert_eq!(csv(&bytes)[1], [AAA, " A  ", "", "40", "2"]);
        rows[1].state = Mark::Failed;
        let error = from_table(
            Tool::Conclusion,
            &rows,
            retry_table(&src, Tool::Conclusion).unwrap(),
        )
        .unwrap_err();
        assert!(error.message.contains("công thức"));
    }

    #[test]
    fn non_executable_csv_or_error_without_mutating_source_values() {
        let headers = ["CCCD".to_owned()];
        for bad in [
            "\tHello",
            "\nHello",
            "#CELL!",
            " =SUM(1)",
            "\u{feff}@SUM(1)",
            "\u{200d}＋1",
            "-unsafe",
        ] {
            assert!(write_csv(&headers, [vec![bad.into()]].into_iter()).is_err());
        }
        let bytes = write_csv(
            &headers,
            [vec!["literal;=not a separate cell".into()]].into_iter(),
        )
        .unwrap();
        assert_eq!(csv(&bytes)[1], ["literal;=not a separate cell"]);
    }

    #[cfg(windows)]
    #[test]
    fn native_store_only_yields_verified_sources_and_supports_lookup_list() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("db.sqlite3")).unwrap();
        let src = upload(&format!("CCCD,Ghi chú\n{AAA},giữ nguyên\n"));
        let mut run = retained_run(
            Tool::Lookup,
            &src,
            vec![
                row(AAA, "M3", Mark::Failed),
                row(AAA, "M4", Mark::Done),
                row(BBB, "M3", Mark::Done),
            ],
        );
        assert!(encode(&run, &store).is_err());
        let fingerprint = run.header.source_hash.clone().unwrap();
        store
            .save_source(&run.header.owner, &fingerprint, &src.bytes)
            .unwrap();
        let bytes = encode(&run, &store).unwrap();
        assert_eq!(csv(&bytes)[1], [AAA, "giữ nguyên"]);
        run.header.owner = "b".repeat(64);
        assert!(encode(&run, &store).is_err());
        run.header.source_hash = None;
        let bytes = encode(&run, &store).unwrap();
        assert_eq!(csv(&bytes), [vec!["CCCD"], vec![AAA]]);
        run.header.tool = Tool::Workplace;
        assert!(encode(&run, &store).is_err());
    }

    #[test]
    fn refuses_retry_csv_over_twelve_megabytes() {
        let headers = ["CCCD".to_owned()];
        let cell = "x".repeat(2 * 1024 * 1024);
        let error = write_csv(&headers, (0..7).map(|_| vec![cell.clone()])).unwrap_err();
        assert!(error.message.contains("12 MB"), "{}", error.message);
    }
}
