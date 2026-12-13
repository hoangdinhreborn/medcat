//! Production NSIS updater. GitHub release metadata is not authority for installing bytes:
//! the Tauri updater verifies the artifact and version against the compiled public key.
use super::{ASSET, TAG_PREFIX, Updates, Version};
use crate::{
    jobs::Controller,
    medinet::{ApiError, ApiResult},
};
use serde::Serialize;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tauri::{Emitter, Manager, WebviewWindow};
use tauri_plugin_updater::UpdaterExt;
use url::Url;

const FEED: &str = "https://github.com/hoangdinhreborn/medinet-desktop/releases/download/tong-hop-updater/latest.json";
const DOWNLOAD_ROOT: &str = "https://github.com/hoangdinhreborn/medinet-desktop/releases/download/";
const TARGET: &str = "windows-x86_64";
const MAX_MANIFEST: usize = 64 * 1024;
const MAX_INSTALLER: usize = 128 * 1024 * 1024;
const PROGRESS_EVENT: &str = "medinet-update-progress";
const HANDOFF_GRACE: Duration = Duration::from_secs(120);

fn handoff_path(base: &std::path::Path) -> std::path::PathBuf {
    base.join(concat!("updater-handoff-", env!("CARGO_PKG_VERSION")))
}

pub(crate) fn handoff_pending(base: &std::path::Path) -> bool {
    let path = handoff_path(base);
    if let Ok(info) = std::fs::symlink_metadata(&path) {
        if info.is_file()
            && info
                .modified()
                .ok()
                .and_then(|time| time.elapsed().ok())
                .is_some_and(|age| age < HANDOFF_GRACE)
        {
            return true;
        }
        let _ = std::fs::remove_file(path);
    }
    false
}

// On launch error this is dropped normally. On successful Windows handoff the plugin exits,
// leaving this old-version marker to protect against a manual relaunch before NSIS finishes.
struct Handoff(std::path::PathBuf);

impl Handoff {
    fn begin(base: &std::path::Path) -> ApiResult<Self> {
        let error = || {
            unavailable(
                "Không chuẩn bị được trạng thái khởi động lại an toàn. Ứng dụng chưa thay đổi.",
            )
        };
        if handoff_pending(base) {
            return Err(error());
        }
        let path = handoff_path(base);
        let marker = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|_| error())?;
        let guard = Self(path);
        let sync = marker.sync_all();
        drop(marker);
        sync.map_err(|_| error())?;
        Ok(guard)
    }
}

impl Drop for Handoff {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[derive(Default)]
pub(crate) struct Installer(tokio::sync::Mutex<()>);

fn unavailable(message: &'static str) -> ApiError {
    ApiError {
        code: "update-unavailable",
        message: message.into(),
    }
}

fn changed() -> ApiError {
    ApiError { code: "update-changed", message: "Phiên bản cập nhật đã thay đổi hoặc chưa được công bố trên kênh cài đặt. Hãy kiểm tra lại.".into() }
}

fn installer_url(version: &str) -> Option<String> {
    Version::parse(version)?;
    Some(format!("{DOWNLOAD_ROOT}{TAG_PREFIX}{version}/{ASSET}"))
}

fn allowed_redirect(url: &Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && url.fragment().is_none()
        && matches!(
            url.host_str(),
            Some("release-assets.githubusercontent.com" | "objects.githubusercontent.com")
        )
}

fn client(timeout: Duration) -> ApiResult<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent(concat!("MedinetTongHop/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(8))
        .timeout(timeout)
        .https_only(true)
        .referer(false)
        .retry(reqwest::retry::never())
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() <= 2 && allowed_redirect(attempt.url()) {
                attempt.follow()
            } else {
                attempt.error("updater redirect rejected")
            }
        }))
        .build()
        .map_err(|_| unavailable("Không chuẩn bị được kết nối cập nhật."))
}

async fn fetch(
    client: &reqwest::Client,
    url: &str,
    limit: usize,
    mut progress: impl FnMut(u64, Option<u64>),
) -> ApiResult<Vec<u8>> {
    let fail = || unavailable("Không tải được bản cập nhật. Hãy kiểm tra kết nối và thử lại.");
    let mut response = client.get(url).send().await.map_err(|_| fail())?;
    let total = response.content_length();
    if !response.status().is_success() || total.is_some_and(|n| n == 0 || n > limit as u64) {
        return Err(fail());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| fail())? {
        if chunk.len() > limit - bytes.len() {
            return Err(fail());
        }
        bytes.extend_from_slice(&chunk);
        progress(bytes.len() as u64, total);
    }
    if bytes.is_empty() || total.is_some_and(|n| n != bytes.len() as u64) {
        return Err(fail());
    }
    Ok(bytes)
}

#[derive(Clone, Serialize)]
struct Progress {
    phase: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    received: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    total: Option<u64>,
}

pub(crate) fn configured(app: &tauri::Config) -> bool {
    if super::private_beta() {
        return false;
    }
    if cfg!(debug_assertions) || !cfg!(all(windows, target_arch = "x86_64")) {
        return false;
    }
    let Some(config) = app.plugins.0.get("updater").and_then(|value| {
        serde_json::from_value::<tauri_plugin_updater::Config>(value.clone()).ok()
    }) else {
        return false;
    };
    if !config.require_signed_version
        || config.allow_downgrades
        || config.dangerous_insecure_transport_protocol
        || config.dangerous_accept_invalid_certs
        || config.dangerous_accept_invalid_hostnames
        || config.pubkey.trim().is_empty()
        || config.endpoints.len() != 1
        || config.endpoints[0].as_str() != FEED
    {
        return false;
    }
    true
}

pub(crate) fn supported(window: &WebviewWindow) -> bool {
    configured(window.config()) && registered_installation(window)
}

#[cfg(windows)]
fn registered_installation(window: &WebviewWindow) -> bool {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};
    use windows_sys::Win32::{
        Foundation::ERROR_SUCCESS,
        System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW},
    };

    fn check(window: &WebviewWindow) -> Option<()> {
        fn wide(s: &str) -> Vec<u16> {
            s.encode_utf16().chain(Some(0)).collect()
        }
        let product = window.config().product_name.as_deref()?;
        if product.is_empty() || product.contains(['\\', '/', '\0']) {
            return None;
        }
        let key = wide(&format!(
            r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{product}"
        ));
        let value = |name: &str| -> Option<OsString> {
            let name = wide(name);
            let mut data = [0u16; 4096];
            let mut size = std::mem::size_of_val(&data) as u32;
            // SAFETY: fixed buffers are valid for their supplied lengths; null terminated key/value names.
            let result = unsafe {
                RegGetValueW(
                    HKEY_CURRENT_USER,
                    key.as_ptr(),
                    name.as_ptr(),
                    RRF_RT_REG_SZ,
                    std::ptr::null_mut(),
                    data.as_mut_ptr().cast(),
                    &mut size,
                )
            };
            if result != ERROR_SUCCESS || size % 2 != 0 {
                return None;
            }
            let end = (size as usize / 2).checked_sub(1)?;
            let value = data.get(..end)?;
            if data.get(end) != Some(&0) || value.contains(&0) {
                return None;
            }
            Some(OsString::from_wide(value))
        };
        matches_installation(
            &std::env::current_exe().ok()?,
            &value("InstallLocation")?,
            &value("DisplayVersion")?,
            &value("MainBinaryName")?,
        )
        .then_some(())
    }
    check(window).is_some()
}

#[cfg(windows)]
fn matches_installation(
    exe: &std::path::Path,
    location: &std::ffi::OsStr,
    version: &std::ffi::OsStr,
    binary: &std::ffi::OsStr,
) -> bool {
    let Some(path) = location.to_str() else {
        return false;
    };
    let path = path
        .strip_prefix('"')
        .and_then(|p| p.strip_suffix('"'))
        .unwrap_or(path);
    let folder = std::path::Path::new(path);
    if version != env!("CARGO_PKG_VERSION")
        || exe.file_name() != Some(binary)
        || !folder.is_absolute()
        || !folder.join("uninstall.exe").is_file()
    {
        return false;
    }
    if let (Ok(registered), Ok(running)) = (folder.join(binary).canonicalize(), exe.canonicalize())
    {
        return registered == running;
    }
    false
}

#[cfg(not(windows))]
fn registered_installation(_: &WebviewWindow) -> bool {
    false
}

impl Installer {
    pub(crate) async fn install(
        &self,
        window: &WebviewWindow,
        jobs: &Arc<Controller>,
        updates: &Updates,
        version: &str,
    ) -> ApiResult<bool> {
        let _exclusive = self.0.try_lock().map_err(|_| ApiError {
            code: "busy",
            message: "Đang xử lý một yêu cầu cập nhật khác.".into(),
        })?;
        if !supported(window) {
            return Err(unavailable(
                "Chỉ có thể cập nhật tự động từ bản cài đặt Windows đã ký.",
            ));
        }
        jobs.require_update_idle()?;
        let exact_url = installer_url(version).ok_or_else(changed)?;
        if !updates.saw_candidate(version).await {
            return Err(changed());
        }
        let feed_client = client(Duration::from_secs(15))?;
        let bytes = fetch(&feed_client, FEED, MAX_MANIFEST, |_, _| {}).await?;
        let manifest: serde_json::Value = serde_json::from_slice(&bytes).map_err(|_| changed())?;
        if manifest["version"].as_str() != Some(version) {
            return Err(changed());
        }
        let updater = window
            .updater_builder()
            .target(TARGET)
            // The Controller reservation drains the only durable writes before install.
            // Don't call Tauri's cleanup hook before ShellExecute: on launch failure the app must remain usable.
            .on_before_exit(|| {})
            .build()
            .map_err(|_| unavailable("Không khởi động được trình cập nhật."))?;
        let update = updater
            .restore_update(manifest)
            .map_err(|_| changed())?
            .ok_or_else(changed)?;
        if update.version != version
            || update.current_version != env!("CARGO_PKG_VERSION")
            || update.target != TARGET
            || update.download_url.as_str() != exact_url
            || update.signature.is_empty()
            || update.signature.len() > 4096
        {
            return Err(changed());
        }
        jobs.require_update_idle()?;
        let download = client(Duration::from_secs(300))?;
        let _ = window.emit(
            PROGRESS_EVENT,
            Progress {
                phase: "downloading",
                received: Some(0),
                total: None,
            },
        );
        let mut last = Instant::now();
        let bytes = fetch(&download, &exact_url, MAX_INSTALLER, |received, total| {
            if last.elapsed() >= Duration::from_millis(400) || total == Some(received) {
                last = Instant::now();
                let _ = window.emit(
                    PROGRESS_EVENT,
                    Progress {
                        phase: "downloading",
                        received: Some(received),
                        total,
                    },
                );
            }
        })
        .await?;
        let (update, bytes) = tauri::async_runtime::spawn_blocking(move || {
            // Only a standalone NSIS .exe is expected, never an archive or MSI.
            if !bytes.starts_with(b"MZ") || update.verify(&bytes).is_err() {
                return Err(unavailable(
                    "Không xác minh được chữ ký của bản cập nhật. Ứng dụng chưa thay đổi.",
                ));
            }
            Ok((update, bytes))
        })
        .await
        .map_err(|_| unavailable("Không xác minh được bản cập nhật."))??;
        if !updates.saw_candidate(version).await || !supported(window) {
            return Err(changed());
        }
        let base = window
            .path()
            .app_local_data_dir()
            .map_err(|_| unavailable("Không tìm được thư mục dữ liệu ứng dụng."))?;
        let reservation = jobs.reserve_install()?;
        let window = window.clone();
        // On Windows successful handoff exits via the plugin. A failure drops both guards.
        tauri::async_runtime::spawn_blocking(move || {
            let _reservation = reservation;
            let _handoff = Handoff::begin(&base)?;
            let _ = window.emit(
                PROGRESS_EVENT,
                Progress {
                    phase: "installing",
                    received: None,
                    total: None,
                },
            );
            update.install(bytes).map(|()| true).map_err(|_| {
                unavailable(
                    "Không chạy được trình cài đặt. Hãy thử lại hoặc mở bản phát hành trên GitHub.",
                )
            })
        })
        .await
        .map_err(|_| unavailable("Không khởi động được trình cài đặt."))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn marker_blocks_only_its_version_and_drops_on_failed_handoff() {
        let base = tempfile::tempdir().unwrap();
        let stale = base.path().join("updater-handoff-previous-version");
        std::fs::write(&stale, []).unwrap();
        assert!(!handoff_pending(base.path()));
        {
            let _pending = Handoff::begin(base.path()).unwrap();
            assert!(handoff_pending(base.path()));
            assert!(Handoff::begin(base.path()).is_err());
        }
        assert!(!handoff_pending(base.path()));
        assert!(stale.is_file());
    }

    #[cfg(windows)]
    #[test]
    fn nsis_marker_matches_only_the_registered_executable_and_version() {
        use std::{
            ffi::{OsStr, OsString},
            fs,
        };
        let base = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let install = base.path().join("medinet-tong-hop.exe");
        let portable = other.path().join("medinet-tong-hop.exe");
        fs::write(&install, []).unwrap();
        fs::write(&portable, []).unwrap();
        let binary = OsStr::new("medinet-tong-hop.exe");
        let version = OsStr::new(env!("CARGO_PKG_VERSION"));
        let mut registered = OsString::from("\"");
        registered.push(base.path());
        registered.push("\"");
        assert!(!matches_installation(
            &install,
            &registered,
            version,
            binary
        ));
        fs::write(base.path().join("uninstall.exe"), []).unwrap();
        assert!(matches_installation(&install, &registered, version, binary));
        assert!(!matches_installation(
            &portable,
            &registered,
            version,
            binary
        ));
        assert!(!matches_installation(
            &install,
            &registered,
            OsStr::new("0.0.0"),
            binary
        ));
        assert!(!matches_installation(
            &install,
            &registered,
            version,
            OsStr::new("medinet-tong-hop")
        ));
    }

    #[test]
    fn artifact_and_cdn_allowlists_are_strict() {
        assert_eq!(
            installer_url("3.4.5").unwrap(),
            format!("{DOWNLOAD_ROOT}tong-hop-v3.4.5/{ASSET}")
        );
        for version in ["v3.4.5", "3.4.5-rc1", "03.4.5", "3.4.5/.."] {
            assert!(installer_url(version).is_none());
        }
        for redirect in [
            "http://release-assets.githubusercontent.com/blob",
            "https://release-assets.githubusercontent.com.evil.invalid/blob",
            "https://user@objects.githubusercontent.com/blob",
            "https://objects.githubusercontent.com:8443/blob",
            "https://objects.githubusercontent.com/blob#x",
            "https://github.com/somewhere",
        ] {
            assert!(
                !allowed_redirect(&Url::parse(redirect).unwrap()),
                "{redirect}"
            );
        }
        assert!(allowed_redirect(
            &Url::parse("https://release-assets.githubusercontent.com/blob?signed=true").unwrap()
        ));
    }
}
