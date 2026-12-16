//! Windows-user-scoped storage for a single opt-in Medinet session.
//!
//! SQLite receives only DPAPI ciphertext. Its rollback journal makes each
//! replacement or deletion atomic, including between concurrent processes.

use crate::medinet::{ApiError, ApiResult, RememberStore, RememberedSession};
use serde::{Deserialize, Serialize};
use std::io::{self, Write};

#[cfg(windows)]
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, types::ValueRef};
use std::path::Path;
#[cfg(windows)]
use std::{fs, sync::Mutex, time::Duration};

#[cfg(windows)]
const FILE_NAME: &str = "remembered-session.sqlite3";
#[cfg(windows)]
const APPLICATION_ID: i32 = 0x4d54_4856; // MTHV
#[cfg(windows)]
const ENTROPY: &[u8] = b"vn.medinet.tonghop:remembered-session:dpapi:v1";
/// Limit on the caller's serialized payload, before encryption.
pub(crate) const MAX_REMEMBER_PAYLOAD: usize = 64 * 1024;
#[cfg(windows)]
const MAX_BLOB: usize = MAX_REMEMBER_PAYLOAD + 64 * 1024;
#[cfg(windows)]
const MAX_DB: u64 = 1024 * 1024;

pub(crate) struct RememberVault {
    #[cfg(windows)]
    connection: Mutex<Connection>,
    #[cfg(not(windows))]
    _unsupported: (),
}

#[cfg(windows)]
impl RememberVault {
    pub(crate) fn open(base: &Path) -> ApiResult<Self> {
        if base.as_os_str().is_empty() {
            return Err(unavailable());
        }
        fs::create_dir_all(base).map_err(|_| unavailable())?;
        let path = base.join(FILE_NAME);
        check_file_size(&path)?;
        check_file_size(&path.with_file_name(format!("{FILE_NAME}-journal")))?;
        let mut conn = Connection::open(path).map_err(|_| unavailable())?;
        conn.busy_timeout(Duration::from_secs(5))
            .map_err(|_| unavailable())?;
        conn.execute_batch(
            "PRAGMA synchronous = FULL;
             PRAGMA trusted_schema = OFF;
             PRAGMA temp_store = MEMORY;
             PRAGMA secure_delete = ON;",
        )
        .map_err(|_| unavailable())?;
        let journal: String = conn
            .query_row("PRAGMA journal_mode = DELETE", [], |row| row.get(0))
            .map_err(|_| unavailable())?;
        if !journal.eq_ignore_ascii_case("delete") {
            return Err(unavailable());
        }
        let page_size: i64 = conn
            .pragma_query_value(None, "page_size", |row| row.get(0))
            .map_err(|_| unavailable())?;
        if !(512..=65_536).contains(&page_size) {
            return Err(unavailable());
        }
        let max_pages = MAX_DB as i64 / page_size;
        let max_pages_actual: i64 = conn
            .query_row(&format!("PRAGMA max_page_count = {max_pages}"), [], |row| {
                row.get(0)
            })
            .map_err(|_| unavailable())?;
        if max_pages_actual != max_pages {
            return Err(unavailable());
        }
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|_| unavailable())?;
        let id: i32 = tx
            .pragma_query_value(None, "application_id", |row| row.get(0))
            .map_err(|_| unavailable())?;
        let version: i32 = tx
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .map_err(|_| unavailable())?;
        match (id, version) {
            (0, 0) => tx
                .execute_batch(&format!(
                    "CREATE TABLE vault (
                       slot INTEGER PRIMARY KEY CHECK (slot = 1),
                       body BLOB NOT NULL CHECK (length(body) BETWEEN 1 AND {MAX_BLOB})
                     ) STRICT;
                     PRAGMA application_id = {APPLICATION_ID};
                     PRAGMA user_version = 1;"
                ))
                .map_err(|_| unavailable())?,
            (APPLICATION_ID, 1) => {}
            _ => return Err(unavailable()),
        }
        tx.commit().map_err(|_| unavailable())?;
        Ok(Self {
            connection: Mutex::new(conn),
        })
    }

    pub(crate) fn load(&self) -> ApiResult<Option<Vec<u8>>> {
        let conn = self.connection.lock().map_err(|_| unavailable())?;
        // length(BLOB) lets SQLite inspect the length before fetching the full
        // value. CASE avoids loading oversized or ill-typed payloads into Rust.
        let ciphertext = conn
            .query_row(
                "SELECT CASE WHEN typeof(body) = 'blob' AND length(body) BETWEEN 1 AND ?1
                             THEN body END FROM vault WHERE slot = 1",
                [MAX_BLOB as i64],
                |row| match row.get_ref(0)? {
                    ValueRef::Blob(bytes) if !bytes.is_empty() && bytes.len() <= MAX_BLOB => {
                        Ok(bytes.to_vec())
                    }
                    _ => Err(rusqlite::Error::InvalidQuery),
                },
            )
            .optional()
            .map_err(|_| unavailable())?;
        drop(conn);
        ciphertext.map(|bytes| crypt(&bytes, false)).transpose()
    }

    pub(crate) fn save(&self, plaintext: &[u8]) -> ApiResult<()> {
        if plaintext.is_empty() || plaintext.len() > MAX_REMEMBER_PAYLOAD {
            return Err(unavailable());
        }
        let ciphertext = crypt(plaintext, true)?;
        let conn = self.connection.lock().map_err(|_| unavailable())?;
        conn.execute(
            "INSERT INTO vault(slot, body) VALUES (1, ?1)
             ON CONFLICT(slot) DO UPDATE SET body = excluded.body",
            [ciphertext.as_slice()],
        )
        .map_err(|_| unavailable())?;
        Ok(())
    }

    pub(crate) fn clear(&self) -> ApiResult<()> {
        let conn = self.connection.lock().map_err(|_| unavailable())?;
        conn.execute("DELETE FROM vault WHERE slot = 1", [])
            .map_err(|_| unavailable())?;
        Ok(())
    }
}

#[cfg(not(windows))]
impl RememberVault {
    pub(crate) fn open(_: &Path) -> ApiResult<Self> {
        // No fallback to a plaintext store on other platforms.
        Err(unavailable())
    }
    pub(crate) fn load(&self) -> ApiResult<Option<Vec<u8>>> {
        Err(unavailable())
    }
    pub(crate) fn save(&self, _: &[u8]) -> ApiResult<()> {
        Err(unavailable())
    }
    pub(crate) fn clear(&self) -> ApiResult<()> {
        Err(unavailable())
    }
}

#[derive(Serialize)]
struct BorrowedSession<'a> {
    version: u8,
    account: &'a str,
    device_id: &'a str,
    refresh_token: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    password: Option<&'a str>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DiskSession {
    version: u8,
    account: String,
    device_id: String,
    refresh_token: String,
    #[serde(default)]
    password: Option<String>,
}

struct Plaintext(Vec<u8>);

impl Drop for Plaintext {
    fn drop(&mut self) {
        for byte in &mut self.0 {
            // SAFETY: Each reference points at an initialized writable byte.
            // Volatile writes keep the best-effort memory wipe on drop.
            unsafe { std::ptr::write_volatile(byte, 0) };
        }
    }
}

impl Write for Plaintext {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > MAX_REMEMBER_PAYLOAD - self.0.len() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl RememberStore for RememberVault {
    fn load(&self) -> ApiResult<Option<RememberedSession>> {
        let Some(bytes) = RememberVault::load(self)? else {
            return Ok(None);
        };
        let bytes = Plaintext(bytes);
        let session: DiskSession = serde_json::from_slice(&bytes.0).map_err(|_| unavailable())?;
        if !matches!(session.version, 1 | 2) || (session.version == 1 && session.password.is_some())
        {
            // No fallback to an unrecognized payload.
            return Err(unavailable());
        }
        RememberedSession::with_password(
            session.account,
            session.device_id,
            session.refresh_token,
            session.password,
        )
        .map(Some)
        .map_err(|_| unavailable())
    }

    fn save(&self, session: &RememberedSession) -> ApiResult<()> {
        // Reserve once so encoded secret bytes are never left behind following a
        // Vec reallocation. Drop wipes written bytes, including on serde failure.
        let mut bytes = Plaintext(Vec::with_capacity(MAX_REMEMBER_PAYLOAD));
        let disk = BorrowedSession {
            version: if session.password().is_some() { 2 } else { 1 },
            account: session.account(),
            device_id: session.device_id(),
            refresh_token: session.refresh_token(),
            password: session.password(),
        };
        serde_json::to_writer(&mut bytes, &disk).map_err(|_| unavailable())?;
        RememberVault::save(self, &bytes.0)
    }

    fn clear(&self) -> ApiResult<()> {
        RememberVault::clear(self)
    }
}

fn unavailable() -> ApiError {
    ApiError {
        code: "storage",
        message: "Không thể truy cập kho phiên đăng nhập mã hóa trên Windows.".into(),
    }
}

#[cfg(windows)]
fn check_file_size(path: &Path) -> ApiResult<()> {
    match fs::metadata(path) {
        Ok(meta) if meta.is_file() && meta.len() <= MAX_DB => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        _ => Err(unavailable()),
    }
}

#[cfg(windows)]
fn crypt(data: &[u8], encrypt: bool) -> ApiResult<Vec<u8>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
        },
    };

    struct Output {
        blob: CRYPT_INTEGER_BLOB,
        wipe: bool,
    }
    impl Drop for Output {
        fn drop(&mut self) {
            if self.blob.pbData.is_null() {
                return;
            }
            // SAFETY: On successful decoding, blob describes DPAPI's writable
            // allocation. DPAPI uses LocalAlloc, so LocalFree owns cleanup even
            // when a result is too large for the caller. The returned Vec, when
            // present, has already copied the bytes before this drop.
            unsafe {
                if self.wipe {
                    for offset in 0..self.blob.cbData as usize {
                        self.blob.pbData.add(offset).write_volatile(0);
                    }
                }
                let _ = LocalFree(self.blob.pbData.cast());
            }
        }
    }

    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(data.len()).map_err(|_| unavailable())?,
        pbData: data.as_ptr().cast_mut(),
    };
    let entropy = CRYPT_INTEGER_BLOB {
        cbData: ENTROPY.len() as u32,
        pbData: ENTROPY.as_ptr().cast_mut(),
    };
    let mut output = Output {
        blob: CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: null_mut(),
        },
        wipe: false,
    };
    // The synchronous calls only read input/entropy. No LOCAL_MACHINE flag:
    // protection is scoped to the current Windows user, with no UI prompt.
    let ok = unsafe {
        if encrypt {
            CryptProtectData(
                &input,
                null(),
                &entropy,
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output.blob,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                &entropy,
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output.blob,
            )
        }
    };
    output.wipe = ok != 0 && !encrypt;
    let len = output.blob.cbData as usize;
    let limit = if encrypt {
        MAX_BLOB
    } else {
        MAX_REMEMBER_PAYLOAD
    };
    if ok == 0 || len == 0 || len > limit || output.blob.pbData.is_null() {
        return Err(unavailable());
    }
    // SAFETY: DPAPI provided len initialized readable bytes on success.
    Ok(unsafe { std::slice::from_raw_parts(output.blob.pbData, len) }.to_vec())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    const FIRST: &[u8] = b"synthetic first remembered-session payload 12345";
    const SECOND: &[u8] = b"synthetic rotated remembered-session payload 67890";

    fn assert_no_plaintext(base: &Path) {
        assert!(base.join(FILE_NAME).exists());
        for entry in fs::read_dir(base).unwrap() {
            let entry = entry.unwrap();
            let bytes = fs::read(entry.path()).unwrap();
            for marker in [FIRST, SECOND] {
                assert!(!bytes.windows(marker.len()).any(|part| part == marker));
            }
        }
    }

    #[test]
    fn roundtrip_reopen_replace_and_clear_without_plaintext_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let vault = RememberVault::open(dir.path()).unwrap();
        assert_eq!(vault.load().unwrap(), None);
        vault.save(FIRST).unwrap();
        assert_eq!(vault.load().unwrap().as_deref(), Some(FIRST));
        assert_no_plaintext(dir.path());
        drop(vault);

        let vault = RememberVault::open(dir.path()).unwrap();
        assert_eq!(vault.load().unwrap().as_deref(), Some(FIRST));
        vault.save(SECOND).unwrap();
        assert_eq!(vault.load().unwrap().as_deref(), Some(SECOND));
        let count: i32 = vault
            .connection
            .lock()
            .unwrap()
            .query_row("SELECT count(*) FROM vault", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 1);
        assert_no_plaintext(dir.path());
        drop(vault);

        let vault = RememberVault::open(dir.path()).unwrap();
        assert_eq!(vault.load().unwrap().as_deref(), Some(SECOND));
        vault.clear().unwrap();
        vault.clear().unwrap();
        drop(vault);
        let vault = RememberVault::open(dir.path()).unwrap();
        assert_eq!(vault.load().unwrap(), None);
        assert_no_plaintext(dir.path());
    }

    #[test]
    fn typed_session_is_round_tripped_and_not_stored_in_plaintext() {
        const TOKEN: &str = "fixture-refresh-token-do-not-store-plain";
        let dir = tempfile::tempdir().unwrap();
        let vault = RememberVault::open(dir.path()).unwrap();
        let session =
            RememberedSession::new("tester".into(), "fixture-device".into(), TOKEN.into())
                .ok()
                .expect("synthetic session passes validation");
        RememberStore::save(&vault, &session).unwrap();
        drop(vault);
        let vault = RememberVault::open(dir.path()).unwrap();
        let decoded = RememberStore::load(&vault).unwrap().unwrap();
        assert_eq!(decoded.account(), "tester");
        assert_eq!(decoded.device_id(), "fixture-device");
        assert_eq!(decoded.refresh_token(), TOKEN);
        let bytes = fs::read(dir.path().join(FILE_NAME)).unwrap();
        assert!(
            !bytes
                .windows(TOKEN.len())
                .any(|part| part == TOKEN.as_bytes())
        );
        RememberStore::clear(&vault).unwrap();
        assert!(RememberStore::load(&vault).unwrap().is_none());
    }

    #[test]
    fn opted_in_password_is_dpapi_encrypted_and_cleared() {
        const PASS: &str = "synthetic-password-only-fixture";
        let dir = tempfile::tempdir().unwrap();
        let vault = RememberVault::open(dir.path()).unwrap();
        let saved = RememberedSession::with_password(
            "tester".into(),
            "fixture-device".into(),
            "".into(),
            Some(PASS.into()),
        )
        .unwrap();
        RememberStore::save(&vault, &saved).unwrap();
        drop(vault);
        let bytes = fs::read(dir.path().join(FILE_NAME)).unwrap();
        assert!(
            !bytes
                .windows(PASS.len())
                .any(|part| part == PASS.as_bytes())
        );
        let vault = RememberVault::open(dir.path()).unwrap();
        assert!(
            RememberStore::load(&vault)
                .unwrap()
                .unwrap()
                .password()
                .is_some_and(|value| value == PASS)
        );
        RememberStore::clear(&vault).unwrap();
        assert!(RememberStore::load(&vault).unwrap().is_none());
    }

    #[test]
    fn rejects_bad_payload_without_destroying_previous_entry_and_detects_tampering() {
        let dir = tempfile::tempdir().unwrap();
        let vault = RememberVault::open(dir.path()).unwrap();
        vault.save(FIRST).unwrap();
        assert!(vault.save(&[]).is_err());
        assert!(vault.save(&vec![0; MAX_REMEMBER_PAYLOAD + 1]).is_err());
        assert_eq!(vault.load().unwrap().as_deref(), Some(FIRST));
        let conn = vault.connection.lock().unwrap();
        conn.execute("UPDATE vault SET body = x'010203' WHERE slot = 1", [])
            .unwrap();
        drop(conn);
        assert_eq!(vault.load().unwrap_err().code, "storage");
        vault.clear().unwrap();
        assert_eq!(vault.load().unwrap(), None);
    }
}
