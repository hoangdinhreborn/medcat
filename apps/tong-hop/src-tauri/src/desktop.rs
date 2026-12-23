use crate::{
    domain::Tool,
    export::{self, Format},
    jobs::{CloseDisposition, Controller, MAX_FILE},
    medinet::{ApiError, ApiResult, Session},
    models::{Mark, Phase, PreviewInput},
    store::Store,
    templates::{self, TemplateKind},
    updates::{
        Updates,
        install::{self, Installer},
    },
};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tauri::{Emitter, Manager, WebviewWindow, WindowEvent};
use tauri_plugin_dialog::DialogExt;
use tokio::sync::oneshot;
use uuid::Uuid;

fn error(code: &'static str, message: &str) -> ApiError {
    ApiError {
        code,
        message: message.into(),
    }
}
fn decode<T: DeserializeOwned>(value: Value) -> ApiResult<T> {
    serde_json::from_value(value).map_err(|_| ApiError::new("invalid-input"))
}
fn exact_id(value: &str) -> ApiResult<&str> {
    if Uuid::parse_str(value).is_ok() && value.len() == 36 {
        Ok(value)
    } else {
        Err(ApiError::new("invalid-input"))
    }
}
fn value<T: serde::Serialize>(data: T) -> ApiResult<Value> {
    serde_json::to_value(data).map_err(|_| ApiError::new("invalid-response"))
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Login {
    username: String,
    password: String,
    #[serde(default)]
    policy_accepted: bool,
    #[serde(default)]
    remember: bool,
}

fn checked_login(payload: Value) -> ApiResult<Login> {
    let request: Login = decode(payload)?;
    if !request.policy_accepted {
        return Err(error(
            "policy-required",
            "Hãy đọc và xác nhận chính sách trước khi đăng nhập.",
        ));
    }
    if request.username.len() > 256 || request.password.len() > 4096 {
        return Err(ApiError::new("invalid-input"));
    }
    Ok(request)
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct JobId {
    job_id: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SnapshotId {
    id: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Choice {
    job_id: String,
    row_id: String,
    candidate_id: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct LookupRow {
    job_id: String,
    row_id: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Start {
    job_id: String,
    confirm_refusal: bool,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ConfirmRefusal {
    confirm_refusal: bool,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Restore {
    tool: Tool,
    job_id: Option<String>,
    file_id: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ToolRequest {
    tool: Tool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TemplateRequest {
    tool: TemplateKind,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Reconcile {
    job_id: String,
    row_id: String,
    outcome: Mark,
}

fn device_id(base: &Path) -> String {
    let file = base.join("device-id");
    if let Ok(existing) = fs::read_to_string(&file)
        && Uuid::parse_str(existing.trim()).is_ok()
    {
        return existing.trim().into();
    }
    let uuid = Uuid::new_v4().to_string();
    let _ = fs::write(file, &uuid);
    uuid
}
fn license_device_id(base: &Path) -> Option<String> {
    use std::io::Write as _;
    let path = base.join("license-device-id");
    match fs::read_to_string(&path) {
        Ok(value) => Uuid::parse_str(value.trim())
            .ok()
            .map(|uuid| uuid.to_string()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let id = Uuid::new_v4().to_string();
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path)
                .ok()?;
            file.write_all(id.as_bytes()).ok()?;
            file.sync_all().ok()?;
            Some(id)
        }
        Err(_) => None,
    }
}

fn read_file(path: &Path) -> ApiResult<Vec<u8>> {
    let fail = || {
        error(
            "file",
            "Không đọc được file. Kiểm tra quyền truy cập và giới hạn 24 MB.",
        )
    };
    let file = fs::File::open(path).map_err(|_| fail())?;
    let info = file.metadata().map_err(|_| fail())?;
    if !info.is_file() || info.len() == 0 || info.len() > MAX_FILE as u64 {
        return Err(fail());
    }
    let mut bytes = Vec::with_capacity(info.len() as usize);
    file.take(MAX_FILE as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| fail())?;
    if bytes.len() != info.len() as usize {
        return Err(fail());
    }
    Ok(bytes)
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ExportRequest {
    job_id: String,
    format: Format,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UpdateRequest {
    version: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ActivationRequest {
    code: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct IntakeFile {
    file_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct IntakeExport {
    file_id: String,
    format: Format,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct IntakeTrialSave {
    file_id: String,
    line: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct FileQueueRequest {
    input: PreviewInput,
    file_ids: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TelemetryRequest {
    enabled: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct OfflineGraceRequest {
    hours: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PurgeOnLogoutRequest {
    enabled: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RetentionRequest {
    days: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PurgeRequest {
    kind: crate::store::PurgeKind,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DroppedFiles {
    paths: Vec<String>,
}

async fn pick_batch_files(window: &WebviewWindow, jobs: &Controller) -> ApiResult<Value> {
    let owner = jobs.account_key()?;
    let (tx, rx) = oneshot::channel();
    window
        .dialog()
        .file()
        .set_parent(window)
        .set_title("Chọn 2–3 tệp dữ liệu")
        .add_filter("Excel và CSV", &["xlsx", "xls", "xlsm", "csv"])
        .pick_files(move |files| {
            let _ = tx.send(files);
        });
    let Some(paths) = rx
        .await
        .map_err(|_| error("file", "Không mở được hộp thoại file."))?
    else {
        return Ok(Value::Null);
    };
    if !(2..=3).contains(&paths.len()) {
        return Err(error("invalid-input", "Hãy chọn 2–3 tệp cùng lúc."));
    }
    let files = tokio::task::spawn_blocking(move || {
        paths
            .into_iter()
            .map(|item| {
                let path = item
                    .into_path()
                    .map_err(|_| ApiError::new("invalid-input"))?;
                let name = path
                    .file_name()
                    .ok_or_else(|| ApiError::new("invalid-input"))?
                    .to_string_lossy()
                    .into_owned();
                Ok((name, read_file(&path)?))
            })
            .collect::<ApiResult<Vec<_>>>()
    })
    .await
    .map_err(|_| ApiError::new("invalid-response"))??;
    value(jobs.accept_batch_files(&owner, files)?)
}

enum SaveDialog<'a> {
    Export(&'a str, Format),
    Template(&'a str),
    Backup(&'a str),
}

async fn choose_path(
    win: &WebviewWindow,
    save: Option<SaveDialog<'_>>,
) -> ApiResult<Option<PathBuf>> {
    let (tx, rx) = oneshot::channel();
    let builder = win.dialog().file().set_parent(win);
    if let Some(format) = save {
        let (name, title, filter, ext) = match format {
            SaveDialog::Export(name, format) => {
                (name, "Xuất kết quả", format.filter(), format.extension())
            }
            SaveDialog::Template(name) => (name, "Lưu file mẫu", "Bảng tính Excel", "xlsx"),
            SaveDialog::Backup(name) => (name, "Sao lưu dữ liệu cục bộ", "Sao lưu MedCat", "medcatbackup"),
        };
        builder
            .set_title(title)
            .add_filter(filter, &[ext])
            .set_file_name(name)
            .save_file(move |item| {
                let _ = tx.send(item);
            });
    } else {
        builder
            .set_title("Chọn danh sách hồ sơ")
            .add_filter("Excel và CSV", &["xlsx", "xls", "xlsm", "csv"])
            .pick_file(move |item| {
                let _ = tx.send(item);
            });
    }
    rx.await
        .map_err(|_| error("file", "Không mở được hộp thoại file."))?
        .map(|item| item.into_path().map_err(|_| ApiError::new("invalid-input")))
        .transpose()
}

async fn choose_backup_file(window: &WebviewWindow) -> ApiResult<Option<PathBuf>> {
    let (tx, rx) = oneshot::channel();
    window
        .dialog()
        .file()
        .set_parent(window)
        .set_title("Chọn tệp sao lưu MedCat")
        .add_filter("Sao lưu MedCat", &["medcatbackup", "sqlite3"])
        .pick_file(move |item| {
            let _ = tx.send(item);
        });
    rx.await
        .map_err(|_| error("file", "Không mở được hộp thoại file."))?
        .map(|item| item.into_path().map_err(|_| ApiError::new("invalid-input")))
        .transpose()
}

async fn save_intake(
    window: &WebviewWindow,
    jobs: &Controller,
    owner: &str,
    name: &str,
    format: Format,
    bytes: Vec<u8>,
    export_log: Option<(String, usize)>,
) -> ApiResult<Value> {
    let Some(path) = choose_path(window, Some(SaveDialog::Export(name, format))).await? else {
        return Ok(json!(false));
    };
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case(format.extension()))
    {
        return Err(error(
            "file",
            "Phần mở rộng của tệp không đúng với định dạng đã chọn.",
        ));
    }
    if jobs.account_key()? != owner {
        return Err(ApiError::new("cancelled"));
    }
    tokio::task::spawn_blocking(move || fs::write(path, bytes))
        .await
        .map_err(|_| ApiError::new("invalid-response"))?
        .map_err(|_| error("file", "Không lưu được tệp vào vị trí đã chọn."))?;
    if let Some((source_name, row_count)) = export_log {
        let _ = jobs.record_export(format.extension(), &source_name, row_count);
    }
    Ok(json!(true))
}

#[tauri::command]
async fn medinet(
    window: WebviewWindow,
    state: tauri::State<'_, Arc<Controller>>,
    updates: tauri::State<'_, Updates>,
    installer: tauri::State<'_, Installer>,
    license: tauri::State<'_, Arc<crate::licensing::License>>,
    mobile: tauri::State<'_, crate::mobile_relay::MobileRelay>,
    action: String,
    payload: Value,
) -> ApiResult<Value> {
    if window.label() != "main" {
        return Err(ApiError::new("permission"));
    }
    let jobs = state.inner();
    match action.as_str() {
        "state" => return value(jobs.snapshot()),
        "mobileState" => return value(mobile.state()),
        "mobileEnable" => {
            #[derive(serde::Deserialize)]
            #[serde(rename_all = "camelCase", deny_unknown_fields)]
            struct MobileEnable {
                job_id: String,
            }
            let request: MobileEnable = decode(payload)?;
            let source = jobs.mobile_share(exact_id(&request.job_id)?)?;
            return value(
                mobile
                    .enable(source)
                    .await
                    .map_err(|message| error("mobile-remote", message))?,
            );
        }
        "mobileDisable" => return value(mobile.disable()),
        "mobileDismissStart" => return value(mobile.dismiss_start()),
        "licenseStatus" => return value(license.status()),
        "licenseRefresh" => {
            let status = license.refresh().await;
            let _ = window.emit("medcat-license-state", &status);
            return value(status);
        }
        "licenseActivate" => {
            let request: ActivationRequest = decode(payload)?;
            let status = license.activate(&request.code).await?;
            let _ = window.emit("medcat-license-state", &status);
            return value(status);
        }
        "openAuthor" => crate::updates::open_author()?,
        "checkUpdate" => {
            return value(
                updates
                    .check()
                    .await?
                    .with_installer(install::supported(&window)),
            );
        }
        "installUpdate" => {
            let request: UpdateRequest = decode(payload)?;
            mobile.disable();
            let result = installer
                .install(&window, jobs, &updates, &request.version)
                .await;
            if result.as_ref().is_err_and(|e| e.code == "update-changed") {
                updates.invalidate_candidate(&request.version).await;
            }
            return value(result?);
        }
        "openUpdate" => {
            let request: UpdateRequest = decode(payload)?;
            updates.open(&request.version).await?;
        }
        "telemetrySettings" => {
            let enabled = jobs.telemetry_enabled()?;
            license.set_telemetry_enabled(enabled);
            return value(json!({"enabled":enabled}));
        }
        "setTelemetryEnabled" => {
            let request: TelemetryRequest = decode(payload)?;
            jobs.set_telemetry_enabled(request.enabled)?;
            license.set_telemetry_enabled(request.enabled);
            return value(json!({"enabled":request.enabled}));
        }
        "dataPreferences" => {
            let hours = jobs.offline_grace_hours()?;
            license.set_offline_grace_hours(hours);
            let purge_on_logout = jobs.purge_on_logout()?;
            return value(json!({"offlineGraceHours":hours,"purgeOnLogout":purge_on_logout}));
        }
        "setOfflineGraceHours" => {
            let request: OfflineGraceRequest = decode(payload)?;
            let hours = jobs.set_offline_grace_hours(request.hours)?;
            license.set_offline_grace_hours(hours);
            return value(json!({"offlineGraceHours":hours}));
        }
        "setPurgeOnLogout" => {
            let request: PurgeOnLogoutRequest = decode(payload)?;
            let enabled = jobs.set_purge_on_logout(request.enabled)?;
            return value(json!({"purgeOnLogout":enabled}));
        }
        "dataStats" => return value(jobs.data_stats()?),
        "setRetentionDays" => {
            let request: RetentionRequest = decode(payload)?;
            if request.days > 3650 {
                return Err(error("invalid-input", "Số ngày lưu dữ liệu không hợp lệ."));
            }
            return value(jobs.set_retention_days(request.days)?);
        }
        "purgeData" => {
            let request: PurgeRequest = decode(payload)?;
            return value(jobs.purge_data(request.kind)?);
        }
        "backupData" => {
            let owner = jobs.account_key()?;
            let name = format!("MedCat-{owner}-backup.medcatbackup");
            let Some(path) = choose_path(&window, Some(SaveDialog::Backup(&name))).await? else {
                return Ok(json!(false));
            };
            if !path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("medcatbackup"))
            {
                return Err(error("file", "Sao lưu phải có phần mở rộng .medcatbackup."));
            }
            let worker = jobs.clone();
            tokio::task::spawn_blocking(move || worker.backup_to(&path, None))
                .await
                .map_err(|_| ApiError::new("invalid-response"))??;
            return Ok(json!(true));
        }
        "restoreData" => {
            let _owner = jobs.account_key()?;
            let Some(path) = choose_backup_file(&window).await? else {
                return Ok(Value::Null);
            };
            let worker = jobs.clone();
            let restored = tokio::task::spawn_blocking(move || worker.restore_backup(&path, None))
                .await
                .map_err(|_| ApiError::new("invalid-response"))??;
            return value(restored);
        }
        "acceptDroppedFiles" => {
            let request: DroppedFiles = decode(payload)?;
            let owner = jobs.account_key()?;
            if !(2..=3).contains(&request.paths.len()) {
                return Err(error("invalid-input", "Thả 2–3 tệp cùng lúc."));
            }
            let paths = request.paths;
            let files = tokio::task::spawn_blocking(move || {
                paths
                    .into_iter()
                    .map(|raw| {
                        let path = PathBuf::from(raw);
                        let name = path
                            .file_name()
                            .ok_or_else(|| ApiError::new("invalid-input"))?
                            .to_string_lossy()
                            .into_owned();
                        Ok((name, read_file(&path)?))
                    })
                    .collect::<ApiResult<Vec<_>>>()
            })
            .await
            .map_err(|_| ApiError::new("invalid-response"))??;
            return value(jobs.accept_batch_files(&owner, files)?);
        }
        "historyPage" => {
            let query: crate::models::HistoryQuery = decode(payload)?;
            return value(jobs.history_page(query)?);
        }
        "listExportLogs" => return value(jobs.list_exports()?),
        "history" => return value(jobs.history()?),
        "lookupDetails" => {
            let x: LookupRow = decode(payload)?;
            exact_id(&x.job_id)?;
            exact_id(&x.row_id)?;
            let owner = jobs.account_key()?;
            let controller = jobs.clone();
            let details = tokio::task::spawn_blocking(move || {
                controller.lookup_details(&x.job_id, &x.row_id)
            })
            .await
            .map_err(|_| ApiError::new("invalid-response"))??;
            if jobs.account_key()? != owner {
                return Err(ApiError::new("cancelled"));
            }
            return value(details);
        }
        "adminDetails" => {
            let x: Choice = decode(payload)?;
            if x.candidate_id.len() > 256 || x.candidate_id.is_empty() {
                return Err(ApiError::new("invalid-input"));
            }
            return value(
                jobs.admin_details(exact_id(&x.job_id)?, exact_id(&x.row_id)?, &x.candidate_id)
                    .await?,
            );
        }
        "listAdminSnapshots" => {
            let owner = jobs.account_key()?;
            let controller = jobs.clone();
            let items = tokio::task::spawn_blocking(move || controller.list_admin_snapshots())
                .await
                .map_err(|_| ApiError::new("invalid-response"))??;
            if jobs.account_key()? != owner {
                return Err(ApiError::new("cancelled"));
            }
            return value(items);
        }
        "getAdminSnapshot" => {
            let x: SnapshotId = decode(payload)?;
            let item = jobs.get_admin_snapshot(exact_id(&x.id)?)?;
            return value(json!({"id":item.info.id,"savedAt":item.info.saved_at,
                "label":item.info.label,"sourceName":item.info.source_name,
                "groups":item.details.groups}));
        }
        "deleteAdminSnapshot" => {
            let x: SnapshotId = decode(payload)?;
            jobs.delete_admin_snapshot(exact_id(&x.id)?)?;
        }
        "historyDetails" => {
            let x: JobId = decode(payload)?;
            return value(jobs.history_details(exact_id(&x.job_id)?)?);
        }
        "deleteHistory" => {
            let x: JobId = decode(payload)?;
            jobs.delete_history(exact_id(&x.job_id)?)?;
        }
        "deleteHistories" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase", deny_unknown_fields)]
            struct IdsRequest {
                ids: Vec<String>,
            }
            let x: IdsRequest = decode(payload)?;
            if x.ids.is_empty() || x.ids.len() > 500 {
                return Err(error("invalid-input", "Danh sách lô cần xóa không hợp lệ."));
            }
            for id in &x.ids {
                exact_id(id)?;
            }
            return value(json!(jobs.delete_histories(x.ids)?));
        }
        "login" => {
            let x = checked_login(payload)?;
            let password = zeroize::Zeroizing::new(x.password);
            jobs.login_remembered(&x.username, &password, x.remember)
                .await?;
        }
        "restoreSession" => jobs.restore_session().await?,
        "logout" => {
            mobile.disable();
            jobs.logout().await?;
        }
        "pickFile" => {
            let owner = jobs.account_key()?;
            let Some(path) = choose_path(&window, None).await? else {
                return Ok(Value::Null);
            };
            let name = path
                .file_name()
                .ok_or_else(|| ApiError::new("invalid-input"))?
                .to_string_lossy()
                .into_owned();
            let bytes = tokio::task::spawn_blocking(move || read_file(&path))
                .await
                .map_err(|_| ApiError::new("invalid-response"))??;
            return value(jobs.accept_file(&owner, name, bytes)?);
        }
        "intakeInspect" => {
            let x: IntakeFile = decode(payload)?;
            let owner = jobs.account_key()?;
            let file = jobs.intake_file(exact_id(&x.file_id)?, &owner)?;
            let report = tokio::task::spawn_blocking(move || crate::intake::preview(&file))
                .await
                .map_err(|_| ApiError::new("invalid-response"))??;
            if jobs.account_key()? != owner {
                return Err(ApiError::new("cancelled"));
            }
            return value(report);
        }
        "adminWards" => {
            #[derive(serde::Deserialize)]
            #[serde(rename_all = "camelCase", deny_unknown_fields)]
            struct WardRequest {
                province_id: u32,
            }
            let x: WardRequest = decode(payload)?;
            return value(jobs.admin_wards(x.province_id).await?);
        }
        "intakeAddresses" => {
            let x: IntakeFile = decode(payload)?;
            let owner = jobs.account_key()?;
            let report = jobs.intake_addresses(exact_id(&x.file_id)?, &owner).await?;
            let total = report.verified_rows.saturating_add(report.rejected_rows);
            if total > 0 && license.uses_remote() {
                let telemetry_license = license.inner().clone();
                let outcome = if report.rejected_rows == 0 {
                    "finished"
                } else {
                    "paused"
                };
                let metric = crate::licensing::RunMetric {
                    tool: "intake",
                    outcome,
                    total,
                    done: report.verified_rows,
                    failed: report.rejected_rows,
                    skipped: 0,
                };
                tauri::async_runtime::spawn(async move {
                    telemetry_license.send_run_metric(metric).await;
                });
            }
            return value(report);
        }
        "intakeTrialSave" => {
            let x: IntakeTrialSave = decode(payload)?;
            let owner = jobs.account_key()?;
            let report = jobs
                .intake_trial_save(exact_id(&x.file_id)?, x.line, &owner)
                .await?;
            return value(report);
        }
        "intakeTrialSaveManual" => {
            let input: crate::intake::ManualRow = decode(payload)?;
            let owner = jobs.account_key()?;
            let report = jobs.intake_trial_save_manual(input, &owner).await?;
            return value(report);
        }
        "intakeExport" => {
            let x: IntakeExport = decode(payload)?;
            let owner = jobs.account_key()?;
            let name = match x.format {
                Format::Csv => "MedCat-Kiem-Tra-Tao-Phieu.csv",
                Format::Xlsx => "MedCat-Kiem-Tra-Tao-Phieu.xlsx",
                _ => return Err(ApiError::new("invalid-input")),
            };
            let file = jobs.intake_file(exact_id(&x.file_id)?, &owner)?;
            let source_name = file.name.clone();
            let (bytes, row_count) =
                tokio::task::spawn_blocking(move || crate::intake::export(&file, x.format))
                    .await
                    .map_err(|_| ApiError::new("invalid-response"))??;
            if jobs.account_key()? != owner {
                return Err(ApiError::new("cancelled"));
            }
            return save_intake(
                &window,
                jobs,
                &owner,
                name,
                x.format,
                bytes,
                Some((source_name, row_count)),
            )
            .await;
        }
        "intakeTemplate" => {
            let owner = jobs.account_key()?;
            let kind = TemplateKind::Create;
            let source_name = kind.filename().to_owned();
            let bytes = templates::workbook(kind)
                .map_err(|_| error("file", "Không tạo được bảng tính mẫu."))?;
            return save_intake(
                &window,
                jobs,
                &owner,
                &source_name,
                Format::Xlsx,
                bytes,
                Some((source_name.clone(), 0)),
            )
            .await;
        }
        "checkSource" => {
            let input: PreviewInput = decode(payload)?;
            let worker = jobs.clone();
            let report = tokio::task::spawn_blocking(move || worker.check_source(input))
                .await
                .map_err(|_| ApiError::new("invalid-response"))??;
            return value(report);
        }
        "pickBatchFiles" => return pick_batch_files(&window, jobs).await,
        "previewFileQueue" => {
            let request: FileQueueRequest = decode(payload)?;
            if !(2..=3).contains(&request.file_ids.len()) {
                return Err(ApiError::new("invalid-input"));
            }
            for id in &request.file_ids {
                exact_id(id)?;
            }
            jobs.preview_file_queue(request.input, request.file_ids)?;
        }
        "selectFileQueue" => {
            let x: JobId = decode(payload)?;
            jobs.select_file_queue(exact_id(&x.job_id)?)?;
        }
        "startFileQueue" => {
            let x: Start = decode(payload)?;
            jobs.start_file_queue(exact_id(&x.job_id)?, x.confirm_refusal)?;
        }
        "resumeFileQueue" => {
            let x: ConfirmRefusal = decode(payload)?;
            jobs.resume_file_queue(x.confirm_refusal)?;
        }
        "clearFileQueue" => jobs.clear_file_queue()?,
        "preview" => jobs.preview(decode::<PreviewInput>(payload)?)?,
        "exportRetry" => {
            let request: JobId = decode(payload)?;
            let id = exact_id(&request.job_id)?.to_owned();
            let owner = jobs.account_key()?;
            let worker = jobs.clone();
            let source_owner = owner.clone();
            let initial_id = id.clone();
            let (original, _, _) =
                tokio::task::spawn_blocking(move || worker.retry_csv(&source_owner, &initial_id))
                    .await
                    .map_err(|_| ApiError::new("invalid-response"))??;
            let name = format!("MedCat-dong-loi-{}.csv", &id[..8]);
            let Some(path) =
                choose_path(&window, Some(SaveDialog::Export(&name, Format::Csv))).await?
            else {
                return Ok(json!(false));
            };
            if !path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("csv"))
            {
                return Err(error("file", "Hãy lưu tệp dòng lỗi với phần mở rộng .csv."));
            }
            let worker = jobs.clone();
            let (source_name, row_count) = tokio::task::spawn_blocking(move || {
                let (current, source_name, row_count) = worker.retry_csv(&owner, &id)?;
                if current != original || worker.account_key()? != owner {
                    return Err(error(
                        "retry-unavailable",
                        "Lô đã thay đổi. Hãy mở lại chi tiết và xuất tệp mới.",
                    ));
                }
                fs::write(path, current)
                    .map_err(|_| error("file", "Không lưu được tệp dòng lỗi vào vị trí đã chọn."))?;
                Ok((source_name, row_count))
            })
            .await
            .map_err(|_| ApiError::new("invalid-response"))??;
            let _ = jobs.record_export("csv", &source_name, row_count);
            return Ok(json!(true));
        }
        "choose" => {
            let x: Choice = decode(payload)?;
            if x.candidate_id.len() > 256 {
                return Err(ApiError::new("invalid-input"));
            }
            jobs.choose(exact_id(&x.job_id)?, exact_id(&x.row_id)?, &x.candidate_id)?;
        }
        "skipRow" => {
            let x: LookupRow = decode(payload)?;
            jobs.skip_row(exact_id(&x.job_id)?, exact_id(&x.row_id)?)?;
        }
        "restoreRow" => {
            let x: LookupRow = decode(payload)?;
            jobs.restore_row(exact_id(&x.job_id)?, exact_id(&x.row_id)?)?;
        }
        "start" => {
            let x: Start = decode(payload)?;
            jobs.start(exact_id(&x.job_id)?, x.confirm_refusal)?;
        }
        "stop" => {
            let x: JobId = decode(payload)?;
            jobs.stop(exact_id(&x.job_id)?)?;
        }
        "restore" => {
            let x: Restore = decode(payload)?;
            jobs.restore(
                x.tool,
                x.job_id.as_deref().map(exact_id).transpose()?,
                x.file_id.as_deref().map(exact_id).transpose()?,
            )?;
        }
        "discard" => jobs.discard(decode::<ToolRequest>(payload)?.tool)?,
        "reconcile" => {
            let x: Reconcile = decode(payload)?;
            jobs.reconcile(exact_id(&x.job_id)?, exact_id(&x.row_id)?, x.outcome)?;
        }
        "downloadTemplate" => {
            let owner = jobs.account_key()?;
            let request = decode::<TemplateRequest>(payload)?;
            let template_tool = request.tool;
            let source_name = template_tool.filename();
            let save = SaveDialog::Template(source_name);
            let Some(path) = choose_path(&window, Some(save)).await? else {
                return Ok(json!(false));
            };
            if jobs.account_key()? != owner {
                return Err(ApiError::new("cancelled"));
            }
            if !path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("xlsx"))
            {
                return Err(error("file", "Hãy lưu file mẫu với phần mở rộng .xlsx."));
            }
            tokio::task::spawn_blocking(move || {
                let bytes = templates::workbook(template_tool)
                    .map_err(|_| error("file", "Không tạo được bảng tính mẫu."))?;
                fs::write(path, bytes)
                    .map_err(|_| error("file", "Không lưu được file mẫu vào vị trí đã chọn."))
            })
            .await
            .map_err(|_| ApiError::new("invalid-response"))??;
            let _ = jobs.record_export("xlsx", source_name, 0);
            return Ok(json!(true));
        }
        "exportReport" => {
            let request: ExportRequest = decode(payload)?;
            let owner = jobs.account_key()?;
            let report_jobs = jobs.clone();
            let run =
                tokio::task::spawn_blocking(move || report_jobs.report(exact_id(&request.job_id)?))
                    .await
                    .map_err(|_| ApiError::new("invalid-response"))??;
            if run.rows.is_empty() {
                return Err(error("file", "Lô này chưa có dữ liệu để xuất."));
            }
            if matches!(run.header.phase, Phase::Preparing | Phase::Running) {
                return Err(error(
                    "file",
                    "Đợi lô hoàn tất hoặc dừng lô trước khi xuất.",
                ));
            }
            if run.header.owner != owner || jobs.account_key()? != owner {
                return Err(ApiError::new("cancelled"));
            }
            let format = request.format;
            let name = format.filename(run.header.tool);
            let Some(path) = choose_path(&window, Some(SaveDialog::Export(&name, format))).await?
            else {
                return Ok(json!(false));
            };
            if !path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case(format.extension()))
            {
                return Err(error(
                    "file",
                    "Phần mở rộng của tệp không khớp với định dạng xuất đã chọn.",
                ));
            }
            let report_jobs = jobs.clone();
            let source_name = run.header.source_name.clone();
            let row_count = run.rows.len();
            tokio::task::spawn_blocking(move || {
                if report_jobs.account_key()? != owner {
                    return Err(ApiError::new("cancelled"));
                }
                let bytes = export::encode(&run, format)?;
                if report_jobs.account_key()? != owner {
                    return Err(ApiError::new("cancelled"));
                }
                fs::write(path, bytes)
                    .map_err(|_| error("file", "Không lưu được báo cáo vào vị trí đã chọn."))
            })
            .await
            .map_err(|_| ApiError::new("invalid-response"))??;
            let _ = jobs.record_export(format.extension(), &source_name, row_count);
            return Ok(json!(true));
        }
        _ => return Err(ApiError::new("permission")),
    }
    Ok(Value::Null)
}

#[cfg(windows)]
fn set_taskbar_identity(identifier: &str) {
    use windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;

    // Tauri's NSIS shortcuts use this same identifier for their AppUserModelID.
    // Set it before any windows are created so Windows groups them with the installed shortcut.
    let wide_id: Vec<u16> = identifier.encode_utf16().chain([0]).collect();
    // SAFETY: The buffer remains alive for the synchronous call and ends with a NUL.
    unsafe { SetCurrentProcessExplicitAppUserModelID(wide_id.as_ptr()) };
}

#[cfg(windows)]
fn set_taskbar_icon(window: &WebviewWindow) {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        ICON_BIG, LoadIconW, SendMessageW, WM_SETICON,
    };

    // Tauri's Windows build embeds bundle.icon as resource 32512; the installed
    // shortcut uses that executable icon. Tao's regular set_icon sets ICON_SMALL only.
    const TAURI_APP_ICON_RESOURCE_ID: usize = 32512;
    let Ok(hwnd) = window.hwnd() else { return };
    // SAFETY: NULL selects the current executable; the integer resource is the
    // documented MAKEINTRESOURCE form. LoadIconW returns a shared handle.
    unsafe {
        let module = GetModuleHandleW(std::ptr::null());
        if !module.is_null() {
            let icon = LoadIconW(module, TAURI_APP_ICON_RESOURCE_ID as *const u16);
            if !icon.is_null() {
                SendMessageW(hwnd.0, WM_SETICON, ICON_BIG as usize, icon as isize);
            }
        }
    }
}

pub fn run() {
    let context = tauri::generate_context!();
    #[cfg(windows)]
    set_taskbar_identity(&context.config().identifier);
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(win) = app.get_webview_window("main") {
                let _ = win.unminimize();
                let _ = win.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            #[cfg(windows)]
            if let Some(window) = app.get_webview_window("main") {
                if let Some(icon) = app.default_window_icon() {
                    let _ = window.set_icon(icon.clone());
                }
                set_taskbar_icon(&window);
            }
            let update_enabled = install::configured(app.config());
            if update_enabled {
                app.handle().plugin(tauri_plugin_updater::Builder::new().build())?;
            }
            let base = app.path().app_local_data_dir()?;
            fs::create_dir_all(&base)?;
            if install::handoff_pending(&base) {
                // This process cannot work, and must not claim the mutex while NSIS restarts the new version.
                tauri_plugin_single_instance::destroy(app.handle());
                let handle = app.handle().clone();
                app.dialog()
                    .message("MedCat đang bàn giao cho trình cài đặt. Chờ cài đặt xong; nếu chưa mở lại, hãy thử sau hai phút.")
                    .title("MedCat · Cập nhật")
                    .show(move |_| handle.exit(0));
                return Ok(());
            }
            let store = Store::open(&base.join("jobs.sqlite3"))?;
            let telemetry_enabled = store.telemetry_enabled().unwrap_or(true);
            let offline_grace_hours = store.offline_grace_hours().unwrap_or(72);
            let device = device_id(&base);
            let license = Arc::new(crate::licensing::License::new(&base, || {
                license_device_id(&base).unwrap_or_default()
            }));
            license.set_telemetry_enabled(telemetry_enabled);
            license.set_offline_grace_hours(offline_grace_hours);
            let gate = license.clone();
            let metric_license = license.clone();
            let vault = crate::remember_vault::RememberVault::open(&base)?;
            let session = Arc::new(Session::new_with_remember_store(device, Arc::new(vault))?);
            let handle = app.handle().clone();
            let jobs = Arc::new(
                Controller::new_with_license(
                    session,
                    store,
                    move || {
                        if let Some(controller) = handle.try_state::<Arc<Controller>>()
                            && let Ok(payload) = serde_json::to_value(controller.snapshot())
                        {
                            let _ = handle.emit_to("main", "medinet-state", payload);
                        }
                    },
                    move || gate.allowed(),
                )
                .with_run_metric(move |metric| {
                    if metric_license.uses_remote() {
                        let client = metric_license.clone();
                        tauri::async_runtime::spawn(async move {
                            client.send_run_metric(metric).await;
                        });
                    }
                }),
            );
            app.manage(license.clone());
            if license.uses_remote() {
                let license_handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    let mut check = tokio::time::interval(Duration::from_secs(60));
                    check.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                    let mut tick_count: u64 = 0;
                    loop {
                        check.tick().await;
                        let status = license.refresh().await;
                        let _ = license_handle.emit_to("main", "medcat-license-state", &status);
                        if tick_count % 15 == 0 {
                            license.send_heartbeat().await;
                        }
                        tick_count = tick_count.wrapping_add(1);
                    }
                });
            }
            app.manage(jobs.clone());
            app.manage(crate::mobile_relay::MobileRelay::default());
            app.manage(Updates::new(update_enabled));
            app.manage(Installer::default());
            let weak = Arc::downgrade(&jobs);
            tauri::async_runtime::spawn(async move {
                let mut ticks = tokio::time::interval(Duration::from_secs(20));
                ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                loop {
                    ticks.tick().await;
                    let Some(controller) = weak.upgrade() else {
                        break;
                    };
                    controller.tick().await;
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![medinet])
        .on_window_event(|win, event| {
            let Some(controller) = win.try_state::<Arc<Controller>>() else {
                return;
            };
            let controller = controller.inner().clone();
            match event {
                WindowEvent::Focused(true) => {
                    tauri::async_runtime::spawn(async move {
                        controller.focus().await;
                    });
                }
                WindowEvent::CloseRequested { api, .. } => {
                    if let Some(mobile) = win.try_state::<crate::mobile_relay::MobileRelay>() {
                        mobile.disable();
                    }
                    match controller.request_window_close() {
                        CloseDisposition::Allow => {}
                        CloseDisposition::InstallerOwnsShutdown => api.prevent_close(),
                        CloseDisposition::WaitForCheckpoint => {
                            api.prevent_close();
                            let window = win.clone();
                            tauri::async_runtime::spawn(async move {
                                while controller.is_busy() {
                                    tokio::time::sleep(Duration::from_millis(120)).await;
                                }
                                let _ = window.close();
                            });
                        }
                    }
                },
                _ => {}
            }
        });
    if builder.run(context).is_err() {
        std::process::exit(1);
    }
}
