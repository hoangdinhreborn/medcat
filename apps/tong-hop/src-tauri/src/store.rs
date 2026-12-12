//! Durable per-account workbook and run storage. Only DPAPI ciphertext is bound to
//! SQLite for workbook bytes, run headers and clinical rows.

use std::{
    fs,
    path::Path,
    sync::{Mutex, MutexGuard},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use rusqlite::{Connection, OptionalExtension, Row, TransactionBehavior, params, types::ValueRef};
use serde::{Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{
    medinet::{ApiError, ApiResult},
    models::{RunHeader, RunRow, StoredRun},
};

const MAX_SOURCE: usize = 12 * 1024 * 1024;
const MAX_HEADER: usize = 1024 * 1024;
const MAX_ROW: usize = 2 * 1024 * 1024;
const MAX_TOTAL_ROWS_BYTES: usize = 32 * 1024 * 1024;
const MAX_ROWS: usize = 10_000;
const DPAPI_OVERHEAD: usize = 64 * 1024;
const SQLITE_APPLICATION_ID: i32 = 0x4d54_4850; // MTHP

pub struct Store {
    connection: Mutex<Connection>,
}

impl Store {
    pub fn open(path: &Path) -> ApiResult<Self> {
        if path.as_os_str().is_empty() {
            return Err(invalid("Vị trí lưu cơ sở dữ liệu không hợp lệ."));
        }
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            fs::create_dir_all(parent).map_err(|_| storage())?;
        }
        let connection = Connection::open(path).map_err(|_| storage())?;
        connection
            .busy_timeout(Duration::from_secs(5))
            .map_err(|_| storage())?;
        let application_id: i32 = connection
            .pragma_query_value(None, "application_id", |row| row.get(0))
            .map_err(|_| storage())?;
        let schema_version: i32 = connection
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .map_err(|_| storage())?;
        if !matches!(
            (application_id, schema_version),
            (0, 0) | (SQLITE_APPLICATION_ID, 1)
        ) {
            return Err(storage());
        }
        let mode: String = connection
            .query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))
            .map_err(|_| storage())?;
        if !mode.eq_ignore_ascii_case("wal") {
            return Err(storage());
        }
        connection
            .execute_batch(&format!(
                "PRAGMA synchronous = FULL;
                 PRAGMA foreign_keys = ON;
                 PRAGMA trusted_schema = OFF;
                 PRAGMA temp_store = MEMORY;
                 BEGIN IMMEDIATE;
                 CREATE TABLE IF NOT EXISTS sources (
                   owner TEXT NOT NULL,
                   fingerprint TEXT NOT NULL,
                   body BLOB NOT NULL,
                   PRIMARY KEY (owner, fingerprint)
                 ) STRICT;
                 CREATE TABLE IF NOT EXISTS runs (
                   owner TEXT NOT NULL,
                   id TEXT NOT NULL,
                   modified_us INTEGER NOT NULL,
                   row_count INTEGER NOT NULL CHECK (row_count >= 0),
                   row_bytes INTEGER NOT NULL CHECK (row_bytes >= 0),
                   body BLOB NOT NULL,
                   PRIMARY KEY (owner, id)
                 ) STRICT;
                 CREATE INDEX IF NOT EXISTS runs_order ON runs(owner, modified_us DESC, id DESC);
                 CREATE TABLE IF NOT EXISTS run_rows (
                   owner TEXT NOT NULL,
                   id TEXT NOT NULL,
                   ordinal INTEGER NOT NULL CHECK (ordinal >= 0),
                   body BLOB NOT NULL,
                   PRIMARY KEY (owner, id, ordinal),
                   FOREIGN KEY (owner, id) REFERENCES runs(owner, id) ON DELETE CASCADE
                 ) STRICT;
                 PRAGMA application_id = {SQLITE_APPLICATION_ID};
                 PRAGMA user_version = 1;
                 COMMIT;"
            ))
            .map_err(|_| storage())?;
        Ok(Self {
            connection: Mutex::new(connection),
        })
    }

    pub fn save_source(&self, owner: &str, hash: &str, bytes: &[u8]) -> ApiResult<()> {
        check_owner(owner)?;
        check_hash(hash)?;
        if bytes.is_empty() || bytes.len() > MAX_SOURCE {
            return Err(invalid("Tệp nguồn phải khác rỗng và không vượt quá 12 MB."));
        }
        if fingerprint(bytes) != hash {
            return Err(invalid("Tệp không khớp mã kiểm tra của bản gốc."));
        }
        if self.verify_source(owner, hash)? {
            return Ok(());
        }
        let blob = protect(bytes, &entropy("source", owner, hash, None), MAX_SOURCE)?;
        self.lock()?
            .execute(
                "INSERT INTO sources(owner,fingerprint,body) VALUES (?1,?2,?3)
                 ON CONFLICT(owner,fingerprint) DO UPDATE SET body = excluded.body",
                params![owner, hash, blob],
            )
            .map_err(|_| storage())?;
        Ok(())
    }

    pub fn verify_source(&self, owner: &str, hash: &str) -> ApiResult<bool> {
        Ok(self.load_source(owner, hash)?.is_some())
    }

    /// Return the original bytes only after owner-bound decryption and SHA-256 verification.
    /// An absent or damaged copy is not a source for a retry export.
    pub(crate) fn load_source(&self, owner: &str, hash: &str) -> ApiResult<Option<Vec<u8>>> {
        check_owner(owner)?;
        check_hash(hash)?;
        let connection = self.lock()?;
        let mut query = connection
            .prepare("SELECT body FROM sources WHERE owner = ?1 AND fingerprint = ?2")
            .map_err(|_| storage())?;
        let mut results = query.query(params![owner, hash]).map_err(|_| storage())?;
        let Some(row) = results.next().map_err(|_| storage())? else {
            return Ok(None);
        };
        let Ok(ciphertext) = blob(row, 0, MAX_SOURCE) else {
            return Ok(None);
        };
        Ok(unprotect(
            ciphertext,
            &entropy("source", owner, hash, None),
            MAX_SOURCE,
        )
        .ok()
        .filter(|bytes| !bytes.is_empty() && fingerprint(bytes) == hash))
    }

    pub fn create_run(&self, header: &RunHeader, rows: &[RunRow]) -> ApiResult<()> {
        let (owner, id) = check_header(header)?;
        if rows.len() > MAX_ROWS {
            return Err(invalid("Lô có quá nhiều dòng để lưu an toàn."));
        }
        let body = seal(header, "run", owner, id, None, MAX_HEADER)?;
        let mut connection = self.lock()?;
        let tx = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|_| storage())?;
        let inserted = tx
            .execute(
                "INSERT INTO runs(owner,id,modified_us,row_count,row_bytes,body) VALUES (?1,?2,?3,?4,0,?5)
                 ON CONFLICT(owner,id) DO NOTHING",
                params![owner, id, modified_us(), rows.len() as u32, body],
            )
            .map_err(|_| storage())?;
        if inserted != 1 {
            return Err(conflict("Lô này đã tồn tại; không ghi đè lịch sử."));
        }
        let mut bytes = 0usize;
        {
            let mut insert = tx
                .prepare("INSERT INTO run_rows(owner,id,ordinal,body) VALUES (?1,?2,?3,?4)")
                .map_err(|_| storage())?;
            for (index, row) in rows.iter().enumerate() {
                let stored = seal(row, "row", owner, id, Some(index), MAX_ROW)?;
                bytes += stored.len();
                if bytes > MAX_TOTAL_ROWS_BYTES {
                    return Err(invalid("Lô vượt giới hạn dung lượng lưu trữ."));
                }
                insert
                    .execute(params![owner, id, index as u32, stored])
                    .map_err(|_| storage())?;
            }
        }
        tx.execute(
            "UPDATE runs SET row_bytes = ?1 WHERE owner = ?2 AND id = ?3",
            params![bytes as u32, owner, id],
        )
        .map_err(|_| storage())?;
        tx.commit().map_err(|_| storage())
    }

    /// Persist the transition and current progress together. The caller must
    /// commit a `working` row before starting an external write.
    pub fn update_row(&self, header: &RunHeader, index: usize, row: &RunRow) -> ApiResult<()> {
        let (owner, id) = check_header(header)?;
        if index >= MAX_ROWS {
            return Err(invalid("Số thứ tự dòng không hợp lệ."));
        }
        let header_body = seal(header, "run", owner, id, None, MAX_HEADER)?;
        let row_body = seal(row, "row", owner, id, Some(index), MAX_ROW)?;
        let mut connection = self.lock()?;
        let tx = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|_| storage())?;
        let previous: Option<(u32, u32)> = tx
            .query_row(
                "SELECT length(r.body), h.row_bytes FROM run_rows r JOIN runs h USING(owner, id)
                 WHERE r.owner = ?1 AND r.id = ?2 AND r.ordinal = ?3",
                params![owner, id, index as u32],
                |saved| Ok((saved.get(0)?, saved.get(1)?)),
            )
            .optional()
            .map_err(|_| storage())?;
        let Some((old_size, old_total)) = previous else {
            return Err(conflict("Không tìm thấy dòng trong lô đã lưu."));
        };
        let new_total = (old_total as usize)
            .checked_sub(old_size as usize)
            .and_then(|remaining| remaining.checked_add(row_body.len()))
            .filter(|total| *total <= MAX_TOTAL_ROWS_BYTES)
            .ok_or_else(|| invalid("Lô vượt giới hạn dung lượng lưu trữ."))?;
        tx.execute(
            "UPDATE run_rows SET body = ?1 WHERE owner = ?2 AND id = ?3 AND ordinal = ?4",
            params![row_body, owner, id, index as u32],
        )
        .map_err(|_| storage())?;
        tx.execute(
            "UPDATE runs SET body = ?1, modified_us = ?2, row_bytes = ?3 WHERE owner = ?4 AND id = ?5",
            params![header_body, modified_us(), new_total as u32, owner, id],
        )
        .map_err(|_| storage())?;
        tx.commit().map_err(|_| storage())
    }

    pub fn update_run(&self, header: &RunHeader) -> ApiResult<()> {
        let (owner, id) = check_header(header)?;
        let body = seal(header, "run", owner, id, None, MAX_HEADER)?;
        let connection = self.lock()?;
        update_header(&connection, owner, id, &body)
    }

    pub fn load_run(&self, owner: &str, id: &str) -> ApiResult<Option<StoredRun>> {
        check_owner(owner)?;
        check_id(id)?;
        let mut connection = self.lock()?;
        let tx = connection
            .transaction_with_behavior(TransactionBehavior::Deferred)
            .map_err(|_| storage())?;
        let (header, expected_count, expected_size) = {
            let mut query = tx
                .prepare("SELECT body,row_count,row_bytes FROM runs WHERE owner = ?1 AND id = ?2")
                .map_err(|_| storage())?;
            let mut results = query.query(params![owner, id]).map_err(|_| storage())?;
            let Some(row) = results.next().map_err(|_| storage())? else {
                return Ok(None);
            };
            let count = row.get::<_, u32>(1).map_err(|_| storage())? as usize;
            let total = row.get::<_, u32>(2).map_err(|_| storage())? as usize;
            if count > MAX_ROWS || total > MAX_TOTAL_ROWS_BYTES {
                return Err(storage());
            }
            (read_header(row, 0, owner, id)?, count, total)
        };
        let mut entries = Vec::with_capacity(expected_count);
        let mut total_size = 0usize;
        {
            let mut query = tx
                .prepare("SELECT ordinal,body FROM run_rows WHERE owner = ?1 AND id = ?2 ORDER BY ordinal")
                .map_err(|_| storage())?;
            let mut results = query.query(params![owner, id]).map_err(|_| storage())?;
            while let Some(row) = results.next().map_err(|_| storage())? {
                let index: u32 = row.get(0).map_err(|_| storage())?;
                if entries.len() >= expected_count || index as usize != entries.len() {
                    return Err(storage());
                }
                let ciphertext = blob(row, 1, MAX_ROW)?;
                total_size += ciphertext.len();
                if total_size > MAX_TOTAL_ROWS_BYTES {
                    return Err(storage());
                }
                entries.push(unseal(
                    ciphertext,
                    "row",
                    owner,
                    id,
                    Some(index as usize),
                    MAX_ROW,
                )?);
            }
        }
        if entries.len() != expected_count || total_size != expected_size {
            return Err(storage());
        }
        tx.commit().map_err(|_| storage())?;
        Ok(Some(StoredRun {
            header,
            rows: entries,
        }))
    }

    pub fn list_runs(&self, owner: &str) -> ApiResult<Vec<RunHeader>> {
        check_owner(owner)?;
        let connection = self.lock()?;
        let mut query = connection
            .prepare("SELECT id,body FROM runs WHERE owner = ?1 ORDER BY modified_us DESC,id DESC")
            .map_err(|_| storage())?;
        let mut results = query.query(params![owner]).map_err(|_| storage())?;
        let mut entries = Vec::new();
        while let Some(row) = results.next().map_err(|_| storage())? {
            let id: String = row.get(0).map_err(|_| storage())?;
            check_id(&id).map_err(|_| storage())?;
            entries.push(read_header(row, 1, owner, &id)?);
        }
        Ok(entries)
    }

    fn lock(&self) -> ApiResult<MutexGuard<'_, Connection>> {
        self.connection.lock().map_err(|_| storage())
    }
}

fn update_header(connection: &Connection, owner: &str, id: &str, body: &[u8]) -> ApiResult<()> {
    let changed = connection
        .execute(
            "UPDATE runs SET body = ?1, modified_us = ?2 WHERE owner = ?3 AND id = ?4",
            params![body, modified_us(), owner, id],
        )
        .map_err(|_| storage())?;
    if changed != 1 {
        return Err(conflict("Không tìm thấy lô của tài khoản đang đăng nhập."));
    }
    Ok(())
}

fn check_header(header: &RunHeader) -> ApiResult<(&str, &str)> {
    check_owner(&header.owner)?;
    check_id(&header.id)?;
    Ok((&header.owner, &header.id))
}

fn check_owner(owner: &str) -> ApiResult<()> {
    if !valid_hash(owner) {
        return Err(invalid("Mã lưu trữ của tài khoản không hợp lệ."));
    }
    Ok(())
}

fn check_hash(hash: &str) -> ApiResult<()> {
    if !valid_hash(hash) {
        return Err(invalid("Mã kiểm tra tệp không hợp lệ."));
    }
    Ok(())
}

fn valid_hash(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn check_id(id: &str) -> ApiResult<()> {
    if !Uuid::parse_str(id).is_ok_and(|parsed| parsed.hyphenated().to_string() == id) {
        return Err(invalid("Mã lô không hợp lệ."));
    }
    Ok(())
}

fn fingerprint(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn modified_us() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| {
            i64::try_from(duration.as_micros()).unwrap_or(i64::MAX)
        })
}

fn blob<'a>(row: &'a Row<'_>, column: usize, limit: usize) -> ApiResult<&'a [u8]> {
    match row.get_ref(column).map_err(|_| storage())? {
        ValueRef::Blob(bytes) if !bytes.is_empty() && bytes.len() <= limit + DPAPI_OVERHEAD => {
            Ok(bytes)
        }
        _ => Err(storage()),
    }
}

fn read_header(row: &Row<'_>, column: usize, owner: &str, id: &str) -> ApiResult<RunHeader> {
    let header: RunHeader = unseal(
        blob(row, column, MAX_HEADER)?,
        "run",
        owner,
        id,
        None,
        MAX_HEADER,
    )?;
    if header.owner != owner || header.id != id {
        return Err(storage());
    }
    Ok(header)
}

fn seal<T: Serialize>(
    value: &T,
    kind: &str,
    owner: &str,
    id: &str,
    index: Option<usize>,
    limit: usize,
) -> ApiResult<Vec<u8>> {
    let bytes = serde_json::to_vec(value).map_err(|_| storage())?;
    protect(&bytes, &entropy(kind, owner, id, index), limit)
}

fn unseal<T: DeserializeOwned>(
    ciphertext: &[u8],
    kind: &str,
    owner: &str,
    id: &str,
    index: Option<usize>,
    limit: usize,
) -> ApiResult<T> {
    let bytes = unprotect(ciphertext, &entropy(kind, owner, id, index), limit)?;
    serde_json::from_slice(&bytes).map_err(|_| storage())
}

fn entropy(kind: &str, owner: &str, id: &str, index: Option<usize>) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(b"medinet-tong-hop:sqlite:dpapi:v1\0");
    for field in [kind, owner, id] {
        hash.update(field.as_bytes());
        hash.update([0]);
    }
    if let Some(index) = index {
        hash.update((index as u64).to_le_bytes());
    }
    hash.finalize().into()
}

fn protect(plaintext: &[u8], entropy: &[u8], limit: usize) -> ApiResult<Vec<u8>> {
    if plaintext.is_empty() || plaintext.len() > limit {
        return Err(invalid("Dữ liệu vượt quá kích thước cho phép."));
    }
    crypt(plaintext, entropy, true, limit + DPAPI_OVERHEAD)
}

fn unprotect(ciphertext: &[u8], entropy: &[u8], limit: usize) -> ApiResult<Vec<u8>> {
    if ciphertext.is_empty() || ciphertext.len() > limit + DPAPI_OVERHEAD {
        return Err(storage());
    }
    crypt(ciphertext, entropy, false, limit)
}

#[cfg(windows)]
fn crypt(data: &[u8], entropy: &[u8], encrypt: bool, output_limit: usize) -> ApiResult<Vec<u8>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
        },
    };

    struct Output(CRYPT_INTEGER_BLOB);
    impl Drop for Output {
        fn drop(&mut self) {
            if !self.0.pbData.is_null() {
                // DPAPI returns a LocalAlloc buffer and transfers ownership to the caller.
                unsafe {
                    let _ = LocalFree(self.0.pbData.cast());
                }
            }
        }
    }

    let input_blob = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(data.len()).map_err(|_| storage())?,
        pbData: data.as_ptr().cast_mut(),
    };
    let entropy_blob = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(entropy.len()).map_err(|_| storage())?,
        pbData: entropy.as_ptr().cast_mut(),
    };
    let mut output = Output(CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    });
    // DPAPI reads (does not mutate) the input and entropy buffers, both of which live
    // through the synchronous call. UI and machine-scope key sharing are disabled.
    let success = unsafe {
        if encrypt {
            CryptProtectData(
                &input_blob,
                null(),
                &entropy_blob,
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output.0,
            )
        } else {
            CryptUnprotectData(
                &input_blob,
                null_mut(),
                &entropy_blob,
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output.0,
            )
        }
    };
    let length = output.0.cbData as usize;
    if success == 0 || output.0.pbData.is_null() || length == 0 || length > output_limit {
        return Err(storage());
    }
    // On success DPAPI supplies a live allocation of exactly cbData bytes. Copy
    // before Output frees it; no pointer or plaintext escapes to SQLite on encryption.
    Ok(unsafe { std::slice::from_raw_parts(output.0.pbData, length) }.to_vec())
}

#[cfg(not(windows))]
fn crypt(_: &[u8], _: &[u8], _: bool, _: usize) -> ApiResult<Vec<u8>> {
    // Do not introduce a plaintext fallback on platforms without DPAPI.
    Err(storage())
}

fn storage() -> ApiError {
    ApiError { code: "storage", message: "Không đọc hoặc lưu được kho mã hóa trên máy. Kiểm tra hồ sơ Windows và dung lượng đĩa trước khi tiếp tục.".into() }
}

fn invalid(message: &'static str) -> ApiError {
    ApiError {
        code: "invalid-input",
        message: message.into(),
    }
}

fn conflict(message: &'static str) -> ApiError {
    ApiError {
        code: "conflict",
        message: message.into(),
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::{
        domain::{PreparedRow, Tool},
        models::{Counts, Mark, Phase},
    };
    use serde_json::json;
    use tempfile::tempdir;

    const SOURCE: &[u8] = b"sensitive synthetic workbook byte marker";
    const PATIENT: &str = "fake-patient-full-name-marker";
    const WORKBOOK: &str = "fake-workbook-archive-marker.xlsx";

    fn contains(bytes: &[u8], marker: &[u8]) -> bool {
        bytes.windows(marker.len()).any(|part| part == marker)
    }

    fn make_row(label: &str) -> RunRow {
        let row: PreparedRow = serde_json::from_value(json!({
            "id": Uuid::new_v4().to_string(), "label": label, "detail": "Dòng thử",
            "candidates": [], "state": "ready", "message": "Chờ ghi"
        }))
        .unwrap();
        row.into()
    }

    fn make_run(owner: &str, id: &str) -> StoredRun {
        let mut run = StoredRun {
            header: RunHeader {
                id: id.into(),
                owner: owner.into(),
                tool: Tool::Conclusion,
                source_name: WORKBOOK.into(),
                source_hash: Some(fingerprint(SOURCE)),
                phase: Phase::Review,
                updated_at: 0,
                message: "fixture".into(),
                count: Counts::default(),
            },
            rows: vec![make_row(PATIENT), make_row("other-fixture-patient")],
        };
        run.update_counts();
        run
    }

    fn check_at_rest(file: &Path, parts: &[&[u8]]) {
        for name in ["jobs.sqlite3", "jobs.sqlite3-wal", "jobs.sqlite3-shm"] {
            if let Ok(bytes) = fs::read(file.with_file_name(name)) {
                for marker in parts {
                    assert!(
                        !contains(&bytes, marker),
                        "sensitive marker appears in {name}"
                    );
                }
            }
        }
    }

    #[test]
    fn retained_workbook_is_encrypted_owner_bound_and_verifiable_after_restart() {
        let temp = tempdir().unwrap();
        let file = temp.path().join("jobs.sqlite3");
        let hash = fingerprint(SOURCE);
        let a = fingerprint(b"account-a");
        let b = fingerprint(b"account-b");
        {
            let store = Store::open(&file).unwrap();
            assert!(!store.verify_source(&a, &hash).unwrap());
            assert_eq!(
                store
                    .save_source(&a, &hash, b"different bytes")
                    .unwrap_err()
                    .code,
                "invalid-input"
            );
            store.save_source(&a, &hash, SOURCE).unwrap();
            store.save_source(&a, &hash, SOURCE).unwrap();
            assert!(store.verify_source(&a, &hash).unwrap());
            assert!(!store.verify_source(&b, &hash).unwrap());
            {
                let connection = store.lock().unwrap();
                let journal: String = connection
                    .pragma_query_value(None, "journal_mode", |r| r.get(0))
                    .unwrap();
                let sync: u32 = connection
                    .pragma_query_value(None, "synchronous", |r| r.get(0))
                    .unwrap();
                assert_eq!(journal, "wal");
                assert_eq!(sync, 2);
                let ciphertext: Vec<u8> = connection
                    .query_row(
                        "SELECT body FROM sources WHERE owner = ?1 AND fingerprint = ?2",
                        params![a, hash],
                        |r| r.get(0),
                    )
                    .unwrap();
                assert!(!contains(&ciphertext, SOURCE));
                connection
                    .execute(
                        "INSERT INTO sources VALUES (?1,?2,?3)",
                        params![b, hash, ciphertext],
                    )
                    .unwrap();
            }
            assert!(
                !store.verify_source(&b, &hash).unwrap(),
                "copying a BLOB between accounts must fail authentication"
            );
            store.save_source(&b, &hash, SOURCE).unwrap();
            assert!(store.verify_source(&b, &hash).unwrap());
            check_at_rest(&file, &[SOURCE]);
        }
        let reopened = Store::open(&file).unwrap();
        assert!(reopened.verify_source(&a, &hash).unwrap());
        assert!(reopened.verify_source(&b, &hash).unwrap());
        let header = fs::read(&file).unwrap();
        assert!(header.starts_with(b"SQLite format 3\0"));
        check_at_rest(&file, &[SOURCE]);
    }

    #[test]
    fn run_history_survives_restart_without_replacing_a_previous_run() {
        let temp = tempdir().unwrap();
        let file = temp.path().join("jobs.sqlite3");
        let a = fingerprint(b"account-a");
        let b = fingerprint(b"account-b");
        let first = Uuid::new_v4().to_string();
        let next = Uuid::new_v4().to_string();
        {
            let store = Store::open(&file).unwrap();
            let mut initial = make_run(&a, &first);
            store.create_run(&initial.header, &initial.rows).unwrap();
            let mut wrong = initial.clone();
            wrong.header.source_name = "do-not-overwrite.xlsx".into();
            assert_eq!(
                store
                    .create_run(&wrong.header, &wrong.rows)
                    .unwrap_err()
                    .code,
                "conflict"
            );
            // The in-flight marker is deliberately committed before an app might send a write.
            initial.header.phase = Phase::Running;
            initial.rows[0].state = Mark::Working;
            initial.update_counts();
            store
                .update_row(&initial.header, 0, &initial.rows[0])
                .unwrap();
            let future = make_run(&a, &next);
            store.create_run(&future.header, &future.rows).unwrap();
            assert!(store.load_run(&b, &first).unwrap().is_none());
            assert!(store.list_runs(&b).unwrap().is_empty());
            check_at_rest(&file, &[PATIENT.as_bytes(), WORKBOOK.as_bytes(), SOURCE]);
        }
        let reopened = Store::open(&file).unwrap();
        let mut same = reopened.load_run(&a, &first).unwrap().unwrap();
        assert_eq!(same.header.source_name, WORKBOOK);
        assert_eq!(same.header.count.unknown, 1);
        assert_eq!(same.rows[0].record.label, PATIENT);
        assert_eq!(same.rows[0].state, Mark::Working);
        assert_eq!(same.rows[1].state, Mark::Ready);
        same.recover();
        assert_eq!(same.header.phase, Phase::Paused);
        assert_eq!(same.rows[0].state, Mark::Unknown);
        assert_eq!(same.rows[1].state, Mark::Ready);
        let account_history = reopened.list_runs(&a).unwrap();
        assert_eq!(account_history.len(), 2);
        assert!(account_history.iter().any(|h| h.id == first));
        assert!(account_history.iter().any(|h| h.id == next));
        check_at_rest(&file, &[PATIENT.as_bytes(), WORKBOOK.as_bytes(), SOURCE]);
    }

    #[test]
    fn header_update_failure_rolls_back_its_row_transition() {
        let temp = tempdir().unwrap();
        let store = Store::open(&temp.path().join("jobs.sqlite3")).unwrap();
        let owner = fingerprint(b"account-a");
        let id = Uuid::new_v4().to_string();
        let mut run = make_run(&owner, &id);
        store.create_run(&run.header, &run.rows).unwrap();
        store.lock().unwrap().execute_batch(
            "CREATE TRIGGER fixture_failure BEFORE UPDATE OF body ON runs BEGIN SELECT RAISE(ABORT, 'fixture'); END;"
        ).unwrap();
        run.header.phase = Phase::Running;
        run.rows[0].state = Mark::Working;
        run.update_counts();
        assert_eq!(
            store
                .update_row(&run.header, 0, &run.rows[0])
                .unwrap_err()
                .code,
            "storage"
        );
        let persisted = store.load_run(&owner, &id).unwrap().unwrap();
        assert_eq!(persisted.header.phase, Phase::Review);
        assert_eq!(persisted.header.count.unknown, 0);
        assert_eq!(persisted.rows[0].state, Mark::Ready);
    }
}
