use super::*;
use crate::medinet::{RequestKind, RequestSpec};
use async_trait::async_trait;
use serde_json::json;
use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
};

use std::io::{Cursor, Write};

const CCCD: &str = "001201012345";

fn workbook(xlsm: bool) -> Upload {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    let main_type = if xlsm {
        "application/vnd.ms-excel.sheet.macroEnabled.main+xml"
    } else {
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"
    };
    let files = [
        ("[Content_Types].xml", format!(r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="{main_type}"/></Types>"#)),
        ("_rels/.rels", r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#.into()),
        ("xl/workbook.xml", r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Notes" sheetId="1" r:id="rId1"/><sheet name="Mẫu 4" sheetId="2" r:id="rId2"/></sheets></workbook>"#.into()),
        ("xl/_rels/workbook.xml.rels", r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet2.xml"/></Relationships>"#.into()),
        ("xl/worksheets/sheet1.xml", r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Not data</t></is></c></row></sheetData></worksheet>"#.into()),
        ("xl/worksheets/sheet2.xml", format!(r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Họ tên</t></is></c><c r="B1" t="inlineStr"><is><t>Số CCCD</t></is></c><c r="C1" t="inlineStr"><is><t>Tuổi</t></is></c><c r="D1" t="inlineStr"><is><t>AST</t></is></c></row><row r="2"><c r="A2" t="inlineStr"><is><t>Hồ Thử</t></is></c><c r="B2" t="inlineStr"><is><t>{CCCD}</t></is></c><c r="C2"><v>65</v></c><c r="D2"><v>20</v></c></row><row r="3"><c r="A3" t="inlineStr"><is><t>Hồ Thử</t></is></c><c r="B3" t="inlineStr"><is><t>{CCCD}</t></is></c><c r="C3"><v>65</v></c><c r="D3"><f>10+10</f><v>20</v></c></row></sheetData></worksheet>"#)),
    ];
    for (path, data) in files {
        zip.start_file(path, options).unwrap();
        zip.write_all(data.as_bytes()).unwrap();
    }
    Upload {
        name: if xlsm { "test.xlsm" } else { "test.xlsx" }.into(),
        bytes: zip.finish().unwrap().into_inner(),
    }
}

#[test]
fn workbook_sheet_selection_keeps_strings_and_rejects_cached_formulas() {
    for xlsm in [false, true] {
        let input = workbook(xlsm);
        let rows = import::exams(Some(&input), false, today()).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].cccd.as_deref(), Some(CCCD));
        assert_eq!(rows[0].age, Some(65));
        assert_eq!(rows[0].labs["SinhHoaMau_ASAT_GOT"], "20");
        assert!(rows[1].labs.is_empty());
        assert_eq!(rows[1].invalid_labs, ["ast"]);
    }
    let bad = Upload {
        name: "test.xlsx".into(),
        bytes: b"not a workbook".to_vec(),
    };
    assert_eq!(
        import::exams(Some(&bad), false, today()).unwrap_err().code,
        "invalid-input"
    );
}
const OTHER: &str = "001201098765";

fn admin_details_target(sample: Sample) -> Target {
    Target {
        sample,
        record_id: 91,
        form_id: 81,
        cd_id: Some("777".into()),
        name: "Hồ sơ giả".into(),
        date: "2025-06-07".into(),
        male: None,
        cccd: Some(CCCD.into()),
        age: None,
    }
}

fn detail_field<'a>(details: &'a AdminDetails, label: &str) -> Option<&'a str> {
    details
        .groups
        .iter()
        .flat_map(|group| &group.fields)
        .find(|field| field.label == label)
        .expect("all projected fields are always present")
        .value
        .as_deref()
}

#[tokio::test]
async fn admin_detail_reads_verified_legacy_without_returning_arbitrary_form_values() {
    let target = admin_details_target(Sample::M3);
    let api = Fake::new(|request: &RequestSpec| {
        assert_eq!(request.path, adapter::FORM_READ);
        assert_eq!(request.kind, RequestKind::Read);
        assert_eq!(request.query["form_id"], "1000092");
        Ok(json!({"result":{"data":{"formData":[{
            "Id":777,"phieukhamId":81,"DinhDanhCaNhan":CCCD,"HoTen":"<b>Hồ sơ giả</b>",
            "NgaySinh":"1964-10-02T00:00:00Z","SDT":"0000000000","TheBHYT":null,
            "NoiCongTac":2648,"DiaChiHienTai_Tinh":5,"HinhThucChiTraKhamSK":4039,
            "DiaChiHienTai_XaPhuong":351,"NoiCongTac_XaPhuong":777,"NgayKham":"2025-06-07T14:00:00",
            "DoiTuong_M13":null,"DoiTuongKham_Display":"Cơ sở khám thử",
            "DiaChiHienTai":"Bearer synthetic-hidden","NgheNghiep":["do-not-project"],
            "AttachmentFile":"do-not-project","accessToken":"do-not-project"
        }]}}}))
    });
    let details = adapter::read_admin_details(&api, &target).await.unwrap();
    assert_eq!(detail_field(&details, "Họ và tên"), Some("Hồ sơ giả"));
    assert_eq!(detail_field(&details, "CCCD/CMND"), Some(CCCD));
    assert_eq!(detail_field(&details, "Ngày sinh"), Some("02/10/1964"));
    assert_eq!(detail_field(&details, "Số điện thoại"), Some("0000000000"));
    assert_eq!(
        detail_field(&details, "Tỉnh/thành hiện tại"),
        Some("Tỉnh Tuyên Quang")
    );
    assert_eq!(
        detail_field(&details, "Hình thức chi trả"),
        Some("Ngân sách thành phố hỗ trợ")
    );
    assert_eq!(detail_field(&details, "Ngày khám"), Some("07/06/2025"));
    assert_eq!(
        detail_field(&details, "Địa điểm khám"),
        Some("Cơ sở khám thử")
    );
    assert_eq!(detail_field(&details, "Xã/phường hiện tại"), Some("Mã 351"));
    assert_eq!(
        detail_field(&details, "Xã/phường nơi công tác"),
        Some("Mã 777")
    );
    for label in [
        "Thẻ BHYT",
        "Địa chỉ hiện tại",
        "Nghề nghiệp",
        "Đối tượng khám",
    ] {
        assert_eq!(detail_field(&details, label), None);
    }
    let json = serde_json::to_value(&details).unwrap();
    assert!(
        json["groups"]
            .as_array()
            .is_some_and(|groups| groups.len() == 4)
    );
    let wire = json.to_string();
    for extra in [
        "do-not-project",
        "synthetic-hidden",
        "accessToken",
        "AttachmentFile",
    ] {
        assert!(!wire.contains(extra));
    }
    assert_eq!(api.calls.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn admin_detail_legacy_identity_fails_closed_unless_both_other_ids_agree() {
    let target = admin_details_target(Sample::M2);
    for form in [
        json!({"Id":777,"HoTen":"Hồ sơ giả"}),
        json!({"Id":777,"HoTen":"Hồ sơ giả","phieukhamId":81,"DinhDanhCaNhan":"***"}),
        json!({"Id":777,"HoTen":"Hồ sơ giả","phieukhamId":81,"DinhDanhCaNhan":OTHER}),
        json!({"Id":777,"HoTen":"Hồ sơ giả","phieukhamId":82,"DinhDanhCaNhan":CCCD}),
    ] {
        let api = Fake::new(|request: &RequestSpec| {
            assert_eq!(request.kind, RequestKind::Read);
            Ok(json!({"result":{"data":{"formData":[form.clone()]}}}))
        });
        assert_eq!(
            adapter::read_admin_details(&api, &target)
                .await
                .err()
                .unwrap()
                .code,
            "form-unverified"
        );
    }
    let api = Fake::new(|request: &RequestSpec| {
        assert_eq!(request.kind, RequestKind::Read);
        Ok(
            json!({"result":{"data":{"formData":[{"Id":777,"phieukhamId":81,"HoTen":"Hồ sơ giả"}]}}}),
        )
    });
    let details = adapter::read_admin_details(&api, &target).await.unwrap();
    assert_eq!(detail_field(&details, "CCCD/CMND"), None);
}

#[tokio::test]
async fn admin_detail_m4_requires_exact_cccd_and_uses_m4_payment_catalog() {
    let target = admin_details_target(Sample::M4);
    for cccd in [CCCD, OTHER] {
        let api = Fake::new(|request: &RequestSpec| {
            assert_eq!(request.path, adapter::FORM_READ);
            assert_eq!(request.kind, RequestKind::Read);
            assert_eq!(request.query["form_id"], "1000156");
            Ok(
                json!({"success":true,"unAuthorizedRequest":false,"result":{"isSucceeded":true,
                "data":{"id":1000156,"code":"KNCT_TTHC","datasourceId":97,"readDatasourceId":97,
                    "storeSetData":"KNCT_TTHC_Set","formData":[{"DinhDanhCaNhan":cccd,
                        "HinhThucChiTraKhamSK":5053,"HinhThucChiTraKhamSK_ChiTiet":5083,
                        "HoTen":"Hồ sơ giả","TheBHYT":false,"NoiCongTac":99999999,
                         "DoiTuong_M13":"5","DoiTuongKham_Display":"Địa điểm thử",
                        "DiaChiHienTai_XaPhuong":351,"DiaChiHienTai_XaPhuong_Display":"Xã giả"}]}}}),
            )
        });
        let result = adapter::read_admin_details(&api, &target).await;
        if cccd == CCCD {
            let details = result.unwrap();
            assert_eq!(detail_field(&details, "CCCD/CMND"), Some(CCCD));
            assert_eq!(
                detail_field(&details, "Hình thức chi trả"),
                Some("Người dân tự chi trả")
            );
            assert_eq!(
                detail_field(&details, "Hình thức khám"),
                Some("Khám theo hợp đồng")
            );
            assert_eq!(detail_field(&details, "Thẻ BHYT"), Some("Không"));
            assert_eq!(detail_field(&details, "Nơi công tác"), Some("Mã 99999999"));
            assert_eq!(detail_field(&details, "Xã/phường hiện tại"), Some("Xã giả"));
            assert_eq!(
                detail_field(&details, "Đối tượng khám"),
                Some("Người cao tuổi")
            );
            assert_eq!(
                detail_field(&details, "Địa điểm khám"),
                Some("Địa điểm thử")
            );
        } else {
            assert_eq!(result.err().unwrap().code, "form-unverified");
        }
    }
}
fn test_input(tool: Tool) -> Input {
    Input {
        tool,
        from: "2025-01-02".into(),
        to: "30/12/2026".into(),
        list: None,
        file: None,
        sample: None,
        workplace: None,
        exam_method: None,
        payment: None,
        admin_extra: None,
        all: false,
        refuse_blanks: false,
    }
}
fn upload(s: &str) -> Upload {
    Upload {
        name: "offline.csv".into(),
        bytes: format!("\u{feff}{s}").into_bytes(),
    }
}
fn row(s: &str) -> Value {
    serde_json::from_str(s).unwrap()
}
fn patient(id: u64, form: u64, cd: &str, cccd: &str, age: u32) -> Value {
    json!({"Id":id,"PhieuKhamId":form,"KSKDK_CDID":cd,"KSKDK_DinhDanhCaNhan":cccd,
        "KSKDK_HoVaTen":"Hồ Thử","KSKDK_GioiTinh":263,"Age":age,"KSKDK_NgayKham":"2025-06-07T09:20:00Z"})
}
fn results(data: Vec<Value>) -> ApiResult<Value> {
    Ok(json!({"result":{"data":data}}))
}
fn ok() -> ApiResult<Value> {
    Ok(json!({"result":{"isSucceeded":true}}))
}
fn var<'a>(request: &'a RequestSpec, key: &str) -> &'a Value {
    request
        .body
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["Varible"] == key)
        .map(|p| &p["Value"])
        .unwrap_or(&Value::Null)
}
fn has(request: &RequestSpec, key: &str) -> bool {
    request
        .body
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p["Varible"] == key)
}

struct Fake<F> {
    calls: Mutex<Vec<RequestSpec>>,
    runner: F,
}
impl<F> Fake<F> {
    fn new(runner: F) -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            runner,
        }
    }
    fn taken(&self) -> Vec<RequestSpec> {
        std::mem::take(&mut *self.calls.lock().unwrap())
    }
}
#[async_trait]
impl<F> Medinet for Fake<F>
where
    F: Fn(&RequestSpec) -> ApiResult<Value> + Send + Sync,
{
    async fn request(&self, request: RequestSpec) -> ApiResult<Value> {
        let response = (self.runner)(&request);
        self.calls.lock().unwrap().push(request);
        response
    }
}

#[tokio::test]
async fn lookup_report_aliases_status_and_matching() {
    let gateway = Fake::new(|r: &RequestSpec| {
        assert_eq!(r.kind, RequestKind::Read);
        assert_eq!(r.path, adapter::REPORT);
        assert_eq!(r.query["SessionSiteId"], "130");
        assert_eq!(r.query["ispopup"], "false");
        assert_eq!(r.query["istab"], "false");
        assert_eq!(var(r, "KSKDK_DinhDanhCaNhan"), CCCD);
        assert_eq!(var(r, "NgayTao"), "02/01/2025 - 30/12/2026");
        assert_eq!(var(r, "CurrentSiteId"), "2");
        assert!(has(r, "KSKDK_NoiLamViecHocTap"));
        let mut matched = patient(91, 81, "777", CCCD, 40);
        matched["HoanTat_Display"] = json!("<span class=\"badge-warning\">Chưa hoàn tất</span>");
        matched["HinhThucChiTraKhamSK_ChiTiet"] = json!(5083);
        matched["SDT"] = json!("0000000123");
        matched["DiaChiHienTai"] = Value::Null;
        matched["Ghi chú nghiệp vụ"] = json!("SpO2 < 95%");
        matched["SoLanKham"] = json!(0);
        matched["DaXacNhan"] = json!(false);
        matched["access_token"] = json!("placeholder");
        matched["Metadata"] = json!({"key":"placeholder"});
        matched["ThongTin"] = json!("{\"key\":\"placeholder\"}");
        matched["MoTa"] = json!("x".repeat(1025));
        let mut other = patient(92, 82, "888", OTHER, 40);
        other["KhongCungNguoi"] = json!("must not appear");
        Ok(json!({"result":{"items":[matched,other]}}))
    });
    let mut input = test_input(Tool::Lookup);
    input.list = Some(format!("{CCCD},{CCCD}"));
    input.sample = Some("all".into());
    let rows = prepare(&gateway, input).await.unwrap();
    assert_eq!(rows.len(), 3);
    let report = rows.first().unwrap().lookup.as_ref().unwrap();
    assert_eq!(report.status, LookupStatus::Incomplete);
    assert_eq!(report.status_text, "Chưa hoàn tất");
    assert_eq!(report.date, "07/06/2025");
    assert_eq!(report.payment, "Khám theo hợp đồng");
    assert_eq!(report.form_id, "81");
    assert_eq!(report.record_id, "91");
    assert_eq!(report.fields["SDT"], "0000000123");
    assert_eq!(report.fields["DiaChiHienTai"], "");
    assert_eq!(report.fields["Ghi chú nghiệp vụ"], "SpO2 < 95%");
    assert_eq!(report.fields["SoLanKham"], "0");
    assert_eq!(report.fields["DaXacNhan"], "false");
    assert_eq!(report.fields["HoanTat_Display"], "Chưa hoàn tất");
    for key in [
        "access_token",
        "Metadata",
        "ThongTin",
        "MoTa",
        "KhongCungNguoi",
    ] {
        assert!(!report.fields.contains_key(key), "{key}");
    }
    assert_eq!(report.omitted_fields, 1);
    let mut old = serde_json::to_value(report).unwrap();
    let object = old.as_object_mut().unwrap();
    object.remove("fields");
    object.remove("omittedFields");
    assert!(
        !serde_json::from_value::<LookupResult>(old)
            .unwrap()
            .has_details()
    );
    let calls = gateway.taken();
    assert_eq!(
        calls
            .iter()
            .map(|r| r.query["id"].as_str())
            .collect::<Vec<_>>(),
        ["1002123", "1002176", "1002181"]
    );
    assert_eq!(
        calls
            .iter()
            .map(|r| var(r, "ReportId").as_u64().unwrap())
            .collect::<Vec<_>>(),
        [1002123, 1002176, 1002181]
    );
    assert!(calls[0].query["UrlPage"].ends_with("KSKDK_DanhSach_KSK_M12"));
    assert!(calls[2].query["UrlPage"].ends_with("KSKDK_DanhSach_KSK_NguoiCaoTuoi_Report"));
    assert_eq!(
        execute(&gateway, &rows[0], None).await.unwrap_err().code,
        "invalid-input"
    );
    assert!(gateway.taken().is_empty());
}

#[tokio::test]
async fn conclusion_routes_and_exact_choice_survive_checkpoint() {
    let gateway = Fake::new(|r: &RequestSpec| {
        if r.kind == RequestKind::Write {
            return ok();
        }
        if r.query["id"] == "1002176" {
            let mut first = patient(101, 91, "777", CCCD, 40);
            first["DeNghi"] = json!(5172);
            let mut second = patient(102, 92, "777", CCCD, 40);
            second["DeNghi_Display"] = json!(suggestion_label(5175).unwrap());
            let mut unrelated = patient(103, 93, "888", OTHER, 40);
            unrelated["DeNghi"] = json!(5174);
            return results(vec![first, second, unrelated]);
        }
        results(vec![patient(88, 78, "777", CCCD, 40)])
    });
    let mut input = test_input(Tool::Conclusion);
    input.file = Some(upload(&format!(
        "Bảng kiểm\r\nĐịnh danh cá nhân,Tuổi,Đề nghị\r\n{CCCD},17,1\r\n{CCCD},40,2\r\n{CCCD},67,4\r\n{CCCD},40,x\r\n"
    )));
    let prepared = prepare(&gateway, input).await.unwrap();
    assert_eq!(
        prepared.iter().map(|r| r.state).collect::<Vec<_>>(),
        [
            RowState::Ready,
            RowState::Choose,
            RowState::Ready,
            RowState::Skipped
        ]
    );
    assert_eq!(
        prepared[1]
            .candidates
            .iter()
            .map(|c| c.id.as_str())
            .collect::<Vec<_>>(),
        ["m3:102:92", "m3:101:91"]
    );
    let preview_requests = gateway.taken();
    assert_eq!(preview_requests.len(), 3);
    assert!(
        preview_requests
            .iter()
            .all(|r| r.kind == RequestKind::Read && r.path == adapter::REPORT)
    );
    let stored: Vec<PreparedRow> =
        serde_json::from_slice(&serde_json::to_vec(&prepared).unwrap()).unwrap();
    let changes = &stored[1].comparisons;
    assert_eq!(changes.len(), 2);
    assert_eq!(changes[0].candidate_id, "m3:102:92");
    assert_eq!(
        changes[0].changes[0].before.as_deref(),
        suggestion_label(5175)
    );
    assert_eq!(changes[1].candidate_id, "m3:101:91");
    assert_eq!(
        changes[1].changes[0].before.as_deref(),
        suggestion_label(5172)
    );
    assert_eq!(
        changes[1].changes[0].after.as_deref(),
        suggestion_label(5173)
    );
    assert_eq!(stored[0].comparisons[0].changes[0].before, None);
    assert!(stored[3].comparisons.is_empty());
    let mut legacy = serde_json::to_value(&stored[1]).unwrap();
    legacy.as_object_mut().unwrap().remove("comparisons");
    assert!(
        serde_json::from_value::<PreparedRow>(legacy)
            .unwrap()
            .comparisons
            .is_empty()
    );
    for invalid in [None, Some("m3:103:93"), Some("101")] {
        assert_eq!(
            execute(&gateway, &stored[1], invalid)
                .await
                .unwrap_err()
                .code,
            "invalid-input"
        );
    }
    assert!(gateway.taken().is_empty());
    execute(&gateway, &stored[0], None).await.unwrap();
    execute(&gateway, &stored[1], Some("m3:101:91"))
        .await
        .unwrap();
    execute(&gateway, &stored[2], None).await.unwrap();
    let writes = gateway.taken();
    assert_eq!(writes[0].path, adapter::LEGACY);
    assert_eq!(writes[0].query["StoreName"], "KSKDK_KetLuanKham_Set");
    assert_eq!(writes[0].query["dataSrcId"], "96");
    assert_eq!(writes[0].query["labelactionId"], "1001294");
    assert_eq!(var(&writes[0], "DeNghi"), "5172");
    assert_eq!(writes[1].query["Id"], "101");
    assert_eq!(var(&writes[1], "phieukhamId"), "101");
    assert_eq!(var(&writes[1], "DeNghi"), "5173");
    assert_eq!(writes[2].path, adapter::FORM_WRITE);
    assert_eq!(writes[2].query["form_id"], "1000159");
    assert_eq!(writes[2].query["record_id"], "88");
    assert!(
        writes[2].query["UrlPage"]
            .contains("/KNCT_KetLuanKham/88?cdId=777&phieukhamId=88&MauKham=mauphieunct")
    );
    assert_eq!(writes[2].body["DeNghi"], "5175");
}

#[tokio::test]
async fn cls_preserves_only_measured_values_for_legacy_and_m4() {
    let gateway = Fake::new(|r: &RequestSpec| {
        if r.kind == RequestKind::Write {
            return ok();
        }
        assert_eq!(var(r, "KSKDK_HoVaTen"), "Hồ Thử");
        assert_eq!(var(r, "KSKDK_DinhDanhCaNhan"), CCCD);
        let mut previous = patient(
            91,
            81,
            "777",
            CCCD,
            if r.query["id"] == "1002181" { 65 } else { 41 },
        );
        previous["XNM_Hematocrit"] = json!("0.38");
        previous["NuocTieu_NiTrit"] = json!(5120);
        previous["NuocTieu_Protein"] = json!(3);
        previous["SinhHoaMau_DuongMau"] = json!("4,2");
        results(vec![previous])
    });
    let mut input = test_input(Tool::Cls);
    input.file = Some(upload(&format!(
        "Họ và tên,Số CCCD,Tuổi,GLU.MM,CREA1,HCT,HGB,MCHC,LEU,SG,NIT,ERY\r\n\"Hồ Thử\",{CCCD},44,\"5,1\",7,40,12.3,31,Positive,1.03,,0\r\nHồ Thử,{CCCD},65,5.2,9,50,13,30,Neg,1.02,Dương tính,\r\n"
    )));
    let rows = prepare(&gateway, input).await.unwrap();
    assert_eq!(
        rows.iter().map(|r| r.state).collect::<Vec<_>>(),
        [RowState::Ready, RowState::Ready]
    );
    let reads = gateway.taken();
    assert!(
        reads
            .iter()
            .all(|r| r.kind == RequestKind::Read && r.path == adapter::REPORT)
    );
    assert_eq!(
        reads
            .iter()
            .map(|r| r.query["id"].as_str())
            .collect::<Vec<_>>(),
        ["1002176", "1002181"]
    );
    let field = |i: usize, key: &str| {
        rows[i].comparisons[0]
            .changes
            .iter()
            .find(|v| v.field == key)
    };
    let hct = field(0, "HCT (%)").unwrap();
    assert_eq!(hct.before.as_deref(), Some("38%"));
    assert_eq!(hct.after.as_deref(), Some("40%"));
    assert!(field(0, "NIT").is_none());
    assert!(field(1, "PRO").is_none());
    let nit = field(1, "NIT").unwrap();
    assert_eq!(nit.before.as_deref(), Some("Âm tính"));
    assert_eq!(nit.after.as_deref(), Some("Dương tính"));
    let glu = field(0, "GLU").unwrap();
    assert_eq!(glu.before.as_deref(), Some("4.2"));
    assert_eq!(glu.after.as_deref(), Some("5.1"));
    for row in &rows {
        execute(&gateway, row, None).await.unwrap();
    }
    let writes = gateway.taken();
    assert_eq!(writes[0].path, adapter::LEGACY);
    assert_eq!(writes[0].query["labelactionId"], "1001380");
    assert_eq!(writes[0].query["Id"], "91");
    assert_eq!(var(&writes[0], "phieukhamId"), "81");
    assert_eq!(var(&writes[0], "SinhHoaMau_DuongMau"), "5,1");
    assert_eq!(var(&writes[0], "SinhHoaMau_Creatinin"), "7");
    assert_eq!(var(&writes[0], "XNM_Hematocrit"), "0.4");
    assert_eq!(var(&writes[0], "XNM_HuyetSacTo"), "123");
    assert_eq!(var(&writes[0], "XNM_MCHC"), "310");
    assert_eq!(var(&writes[0], "IsNamGioi"), "1");
    assert_eq!(var(&writes[0], "NuocTieu_BC"), 1);
    assert_eq!(var(&writes[0], "NuocTieu_HC").as_f64(), Some(0.0));
    assert!(!has(&writes[0], "NuocTieu_Protein"));
    assert!(!has(&writes[0], "NuocTieu_NiTrit"));
    assert_eq!(writes[1].path, adapter::FORM_WRITE);
    assert_eq!(writes[1].query["form_id"], "1000293");
    assert_eq!(writes[1].query["record_id"], "81");
    assert_eq!(writes[1].body["SinhHoaMau_DuongMau"], 5.2);
    assert_eq!(writes[1].body["XNM_Hematocrit"], 0.5);
    assert_eq!(writes[1].body["NuocTieu_NiTrit"], 5121);
    assert_eq!(writes[1].body["NuocTieu_NiTrit-Display"], "Dương Tính");
    assert!(writes[1].body.get("NuocTieu_HC").is_none());
    assert!(writes[1].body.get("DHDL_SinhHoaMau_DuongMau").is_none());
}

#[tokio::test]
async fn cls_aliases_exact_name_and_age() {
    let gateway = Fake::new(|r: &RequestSpec| {
        assert_eq!(r.kind, RequestKind::Read);
        assert_eq!(var(r, "KSKDK_DinhDanhCaNhan"), &Value::Null);
        let mut different = patient(91, 81, "777", CCCD, 42);
        different["KSKDK_HoVaTen"] = json!("Hổ Thử");
        results(vec![
            patient(90, 80, "777", CCCD, 42),
            different,
            patient(94, 84, "777", CCCD, 49),
        ])
    });
    let mut input = test_input(Tool::Cls);
    input.file = Some(upload("Họ tên;Tuổi;AST\nHồ Thử;41;20\n"));
    input.sample = Some("m4".into());
    assert_eq!(
        prepare(&gateway, input.clone()).await.unwrap()[0].state,
        RowState::Skipped
    );
    assert!(gateway.taken().is_empty());
    input.sample = Some("m3".into());
    let rows = prepare(&gateway, input).await.unwrap();
    assert_eq!(rows[0].state, RowState::Ready);
    assert_eq!(rows[0].candidates[0].id, "m3:90:80");
}

#[tokio::test]
async fn refusal_opt_in_checks_schema_and_preserves_tthc() {
    let gateway = Fake::new(|r: &RequestSpec| match r.path.as_str() {
        adapter::REPORT => {
            let mut raw = patient(91, 81, "777", CCCD, 41);
            raw["TinhTrangThucHienXetNghiem"] = json!(5350);
            raw["XNM_Hematocrit"] = json!(0.40);
            results(vec![raw])
        }
        adapter::FORM_READ => {
            assert_eq!(r.query["form_id"], "1000092");
            assert_eq!(r.query["SessionSiteId"], "130");
            assert_eq!(var(r, "cdId"), "777");
            Ok(
                json!({"result":{"data":{"formData":[{"Id":777,"PhieuKhamId":81,"NoiCongTac":1,
                "NoiCongTac_Display":"Cũ","TinhTrangThucHienXetNghiem":5350,"TinhTrangThucHienXetNghiem-Display":"Cũ",
                "HinhThucChiTraKhamSK_Display":null,"HinhThucChiTraKhamSK":4039,
                "SomeField":{"nested":[1,null,"stay"]},"AttachmentFile":"original"}]}}}),
            )
        }
        adapter::LEGACY => ok(),
        _ => panic!("unexpected endpoint"),
    });
    let mut input = test_input(Tool::Cls);
    input.file = Some(upload(&format!(
        "Họ tên,Tuổi,CCCD,NIT\nHồ Thử,41,{CCCD},\nHồ Thử,42,{CCCD},invalid\n"
    )));
    assert!(
        prepare(&gateway, input.clone())
            .await
            .unwrap()
            .iter()
            .all(|r| r.state == RowState::Skipped)
    );
    assert!(gateway.taken().is_empty());
    input.refuse_blanks = true;
    let rows = prepare(&gateway, input.clone()).await.unwrap();
    assert_eq!(rows[0].state, RowState::Ready);
    assert!(rows[0].requires_refusal_confirmation);
    assert_eq!(rows[1].state, RowState::Skipped);
    let changes = &rows[0].comparisons[0].changes;
    assert_eq!(
        changes.len(),
        1,
        "do not claim the server clears an exact list of CLS fields"
    );
    assert_eq!(changes[0].before.as_deref(), Some("Đồng ý xét nghiệm"));
    assert_eq!(changes[0].after.as_deref(), Some("Từ chối xét nghiệm"));
    let requests = gateway.taken();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].path, adapter::REPORT);
    execute(&gateway, &rows[0], None).await.unwrap();
    let requests = gateway.taken();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[1].query["Id"], "81");
    assert_eq!(requests[1].query["StoreName"], "KSKDK_TTHC_Set");
    assert_eq!(requests[1].query["dataSrcId"], "97");
    assert_eq!(requests[1].query["labelactionId"], "1001278");
    assert_eq!(var(&requests[1], "TinhTrangThucHienXetNghiem"), "5352");
    assert_eq!(
        var(&requests[1], "TinhTrangThucHienXetNghiem-Display"),
        "Từ chối xét nghiệm"
    );
    assert_eq!(var(&requests[1], "NoiCongTac"), 1);
    assert_eq!(var(&requests[1], "AttachmentFile"), "original");
    assert_eq!(
        var(&requests[1], "SomeField"),
        &json!({"nested":[1,null,"stay"]})
    );
    assert_eq!(
        var(&requests[1], "HinhThucChiTraKhamSK_Display"),
        &Value::Null
    );
    input.file = Some(upload(&format!("Họ tên,Tuổi,CCCD\nHồ Thử,41,{CCCD}\n")));
    assert_eq!(
        prepare(&gateway, input).await.unwrap()[0].state,
        RowState::Skipped
    );
    assert!(gateway.taken().is_empty());
}

#[test]
fn legacy_workplace_checkpoint_has_no_implicit_billing_changes() {
    let parsed =
        serde_json::from_value::<Operation>(json!({"type":"workplace","workplace":2648})).unwrap();
    assert!(matches!(
        parsed,
        Operation::Workplace {
            workplace: Some(2648),
            exam_method: None,
            payment: None,
            extra: None
        }
    ));
}

#[tokio::test]
async fn legacy_admin_extra_preview_and_save_match_verified_targets_and_ward_catalog() {
    use std::sync::atomic::{AtomicBool, Ordering};
    for scenario in [
        "saved",
        "saved-m2",
        "mismatch",
        "wrong-id",
        "wrong-province",
        "multi-subject",
        "ambiguous-subject",
    ] {
        let written = AtomicBool::new(false);
        let (report_id, wire_subject) = if scenario == "saved-m2" {
            ("1002123", 71)
        } else {
            ("1002176", 72)
        };
        let api = Fake::new(|request: &RequestSpec| {
            if request.path == adapter::REPORT {
                return results(if request.query["id"] == report_id {
                    vec![patient(91, 81, "777", CCCD, 41)]
                } else {
                    vec![]
                });
            }
            if request.path.ends_with("/FormViewerData") {
                assert_eq!(request.kind, RequestKind::Read);
                return Ok(
                    json!({"success":true,"unAuthorizedRequest":false,"error":null,"result":{"isSucceeded":true,"data":{
                        "id":1000092,"code":"KSKDK_TTHC","datasourceId":97,"storeSetData":"KSKDK_TTHC_Set","formData":[{"Id":null}]
                    }}}),
                );
            }
            if let Some(service) = request.query.get("serviceId") {
                assert_eq!(request.kind, RequestKind::Read);
                if service == "1001360" {
                    assert_eq!(request.body[0]["Value"], "mauphieudk");
                    let label = catalog_label(crate::intake::catalogs::SUBJECT, 2).unwrap();
                    let mut entries = vec![json!({"Id":wire_subject,"Name":label})];
                    if scenario == "ambiguous-subject" {
                        entries.push(json!({"Id":73,"Name":label}));
                    }
                    return Ok(
                        json!({"success":true,"unAuthorizedRequest":false,"error":null,"result":{"isSucceeded":true,"data":entries}}),
                    );
                }
                assert_eq!(service, "1000058");
                assert_eq!(
                    request.body[2],
                    json!({"varible":"DiaChiHienTai_Tinh","value":5})
                );
                return Ok(
                    json!({"success":true,"unAuthorizedRequest":false,"error":null,"result":{"isSucceeded":true,"data":[{"Id":351,"Name":"Xã thử nghiệm"}]}}),
                );
            }
            if request.path == adapter::FORM_READ {
                assert_eq!(request.query["record_id"], "81");
                let changed = written.load(Ordering::SeqCst);
                return Ok(json!({"result":{"data":{"formData":[{
                    "Id":"777","phieukhamId":"81","DinhDanhCaNhan":CCCD,
                    "DiaChiHienTai_Tinh": if scenario == "wrong-province" {"50"} else {"5"},
                    "DiaChiHienTai_XaPhuong": if changed {"351"} else {"352"},
                    "DoiTuong_M13": if scenario == "multi-subject" {"1,2".to_owned()} else if changed {wire_subject.to_string()} else {"1".to_owned()},
                    "DoiTuongKham": if changed {"4053"} else {"4052"},
                    "NgayKham": if changed && scenario != "mismatch" {"2025-07-01T00:00:00"} else {"2025-06-07T00:00:00"},
                    "HinhThucChiTraKhamSK":"4039","HinhThucChiTraKhamSK_ChiTiet":"5083","NoiCongTac_XaPhuong":"456"
                }]}}}));
            }
            assert_eq!(request.kind, RequestKind::Write);
            assert_eq!(request.query["Id"], "81");
            for (key, value) in [
                ("NgayKham", json!("2025-07-01T00:00:00")),
                ("recordid", json!(81)),
                ("DiaChiHienTai_XaPhuong", json!("351")),
                ("DiaChiHienTai_XaPhuong_Display", json!("Xã thử nghiệm")),
                ("DoiTuong_M13", json!(wire_subject.to_string())),
                ("DoiTuongKham", json!("4053")),
                ("NoiCongTac_XaPhuong", json!("456")),
            ] {
                let matches: Vec<_> = request
                    .body
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|row| row["Varible"] == key)
                    .collect();
                assert_eq!(matches.len(), 1, "{key}");
                assert_eq!(matches[0]["Value"], value, "{key}");
            }
            assert!(!written.swap(true, Ordering::SeqCst));
            let id = if scenario == "wrong-id" { 82 } else { 81 };
            Ok(
                json!({"success":true,"unAuthorizedRequest":false,"error":null,"result":{"isSucceeded":true,"data":[{"Id":id}]}}),
            )
        });
        let mut input = test_input(Tool::Workplace);
        input.list = Some(CCCD.into());
        input.admin_extra = Some(AdminExtra {
            ward: Some(AdminWard {
                province_id: 5,
                ward_id: 351,
            }),
            exam_date: Some("2025-07-01".into()),
            subject: Some(2),
            location: Some(4053),
        });
        let rows = prepare(&api, input).await.unwrap();
        assert!(!written.load(Ordering::SeqCst));
        assert_eq!(rows.len(), 1);
        if matches!(
            scenario,
            "wrong-province" | "multi-subject" | "ambiguous-subject"
        ) {
            assert_eq!(rows[0].state, RowState::Failed);
            continue;
        }
        assert_eq!(rows[0].state, RowState::Ready, "{}", rows[0].message);
        assert_eq!(rows[0].comparisons[0].changes.len(), 4);
        let result = execute(&api, &rows[0], None).await;
        if matches!(scenario, "saved" | "saved-m2") {
            assert!(result.unwrap().contains("đối chiếu"));
        } else {
            assert_eq!(result.unwrap_err().code, "write-unknown");
        }
        assert!(written.load(Ordering::SeqCst));
    }
}

#[tokio::test]
async fn admin_method_only_preserves_payment_and_rechecks_before_completing() {
    use std::sync::atomic::{AtomicBool, Ordering};
    for unexpected in [false, true] {
        let saved = AtomicBool::new(false);
        let gateway = Fake::new(move |r: &RequestSpec| match r.path.as_str() {
            adapter::REPORT if r.query["id"] == "1002176" => {
                let mut row = patient(91, 81, "777", CCCD, 41);
                row["HinhThucKham"] = json!(5083);
                row["HinhThucChiTra"] = json!(4039);
                results(vec![row])
            }
            adapter::REPORT => results(vec![]),
            adapter::FORM_READ => {
                let was_saved = saved.load(Ordering::SeqCst);
                Ok(
                    json!({"result":{"data":{"formData":[{"Id":777,"PhieuKhamId":81,
                    "HinhThucChiTraKhamSK":if was_saved && unexpected { 4040 } else { 4039 },
                    "HinhThucChiTraKhamSK_Display":"Ngân sách thành phố hỗ trợ ",
                    "HinhThucChiTraKhamSK_ChiTiet":if was_saved { 5133 } else { 5083 },
                    "HinhThucChiTraKhamSK_ChiTiet_Display":"Cũ", "NoiCongTac":123}]}}}),
                )
            }
            adapter::LEGACY => {
                assert!(
                    !saved.swap(true, Ordering::SeqCst),
                    "must never replay the SAVE"
                );
                assert_eq!(r.query["Id"], "81");
                assert_eq!(var(r, "HinhThucChiTraKhamSK"), 4039);
                assert_eq!(
                    var(r, "HinhThucChiTraKhamSK_Display"),
                    "Ngân sách thành phố hỗ trợ "
                );
                assert_eq!(var(r, "HinhThucChiTraKhamSK_ChiTiet"), "5133");
                assert_eq!(
                    var(r, "HinhThucChiTraKhamSK_ChiTiet-Display"),
                    "Tự thực hiện"
                );
                assert!(!has(r, "HinhThucChiTraKhamSK_ChiTiet_Display"));
                assert_eq!(var(r, "NoiCongTac"), 123);
                ok()
            }
            _ => panic!("unexpected route"),
        });
        let mut input = test_input(Tool::Workplace);
        input.file = Some(upload(&format!(
            "CCCD,Hình thức khám,Hình thức chi trả\n{CCCD},5133,\n{OTHER},,\n"
        )));
        input.payment = Some(4041); // The global value must NEVER fill a blank workbook cell.
        let rows = prepare(&gateway, input).await.unwrap();
        assert_eq!(rows.len(), 2);
        let row = rows.iter().find(|r| r.state == RowState::Ready).unwrap();
        assert_eq!(row.comparisons[0].changes.len(), 1);
        assert_eq!(row.comparisons[0].changes[0].field, "Hình thức khám");
        assert_eq!(
            row.comparisons[0].changes[0].before.as_deref(),
            Some("Khám theo hợp đồng")
        );
        assert_eq!(
            gateway.taken().len(),
            3,
            "no requests for a fully blank row"
        );
        let result = execute(&gateway, row, None).await;
        if unexpected {
            assert_eq!(result.unwrap_err().code, "write-unknown");
        } else {
            assert!(result.unwrap().contains("đối chiếu lại"));
        }
        assert_eq!(
            gateway.taken().iter().map(|r| r.kind).collect::<Vec<_>>(),
            [RequestKind::Read, RequestKind::Write, RequestKind::Read]
        );
    }
}

#[tokio::test]
async fn admin_other_payment_without_existing_reason_never_writes() {
    let gateway = Fake::new(|r: &RequestSpec| match r.path.as_str() {
        adapter::REPORT if r.query["id"] == "1002176" => {
            results(vec![patient(91, 81, "777", CCCD, 41)])
        }
        adapter::REPORT => results(vec![]),
        adapter::FORM_READ => Ok(
            json!({"result":{"data":{"formData":[{"Id":777,"PhieuKhamId":81,
            "HinhThucChiTraKhamSK":4039,"HinhThucChiTraKhamSK_ChiTiet":5083,"NguonKhac_GhiRo":null}]}}}),
        ),
        _ => panic!("must not write"),
    });
    let mut input = test_input(Tool::Workplace);
    input.list = Some(CCCD.into());
    input.payment = Some(4042);
    let rows = prepare(&gateway, input).await.unwrap();
    assert_eq!(
        execute(&gateway, &rows[0], None).await.unwrap_err().code,
        "write-rejected"
    );
    assert!(gateway.taken().iter().all(|r| r.kind == RequestKind::Read));
}

#[tokio::test]
async fn workplace_one_row_per_target_fresh_form_proof_and_status() {
    let gateway = Fake::new(|r: &RequestSpec| match r.path.as_str() {
        adapter::REPORT => {
            assert!(!has(r, "KSKDK_NoiLamViecHocTap"));
            let (record, form) = match r.query["id"].as_str() {
                "1002123" => (85, 75),
                "1002176" => (91, 81),
                _ => (102, 82),
            };
            let mut raw = patient(record, form, "777", CCCD, 41);
            if record == 91 {
                raw["NoiCongTac"] = json!(2648);
                raw["NoiCongTac_Display"] = json!("ĐH Nguyễn Tất Thành");
            } else {
                // A different report field is not a verified current TTHC workplace.
                raw["KSKDK_NoiLamViecHocTap"] = json!("Không dùng để đối chiếu");
            }
            results(vec![raw])
        }
        adapter::FORM_READ => Ok(
            json!({"result":{"data":{"formData":[{"Id":777,"PhieuKhamId":r.query["record_id"],"TinhTrangThucHienXetNghiem":5351}]}}}),
        ),
        _ => ok(),
    });
    let mut input = test_input(Tool::Workplace);
    input.list = Some(CCCD.into());
    input.workplace = Some(16223);
    let newest = prepare(&gateway, input.clone()).await.unwrap();
    assert_eq!(newest.len(), 1);
    assert_eq!(newest[0].candidates[0].id, "m4:102:82");
    input.all = true;
    let rows = prepare(&gateway, input.clone()).await.unwrap();
    assert_eq!(
        rows.iter()
            .map(|r| r.candidates[0].id.as_str())
            .collect::<Vec<_>>(),
        ["m4:102:82", "m3:91:81", "m2:85:75"]
    );
    assert_eq!(rows[0].comparisons[0].changes[0].before, None);
    assert_eq!(
        rows[1].comparisons[0].changes[0].before.as_deref(),
        Some("ĐH Nguyễn Tất Thành")
    );
    assert_eq!(
        rows[1].comparisons[0].changes[0].after.as_deref(),
        workplace_name(16223)
    );
    assert_eq!(rows[2].comparisons[0].changes[0].before, None);
    assert!(
        gateway
            .taken()
            .iter()
            .all(|r| r.kind == RequestKind::Read && r.path == adapter::REPORT)
    );
    execute(&gateway, &rows[1], None).await.unwrap();
    let calls = gateway.taken();
    assert_eq!(var(&calls[1], "NoiCongTac"), 16223);
    assert_eq!(
        var(&calls[1], "NoiCongTac_Display"),
        "TRƯỜNG ĐẠI HỌC LUẬT TP.HCM"
    );
    assert_eq!(var(&calls[1], "TinhTrangThucHienXetNghiem"), 5351);
    let bad = Fake::new(|r: &RequestSpec| match r.path.as_str() {
        adapter::REPORT => {
            let mut p = patient(91, 81, "777", CCCD, 41);
            p.as_object_mut().unwrap().remove("KSKDK_CDID");
            results(vec![p])
        }
        adapter::FORM_READ => {
            Ok(json!({"result":{"data":{"formData":[{"Id":777,"HoTen":"Không xác định"}]}}}))
        }
        _ => panic!("no unverified write"),
    });
    let unsafely_missing = prepare(&bad, input).await.unwrap();
    assert_eq!(
        execute(
            &bad,
            unsafely_missing
                .iter()
                .find(|row| row.state == RowState::Ready)
                .unwrap(),
            None
        )
        .await
        .unwrap_err()
        .code,
        "write-rejected"
    );
    assert!(bad.taken().iter().all(|r| r.kind == RequestKind::Read));
}

#[tokio::test]
async fn m4_admin_uses_own_form_and_catalog_and_preserves_blank_method() {
    use std::sync::atomic::{AtomicBool, Ordering};
    for scenario in ["ok", "wrong-person", "bad-ack", "changed-method"] {
        let sent = AtomicBool::new(false);
        let context = Mutex::new(None);
        let gateway = Fake::new(move |r: &RequestSpec| match r.path.as_str() {
            adapter::REPORT if r.query["id"] == "1002181" => {
                let mut row = patient(202, 303, "707", CCCD, 70);
                row["HinhThucChiTra"] = json!(5052);
                results(vec![row])
            }
            adapter::REPORT => results(vec![]),
            adapter::FORM_READ => {
                assert_eq!(r.query["form_id"], "1000156");
                assert_eq!(r.query["record_id"], "303");
                assert_eq!(r.query["SessionSiteId"], "130");
                assert!(
                    r.query["UrlPage"]
                        .ends_with("/KNCT_TTHC/303?cdId=707&phieukhamId=303&MauKham=mauphieunct")
                );
                assert_eq!(var(r, "recordid"), 303);
                assert_eq!(var(r, "phieukhamId"), "303");
                assert_eq!(var(r, "cdId"), "707");
                *context.lock().unwrap() =
                    Some((var(r, "navguid").clone(), var(r, "KNCT_TTHC_guid").clone()));
                let saved = sent.load(Ordering::SeqCst);
                Ok(
                    json!({"success":true,"unAuthorizedRequest":false,"error":null,"result":{"isSucceeded":true,"data":{
                        "id":1000156,"code":"KNCT_TTHC","datasourceId":97,"readDatasourceId":97,"storeSetData":"KNCT_TTHC_Set","formData":[{
                            "DinhDanhCaNhan": if scenario == "wrong-person" { OTHER } else { CCCD },
                            "HinhThucChiTraKhamSK": if saved { 5053 } else { 5052 },
                            "HinhThucChiTraKhamSK_ChiTiet": if saved && scenario == "changed-method" { 5084 } else { 5083 },
                            "NguonKhac_GhiRo": null, "TheBHYT": null, "TinhTrangThucHienXetNghiem": 5350, "NoiCongTac":null
                        }]
                    }}}),
                )
            }
            adapter::LEGACY => {
                assert!(!sent.swap(true, Ordering::SeqCst));
                assert_eq!(r.query["Id"], "303");
                assert_eq!(r.query["StoreName"], "KNCT_TTHC_Set");
                assert_eq!(r.query["labelactionId"], "1001425");
                assert_eq!(r.query["dataSrcId"], "97");
                let state = context.lock().unwrap();
                let (nav_guid, form_guid) = state.as_ref().unwrap();
                assert_eq!(var(r, "navguid"), nav_guid);
                assert_eq!(var(r, "KNCT_TTHC_guid"), form_guid);
                for key in [
                    "Id",
                    "__label_action_code",
                    "KSKDK_TTHC_guid",
                    "HinhThucChiTraKhamSK_ChiTiet-Display",
                ] {
                    assert!(!has(r, key));
                }
                assert_eq!(var(r, "HinhThucChiTraKhamSK"), "5053");
                assert_eq!(var(r, "HinhThucChiTraKhamSK_ChiTiet"), "5083");
                assert_eq!(var(r, "TinhTrangThucHienXetNghiem"), "5350");
                assert!(var(r, "TheBHYT").is_null() && var(r, "NoiCongTac").is_null());
                let cd = if scenario == "bad-ack" { 708 } else { 707 };
                Ok(
                    json!({"success":true,"unAuthorizedRequest":false,"error":null,"result":{"isSucceeded":true,"code":"SUCCESS","data":[{"Id":303,"cdId":cd}]}}),
                )
            }
            _ => panic!("unexpected route"),
        });
        let mut input = test_input(Tool::Workplace);
        input.file = Some(upload(&format!(
            "CCCD,Hình thức khám,Hình thức chi trả\n{CCCD},,5053\n"
        )));
        let rows = prepare(&gateway, input).await.unwrap();
        assert_eq!(rows[0].state, RowState::Ready);
        assert_eq!(rows[0].comparisons[0].changes.len(), 1);
        assert_eq!(
            rows[0].comparisons[0].changes[0].before.as_deref(),
            Some("Ngân sách thành phố hỗ trợ")
        );
        assert_eq!(
            rows[0].comparisons[0].changes[0].after.as_deref(),
            Some("Người dân tự chi trả")
        );
        gateway.taken();
        let result = execute(&gateway, &rows[0], None).await;
        let requests = gateway.taken();
        assert_eq!(
            requests
                .iter()
                .filter(|r| r.kind == RequestKind::Write)
                .count(),
            usize::from(scenario != "wrong-person")
        );
        match scenario {
            "ok" => assert!(result.unwrap().contains("đối chiếu lại")),
            "wrong-person" => assert_eq!(result.unwrap_err().code, "write-rejected"),
            _ => assert_eq!(result.unwrap_err().code, "write-unknown"),
        }
    }
}

#[tokio::test]
async fn m4_shared_subject_reads_its_own_catalog_and_reconciles_exact_form() {
    use std::sync::atomic::{AtomicBool, Ordering};
    for scenario in [
        "saved",
        "already",
        "no-match",
        "multi",
        "wrong-ack",
        "readback",
    ] {
        let sent = AtomicBool::new(false);
        let context = Mutex::new(None);
        let api = Fake::new(move |r: &RequestSpec| match r.path.as_str() {
            adapter::REPORT => results(if r.query["id"] == "1002181" {
                vec![patient(202, 303, "707", CCCD, 70)]
            } else {
                vec![]
            }),
            adapter::FORM_READ => {
                assert_eq!(r.query["record_id"], "303");
                assert_eq!(r.query["form_id"], "1000156");
                *context.lock().unwrap() =
                    Some((var(r, "navguid").clone(), var(r, "KNCT_TTHC_guid").clone()));
                let subject = match (scenario, sent.load(Ordering::SeqCst)) {
                    ("already", _) => json!(55),
                    ("multi", _) => json!([6, 55]),
                    ("readback", _) | (_, false) => json!(6),
                    (_, true) => json!(55),
                };
                Ok(
                    json!({"success":true,"unAuthorizedRequest":false,"error":null,"result":{"isSucceeded":true,"data":{
                        "id":1000156,"code":"KNCT_TTHC","datasourceId":97,"readDatasourceId":97,"storeSetData":"KNCT_TTHC_Set","formData":[{
                            "DinhDanhCaNhan":CCCD,"DoiTuong_M13":subject,"HinhThucChiTraKhamSK":5052,"HinhThucChiTraKhamSK_ChiTiet":5083,
                            "TinhTrangThucHienXetNghiem":5352,"DiaChiHienTai_XaPhuong":"877","NgayKham":"2025-06-07T00:00:00","DoiTuongKham":"4053"
                        }]
                    }}}),
                )
            }
            adapter::LEGACY => {
                assert_eq!(r.kind, RequestKind::Write);
                assert_eq!(r.query["Id"], "303");
                assert_eq!(r.query["StoreName"], "KNCT_TTHC_Set");
                assert_eq!(r.query["labelactionId"], "1001425");
                for (key, expected) in [
                    ("DoiTuong_M13", "55"),
                    ("TinhTrangThucHienXetNghiem", "5352"),
                    ("DiaChiHienTai_XaPhuong", "877"),
                    ("NgayKham", "2025-06-07T00:00:00"),
                    ("DoiTuongKham", "4053"),
                ] {
                    assert_eq!(var(r, key), expected);
                }
                assert!(!sent.swap(true, Ordering::SeqCst));
                let cd = if scenario == "wrong-ack" { 708 } else { 707 };
                Ok(
                    json!({"success":true,"unAuthorizedRequest":false,"error":null,"result":{"isSucceeded":true,"data":[{"Id":303,"cdId":cd}]}}),
                )
            }
            "/api/services/app/DRReportService/HF_ExecuteServiceWithParam" => {
                assert_eq!(r.kind, RequestKind::Read);
                assert_eq!(r.query["serviceId"], "1001360");
                assert_eq!(var(r, "MauKham"), "mauphieunct");
                let ctx = context.lock().unwrap();
                let (nav, guid) = ctx.as_ref().unwrap();
                assert_eq!(var(r, "navguid"), nav);
                assert_eq!(var(r, "KNCT_TTHC_guid"), guid);
                let data = if scenario == "no-match" {
                    json!([{"Id":6,"Name":"Người khuyết tật"}])
                } else {
                    json!([{"Id":55,"Name":"Người cao tuổi"}])
                };
                Ok(
                    json!({"success":true,"unAuthorizedRequest":false,"error":null,"result":{"isSucceeded":true,"data":data}}),
                )
            }
            _ => panic!("unexpected route"),
        });
        let mut input = test_input(Tool::Workplace);
        input.list = Some(CCCD.into());
        input.admin_extra = Some(AdminExtra {
            subject: Some(5),
            ..Default::default()
        });
        let rows = prepare(&api, input).await.unwrap();
        assert!(
            api.taken()
                .iter()
                .all(|request| request.kind == RequestKind::Read)
        );
        match scenario {
            "multi" => assert_eq!(rows[0].state, RowState::Failed),
            "no-match" => assert_eq!(rows[0].state, RowState::Skipped),
            _ => {
                assert_eq!(rows[0].state, RowState::Ready, "{}", rows[0].message);
                assert_eq!(
                    rows[0].comparisons[0].changes[0].after.as_deref(),
                    Some("Người cao tuổi")
                );
                let result = execute(&api, &rows[0], None).await;
                let requests = api.taken();
                assert_eq!(
                    requests
                        .iter()
                        .filter(|r| r.kind == RequestKind::Write)
                        .count(),
                    usize::from(scenario != "already")
                );
                match scenario {
                    "already" => assert!(result.unwrap().contains("không gửi")),
                    "saved" => assert!(result.unwrap().contains("đối chiếu lại")),
                    _ => assert_eq!(result.unwrap_err().code, "write-unknown"),
                }
            }
        }
    }
}

#[tokio::test]
async fn m4_admin_skips_employer_payer_without_reading_a_form() {
    let gateway = Fake::new(|r: &RequestSpec| {
        assert_eq!(r.path, adapter::REPORT);
        results(if r.query["id"] == "1002181" {
            vec![patient(202, 303, "707", CCCD, 70)]
        } else {
            vec![]
        })
    });
    let mut input = test_input(Tool::Workplace);
    input.list = Some(CCCD.into());
    input.payment = Some(4040);
    let rows = prepare(&gateway, input).await.unwrap();
    assert_eq!(rows[0].state, RowState::Skipped);
    assert!(rows[0].message.contains("Mẫu 4 không có"));
}

#[tokio::test]
async fn comparison_conflicts_are_unknown_and_large_candidate_sets_are_bounded() {
    let gateway = Fake::new(|_: &RequestSpec| {
        let mut items = (1..=40_u64)
            .map(|record| {
                let mut item = patient(record, record + 100, "777", CCCD, 41);
                item["DeNghi"] = json!(5172);
                item
            })
            .collect::<Vec<_>>();
        let mut duplicate = patient(40, 140, "777", CCCD, 41);
        duplicate["DeNghi"] = json!(5173);
        items.push(duplicate);
        results(items)
    });
    let mut input = test_input(Tool::Conclusion);
    input.file = Some(upload(&format!("CCCD,Tuổi,DeNghi\n{CCCD},44,4")));
    let rows = prepare(&gateway, input).await.unwrap();
    let row = &rows[0];
    assert_eq!(row.candidates.len(), 40);
    assert_eq!(row.comparisons.len(), compare::MAX_COMPARISONS_PER_ROW);
    assert_eq!(row.comparisons[0].candidate_id, "m3:40:140");
    assert_eq!(row.comparisons[0].changes[0].before, None);
    assert_eq!(
        row.comparisons[0].changes[0].after.as_deref(),
        suggestion_label(5175)
    );
    assert_eq!(
        row.comparisons[1].changes[0].before.as_deref(),
        suggestion_label(5172)
    );
    let calls = gateway.taken();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].path, adapter::REPORT);
}

#[tokio::test]
async fn uncertainty_auth_and_cancellation_never_replay() {
    let mut input = test_input(Tool::Conclusion);
    input.file = Some(upload(&format!("CCCD,Tuổi,DeNghi\n{CCCD},44,2")));
    for (reply, code) in [
        (row(r#"{"success":false}"#), "write-rejected"),
        (row(r#"{"result":null}"#), "write-unknown"),
    ] {
        let gateway = Fake::new(|r: &RequestSpec| {
            if r.kind == RequestKind::Read {
                results(vec![patient(91, 81, "777", CCCD, 41)])
            } else {
                Ok(reply.clone())
            }
        });
        let rows = prepare(&gateway, input.clone()).await.unwrap();
        assert_eq!(
            execute(&gateway, &rows[0], None).await.unwrap_err().code,
            code
        );
        assert_eq!(
            gateway.taken().iter().map(|r| r.kind).collect::<Vec<_>>(),
            [RequestKind::Read, RequestKind::Write]
        );
    }
    let auth = Fake::new(|_: &RequestSpec| Err(api_error("expired", "auth fixture")));
    match prepare(&auth, input).await {
        Err(e) => assert_eq!(e.message, "auth fixture"),
        Ok(_) => panic!("auth is terminal"),
    };
    let stop = AtomicBool::new(false);
    let gateway = Fake::new(|_: &RequestSpec| results(vec![patient(91, 81, "777", CCCD, 41)]));
    let mut lookup = test_input(Tool::Lookup);
    lookup.list = Some(format!("{CCCD},{OTHER}"));
    let result = prepare_with(
        &gateway,
        lookup,
        &|| stop.load(Ordering::Acquire),
        &mut |_| stop.store(true, Ordering::Release),
    )
    .await;
    assert!(result.is_err_and(|e| e.code == "cancelled"));
    assert_eq!(gateway.taken().len(), 1);
}
