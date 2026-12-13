//! Offline, landscape A4 reports. A Unicode CID font keeps Vietnamese text selectable.
use super::{HEADERS, Report};
use crate::medinet::{ApiError, ApiResult};
use pdf_writer::types::{CidFontType, FontFlags, SystemInfo, UnicodeCmap};
use pdf_writer::{Content, Finish, Name, Pdf, Rect, Ref, Str, TextStr};
use std::{borrow::Cow, collections::HashMap};
use ttf_parser::{Face, GlyphId};
use unicode_normalization::UnicodeNormalization;

const FONT_DATA: &[u8] = include_bytes!("../../fonts/NotoSans-Regular.ttf");
const FONT_LICENSE: &str = include_str!("../../fonts/OFL-NotoSans.txt");
const FONT_NAME: Name = Name(b"NotoSans-Regular");
const FONT_RESOURCE: Name = Name(b"F1");
const CATALOG: Ref = Ref::new(1);
const PAGES: Ref = Ref::new(2);
const FONT: Ref = Ref::new(3);
const CID_FONT: Ref = Ref::new(4);
const DESCRIPTOR: Ref = Ref::new(5);
const FONT_FILE: Ref = Ref::new(6);
const CID_TO_GID: Ref = Ref::new(7);
const TO_UNICODE: Ref = Ref::new(8);
const INFO: Ref = Ref::new(9);
const FIRST_PAGE_ID: i32 = 10;
const MAX_PAGES: usize = 1_024;
const WIDTH: f32 = 842.0;
const HEIGHT: f32 = 595.0;
const MARGIN: f32 = 32.0;
const TABLE_WIDTH: f32 = WIDTH - 2.0 * MARGIN;
const HEADER_TOP: f32 = 520.0;
const HEADER_HEIGHT: f32 = 23.0;
const TABLE_BOTTOM: f32 = 42.0;
const CELL_PADDING: f32 = 6.0;
const TEXT_SIZE: f32 = 9.0;
const LINE_HEIGHT: f32 = 13.0;
const COLUMNS: [f32; 6] = [34.0, 150.0, 211.0, 83.0, 115.0, 185.0];
const LOOKUP_DETAIL_COLUMNS: [f32; 3] = [44.0, 210.0, 524.0];
const LOOKUP_DETAIL_HEADERS: [&str; 3] = ["STT", "Trường dữ liệu Medinet", "Giá trị"];
const LOOKUP_DETAIL_NOTE: &str = "Dữ liệu gốc theo STT ở bảng tổng hợp";
const SYSTEM: SystemInfo = SystemInfo {
    registry: Str(b"Adobe"),
    ordering: Str(b"Identity"),
    supplement: 0,
};

fn file_error(message: &str) -> ApiError {
    ApiError {
        code: "file",
        message: message.into(),
    }
}

struct Font {
    face: Face<'static>,
    by_char: HashMap<char, u16>,
    codes: Vec<(char, GlyphId, f32)>,
}

impl Font {
    fn new() -> ApiResult<Self> {
        let face = Face::parse(FONT_DATA, 0)
            .map_err(|_| file_error("Không thể đọc phông chữ xuất PDF."))?;
        Ok(Self {
            face,
            by_char: HashMap::new(),
            codes: Vec::new(),
        })
    }

    fn scaled(&self, units: f32) -> f32 {
        units * 1_000.0 / f32::from(self.face.units_per_em())
    }

    fn glyph(&self, ch: char) -> GlyphId {
        self.face
            .glyph_index(ch)
            .or_else(|| self.face.glyph_index('\u{25A1}'))
            .unwrap_or(GlyphId(0))
    }

    fn glyph_width(&self, glyph: GlyphId) -> f32 {
        self.scaled(f32::from(self.face.glyph_hor_advance(glyph).unwrap_or(600)))
    }

    fn width(&self, text: &str) -> f32 {
        text.chars()
            .map(|ch| self.glyph_width(self.glyph(ch)))
            .sum::<f32>()
            * TEXT_SIZE
            / 1_000.0
    }

    fn encode(&mut self, text: &str) -> ApiResult<Vec<u8>> {
        let mut output = Vec::with_capacity(text.len() * 2);
        for ch in text.chars() {
            let code = if let Some(&code) = self.by_char.get(&ch) {
                code
            } else {
                let code = u16::try_from(self.codes.len() + 1)
                    .map_err(|_| file_error("Báo cáo PDF có quá nhiều ký tự khác nhau."))?;
                let glyph = self.glyph(ch);
                self.codes.push((ch, glyph, self.glyph_width(glyph)));
                self.by_char.insert(ch, code);
                code
            };
            output.extend(code.to_be_bytes());
        }
        Ok(output)
    }

    fn write(&self, pdf: &mut Pdf) {
        pdf.type0_font(FONT)
            .base_font(FONT_NAME)
            .encoding_predefined(Name(b"Identity-H"))
            .descendant_font(CID_FONT)
            .to_unicode(TO_UNICODE);
        pdf.cid_font(CID_FONT)
            .subtype(CidFontType::Type2)
            .base_font(FONT_NAME)
            .system_info(SYSTEM)
            .font_descriptor(DESCRIPTOR)
            .cid_to_gid_map_stream(CID_TO_GID)
            .widths()
            .consecutive(1, self.codes.iter().map(|(_, _, width)| *width));
        let bb = self.face.global_bounding_box();
        let scaled = |i| self.scaled(f32::from(i));
        pdf.font_descriptor(DESCRIPTOR)
            .name(FONT_NAME)
            .flags(FontFlags::SYMBOLIC)
            .bbox(Rect::new(
                scaled(bb.x_min),
                scaled(bb.y_min),
                scaled(bb.x_max),
                scaled(bb.y_max),
            ))
            .italic_angle(0.0)
            .ascent(scaled(self.face.ascender()))
            .descent(scaled(self.face.descender()))
            .cap_height(scaled(self.face.capital_height().unwrap_or(714)))
            .stem_v(80.0)
            .font_file2(FONT_FILE);
        pdf.stream(FONT_FILE, FONT_DATA)
            .pair(Name(b"Length1"), FONT_DATA.len() as i32);
        let mut gids = vec![0, 0]; // CID zero is .notdef.
        let mut unicode = UnicodeCmap::new(Name(b"NotoSans-UCS"), SYSTEM);
        for (i, (ch, glyph, _)) in self.codes.iter().enumerate() {
            gids.extend(glyph.0.to_be_bytes());
            unicode.pair((i + 1) as u16, *ch);
        }
        pdf.stream(CID_TO_GID, &gids);
        pdf.stream(TO_UNICODE, unicode.finish().as_slice());
    }
}

fn wrap(text: &str, width: f32, font: &Font) -> Vec<String> {
    let normalized: String = text.nfc().collect();
    let mut lines = Vec::new();
    let space = font.width(" ");
    for paragraph in normalized.split('\n') {
        let mut line = String::new();
        let mut current = 0.0;
        for word in paragraph.split_whitespace() {
            let word_width = font.width(word);
            if !line.is_empty() && current + space + word_width > width {
                lines.push(std::mem::take(&mut line));
                current = 0.0;
            }
            if !line.is_empty() {
                line.push(' ');
                current += space;
            }
            if word_width <= width {
                line.push_str(word);
                current += word_width;
            } else {
                // Split an unbroken long word at Unicode scalar boundaries, never at byte offsets.
                for ch in word.chars() {
                    let advance = font.glyph_width(font.glyph(ch)) * TEXT_SIZE / 1_000.0;
                    if !line.is_empty() && current + advance > width {
                        lines.push(std::mem::take(&mut line));
                        current = 0.0;
                    }
                    line.push(ch);
                    current += advance;
                }
            }
        }
        lines.push(line);
    }
    lines
}

fn text(
    content: &mut Content,
    font: &mut Font,
    x: f32,
    y: f32,
    size: f32,
    value: &str,
) -> ApiResult<()> {
    if value.is_empty() {
        return Ok(());
    }
    let bytes = font.encode(value)?;
    content
        .begin_text()
        .set_font(FONT_RESOURCE, size)
        .next_line(x, y)
        .show(Str(&bytes))
        .end_text();
    Ok(())
}

struct Page {
    content: Content,
    top: f32,
}

impl Page {
    fn new<const N: usize>(
        report: &Report<'_>,
        font: &mut Font,
        number: usize,
        note: &str,
        headers: &[&str; N],
        columns: &[f32; N],
    ) -> ApiResult<Self> {
        let mut content = Content::new();
        content.set_fill_gray(0.12);
        text(&mut content, font, MARGIN, 554.0, 18.0, report.title)?;
        text(&mut content, font, MARGIN, 536.0, 10.0, note)?;
        text(
            &mut content,
            font,
            MARGIN,
            23.0,
            8.0,
            &format!("MedCat  ·  Trang {number}"),
        )?;
        content
            .set_fill_gray(0.93)
            .rect(
                MARGIN,
                HEADER_TOP - HEADER_HEIGHT,
                TABLE_WIDTH,
                HEADER_HEIGHT,
            )
            .fill_nonzero()
            .set_fill_gray(0.12)
            .set_stroke_gray(0.76)
            .set_line_width(0.4);
        let mut x = MARGIN;
        for (i, heading) in headers.iter().enumerate() {
            text(
                &mut content,
                font,
                x + CELL_PADDING,
                HEADER_TOP - 15.0,
                9.5,
                heading,
            )?;
            x += columns[i];
        }
        let top = HEADER_TOP - HEADER_HEIGHT;
        horizontal_rule(&mut content, top);
        Ok(Self { content, top })
    }

    fn available_lines(&self) -> usize {
        ((self.top - TABLE_BOTTOM - 2.0 * CELL_PADDING) / LINE_HEIGHT).max(0.0) as usize
    }

    fn row_slice<const N: usize>(
        &mut self,
        font: &mut Font,
        index: usize,
        columns: &[f32; N],
        cells: &[Vec<String>; N],
        range: std::ops::Range<usize>,
    ) -> ApiResult<()> {
        let height = range.len() as f32 * LINE_HEIGHT + 2.0 * CELL_PADDING;
        let bottom = self.top - height;
        if index % 2 == 1 {
            self.content
                .set_fill_gray(0.975)
                .rect(MARGIN, bottom, TABLE_WIDTH, height)
                .fill_nonzero()
                .set_fill_gray(0.12);
        }
        let mut x = MARGIN;
        for (i, lines) in cells.iter().enumerate() {
            for (row, value) in lines.iter().skip(range.start).take(range.len()).enumerate() {
                text(
                    &mut self.content,
                    font,
                    x + CELL_PADDING,
                    self.top - CELL_PADDING - TEXT_SIZE - row as f32 * LINE_HEIGHT,
                    TEXT_SIZE,
                    value,
                )?;
            }
            x += columns[i];
        }
        horizontal_rule(&mut self.content, bottom);
        self.top = bottom;
        Ok(())
    }

    fn finish(self, pdf: &mut Pdf, kids: &mut Vec<Ref>) -> ApiResult<()> {
        if kids.len() >= MAX_PAGES {
            return Err(file_error(
                "Báo cáo quá dài để tạo PDF. Hãy xuất XLSX hoặc CSV.",
            ));
        }
        let id = Ref::new(FIRST_PAGE_ID + 2 * kids.len() as i32);
        let contents = Ref::new(FIRST_PAGE_ID + 2 * kids.len() as i32 + 1);
        let mut page = pdf.page(id);
        page.parent(PAGES)
            .media_box(Rect::new(0.0, 0.0, WIDTH, HEIGHT))
            .contents(contents)
            .resources()
            .fonts()
            .pair(FONT_RESOURCE, FONT);
        page.finish();
        pdf.stream(contents, &self.content.finish());
        kids.push(id);
        Ok(())
    }
}

fn horizontal_rule(content: &mut Content, y: f32) {
    content
        .move_to(MARGIN, y)
        .line_to(WIDTH - MARGIN, y)
        .stroke();
}

struct TableStyle<'a, const N: usize> {
    note: &'a str,
    headers: &'a [&'a str; N],
    columns: &'a [f32; N],
}

fn append_table<const N: usize>(
    report: &Report<'_>,
    style: TableStyle<'_, N>,
    rows: impl Iterator<Item = [impl AsRef<str>; N]>,
    pdf: &mut Pdf,
    font: &mut Font,
    kids: &mut Vec<Ref>,
) -> ApiResult<()> {
    let new_page = |font: &mut Font, number| {
        Page::new(
            report,
            font,
            number,
            style.note,
            style.headers,
            style.columns,
        )
    };
    let mut page = new_page(font, kids.len() + 1)?;
    let max_lines = page.available_lines();
    for (index, row) in rows.enumerate() {
        let cells: [Vec<String>; N] = std::array::from_fn(|i| {
            wrap(row[i].as_ref(), style.columns[i] - 2.0 * CELL_PADDING, font)
        });
        let total_lines = cells.iter().map(Vec::len).max().unwrap_or(1);
        // Keep normal rows together; a single unusually tall row may span multiple pages.
        if total_lines > page.available_lines()
            && (total_lines <= max_lines || page.available_lines() == 0)
        {
            page.finish(pdf, kids)?;
            page = new_page(font, kids.len() + 1)?;
        }
        let mut start = 0;
        while start < total_lines {
            let end = start + (total_lines - start).min(page.available_lines());
            page.row_slice(font, index, style.columns, &cells, start..end)?;
            start = end;
            if start < total_lines {
                page.finish(pdf, kids)?;
                page = new_page(font, kids.len() + 1)?;
            }
        }
    }
    page.finish(pdf, kids)
}

pub(super) fn encode(report: &Report<'_>) -> ApiResult<Vec<u8>> {
    let mut pdf = Pdf::new();
    let mut font = Font::new()?;
    let mut kids = Vec::new();
    append_table(
        report,
        TableStyle {
            note: &report.date_range,
            headers: &HEADERS,
            columns: &COLUMNS,
        },
        report.rows.iter().map(|row| row.each_ref()),
        &mut pdf,
        &mut font,
        &mut kids,
    )?;
    if !report.lookup_details.is_empty() {
        // A narrow detail table keeps arbitrary source schemas legible. Empty values retain
        // their field label, and STT refers back to the original summary record.
        let rows = report.lookup_details.iter().flat_map(|(row, fields)| {
            fields.iter().map(move |(key, value)| {
                [
                    Cow::Owned(row.to_string()),
                    Cow::Borrowed(key.as_str()),
                    Cow::Borrowed(value.as_str()),
                ]
            })
        });
        append_table(
            report,
            TableStyle {
                note: LOOKUP_DETAIL_NOTE,
                headers: &LOOKUP_DETAIL_HEADERS,
                columns: &LOOKUP_DETAIL_COLUMNS,
            },
            rows,
            &mut pdf,
            &mut font,
            &mut kids,
        )?;
    }
    pdf.catalog(CATALOG).pages(PAGES).lang(TextStr("vi-VN"));
    pdf.pages(PAGES).count(kids.len() as i32).kids(kids);
    pdf.document_info(INFO)
        .title(TextStr(report.title))
        .creator(TextStr("MedCat"))
        .pair(Name(b"EmbeddedFontLicense"), TextStr(FONT_LICENSE));
    font.write(&mut pdf);
    Ok(pdf.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_supports_vietnamese_and_wraps_text_to_column_width() {
        let font = Font::new().unwrap();
        let normal = "Hồ sơ giả: Nguyễn Thị Ánh, Võ Đặng Tấn Đức – hoàn tất";
        assert!(normal.chars().all(|ch| font.face.glyph_index(ch).is_some()));
        let decomposed: String = normal.nfd().collect();
        let lines = wrap(&decomposed, 86.0, &font);
        assert!(lines.len() > 1);
        assert!(lines.iter().all(|s| font.width(s) <= 86.0));
        assert_eq!(lines.join(" "), normal);
        let unbroken = "Ẩ".repeat(230);
        let lines = wrap(&unbroken, 86.0, &font);
        assert!(lines.iter().all(|s| font.width(s) <= 86.0));
        assert_eq!(lines.concat(), unbroken);
    }

    #[test]
    fn appendix_preserves_blank_field_labels_and_paginates_multiline_values() {
        let mut entries = std::collections::BTreeMap::new();
        entries.insert(
            "A - Giá trị nhiều dòng".into(),
            format!("{}Ẍ", "Dữ liệu dòng tiếp theo.\n".repeat(80)),
        );
        // A null source field represented by an empty value is still present by its label.
        entries.insert("Z - Trường để trống Ǣ".into(), String::new());
        let report = Report {
            title: "Báo cáo tra cứu",
            date_range: String::new(),
            rows: vec![[
                "1".into(),
                "Bản ghi".into(),
                "".into(),
                "".into(),
                "".into(),
                "".into(),
            ]],
            lookup_details: vec![(1, &entries)],
        };
        let pdf = String::from_utf8_lossy(&encode(&report).unwrap()).into_owned();
        assert!(pdf.matches("/Type /Page\n").count() >= 4);
        // These glyphs occur only at the end of the split value and on the blank field's label.
        assert!(pdf.contains("<1E8C>") && pdf.contains("<01E2>"));
    }

    #[test]
    fn emits_landscape_pages_with_embedded_font_and_unicode_map() {
        let report = Report {
            title: "Báo cáo tra cứu",
            date_range: "Từ 01/01/2026 đến 31/01/2026".into(),
            lookup_details: Vec::new(),
            rows: (1..=65)
                .map(|i| {
                    [
                        i.to_string(),
                        "Nguyễn Thị Ánh".into(),
                        "Dữ liệu kiểm thử".into(),
                        "Hoàn tất".into(),
                        "(Phiếu thử)".into(),
                        if i == 1 {
                            "Ghi chú rất dài.\n".repeat(80)
                        } else {
                            String::new()
                        },
                    ]
                })
                .collect(),
        };
        let bytes = encode(&report).unwrap();
        let pdf = String::from_utf8_lossy(&bytes);
        assert!(pdf.starts_with("%PDF-"));
        assert!(pdf.contains("/MediaBox [0 0 842 595]"));
        assert!(pdf.contains("/FontFile2 6 0 R") && pdf.contains("/ToUnicode 8 0 R"));
        assert!(pdf.contains("<1EC5>") && pdf.contains("<0111>"));
        assert_eq!(pdf.matches("/Type /Page\n").count(), 6);
    }
}
