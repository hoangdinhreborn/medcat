//! Blank import workbooks. No input from the user's records is used to generate these files.

use std::{
    fmt::Write as _,
    io::{Cursor, Write},
};

use crate::{
    domain::{import::ADMIN_HEADERS, suggestion_label},
    intake::catalogs,
};
use serde::Deserialize;
use zip::{CompressionMethod, ZipWriter, result::ZipResult, write::SimpleFileOptions};

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TemplateKind {
    Lookup,
    Conclusion,
    Cls,
    Workplace,
    Create,
}

const ID_HEADERS: &[&str] = &["CCCD"];
const LOOKUP_NOTES: &[&str] = &[
    "Nhập một số CCCD/CMND (9–12 chữ số) mỗi dòng, tối đa 20.000 số. Không điền họ tên hoặc ngày sinh.",
    "Chọn tệp trong mục Tra cứu, rồi chọn mẫu phiếu và khoảng ngày nếu cần lọc kết quả.",
];
const WORKPLACE_NOTES: &[&str] = &[
    "Nhập một số CCCD/CMND (9–12 chữ số) mỗi dòng, tối đa 20.000 số. Tệp chỉ có cột CCCD vẫn được hỗ trợ.",
    "Hình thức khám và Hình thức chi trả: chọn tên trong danh sách thả xuống. Vẫn nhận mã cũ. Bỏ trống từng ô để giữ nguyên giá trị trên phiếu.",
    "Không dùng giá trị khám/chi trả chung để điền ô trống trong tệp; các lựa chọn chung đó chỉ áp dụng cho danh sách CCCD nhập tay.",
    "Nếu cần đổi Nơi công tác, chọn giá trị chung trong ứng dụng. Lựa chọn này áp dụng cho cả tệp và danh sách nhập tay; không điền nơi công tác vào Excel.",
    "Mã chi trả trong tệp là mã lựa chọn tương đương. Ứng dụng dùng mã theo mẫu của phiếu đã chọn; không ghi mã của mẫu khác lên phiếu.",
    "Người sử dụng lao động chi trả (4040) chỉ áp dụng M2/M3. Nguồn khác (4042 hoặc 5054) chỉ áp dụng khi phiếu đã ghi rõ nguồn chi trả. Xem trước đúng phiếu trước khi ghi.",
];
const CONCLUSION_HEADERS: &[&str] = &["CCCD", "Họ tên", "Ngày sinh", "Tuổi", "Đề nghị"];
const CLS_HEADERS: &[&str] = &[
    "CCCD",
    "Họ tên",
    "Ngày sinh",
    "Tuổi",
    "PRO",
    "GLU.NT",
    "KET",
    "BIL",
    "URO",
    "NIT",
    "ERY",
    "LEU",
    "PH",
    "SG",
    "ALT",
    "AST",
    "CREA",
    "GLU",
    "URE",
    "PLT",
    "LYM#",
    "MID#",
    "WBC",
    "RDW-CV",
    "MCHC",
    "MCH",
    "MCV",
    "HCT",
    "HGB",
    "RBC",
];
const COMMON_NOTES: &[&str] = &[
    "Nhập từ dòng 2 tại trang Dữ liệu. Giữ nguyên hàng tiêu đề và không nhập công thức.",
    "Cột CCCD dùng định dạng Văn bản để giữ số 0 ở đầu. Nếu sao chép, hãy dán giá trị vào mẫu.",
];
const CONCLUSION_NOTES: &[&str] = &[
    "Bắt buộc điền CCCD, Đề nghị và ít nhất một trong hai cột Tuổi / Ngày sinh (dd/mm/yyyy).",
    "Chọn tên đề nghị đã xác nhận trong danh sách thả xuống. Vẫn nhận mã 1–4 hoặc 5172–5175 từ tệp cũ.",
];
const CLS_NOTES: &[&str] = &[
    "Bắt buộc điền Họ tên và ít nhất một trong hai cột Tuổi / Ngày sinh (dd/mm/yyyy). Nên điền CCCD để đối chiếu.",
    "Chỉ nhập kết quả đã xác nhận. Ô trống không phải âm tính. Không dùng số 0 thay cho kết quả chưa có.",
    "Dòng không có kết quả chỉ được ghi là Từ chối xét nghiệm khi bật tùy chọn và xác nhận riêng trong ứng dụng.",
    "NIT dùng Âm tính / Dương tính (hoặc NEG / POS). Với HCT, nhập trị số phần trăm, không định dạng Phần trăm trong Excel.",
];

impl TemplateKind {
    pub fn filename(self) -> &'static str {
        match self {
            Self::Lookup => "MedCat-Mau-Tra-Cuu-Ho-So.xlsx",
            Self::Conclusion => "MedCat-Mau-Ket-Luan.xlsx",
            Self::Cls => "MedCat-Mau-Can-Lam-Sang.xlsx",
            Self::Workplace => "MedCat-Mau-Cap-Nhat-Hanh-Chinh.xlsx",
            Self::Create => "MedCat-Mau-Tao-Phieu.xlsx",
        }
    }

    fn headers(self) -> &'static [&'static str] {
        match self {
            Self::Conclusion => CONCLUSION_HEADERS,
            Self::Cls => CLS_HEADERS,
            Self::Lookup => ID_HEADERS,
            Self::Workplace => ADMIN_HEADERS,
            Self::Create => &crate::intake::HEADERS,
        }
    }

    fn notes(self) -> &'static [&'static str] {
        match self {
            Self::Lookup => LOOKUP_NOTES,
            Self::Conclusion => CONCLUSION_NOTES,
            Self::Cls => CLS_NOTES,
            Self::Workplace => WORKPLACE_NOTES,
            Self::Create => &[
                "Mẫu mauphieudk, một người một dòng. Điền đủ cột; dùng dd/mm/yyyy cho Ngày sinh và Ngày khám.",
                "Nhập CCCD 12 chữ số và số điện thoại dưới dạng văn bản. Quy tắc kiểm tra của Medinet có thể chặt hơn kiểm tra định dạng trong app.",
                "Cột Xã/Phường: nhập tên đầy đủ (gồm Xã hoặc Phường), có thể không dấu. Nếu biết ID Medinet thì nhập ID; không cần tự tìm mã.",
                "Ví dụ: Tỉnh/Thành ghi Tỉnh Tuyên Quang (hoặc 5); Xã/Phường ghi Xã Yên Cường (hoặc 351).",
                "Sau khi nhập tệp, bấm Đối chiếu Xã/Phường. App tra theo tỉnh đã chọn, báo dòng không khớp hoặc trùng tên, không tự đoán hay sửa tệp Excel.",
                "Tỉnh/Thành dùng ID của Medinet, không dùng mã tỉnh từ nguồn khác. Không suy ra tình trạng xét nghiệm từ dữ liệu trống.",
                "Chèn dữ liệu từ dòng 2 ở trang Dữ liệu. Giữ nguyên tên cột; không dùng công thức và không tạo dòng trùng CCCD + ngày khám.",
                "Mẫu này dùng để kiểm tra bản nháp. Không tạo phiếu hoặc tự gửi nội dung lên Medinet.",
            ],
        }
    }
}

const XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;
const SHEET_NS: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const CONTENT_TYPES: &str = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/xml"/>
  <Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
  <Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>
  <Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>
  <Override PartName="/xl/worksheets/sheet2.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>
</Types>"#;
const ROOT_RELS: &str = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>
</Relationships>"#;
const WORKBOOK: &str = r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <bookViews><workbookView/></bookViews>
  <sheets><sheet name="Dữ liệu" sheetId="1" r:id="rId1"/><sheet name="Hướng dẫn" sheetId="2" r:id="rId2"/></sheets>
</workbook>"#;
const WORKBOOK_RELS: &str = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
  <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet2.xml"/>
  <Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>
</Relationships>"#;
const STYLES: &str = r#"<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <fonts count="2"><font><sz val="11"/><name val="Calibri"/></font><font><b/><sz val="11"/><color rgb="FFFFFFFF"/><name val="Calibri"/></font></fonts>
  <fills count="3"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill><fill><patternFill patternType="solid"><fgColor rgb="FF4338CA"/><bgColor indexed="64"/></patternFill></fill></fills>
  <borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders>
  <cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs>
  <cellXfs count="4">
    <xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/>
    <xf numFmtId="0" fontId="1" fillId="2" borderId="0" xfId="0" applyFont="1" applyFill="1"/>
    <xf numFmtId="49" fontId="0" fillId="0" borderId="0" xfId="0" applyNumberFormat="1"/>
    <xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0" applyAlignment="1"><alignment vertical="center" wrapText="1"/></xf>
  </cellXfs>
  <cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles>
</styleSheet>"#;

fn column_name(mut index: usize) -> String {
    let mut result = Vec::new();
    loop {
        result.push((b'A' + (index % 26) as u8) as char);
        if index < 26 {
            break;
        }
        index = index / 26 - 1;
    }
    result.into_iter().rev().collect()
}

fn inline_cell(sheet: &mut String, reference: &str, style: u8, text: &str) {
    write!(
        sheet,
        r#"<c r="{reference}" s="{style}" t="inlineStr"><is><t>"#
    )
    .unwrap();
    for ch in text.chars() {
        match ch {
            '&' => sheet.push_str("&amp;"),
            '<' => sheet.push_str("&lt;"),
            '>' => sheet.push_str("&gt;"),
            _ => sheet.push(ch),
        }
    }
    sheet.push_str("</t></is></c>");
}

struct Dropdown {
    target: &'static str,
    name: &'static str,
    labels: Vec<&'static str>,
}

fn dropdowns(kind: TemplateKind) -> Vec<Dropdown> {
    let catalog_labels =
        |entries: &'static [(u32, &'static str)]| entries.iter().map(|&(_, label)| label).collect();
    match kind {
        TemplateKind::Conclusion => vec![Dropdown {
            target: "E2:E5001",
            name: "MedCatDeNghi",
            labels: (5172..=5175)
                .map(|id| suggestion_label(id).unwrap())
                .collect(),
        }],
        TemplateKind::Workplace => vec![
            Dropdown {
                target: "B2:B5001",
                name: "MedCatHinhThucKham",
                labels: catalog_labels(catalogs::METHOD),
            },
            // Shared labels appear once; the importer chooses the wire ID for M2/M3 or M4.
            Dropdown {
                target: "C2:C5001",
                name: "MedCatHinhThucChiTra",
                labels: catalog_labels(catalogs::PAYMENT),
            },
        ],
        _ => vec![],
    }
}

fn workbook_xml(lists: &[Dropdown]) -> String {
    let mut xml = WORKBOOK.trim_end_matches("</workbook>").to_owned();
    if !lists.is_empty() {
        xml.push_str("<definedNames>");
        for (index, list) in lists.iter().enumerate() {
            let col = column_name(index + 1);
            write!(
                xml,
                r#"<definedName name="{}">'Hướng dẫn'!${col}$2:${col}${}</definedName>"#,
                list.name,
                list.labels.len() + 1
            )
            .unwrap();
        }
        xml.push_str("</definedNames>");
    }
    xml.push_str("</workbook>");
    xml
}

fn data_sheet(kind: TemplateKind, lists: &[Dropdown]) -> String {
    let headers = kind.headers();
    let mut sheet = format!(
        r#"<worksheet xmlns="{SHEET_NS}"><dimension ref="A1:{}1"/><sheetViews><sheetView workbookViewId="0"><pane ySplit="1" topLeftCell="A2" activePane="bottomLeft" state="frozen"/></sheetView></sheetViews><cols><col min="1" max="1" width="20" style="2" customWidth="1"/>"#,
        column_name(headers.len() - 1),
    );
    if matches!(kind, TemplateKind::Create) {
        for (index, header) in headers.iter().enumerate().skip(1) {
            let col = index + 1;
            let style = if matches!(*header, "Số điện thoại" | "Ngày sinh" | "Ngày khám")
            {
                2
            } else {
                0
            };
            write!(
                sheet,
                r#"<col min="{col}" max="{col}" width="26" style="{style}" customWidth="1"/>"#
            )
            .unwrap();
        }
    } else if matches!(kind, TemplateKind::Workplace) {
        sheet.push_str(r#"<col min="2" max="3" width="37" customWidth="1"/>"#);
    } else if headers.len() > 1 {
        sheet.push_str(r#"<col min="2" max="2" width="27" customWidth="1"/><col min="3" max="3" width="16" customWidth="1"/>"#);
    }
    if matches!(kind, TemplateKind::Conclusion) {
        sheet.push_str(r#"<col min="5" max="5" width="62" customWidth="1"/>"#);
    }
    if let TemplateKind::Cls = kind {
        // Text cells for HCT let a typed percentage be preserved as entered, not as an Excel fraction.
        let hct = headers.iter().position(|&header| header == "HCT").unwrap() + 1;
        write!(
            sheet,
            r#"<col min="{hct}" max="{hct}" width="12" style="2" customWidth="1"/>"#
        )
        .unwrap();
    }
    sheet.push_str(r#"</cols><sheetData><row r="1" ht="23" customHeight="1">"#);
    for (index, header) in headers.iter().enumerate() {
        inline_cell(&mut sheet, &format!("{}1", column_name(index)), 1, header);
    }
    sheet.push_str("</row></sheetData>");
    if !lists.is_empty() {
        write!(sheet, r#"<dataValidations count="{}">"#, lists.len()).unwrap();
        let prompt = if matches!(kind, TemplateKind::Workplace) {
            "Chọn tên trong danh sách. Để trống nếu muốn giữ nguyên."
        } else {
            "Chọn tên đề nghị đã xác nhận."
        };
        for list in lists {
            // Keep legacy IDs pasteable; the importer still validates every non-blank value.
            write!(sheet, r#"<dataValidation type="list" allowBlank="1" showInputMessage="1" showErrorMessage="0" promptTitle="Chọn theo tên" prompt="{prompt}" sqref="{}"><formula1>{}</formula1></dataValidation>"#, list.target, list.name).unwrap();
        }
        sheet.push_str("</dataValidations>");
    }
    sheet.push_str("</worksheet>");
    sheet
}

fn instructions_sheet(kind: TemplateKind, lists: &[Dropdown]) -> String {
    let mut sheet = format!(
        r#"<worksheet xmlns="{SHEET_NS}"><cols><col min="1" max="1" width="104" customWidth="1"/>"#
    );
    if !lists.is_empty() {
        write!(
            sheet,
            r#"<col min="2" max="{}" hidden="1"/>"#,
            lists.len() + 1
        )
        .unwrap();
    }
    sheet.push_str(r#"</cols><sheetData><row r="1" ht="23" customHeight="1">"#);
    inline_cell(&mut sheet, "A1", 1, "Hướng dẫn sử dụng mẫu Medinet");
    sheet.push_str("</row>");
    let codes = (1..=4)
        .filter(|_| matches!(kind, TemplateKind::Conclusion))
        .map(|code| {
            let wire = 5171 + code;
            let label =
                suggestion_label(wire).expect("all conclusion codes must have an import label");
            format!("{code} (hoặc {wire}): {label}")
        })
        .collect::<Vec<_>>();
    let reference: Vec<_> = match kind {
        TemplateKind::Create => crate::intake::template_catalog_notes().collect(),
        TemplateKind::Workplace => [
            (ADMIN_HEADERS[1], catalogs::METHOD),
            ("Hình thức chi trả (M2/M3)", catalogs::PAYMENT),
            ("Hình thức chi trả (M4)", catalogs::PAYMENT_M4),
        ]
        .into_iter()
        .flat_map(|(column, values)| {
            values
                .iter()
                .map(move |(id, label)| format!("{column} · {id}: {label}"))
        })
        .collect(),
        _ => Vec::new(),
    };
    let notes: Vec<_> = COMMON_NOTES
        .iter()
        .chain(kind.notes())
        .copied()
        .chain(codes.iter().chain(&reference).map(String::as_str))
        .collect();
    let list_rows = lists
        .iter()
        .map(|list| list.labels.len())
        .max()
        .unwrap_or(0);
    for index in 0..notes.len().max(list_rows) {
        let row = index + 2;
        write!(sheet, r#"<row r="{row}" ht="32" customHeight="1">"#).unwrap();
        if let Some(note) = notes.get(index) {
            inline_cell(&mut sheet, &format!("A{row}"), 3, note);
        }
        for (col, list) in lists.iter().enumerate() {
            if let Some(label) = list.labels.get(index) {
                inline_cell(
                    &mut sheet,
                    &format!("{}{row}", column_name(col + 1)),
                    0,
                    label,
                );
            }
        }
        sheet.push_str("</row>");
    }
    sheet.push_str("</sheetData></worksheet>");
    sheet
}

pub fn workbook(kind: TemplateKind) -> ZipResult<Vec<u8>> {
    let lists = dropdowns(kind);
    let data = data_sheet(kind, &lists);
    let instructions = instructions_sheet(kind, &lists);
    let workbook = workbook_xml(&lists);
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    for (path, xml) in [
        ("[Content_Types].xml", CONTENT_TYPES),
        ("_rels/.rels", ROOT_RELS),
        ("xl/workbook.xml", &workbook),
        ("xl/_rels/workbook.xml.rels", WORKBOOK_RELS),
        ("xl/styles.xml", STYLES),
        ("xl/worksheets/sheet1.xml", &data),
        ("xl/worksheets/sheet2.xml", &instructions),
    ] {
        zip.start_file(path, options)?;
        zip.write_all(XML.as_bytes())?;
        zip.write_all(xml.as_bytes())?;
    }
    Ok(zip.finish()?.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        domain::{self, Input, Tool, Upload},
        medinet::{ApiResult, Medinet, RequestSpec},
    };
    use async_trait::async_trait;
    use calamine::{Data, Reader, Xlsx};
    use serde_json::Value;
    use std::io::Read;

    struct Offline;

    #[async_trait]
    impl Medinet for Offline {
        async fn request(&self, _: RequestSpec) -> ApiResult<Value> {
            panic!("a blank template must not make any Medinet requests");
        }
    }

    #[tokio::test]
    async fn importer_recognizes_all_four_templates_but_ignores_blank_data() {
        for (kind, tool) in [
            (TemplateKind::Lookup, Tool::Lookup),
            (TemplateKind::Conclusion, Tool::Conclusion),
            (TemplateKind::Cls, Tool::Cls),
            (TemplateKind::Workplace, Tool::Workplace),
        ] {
            let result = domain::prepare(
                &Offline,
                Input {
                    tool,
                    from: "2026-01-01".into(),
                    to: "2026-01-01".into(),
                    list: None,
                    file: Some(Upload {
                        name: kind.filename().into(),
                        bytes: workbook(kind).unwrap(),
                    }),
                    sample: None,
                    workplace: (tool == Tool::Workplace).then(|| domain::workplaces()[0].id),
                    exam_method: None,
                    payment: None,
                    admin_extra: None,
                    all: false,
                    refuse_blanks: true,
                },
            )
            .await;
            let Err(error) = result else {
                panic!("expected the importer to reject a workbook without data rows");
            };
            assert_eq!(error.code, "invalid-input");
            let expected = match tool {
                Tool::Lookup => "Cần 1–20.000 CCCD/CMND",
                Tool::Workplace => "Tệp chưa có dòng định danh",
                _ => "File phải có từ 1 đến 20.000 dòng",
            };
            assert!(error.message.contains(expected), "{}", error.message);
        }
    }

    fn check(kind: TemplateKind, headers: &[&str], expected_notes: &str, range_end: &str) {
        let bytes = workbook(kind).unwrap();
        let mut book = Xlsx::new(Cursor::new(bytes.as_slice())).unwrap();
        assert_eq!(book.sheet_names(), ["Dữ liệu", "Hướng dẫn"]);
        let data = book.worksheet_range("Dữ liệu").unwrap();
        assert_eq!(
            data.height(),
            1,
            "the workbook must not contain patient rows"
        );
        let expected: Vec<Data> = headers.iter().map(|s| Data::String((*s).into())).collect();
        assert_eq!(data.rows().next().unwrap(), expected.as_slice());
        let notes = book.worksheet_range("Hướng dẫn").unwrap();
        assert!(
            notes
                .rows()
                .flatten()
                .any(|cell| matches!(cell, Data::String(text) if text.contains(expected_notes)))
        );
        assert!(book.worksheet_formula("Dữ liệu").unwrap().is_empty());
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut styles = String::new();
        zip.by_name("xl/styles.xml")
            .unwrap()
            .read_to_string(&mut styles)
            .unwrap();
        assert!(styles.contains(r#"<xf numFmtId="49""#));
        let mut sheet = String::new();
        zip.by_name("xl/worksheets/sheet1.xml")
            .unwrap()
            .read_to_string(&mut sheet)
            .unwrap();
        assert!(sheet.contains(&format!(r#"<dimension ref="A1:{range_end}1""#)));
        assert!(sheet.contains(r#"<col min="1" max="1" width="20" style="2""#));
    }

    #[test]
    fn conclusion_template_is_header_only_and_preserves_text_ids() {
        check(
            TemplateKind::Conclusion,
            &["CCCD", "Họ tên", "Ngày sinh", "Tuổi", "Đề nghị"],
            "5172–5175",
            "E",
        );
    }

    #[test]
    fn conclusion_instructions_match_all_import_codes_and_add_dropdown() {
        let bytes = workbook(TemplateKind::Conclusion).unwrap();
        let mut book = Xlsx::new(Cursor::new(bytes.as_slice())).unwrap();
        let notes = book.worksheet_range("Hướng dẫn").unwrap();
        for (short, wire, label) in [
            (1, 5172, "Bình thường, hẹn khám định kỳ lần sau"),
            (2, 5173, "Có yếu tố nguy cơ, cần theo dõi thêm"),
            (
                3,
                5174,
                "Đã có bệnh mạn tính, tiếp tục điều trị theo phác đồ/toa cũ",
            ),
            (4, 5175, "Chuyển tuyến, khám chuyên khoa"),
        ] {
            let expected = Data::String(format!("{short} (hoặc {wire}): {label}"));
            assert!(notes.rows().flatten().any(|cell| *cell == expected));
            assert_eq!(
                notes.get_value((short, 1)),
                Some(&Data::String(label.into()))
            );
            assert_eq!(domain::import::suggestion(label), Some(wire));
        }
        assert!(
            book.defined_names()
                .iter()
                .any(|(name, range)| name == "MedCatDeNghi" && range == "'Hướng dẫn'!$B$2:$B$5")
        );
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes.as_slice())).unwrap();
        let mut sheet = String::new();
        zip.by_name("xl/worksheets/sheet1.xml")
            .unwrap()
            .read_to_string(&mut sheet)
            .unwrap();
        assert!(sheet.contains(r#"sqref="E2:E5001""#));
        assert!(sheet.contains("<formula1>MedCatDeNghi</formula1>"));
    }

    #[test]
    fn lookup_template_is_single_text_column_with_tool_specific_help() {
        check(TemplateKind::Lookup, &["CCCD"], "chọn mẫu phiếu", "A");
    }

    #[test]
    fn admin_template_has_optional_catalogs_blank_semantics_and_dropdowns() {
        check(
            TemplateKind::Workplace,
            ADMIN_HEADERS,
            "Bỏ trống từng ô",
            "C",
        );
        let bytes = workbook(TemplateKind::Workplace).unwrap();
        let mut book = Xlsx::new(Cursor::new(bytes.as_slice())).unwrap();
        let notes = book.worksheet_range("Hướng dẫn").unwrap();
        for (title, entries) in [
            (ADMIN_HEADERS[1], catalogs::METHOD),
            ("Hình thức chi trả (M2/M3)", catalogs::PAYMENT),
            ("Hình thức chi trả (M4)", catalogs::PAYMENT_M4),
        ] {
            for (id, label) in entries {
                let expected = Data::String(format!("{title} · {id}: {label}"));
                assert!(notes.rows().flatten().any(|cell| *cell == expected));
            }
        }
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes.as_slice())).unwrap();
        let mut sheet = String::new();
        zip.by_name("xl/worksheets/sheet1.xml")
            .unwrap()
            .read_to_string(&mut sheet)
            .unwrap();
        assert!(sheet.contains(r#"sqref="B2:B5001""#));
        assert!(sheet.contains(r#"sqref="C2:C5001""#));
        assert!(sheet.contains("<formula1>MedCatHinhThucKham</formula1>"));
        assert!(sheet.contains("<formula1>MedCatHinhThucChiTra</formula1>"));
        assert_eq!(
            book.defined_names(),
            [
                ("MedCatHinhThucKham".into(), "'Hướng dẫn'!$B$2:$B$4".into()),
                (
                    "MedCatHinhThucChiTra".into(),
                    "'Hướng dẫn'!$C$2:$C$5".into()
                ),
            ]
        );
        for (index, &(_, label)) in catalogs::METHOD.iter().enumerate() {
            assert_eq!(
                notes.get_value((index as u32 + 1, 1)),
                Some(&Data::String(label.into()))
            );
        }
        for (index, &(id, label)) in catalogs::PAYMENT.iter().enumerate() {
            assert_eq!(
                notes.get_value((index as u32 + 1, 2)),
                Some(&Data::String(label.into()))
            );
            assert_eq!(catalogs::admin_payment_input(label), Some(id));
        }
    }

    #[test]
    fn cls_template_has_every_supported_lab_column_and_blank_warning() {
        check(
            TemplateKind::Cls,
            &[
                "CCCD",
                "Họ tên",
                "Ngày sinh",
                "Tuổi",
                "PRO",
                "GLU.NT",
                "KET",
                "BIL",
                "URO",
                "NIT",
                "ERY",
                "LEU",
                "PH",
                "SG",
                "ALT",
                "AST",
                "CREA",
                "GLU",
                "URE",
                "PLT",
                "LYM#",
                "MID#",
                "WBC",
                "RDW-CV",
                "MCHC",
                "MCH",
                "MCV",
                "HCT",
                "HGB",
                "RBC",
            ],
            "Ô trống không phải âm tính",
            "AD",
        );
    }
}
