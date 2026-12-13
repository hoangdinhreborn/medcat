//! Anonymous update discovery on the fixed MedCat channel, separate from Medinet auth.
#[cfg(feature = "desktop")]
pub(crate) mod install;
use crate::medinet::{ApiError, ApiResult};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use std::{
    path::PathBuf,
    process::Command,
    time::{Duration, Instant},
};
use tokio::sync::Mutex;

pub(crate) const FEED: &str = "https://medcat.maintaindev.id.vn/updates/latest.json";
const DOWNLOAD_ROOT: &str = "https://medcat.maintaindev.id.vn/updates/releases/";
const ASSET: &str = "MedCat-Windows-x64.exe";
const MAX_MANIFEST: usize = 32 * 1024;
const NOTES_LIMIT: usize = 4000;
const MAX_SIGNATURE: usize = 4096;
const CACHE_OK: Duration = Duration::from_secs(300);
const CACHE_FAILURE: Duration = Duration::from_secs(30);

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UpdateStatus {
    current_version: &'static str,
    update: Option<Update>,
    installable: bool,
    #[serde(skip_serializing_if = "is_false")]
    manual_only: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

#[cfg(feature = "desktop")]
fn enabled_release() -> bool {
    option_env!("MEDCAT_ENABLE_UPDATER") == Some("1")
}

#[derive(Clone, Debug, Serialize)]
struct Update {
    version: String,
    notes: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: String,
    notes: Option<String>,
    pub_date: Option<String>,
    platforms: Platforms,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Platforms {
    #[serde(rename = "windows-x86_64")]
    windows: Package,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Package {
    url: String,
    signature: String,
}

// A manifest is not itself signed. Preserve the exact URL and signature shown by
// the feed so the fresh check cannot substitute another artifact under the same
// version. Tauri verifies both the package and its signed version at install.
#[derive(Clone, PartialEq, Eq)]
struct Proof {
    version: String,
    url: String,
    signature: String,
}

struct Release {
    proof: Proof,
    notes: String,
}

impl Release {
    fn parse(raw: &[u8]) -> Option<Self> {
        if raw.is_empty() || raw.len() > MAX_MANIFEST {
            return None;
        }
        let manifest: Manifest = serde_json::from_slice(raw).ok()?;
        let package = manifest.platforms.windows;
        if installer_url(&manifest.version)?.as_str() != package.url
            || !signature_shape(&package.signature, &manifest.version)
            || manifest.pub_date.as_ref().is_some_and(|date| {
                date.len() > 64 || chrono::DateTime::parse_from_rfc3339(date).is_err()
            })
        {
            return None;
        }
        Some(Self {
            proof: Proof {
                version: manifest.version,
                url: package.url,
                signature: package.signature,
            },
            notes: notes(manifest.notes),
        })
    }

    #[cfg(feature = "desktop")]
    fn tauri_manifest(&self) -> serde_json::Value {
        // The plugin sees only the validated, unambiguous platform proof. Notes
        // and publication dates are display metadata, not install authority.
        serde_json::json!({
            "version": self.proof.version,
            "platforms": {"windows-x86_64": {
                "url": self.proof.url, "signature": self.proof.signature,
            }},
        })
    }

    fn is_newer(&self, current: &Version) -> bool {
        Version::parse(&self.proof.version).is_some_and(|version| &version > current)
    }
}

fn signature_shape(signature: &str, version: &str) -> bool {
    if signature.is_empty() || signature.len() > MAX_SIGNATURE {
        return false;
    }
    let Ok(bytes) = STANDARD.decode(signature) else {
        return false;
    };
    let Ok(text) = std::str::from_utf8(&bytes) else {
        return false;
    };
    let mut lines = text.lines();
    let (Some(comment), Some(fragment), Some(trusted), Some(global), None) = (
        lines.next(),
        lines.next(),
        lines.next(),
        lines.next(),
        lines.next(),
    ) else {
        return false;
    };
    if !comment.starts_with("untrusted comment: ")
        || !STANDARD.decode(fragment).is_ok_and(|s| s.len() == 74)
        || !STANDARD.decode(global).is_ok_and(|s| s.len() == 64)
    {
        return false;
    }
    // This is a structural check, not proof; update.verify authenticates the
    // trusted comment together with the actual package signature after download.
    let Some(trusted) = trusted.strip_prefix("trusted comment: ") else {
        return false;
    };
    let mut versions = trusted
        .split('\t')
        .filter_map(|part| part.strip_prefix("version:"));
    versions.next() == Some(version) && versions.next().is_none()
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Version(u32, u32, u32);

impl Version {
    fn parse(value: &str) -> Option<Self> {
        fn part(input: &str) -> Option<u32> {
            if input.is_empty()
                || input.len() > 10
                || !input.bytes().all(|b| b.is_ascii_digit())
                || (input.len() > 1 && input.starts_with('0'))
            {
                return None;
            }
            input.parse().ok()
        }
        let mut parts = value.split('.');
        let version = Self(
            part(parts.next()?)?,
            part(parts.next()?)?,
            part(parts.next()?)?,
        );
        parts.next().is_none().then_some(version)
    }
}

fn notes(body: Option<String>) -> String {
    let mut text: String = body.unwrap_or_default().chars()
        .filter(|&c| matches!(c, '\n' | '\t') || (!c.is_control() && !matches!(c,
            '\u{061c}' | '\u{200e}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')))
        .take(NOTES_LIMIT + 1)
        .collect();
    if let Some((limit, _)) = text.char_indices().nth(NOTES_LIMIT) {
        text.truncate(limit);
        text.push('…');
    }
    text.trim().to_owned()
}

fn unavailable() -> ApiError {
    ApiError {
        code: "update-unavailable",
        message: "Chưa kiểm tra được bản cập nhật. Vui lòng thử lại sau.".into(),
    }
}

fn installer_url(version: &str) -> Option<String> {
    Version::parse(version)?;
    Some(format!("{DOWNLOAD_ROOT}{version}/{ASSET}"))
}

pub(crate) fn client(timeout: Duration) -> Option<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent(concat!("MedCat/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(8))
        .timeout(timeout)
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .referer(false)
        .no_gzip()
        .build()
        .ok()
}

async fn fetch(client: &reqwest::Client) -> ApiResult<Release> {
    let mut response = client
        .get(FEED)
        .header(reqwest::header::ACCEPT, "application/json")
        .header(reqwest::header::CACHE_CONTROL, "no-cache")
        .send()
        .await
        .map_err(|_| unavailable())?;
    let total = response.content_length();
    let json = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|header| header.to_str().ok())
        .and_then(|header| header.split(';').next())
        .is_some_and(|mime| mime.trim().eq_ignore_ascii_case("application/json"));
    if response.status() != reqwest::StatusCode::OK
        || !json
        || total.is_some_and(|n| n == 0 || n > MAX_MANIFEST as u64)
    {
        return Err(unavailable());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| unavailable())? {
        if chunk.len() > MAX_MANIFEST - bytes.len() {
            return Err(unavailable());
        }
        bytes.extend_from_slice(&chunk);
    }
    if total.is_some_and(|n| n != bytes.len() as u64) {
        return Err(unavailable());
    }
    Release::parse(&bytes).ok_or_else(unavailable)
}

#[derive(Default)]
struct Cached {
    last: Option<(Instant, ApiResult<UpdateStatus>)>,
    last_candidate: Option<Proof>,
}

pub(crate) struct Updates {
    enabled: bool,
    client: Option<reqwest::Client>,
    cache: Mutex<Cached>,
}

impl UpdateStatus {
    #[cfg(feature = "desktop")]
    pub(crate) fn with_installer(mut self, supported: bool) -> Self {
        self.installable = supported && self.update.is_some();
        self
    }
}

impl Updates {
    pub(crate) fn new(enabled: bool) -> Self {
        Self {
            enabled,
            client: if enabled {
                client(Duration::from_secs(15))
            } else {
                None
            },
            cache: Mutex::new(Cached::default()),
        }
    }

    pub(crate) async fn check(&self) -> ApiResult<UpdateStatus> {
        let current_version = env!("CARGO_PKG_VERSION");
        if !self.enabled {
            return Ok(UpdateStatus {
                current_version,
                update: None,
                installable: false,
                manual_only: true,
            });
        }
        let mut cache = self.cache.lock().await;
        if let Some((at, result)) = &cache.last
            && at.elapsed()
                < if result.is_ok() {
                    CACHE_OK
                } else {
                    CACHE_FAILURE
                }
        {
            return result.clone();
        }
        let current = Version::parse(current_version).ok_or_else(unavailable)?;
        let client = self.client.as_ref().ok_or_else(unavailable)?;
        let result = fetch(client).await.map(|release| {
            let update = release.is_newer(&current).then_some(release);
            cache.last_candidate = update.as_ref().map(|release| release.proof.clone());
            UpdateStatus {
                current_version,
                update: update.map(|release| Update {
                    version: release.proof.version,
                    notes: release.notes,
                }),
                installable: false,
                manual_only: false,
            }
        });
        // An unavailable/rejected feed is not a fresh endorsement of a stale installer.
        if result.is_err() {
            cache.last_candidate = None;
        }
        cache.last = Some((Instant::now(), result.clone()));
        result
    }

    #[cfg(feature = "desktop")]
    async fn fresh_candidate(&self, version: &str) -> ApiResult<Release> {
        let invalid = install::changed;
        let expected = self
            .cache
            .lock()
            .await
            .last_candidate
            .clone()
            .filter(|proof| proof.version == version)
            .ok_or_else(invalid)?;
        let current = Version::parse(env!("CARGO_PKG_VERSION")).ok_or_else(invalid)?;
        let client = self.client.as_ref().ok_or_else(unavailable)?;
        let release = fetch(client).await?;
        if release.proof != expected || !release.is_newer(&current) {
            return Err(invalid());
        }
        Ok(release)
    }

    #[cfg(feature = "desktop")]
    async fn still_candidate(&self, proof: &Proof) -> bool {
        self.cache.lock().await.last_candidate.as_ref() == Some(proof)
    }

    #[cfg(feature = "desktop")]
    pub(crate) async fn invalidate_candidate(&self, version: &str) {
        let mut cache = self.cache.lock().await;
        if cache
            .last_candidate
            .as_ref()
            .is_some_and(|candidate| candidate.version == version)
        {
            *cache = Cached::default();
        }
    }

    pub(crate) async fn open(&self, version: &str) -> ApiResult<()> {
        if !self.enabled {
            return Err(unavailable());
        }
        let url = installer_url(version).ok_or_else(|| ApiError::new("invalid-input"))?;
        let cache = self.cache.lock().await;
        if !cache
            .last_candidate
            .as_ref()
            .is_some_and(|proof| proof.version == version && proof.url == url)
        {
            return Err(ApiError::new("invalid-input"));
        }
        open_in_browser(&url)
    }
}

#[cfg(feature = "desktop")]
pub(crate) fn open_author() -> ApiResult<()> {
    open_in_browser("https://github.com/hoangdinhreborn")
}

fn open_in_browser(url: &str) -> ApiResult<()> {
    // Both callers use a fixed origin and validated paths, never a renderer-supplied URL.
    let root = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .ok_or_else(open_failed)?;
    Command::new(root.join("explorer.exe"))
        .arg(url)
        .spawn()
        .map_err(|_| open_failed())?;
    Ok(())
}

fn open_failed() -> ApiError {
    ApiError {
        code: "update-open-failed",
        message: "Không mở được trang phát hành trong trình duyệt.".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn signature(version: &str) -> String {
        STANDARD.encode(format!("untrusted comment: signature from tauri secret key\n{}\ntrusted comment: timestamp:123\tfile:{ASSET}\tversion:{version}\n{}\n", STANDARD.encode([0;74]),STANDARD.encode([0;64])))
    }

    fn manifest(version: &str) -> Value {
        json!({"version":version,"notes":"Tiếng Việt\r\n- Điểm mới\u{202e}\u{0000}","pub_date":"2026-12-13T00:00:00Z","platforms":{
            "windows-x86_64":{"url":format!("{DOWNLOAD_ROOT}{version}/{ASSET}"),"signature":signature(version)}
        }})
    }

    fn parse(value: &Value) -> Option<Release> {
        Release::parse(&serde_json::to_vec(value).unwrap())
    }

    #[test]
    fn manifest_requires_canonical_version_url_target_and_shape() {
        let release = parse(&manifest("3.10.2")).unwrap();
        assert!(release.is_newer(&Version::parse("3.9.0").unwrap()));
        assert!(!release.is_newer(&Version::parse("3.10.2").unwrap()));
        assert!(!release.is_newer(&Version::parse("3.11.0").unwrap()));
        assert_eq!(release.notes, "Tiếng Việt\n- Điểm mới");
        for version in [
            "3.01.0", "v3.1.0", "3.1.0/..", "3.1.0-rc", "3.1.0.1", "3.1.-1",
        ] {
            assert!(parse(&manifest(version)).is_none());
        }
        let mut release = manifest("3.10.2");
        release["platforms"]["windows-x86_64"]["url"] = json!(
            "https://medcat.maintaindev.id.vn/updates/releases/3.10.2/MedCat-Windows-x64.exe?download=1"
        );
        assert!(parse(&release).is_none());
        let mut release = manifest("3.10.2");
        release["url"] = json!("https://example.invalid");
        assert!(parse(&release).is_none());
        let mut release = manifest("3.10.2");
        release["platforms"]["linux-x86_64"] = json!({});
        assert!(parse(&release).is_none());
        let mut release = manifest("3.10.2");
        release["pub_date"] = json!("not a date");
        assert!(parse(&release).is_none());
        let mut release = manifest("3.10.2");
        release["platforms"]["windows-x86_64"]["signature"] = json!(signature("3.10.1"));
        assert!(parse(&release).is_none());
        let raw = serde_json::to_string(&manifest("3.10.2"))
            .unwrap()
            .replace("\"version\":", "\"version\":\"3.10.2\",\"version\":");
        assert!(Release::parse(raw.as_bytes()).is_none());
        assert!(Release::parse(&vec![b' '; MAX_MANIFEST + 1]).is_none());
    }

    #[test]
    fn verifies_manifest_proof_identity_without_exposing_it_to_ui() {
        let mut value = manifest("3.10.2");
        let first = parse(&value).unwrap();
        value["notes"] = json!("Other notes");
        assert!(first.proof == parse(&value).unwrap().proof);
        let mut bytes = STANDARD.decode(signature("3.10.2")).unwrap();
        let pos = bytes.iter().position(|b| *b == b'\n').unwrap() + 1;
        bytes[pos] = b'B';
        value["platforms"]["windows-x86_64"]["signature"] = json!(STANDARD.encode(bytes));
        assert!(first.proof != parse(&value).unwrap().proof);
        let text = notes(Some("ệ".repeat(NOTES_LIMIT + 5)));
        assert_eq!(text.chars().count(), NOTES_LIMIT + 1);
        assert!(text.ends_with('…'));
    }

    #[tokio::test]
    async fn disabled_build_returns_manual_status_without_network() {
        let updates = Updates::new(false);
        assert!(updates.client.is_none());
        let status = updates.check().await.unwrap();
        assert!(status.manual_only && !status.installable && status.update.is_none());
        assert_eq!(serde_json::to_value(status).unwrap()["manualOnly"], true);
        assert!(updates.open("99.0.0").await.is_err());
    }

    #[tokio::test]
    async fn reuses_fresh_update_status_and_errors_without_network() {
        let updates = Updates {
            enabled: true,
            client: None,
            cache: Mutex::new(Cached {
                last: Some((
                    Instant::now(),
                    Ok(UpdateStatus {
                        current_version: "3.0.0",
                        installable: false,
                        manual_only: false,
                        update: Some(Update {
                            version: "3.1.0".into(),
                            notes: "Mới".into(),
                        }),
                    }),
                )),
                last_candidate: None,
            }),
        };
        let value = serde_json::to_value(updates.check().await.unwrap()).unwrap();
        assert_eq!(
            value,
            json!({"currentVersion":"3.0.0","update":{"version":"3.1.0","notes":"Mới"},"installable":false})
        );
        updates.cache.lock().await.last = Some((Instant::now(), Err(unavailable())));
        assert_eq!(
            updates.check().await.unwrap_err().code,
            "update-unavailable"
        );
        assert_eq!(
            updates.open("3.9.0").await.unwrap_err().code,
            "invalid-input"
        );
    }
}
