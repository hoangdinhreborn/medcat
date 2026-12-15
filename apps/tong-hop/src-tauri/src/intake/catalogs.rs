//! Reference codes observed for `mauphieudk`. Resolve exact labels or explicit IDs only.
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

pub(crate) type Catalog = &'static [(u32, &'static str)];
pub(crate) const GENDER: Catalog = &[(262, "Nữ"), (263, "Nam")];
pub(crate) const SUBJECT: Catalog = &[
    (1, "Sinh viên, học viên"),
    (
        2,
        "Người lao động chính thức (theo pháp luật về an toàn, vệ sinh lao động)",
    ),
    (3, "Người lao động phi chính thức"),
    (6, "Người khuyết tật"),
    (7, "Người thuộc hộ nghèo, cận nghèo"),
    (8, "Người có công"),
    (9, "Người mắc bệnh mạn tính"),
    (
        10,
        "Người sống tại vùng đồng bào dân tộc thiểu số và miền núi",
    ),
    (
        11,
        "Người sống tại vùng có điều kiện kinh tế - xã hội khó khăn, đặc biệt khó khăn",
    ),
    (12, "Người sống tại xã đảo"),
    (13, "Người sống tại đặc khu"),
    (19, "Nhân khẩu đặc biệt"),
];
// Catalogue observed for mauphieunct. Used for display only, not for M4 writes.
pub(crate) const SUBJECT_M4: Catalog = &[
    (5, "Người cao tuổi"),
    (6, "Người khuyết tật"),
    (7, "Người thuộc hộ nghèo, cận nghèo"),
    (8, "Người có công"),
    (9, "Người mắc bệnh mạn tính"),
    (
        10,
        "Người sống tại vùng đồng bào dân tộc thiểu số và miền núi",
    ),
    (
        11,
        "Người sống tại vùng có điều kiện kinh tế - xã hội khó khăn, đặc biệt khó khăn",
    ),
    (12, "Người sống tại xã đảo"),
    (13, "Người sống tại đặc khu"),
    (19, "Nhân khẩu đặc biệt"),
];
pub(crate) const LOCATION: Catalog = &[
    (4052, "Cơ sở khám chữa bệnh"),
    (4053, "Khám lưu động"),
    (5057, "Trạm y tế"),
    (5060, "KSK tại nhà"),
    (5131, "Trường học"),
];
pub(crate) const PAYMENT: Catalog = &[
    (4039, "Ngân sách thành phố hỗ trợ"),
    (4040, "Người sử dụng lao động chi trả"),
    (4041, "Người dân tự chi trả"),
    (4042, "Nguồn khác"),
];
pub(crate) const PAYMENT_M4: Catalog = &[
    (5052, "Ngân sách thành phố hỗ trợ"),
    (5053, "Người dân tự chi trả"),
    (5054, "Nguồn khác"),
];

/// Internal operation IDs remain the legacy M2/M3 IDs. Names and both sets of input IDs
/// describe choices, not the wire ID to send to a particular form.
pub(crate) fn admin_payment_input(raw: &str) -> Option<u32> {
    resolve(raw, PAYMENT)
        .or_else(|| {
            let (_, label) = resolve(raw, PAYMENT_M4)?;
            resolve(label, PAYMENT)
        })
        .map(|(id, _)| id)
}

pub(crate) const METHOD: Catalog = &[
    (5083, "Khám theo hợp đồng"),
    (5084, "Khám phi địa giới"),
    (5133, "Tự thực hiện"),
];
pub(crate) const LAB: Catalog = &[
    (5350, "Đồng ý xét nghiệm"),
    (5351, "Sử dụng kết quả xét nghiệm sẵn có"),
    (5352, "Từ chối xét nghiệm"),
];
pub(crate) const PROVINCES: Catalog = &[
    (1, "Thành phố Hà Nội"),
    (3, "Tỉnh Cao Bằng"),
    (5, "Tỉnh Tuyên Quang"),
    (6, "Tỉnh Lào Cai"),
    (7, "Tỉnh Điện Biên"),
    (8, "Tỉnh Lai Châu"),
    (9, "Tỉnh Sơn La"),
    (12, "Tỉnh Thái Nguyên"),
    (13, "Tỉnh Lạng Sơn"),
    (14, "Tỉnh Quảng Ninh"),
    (16, "Tỉnh Phú Thọ"),
    (18, "Tỉnh Bắc Ninh"),
    (20, "Thành phố Hải Phòng"),
    (21, "Tỉnh Hưng Yên"),
    (25, "Tỉnh Ninh Bình"),
    (26, "Tỉnh Thanh Hóa"),
    (27, "Tỉnh Nghệ An"),
    (28, "Tỉnh Hà Tĩnh"),
    (30, "Tỉnh Quảng Trị"),
    (31, "Thành phố Huế"),
    (32, "Thành phố Đà Nẵng"),
    (34, "Tỉnh Quảng Ngãi"),
    (37, "Tỉnh Khánh Hòa"),
    (41, "Tỉnh Gia Lai"),
    (42, "Tỉnh Đắk Lắk"),
    (44, "Tỉnh Lâm Đồng"),
    (46, "Tỉnh Tây Ninh"),
    (48, "Tỉnh Đồng Nai"),
    (50, "Thành phố Hồ Chí Minh"),
    (55, "Tỉnh Vĩnh Long"),
    (56, "Tỉnh Đồng Tháp"),
    (57, "Tỉnh An Giang"),
    (59, "Thành phố Cần Thơ"),
    (63, "Tỉnh Cà Mau"),
];

pub(crate) fn key(value: &str) -> String {
    value
        .nfd()
        .filter(|c| !is_combining_mark(*c))
        .flat_map(char::to_lowercase)
        .map(|c| if c == 'đ' { 'd' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
pub(crate) fn resolve(value: &str, catalog: Catalog) -> Option<(u32, &'static str)> {
    let numeric = value.trim().parse::<u32>().ok();
    let text = key(value);
    let mut hits = catalog
        .iter()
        .copied()
        .filter(|(id, label)| numeric == Some(*id) || key(label) == text);
    let value = hits.next()?;
    if hits.next().is_some() {
        return None;
    }
    Some(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_label_or_id_and_no_fuzzy_matching() {
        assert_eq!(resolve(" Nu ", GENDER).map(|x| x.0), Some(262));
        assert_eq!(
            resolve("3", SUBJECT).map(|x| x.1),
            Some("Người lao động phi chính thức")
        );
        assert!(resolve("học viên", SUBJECT).is_none());
        assert!(resolve("1000056", GENDER).is_none());
        assert_eq!(PROVINCES.len(), 34);
    }
}
