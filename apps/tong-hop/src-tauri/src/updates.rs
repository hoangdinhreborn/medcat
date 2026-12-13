//! Anonymous update discovery. The production installer path is separate from Medinet auth.
#[cfg(feature = "desktop")]
pub(crate) mod install;
use crate::medinet::{ApiError, ApiResult};
use serde::{Deserialize, Serialize};
use std::{
    path::PathBuf,
    process::Command,
    time::{Duration, Instant},
};
use tokio::sync::Mutex;

const RELEASES_API: &str =
    "https://api.github.com/repos/hoangdinhreborn/medinet-desktop/releases?per_page=30";
const RELEASES_PAGE: &str = "https://github.com/hoangdinhreborn/medinet-desktop/releases/tag/";
const TAG_PREFIX: &str = "tong-hop-v";
const ASSET: &str = "Medinet-Tong-Hop-Windows-x64.exe";
const HTTP_LIMIT: usize = 512 * 1024;
const NOTES_LIMIT: usize = 4000;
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

fn private_beta() -> bool {
    option_env!("MEDINET_PRIVATE_BETA") == Some("1")
}

#[derive(Clone, Debug, Serialize)]
struct Update {
    version: String,
    notes: String,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    body: Option<String>,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    state: String,
    size: u64,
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

fn pick(current: &Version, releases: Vec<Release>) -> Option<Update> {
    releases
        .into_iter()
        .filter_map(|release| {
            if release.draft
                || release.prerelease
                || !release
                    .assets
                    .iter()
                    .any(|asset| asset.name == ASSET && asset.state == "uploaded" && asset.size > 0)
            {
                return None;
            }
            let value = release.tag_name.strip_prefix(TAG_PREFIX)?;
            let version = Version::parse(value)?;
            (&version > current).then_some((version, value.to_owned(), release.body))
        })
        .max_by(|left, right| left.0.cmp(&right.0))
        .map(|(_, version, body)| Update {
            version,
            notes: notes(body),
        })
}

fn unavailable() -> ApiError {
    ApiError {
        code: "update-unavailable",
        message: "Chưa kiểm tra được bản cập nhật. Vui lòng thử lại sau.".into(),
    }
}

fn link(version: &str) -> Option<String> {
    Version::parse(version)?;
    Some(format!("{RELEASES_PAGE}{TAG_PREFIX}{version}"))
}

async fn fetch(client: &reqwest::Client) -> ApiResult<Vec<Release>> {
    let mut response = client
        .get(RELEASES_API)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .send()
        .await
        .map_err(|_| unavailable())?;
    if !response.status().is_success()
        || response
            .content_length()
            .is_some_and(|n| n > HTTP_LIMIT as u64)
    {
        return Err(unavailable());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| unavailable())? {
        if chunk.len() > HTTP_LIMIT - bytes.len() {
            return Err(unavailable());
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| unavailable())
}

#[derive(Default)]
struct Cached {
    last: Option<(Instant, ApiResult<UpdateStatus>)>,
    last_candidate: Option<Update>,
}

pub(crate) struct Updates {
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
    pub(crate) fn new() -> Self {
        let client = reqwest::Client::builder()
            .user_agent(concat!("MedinetTongHop/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(4))
            .timeout(Duration::from_secs(8))
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .referer(false)
            .build()
            .ok();
        Self {
            client,
            cache: Mutex::new(Cached::default()),
        }
    }

    pub(crate) async fn check(&self) -> ApiResult<UpdateStatus> {
        if private_beta() {
            return Ok(UpdateStatus {
                current_version: env!("CARGO_PKG_VERSION"),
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
        let current_version = env!("CARGO_PKG_VERSION");
        let version = Version::parse(current_version).ok_or_else(unavailable)?;
        let client = self.client.as_ref().ok_or_else(unavailable)?;
        let result = fetch(client).await.map(|releases| UpdateStatus {
            current_version,
            update: pick(&version, releases),
            installable: false,
            manual_only: false,
        });
        if let Ok(status) = &result {
            cache.last_candidate = status.update.clone();
        }
        cache.last = Some((Instant::now(), result.clone()));
        result
    }

    #[cfg(feature = "desktop")]
    async fn saw_candidate(&self, version: &str) -> bool {
        Version::parse(version).is_some()
            && self
                .cache
                .lock()
                .await
                .last_candidate
                .as_ref()
                .is_some_and(|candidate| candidate.version == version)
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
        if private_beta() {
            return Err(unavailable());
        }
        let url = link(version).ok_or_else(|| ApiError::new("invalid-input"))?;
        let cache = self.cache.lock().await;
        if !cache
            .last_candidate
            .as_ref()
            .is_some_and(|update| update.version == version)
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
    // Both callers use a fixed URL or a validated release tag, never a renderer-supplied URL.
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
    use serde_json::json;

    fn release(
        tag: &str,
        draft: bool,
        prerelease: bool,
        name: &str,
        state: &str,
        size: u64,
    ) -> serde_json::Value {
        json!({"tag_name":tag, "draft":draft, "prerelease":prerelease,
            "body":"Tiếng Việt\r\n- Điểm mới\u{202e}\u{0000}", "assets":[{"name":name,"state":state,"size":size}]})
    }

    #[test]
    fn selects_highest_complete_newer_stable_manager_release() {
        let fixtures = json!([
            release("tong-hop-v3.3.0", false, false, ASSET, "uploaded", 10),
            release("tong-hop-v3.10.2", false, false, ASSET, "uploaded", 10),
            release("tong-hop-v3.10.1", false, false, ASSET, "uploaded", 10),
            release("tong-hop-v99.0.0", true, false, ASSET, "uploaded", 10),
            release("tong-hop-v98.0.0", false, true, ASSET, "uploaded", 10),
            release(
                "tong-hop-v97.0.0-alpha",
                false,
                false,
                ASSET,
                "uploaded",
                10
            ),
            release("tong-hop-v96.0.0", false, false, ASSET, "new", 10),
            release("tong-hop-v95.0.0", false, false, ASSET, "uploaded", 0),
            release(
                "tong-hop-v94.0.0",
                false,
                false,
                "medinet.exe",
                "uploaded",
                10
            ),
            release("dien-nhanh-v99.0.0", false, false, ASSET, "uploaded", 10)
        ]);
        let current = Version::parse("3.9.0").unwrap();
        let result = pick(&current, serde_json::from_value(fixtures.clone()).unwrap()).unwrap();
        assert_eq!(result.version, "3.10.2");
        assert_eq!(result.notes, "Tiếng Việt\n- Điểm mới");
        let current = Version::parse("3.10.2").unwrap();
        assert!(pick(&current, serde_json::from_value(fixtures).unwrap()).is_none());
    }

    #[test]
    fn validates_plain_notes_and_fixed_destination() {
        assert_eq!(
            link("3.11.0").unwrap(),
            format!("{RELEASES_PAGE}tong-hop-v3.11.0")
        );
        for invalid in [
            "3.01.0",
            "https://example.invalid",
            "3.1.0/?next=x",
            "3.1.0-rc",
            "3.1.0&calc",
            "3.1.0.1",
            "3.1.-1",
        ] {
            assert!(link(invalid).is_none());
        }
        let text = notes(Some("ệ".repeat(NOTES_LIMIT + 5)));
        assert_eq!(text.chars().count(), NOTES_LIMIT + 1);
        assert!(text.ends_with('…'));
    }

    #[tokio::test]
    async fn manual_beta_does_not_require_a_network_client() {
        let updates = Updates {
            client: None,
            cache: Mutex::new(Cached::default()),
        };
        let result = updates.check().await;
        if private_beta() {
            let status = result.unwrap();
            assert!(status.manual_only && !status.installable && status.update.is_none());
            assert_eq!(serde_json::to_value(status).unwrap()["manualOnly"], true);
            assert!(updates.open("99.0.0").await.is_err());
        } else {
            assert!(result.is_err());
        }
    }

    #[tokio::test]
    async fn reuses_fresh_update_status_and_errors_without_network() {
        if private_beta() {
            return;
        }
        let updates = Updates {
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
        let result = updates.check().await.unwrap();
        assert_eq!(
            serde_json::to_value(result).unwrap(),
            json!({
                "currentVersion": "3.0.0", "update": {"version": "3.1.0", "notes": "Mới"}, "installable": false
            })
        );
        updates.cache.lock().await.last = Some((Instant::now(), Err(unavailable())));
        assert_eq!(
            updates.check().await.unwrap_err().code,
            "update-unavailable"
        );
    }

    #[tokio::test]
    async fn rejects_uncached_version_without_opening_browser() {
        let updates = Updates::new();
        assert_eq!(
            updates.open("3.9.0").await.unwrap_err().code,
            if private_beta() {
                "update-unavailable"
            } else {
                "invalid-input"
            }
        );
    }
}
