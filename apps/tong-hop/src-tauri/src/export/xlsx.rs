//! Offline OOXML report. All cells use literal text, never formulas or external links.

use crate::medinet::{ApiError, ApiResult};
use std::io::{Cursor, Write};
use zip::{CompressionMethod, ZipWriter, result::ZipResult, write::SimpleFileOptions};

const XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;
const SHEET_NS: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
pub(super) const MAX_COLUMNS: usize = 256;

pub(super) fn too_many_columns() -> ApiError {
    file_error("Báo cáo có hơn 256 cột. Hãy xuất CSV để giữ đủ các trường.")
}
const MAX_ROWS: usize = 1_048_573; // Excel's sheet limit less the three heading rows.
const CONTENT_TYPES: &str = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/xml"/>
  <Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
  <Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>
  <Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>
</Types>"#;
const ROOT_RELS: &str = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>
</Relationships>"#;
const WORKBOOK: &str = r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <bookViews><workbookView/></bookViews><sheets><sheet name="Kết quả" sheetId="1" r:id="rId1"/></sheets>
</workbook>"#;
const WORKBOOK_RELS: &str = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
  <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>
</Relationships>"#;
const STYLES: &str = r#"<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <fonts count="3"><font><sz val="11"/><name val="Calibri"/></font><font><b/><sz val="18"/><name val="Calibri"/></font><font><b/><sz val="11"/><color rgb="FFFFFFFF"/><name val="Calibri"/></font></fonts>
  <fills count="3"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill><fill><patternFill patternType="solid"><fgColor rgb="FF4338CA"/><bgColor indexed="64"/></patternFill></fill></fills>
  <borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders>
  <cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs>
  <cellXfs count="4">
    <xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/>
    <xf numFmtId="0" fontId="1" fillId="0" borderId="0" xfId="0" applyFont="1"/>
    <xf numFmtId="0" fontId="2" fillId="2" borderId="0" xfId="0" applyFont="1" applyFill="1" applyAlignment="1"><alignment vertical="center"/></xf>
    <xf numFmtId="49" fontId="0" fillId="0" borderId="0" xfId="0" applyNumberFormat="1" applyAlignment="1"><alignment vertical="top" wrapText="1"/></xf>
  </cellXfs>
  <cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles>
</styleSheet>"#;

// Widths allow the header or identifiers to remain visible while notes and details wrap.
fn column_width(header: &str) -> usize {
    match header {
        "Dòng" => 9,
        "Mẫu" => 13,
        "CCCD" | "Ngày khám" | "Mã bản ghi" | "Mã phiếu" => 18,
        "Họ tên" => 28,
        "Tình trạng" | "Hình thức chi trả" | "Kết quả xử lý" | "Trạng thái" => 23,
        "Thông tin" => 32,
        "Hồ sơ" | "Phiếu đã chọn" => 38,
        "Ghi chú" => 52,
        _ => 24,
    }
}

fn file_error(message: &str) -> ApiError {
    ApiError {
        code: "file",
        message: message.into(),
    }
}

pub(super) fn encode(
    title: &str,
    date_range: &str,
    headers: &[&str],
    rows: &[Vec<String>],
) -> ApiResult<Vec<u8>> {
    encode_rows(title, date_range, headers, rows.iter())
}

pub(super) fn encode_rows<T: AsRef<[String]>>(
    title: &str,
    date_range: &str,
    headers: &[&str],
    rows: impl ExactSizeIterator<Item = T>,
) -> ApiResult<Vec<u8>> {
    if headers.len() > MAX_COLUMNS {
        return Err(file_error(
            "Báo cáo có hơn 256 cột. Hãy xuất CSV để giữ đủ các trường.",
        ));
    }
    if headers.len() < 2 || rows.len() > MAX_ROWS {
        return Err(file_error("Dữ liệu không hợp lệ để xuất XLSX."));
    }
    fn too_long(text: &str) -> bool {
        text.len() > 32_767 && text.encode_utf16().take(32_768).count() > 32_767
    }
    let cell_error = || file_error("Có ô vượt giới hạn 32.767 ký tự của Excel.");
    if [title, date_range]
        .into_iter()
        .chain(headers.iter().copied())
        .any(too_long)
    {
        return Err(cell_error());
    }
    // Consume source cells one row at a time, without allocating a second wide table in memory.
    let count = rows.len();
    let mut error = None;
    let result = workbook(
        title,
        date_range,
        headers,
        count,
        rows.take_while(|row| {
            let row = row.as_ref();
            error = if row.len() != headers.len() {
                Some(file_error("Dữ liệu không hợp lệ để xuất XLSX."))
            } else if row.iter().any(|s| too_long(s)) {
                Some(cell_error())
            } else {
                None
            };
            error.is_none()
        }),
    );
    match error {
        Some(error) => Err(error),
        None => result.map_err(|_| file_error("Không tạo được tệp XLSX.")),
    }
}

fn workbook<T: AsRef<[String]>>(
    title: &str,
    date_range: &str,
    headers: &[&str],
    row_count: usize,
    rows: impl Iterator<Item = T>,
) -> ZipResult<Vec<u8>> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    for (name, body) in [
        ("[Content_Types].xml", CONTENT_TYPES),
        ("_rels/.rels", ROOT_RELS),
        ("xl/workbook.xml", WORKBOOK),
        ("xl/_rels/workbook.xml.rels", WORKBOOK_RELS),
        ("xl/styles.xml", STYLES),
    ] {
        zip.start_file(name, options)?;
        zip.write_all(XML.as_bytes())?;
        zip.write_all(body.as_bytes())?;
    }
    zip.start_file("xl/worksheets/sheet1.xml", options)?;
    zip.write_all(XML.as_bytes())?;
    write_sheet(&mut zip, title, date_range, headers, row_count, rows)?;
    Ok(zip.finish()?.into_inner())
}

fn column_name(index: usize) -> String {
    let mut column = index + 1;
    let mut reversed = Vec::new();
    while column != 0 {
        column -= 1;
        reversed.push(char::from(b'A' + (column % 26) as u8));
        column /= 26;
    }
    reversed.into_iter().rev().collect()
}

fn write_sheet<T: AsRef<[String]>>(
    out: &mut impl Write,
    title: &str,
    date_range: &str,
    headers: &[&str],
    row_count: usize,
    rows: impl Iterator<Item = T>,
) -> std::io::Result<()> {
    let columns: Vec<_> = (0..headers.len()).map(column_name).collect();
    let last_col = &columns[headers.len() - 1];
    let last_row = row_count + 3;
    write!(
        out,
        r#"<worksheet xmlns="{SHEET_NS}"><dimension ref="A1:{last_col}{last_row}"/><sheetViews><sheetView workbookViewId="0"><pane ySplit="3" topLeftCell="A4" activePane="bottomLeft" state="frozen"/><selection pane="bottomLeft" activeCell="A4" sqref="A4"/></sheetView></sheetViews><sheetFormatPr defaultRowHeight="17"/><cols>"#
    )?;
    for (index, header) in headers.iter().enumerate() {
        let col = index + 1;
        let width = column_width(header);
        write!(
            out,
            r#"<col min="{col}" max="{col}" width="{width}" customWidth="1"/>"#
        )?;
    }
    out.write_all(br#"</cols><sheetData><row r="1" ht="30" customHeight="1">"#)?;
    write_cell(out, "A", 1, 1, title)?;
    out.write_all(b"</row>")?;
    if !date_range.is_empty() {
        out.write_all(br#"<row r="2">"#)?;
        write_cell(out, "A", 2, 0, date_range)?;
        out.write_all(b"</row>")?;
    }
    out.write_all(br#"<row r="3" ht="22" customHeight="1">"#)?;
    for (column, header) in columns.iter().zip(headers) {
        write_cell(out, column, 3, 2, header)?;
    }
    out.write_all(b"</row>")?;
    for (index, row) in rows.enumerate() {
        let row_number = index + 4;
        write!(out, r#"<row r="{row_number}">"#)?;
        for (column, value) in columns.iter().zip(row.as_ref()) {
            if !value.is_empty() {
                write_cell(out, column, row_number, 3, value)?;
            }
        }
        out.write_all(b"</row>")?;
    }
    write!(
        out,
        r#"</sheetData><autoFilter ref="A3:{last_col}{last_row}"/><mergeCells count="2"><mergeCell ref="A1:{last_col}1"/><mergeCell ref="A2:{last_col}2"/></mergeCells></worksheet>"#
    )
}

fn write_cell(
    out: &mut impl Write,
    col: &str,
    row: usize,
    style: u8,
    text: &str,
) -> std::io::Result<()> {
    write!(
        out,
        r#"<c r="{col}{row}" s="{style}" t="inlineStr"><is><t xml:space="preserve">"#
    )?;
    let mut start = 0;
    for (offset, ch) in text.char_indices() {
        let replacement = match ch {
            '&' => "&amp;",
            '<' => "&lt;",
            '>' => "&gt;",
            '\r' => "&#13;",
            // Escape the leading underscore of a literal OOXML escape to prevent Excel
            // interpreting the text (for example, a name containing `_x000A_`).
            '_' if text
                .as_bytes()
                .get(offset..offset + 7)
                .is_some_and(is_encoded_unit) =>
            {
                "_x005F_"
            }
            // Characters forbidden by XML 1.0 are malformed input, not spreadsheet markup.
            '\u{0}'..='\u{8}'
            | '\u{B}'
            | '\u{C}'
            | '\u{E}'..='\u{1F}'
            | '\u{FFFE}'
            | '\u{FFFF}' => "\u{FFFD}",
            _ => continue,
        };
        out.write_all(&text.as_bytes()[start..offset])?;
        out.write_all(replacement.as_bytes())?;
        start = offset + ch.len_utf8();
    }
    out.write_all(&text.as_bytes()[start..])?;
    out.write_all(b"</t></is></c>")
}

fn is_encoded_unit(bytes: &[u8]) -> bool {
    bytes[1] == b'x' && bytes[6] == b'_' && bytes[2..6].iter().all(u8::is_ascii_hexdigit)
}

#[cfg(test)]
mod tests {
    use super::*;
    use calamine::{Data, Reader, Xlsx};
    use std::io::Read;

    #[test]
    fn lookup_workbook_preserves_text_zeros_unicode_and_formula_like_input() {
        let headers = [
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
        let values = [
            "000123456789",
            "M3",
            "  Nguyễn Văn A & <B>  ",
            "01/12/2026",
            "00042",
            "=1+1",
            "+chờ",
            "-trống",
            "@đã xem",
            "dòng 1\ndòng 2",
        ];
        let title = "Medinet Tổng hợp — Tra cứu CCCD";
        let range = "01/12/2026 – 04/12/2026";
        let bytes = encode(
            title,
            range,
            &headers,
            &[values.map(str::to_owned).to_vec()],
        )
        .unwrap();
        let mut xlsx: Xlsx<_> = Xlsx::new(Cursor::new(&bytes)).unwrap();
        assert_eq!(xlsx.sheet_names(), ["Kết quả"]);
        let cells = xlsx.worksheet_range("Kết quả").unwrap();
        assert_eq!(cells.get_value((0, 0)), Some(&Data::String(title.into())));
        assert_eq!(cells.get_value((1, 0)), Some(&Data::String(range.into())));
        for (col, text) in headers.iter().enumerate() {
            assert_eq!(
                cells.get_value((2, col as u32)),
                Some(&Data::String((*text).into()))
            );
        }
        for (col, text) in values.iter().enumerate() {
            assert_eq!(
                cells.get_value((3, col as u32)),
                Some(&Data::String((*text).into()))
            );
        }
        assert!(xlsx.worksheet_formula("Kết quả").unwrap().is_empty());
        let mut zip = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
        let mut xml = String::new();
        zip.by_name("xl/worksheets/sheet1.xml")
            .unwrap()
            .read_to_string(&mut xml)
            .unwrap();
        assert!(xml.contains(r#"ySplit="3""#) && xml.contains(r#"<autoFilter ref="A3:J4"/>"#));
    }

    #[test]
    fn six_columns_allow_empty_fields_and_replace_invalid_xml() {
        let headers = [
            "Dòng",
            "Thông tin",
            "Hồ sơ",
            "Phiếu đã chọn",
            "Trạng thái",
            "Ghi chú",
        ];
        let row = ["1", "Nguyễn", "", "", "Đã xử lý", "ký tự\u{0}lỗi"]
            .map(str::to_owned)
            .to_vec();
        let bytes = encode("Kết luận KSK", "", &headers, &[row]).unwrap();
        let mut xlsx: Xlsx<_> = Xlsx::new(Cursor::new(&bytes)).unwrap();
        let cells = xlsx.worksheet_range("Kết quả").unwrap();
        assert_eq!(cells.get_value((3, 2)), Some(&Data::Empty));
        assert_eq!(
            cells.get_value((3, 5)),
            Some(&Data::String("ký tự\u{FFFD}lỗi".into()))
        );
        let mut cell = Vec::new();
        write_cell(&mut cell, "A", 1, 3, "_x000A_ & <script>").unwrap();
        let cell = String::from_utf8(cell).unwrap();
        assert!(cell.contains("_x005F_x000A_ &amp; &lt;script&gt;"));
    }

    #[test]
    fn wide_workbook_uses_excel_coordinates_past_z_and_enforces_column_bound() {
        assert_eq!(
            [
                column_name(0),
                column_name(25),
                column_name(26),
                column_name(51),
                column_name(52),
                column_name(255)
            ],
            ["A", "Z", "AA", "AZ", "BA", "IV"]
        );
        let headers: Vec<_> = (0..MAX_COLUMNS).map(column_name).collect();
        let refs: Vec<_> = headers.iter().map(String::as_str).collect();
        let mut row = vec![String::new(); MAX_COLUMNS];
        row[26] = "Ô AA".into();
        row[MAX_COLUMNS - 1] = "Ô IV".into();
        let bytes = encode("Báo cáo", "", &refs, &[row]).unwrap();
        let mut xlsx = Xlsx::new(Cursor::new(&bytes)).unwrap();
        let cells = xlsx.worksheet_range("Kết quả").unwrap();
        assert_eq!(cells.get((2, 26)).unwrap().to_string(), "AA");
        assert_eq!(cells.get((3, 26)).unwrap().to_string(), "Ô AA");
        assert_eq!(cells.get((3, 255)).unwrap().to_string(), "Ô IV");
        let mut zip = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
        let mut xml = String::new();
        zip.by_name("xl/worksheets/sheet1.xml")
            .unwrap()
            .read_to_string(&mut xml)
            .unwrap();
        assert!(xml.contains(r#"<dimension ref="A1:IV4"/>"#));
        assert!(xml.contains(r#"<autoFilter ref="A3:IV4"/>"#));
        assert!(xml.contains(r#"<c r="AA4""#));
        let error = encode("Báo cáo", "", &["x"; MAX_COLUMNS + 1], &[]).unwrap_err();
        assert!(error.message.contains("CSV"));
    }

    #[test]
    fn rejects_invalid_shapes_and_excessive_excel_cell_length() {
        assert!(encode("Báo cáo", "", &["A", "B"], &[vec!["một ô".into()]]).is_err());
        let rows = vec![vec!["😀".repeat(16_384), "".into()]];
        assert!(encode("Báo cáo", "", &["A", "B"], &rows).is_err());
    }
}
