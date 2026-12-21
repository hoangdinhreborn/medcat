//! Durable per-account workbook, run and administrative snapshot storage. Only DPAPI
//! ciphertext is bound to SQLite for workbook bytes, run headers, clinical rows and
//! snapshot labels or details. Snapshot history is independent of the run lifecycle.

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
    domain::AdminDetails,
    medinet::{ApiError, ApiResult},
    models::{AdminSnapshot, AdminSnapshotInfo, RunHeader, RunRow, StoredRun},
};

const MAX_SOURCE: usize = 12 * 1024 * 1024;
const MAX_HEADER: usize = 1024 * 1024;
const MAX_ROW: usize = 2 * 1024 * 1024;
const MAX_TOTAL_ROWS_BYTES: usize = 32 * 1024 * 1024;
const MAX_ROWS: usize = 10_000;
// At most this many distinct selections per account. Never silently evict snapshots.
const MAX_ADMIN_SNAPSHOTS: i64 = 5_000;
const MAX_ADMIN_METADATA: usize = 24 * 1024;
const MAX_ADMIN_DETAILS: usize = 256 * 1024;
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
                 CREATE TABLE IF NOT EXISTS admin_snapshots (
                   owner TEXT NOT NULL,
                   id TEXT NOT NULL,
                   selection TEXT NOT NULL,
                   saved_us INTEGER NOT NULL CHECK (saved_us >= 0),
                   metadata BLOB NOT NULL,
                   body BLOB NOT NULL,
                   PRIMARY KEY (owner, id),
                   UNIQUE (owner, selection)
                 ) STRICT;
                 CREATE INDEX IF NOT EXISTS admin_snapshots_order ON admin_snapshots(owner, saved_us DESC, id DESC);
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

    /// Keep only the newest verified copy for this selection. At the per-account
    /// limit, existing copies may still be refreshed but new ones require deletion first.
    #[allow(clippy::too_many_arguments)]
    pub fn save_admin_snapshot(
        &self,
        owner: &str,
        job_id: &str,
        row_id: &str,
        candidate_id: &str,
        candidate_label: &str,
        source_name: &str,
        details: &AdminDetails,
    ) -> ApiResult<AdminSnapshotInfo> {
        check_owner(owner)?;
        check_id(job_id)?;
        check_id(row_id)?;
        if candidate_id.is_empty()
            || candidate_id.len() > 128
            || !candidate_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b':' | b'-' | b'_'))
            || candidate_label.len() > 2048
            || source_name.len() > 2048
        {
            return Err(invalid("Thông tin bản lưu hành chính không hợp lệ."));
        }
        let selection = admin_selection(job_id, row_id, candidate_id);
        let mut connection = self.lock()?;
        let tx = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|_| storage())?;
        let previous: Option<(String, i64)> = tx
            .query_row(
                "SELECT id,saved_us FROM admin_snapshots WHERE owner = ?1 AND selection = ?2",
                params![owner, selection],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(|_| storage())?;
        let (id, saved_us) = if let Some((id, previous_us)) = previous {
            check_id(&id).map_err(|_| storage())?;
            (
                id,
                modified_us().max(previous_us.checked_add(1).ok_or_else(storage)?),
            )
        } else {
            let count: i64 = tx
                .query_row(
                    "SELECT count(*) FROM admin_snapshots WHERE owner = ?1",
                    params![owner],
                    |row| row.get(0),
                )
                .map_err(|_| storage())?;
            if count >= MAX_ADMIN_SNAPSHOTS {
                return Err(ApiError {
                    code: "snapshot-limit",
                    message: "Đã có 5.000 bản lưu hành chính. Hãy xóa một bản lưu trước khi lưu phiếu mới.".into(),
                });
            }
            (Uuid::new_v4().to_string(), modified_us())
        };
        let info = AdminSnapshotInfo {
            id,
            saved_at: saved_us / 1000,
            label: candidate_label.into(),
            source_name: source_name.into(),
        };
        let key = admin_snapshot_key(&info.id, &selection, saved_us)?;
        let metadata = seal(
            &info,
            "admin-snapshot-meta",
            owner,
            &key,
            None,
            MAX_ADMIN_METADATA,
        )?;
        let body = seal(
            &details.groups,
            "admin-snapshot-details",
            owner,
            &key,
            None,
            MAX_ADMIN_DETAILS,
        )?;
        tx.execute(
            "INSERT INTO admin_snapshots(owner,id,selection,saved_us,metadata,body)
             VALUES (?1,?2,?3,?4,?5,?6)
             ON CONFLICT(owner,id) DO UPDATE SET saved_us = excluded.saved_us,
                 metadata = excluded.metadata, body = excluded.body",
            params![owner, info.id, selection, saved_us, metadata, body],
        )
        .map_err(|_| storage())?;
        tx.commit().map_err(|_| storage())?;
        Ok(info)
    }

    /// Open only compact encrypted metadata; never read form payloads for listing.
    pub fn list_admin_snapshots(&self, owner: &str) -> ApiResult<Vec<AdminSnapshotInfo>> {
        check_owner(owner)?;
        let connection = self.lock()?;
        let mut query = connection
            .prepare(
                "SELECT id,selection,saved_us,metadata FROM admin_snapshots
             WHERE owner = ?1 ORDER BY saved_us DESC,id DESC LIMIT ?2",
            )
            .map_err(|_| storage())?;
        let mut rows = query
            .query(params![owner, MAX_ADMIN_SNAPSHOTS + 1])
            .map_err(|_| storage())?;
        let mut entries = Vec::new();
        while let Some(row) = rows.next().map_err(|_| storage())? {
            if entries.len() >= MAX_ADMIN_SNAPSHOTS as usize {
                return Err(storage());
            }
            entries.push(read_admin_snapshot_info(row, owner)?.0);
        }
        Ok(entries)
    }

    pub fn load_admin_snapshot(&self, owner: &str, id: &str) -> ApiResult<Option<AdminSnapshot>> {
        check_owner(owner)?;
        check_id(id)?;
        let connection = self.lock()?;
        let mut query = connection.prepare(
            "SELECT id,selection,saved_us,metadata,body FROM admin_snapshots WHERE owner = ?1 AND id = ?2",
        ).map_err(|_| storage())?;
        let mut rows = query.query(params![owner, id]).map_err(|_| storage())?;
        let Some(row) = rows.next().map_err(|_| storage())? else {
            return Ok(None);
        };
        let (info, key) = read_admin_snapshot_info(row, owner)?;
        let groups = unseal(
            blob(row, 4, MAX_ADMIN_DETAILS)?,
            "admin-snapshot-details",
            owner,
            &key,
            None,
            MAX_ADMIN_DETAILS,
        )?;
        Ok(Some(AdminSnapshot {
            info,
            details: AdminDetails {
                groups,
                saved_at: None,
            },
        }))
    }

    /// Delete just this local copy. Does not change run history or the source workbook.
    pub fn delete_admin_snapshot(&self, owner: &str, id: &str) -> ApiResult<bool> {
        check_owner(owner)?;
        check_id(id)?;
        self.lock()?
            .execute(
                "DELETE FROM admin_snapshots WHERE owner = ?1 AND id = ?2",
                params![owner, id],
            )
            .map(|changed| changed == 1)
            .map_err(|_| storage())
    }

    pub fn has_run(&self, owner: &str, id: &str) -> ApiResult<bool> {
        check_owner(owner)?;
        check_id(id)?;
        let exists: i64 = self
            .lock()?
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM runs WHERE owner = ?1 AND id = ?2)",
                params![owner, id],
                |row| row.get(0),
            )
            .map_err(|_| storage())?;
        Ok(exists == 1)
    }

    /// Remove one run and its encrypted rows. Administrative snapshots are separate and
    /// never removed here. The original source copy is pruned only when no remaining run
    /// of the same account references it.
    pub fn delete_run(&self, owner: &str, id: &str) -> ApiResult<bool> {
        check_owner(owner)?;
        check_id(id)?;
        let mut connection = self.lock()?;
        let tx = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|_| storage())?;
        let header = {
            let mut query = tx
                .prepare("SELECT body FROM runs WHERE owner = ?1 AND id = ?2")
                .map_err(|_| storage())?;
            let mut rows = query.query(params![owner, id]).map_err(|_| storage())?;
            match rows.next().map_err(|_| storage())? {
                Some(row) => Some(read_header(row, 0, owner, id)?),
                None => None,
            }
        };
        let Some(header) = header else {
            return Ok(false);
        };
        let deleted = tx
            .execute(
                "DELETE FROM runs WHERE owner = ?1 AND id = ?2",
                params![owner, id],
            )
            .map_err(|_| storage())?;
        if deleted != 1 {
            return Err(storage());
        }
        if let Some(hash) = header.source_hash.as_deref() {
            let referenced = {
                let mut query = tx
                    .prepare("SELECT id,body FROM runs WHERE owner = ?1")
                    .map_err(|_| storage())?;
                let mut rows = query.query(params![owner]).map_err(|_| storage())?;
                let mut referenced = false;
                while let Some(row) = rows.next().map_err(|_| storage())? {
                    let other_id: String = row.get(0).map_err(|_| storage())?;
                    check_id(&other_id).map_err(|_| storage())?;
                    let other = read_header(row, 1, owner, &other_id)?;
                    if other.source_hash.as_deref() == Some(hash) {
                        referenced = true;
                        break;
                    }
                }
                referenced
            };
            if !referenced {
                tx.execute(
                    "DELETE FROM sources WHERE owner = ?1 AND fingerprint = ?2",
                    params![owner, hash],
                )
                .map_err(|_| storage())?;
            }
        }
        tx.commit().map_err(|_| storage())?;
        Ok(true)
    }

    fn lock(&self) -> ApiResult<MutexGuard<'_, Connection>> {
        self.connection.lock().map_err(|_| storage())
    }
}

fn admin_selection(job_id: &str, row_id: &str, candidate_id: &str) -> String {
    // The candidate identifier includes Medinet record identifiers; store only a
    // digest tied to the two random local UUIDs, never the raw candidate key.
    let mut hash = Sha256::new();
    for field in ["admin-selection-v1", job_id, row_id, candidate_id] {
        hash.update(field.as_bytes());
        hash.update([0]);
    }
    format!("{:x}", hash.finalize())
}

fn admin_snapshot_key(id: &str, selection: &str, saved_us: i64) -> ApiResult<String> {
    check_id(id).map_err(|_| storage())?;
    if !valid_hash(selection) || saved_us < 0 {
        return Err(storage());
    }
    Ok(format!("{id}:{selection}:{saved_us}"))
}

fn read_admin_snapshot_info(row: &Row<'_>, owner: &str) -> ApiResult<(AdminSnapshotInfo, String)> {
    let id: String = row.get(0).map_err(|_| storage())?;
    let selection: String = row.get(1).map_err(|_| storage())?;
    let saved_us: i64 = row.get(2).map_err(|_| storage())?;
    let key = admin_snapshot_key(&id, &selection, saved_us)?;
    let info: AdminSnapshotInfo = unseal(
        blob(row, 3, MAX_ADMIN_METADATA)?,
        "admin-snapshot-meta",
        owner,
        &key,
        None,
        MAX_ADMIN_METADATA,
    )?;
    if info.id != id || info.saved_at != saved_us / 1000 {
        return Err(storage());
    }
    Ok((info, key))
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

    fn admin_fixture(marker: &str) -> AdminDetails {
        serde_json::from_value(
            json!({"groups":[{"title":"Synthetic admin details","fields":[
                {"label":"Synthetic field","value":marker},{"label":"Absent value","value":null}
            ]}]}),
        )
        .unwrap()
    }

    #[test]
    fn snapshots_are_independent_owner_bound_encrypted_and_replace_only_the_exact_selection() {
        const OLD: &str = "old-secret-administrative-payload";
        const NEW: &str = "new-secret-administrative-payload";
        const FIRST: &str = "m4:999999999991:999999999992";
        const SECOND: &str = "m4:999999999991:999999999993";
        let temp = tempdir().unwrap();
        let file = temp.path().join("jobs.sqlite3");
        let a = fingerprint(b"account-a");
        let b = fingerprint(b"account-b");
        let job = Uuid::new_v4().to_string();
        let row = Uuid::new_v4().to_string();
        let (saved, sibling) = {
            let store = Store::open(&file).unwrap();
            let first = store
                .save_admin_snapshot(
                    &a,
                    &job,
                    &row,
                    FIRST,
                    PATIENT,
                    WORKBOOK,
                    &admin_fixture(OLD),
                )
                .unwrap();
            let sibling = store
                .save_admin_snapshot(
                    &a,
                    &job,
                    &row,
                    SECOND,
                    "Other synthetic form",
                    "",
                    &admin_fixture(OLD),
                )
                .unwrap();
            let saved = store
                .save_admin_snapshot(
                    &a,
                    &job,
                    &row,
                    FIRST,
                    PATIENT,
                    WORKBOOK,
                    &admin_fixture(NEW),
                )
                .unwrap();
            let foreign = store
                .save_admin_snapshot(
                    &b,
                    &job,
                    &row,
                    FIRST,
                    PATIENT,
                    WORKBOOK,
                    &admin_fixture(OLD),
                )
                .unwrap();
            assert_eq!(saved.id, first.id);
            assert!(saved.saved_at >= first.saved_at);
            assert_ne!(saved.id, sibling.id);
            assert_ne!(saved.id, foreign.id);
            assert!(store.load_run(&a, &job).unwrap().is_none());
            assert!(store.load_admin_snapshot(&b, &saved.id).unwrap().is_none());
            assert!(!store.delete_admin_snapshot(&b, &saved.id).unwrap());
            assert_eq!(store.list_admin_snapshots(&b).unwrap().len(), 1);
            check_at_rest(
                &file,
                &[
                    OLD.as_bytes(),
                    NEW.as_bytes(),
                    PATIENT.as_bytes(),
                    WORKBOOK.as_bytes(),
                    FIRST.as_bytes(),
                ],
            );
            (saved, sibling)
        };
        let store = Store::open(&file).unwrap();
        let listed = store.list_admin_snapshots(&a).unwrap();
        assert_eq!(listed.len(), 2);
        let listed = listed.iter().find(|item| item.id == saved.id).unwrap();
        assert_eq!(listed.label, PATIENT);
        assert_eq!(listed.source_name, WORKBOOK);
        assert_eq!(listed.saved_at, saved.saved_at);
        let metadata = serde_json::to_value(listed).unwrap();
        assert_eq!(metadata["label"], PATIENT);
        assert!(metadata.get("groups").is_none());
        let opened = store.load_admin_snapshot(&a, &saved.id).unwrap().unwrap();
        assert_eq!(
            opened.details.groups[0].fields[0].value.as_deref(),
            Some(NEW)
        );
        assert_eq!(opened.details.groups[0].fields[1].value, None);
        // Simulate a damaged form payload: metadata listing must not read or decrypt it.
        store
            .lock()
            .unwrap()
            .execute(
                "UPDATE admin_snapshots SET body = X'00' WHERE owner = ?1 AND id = ?2",
                params![a, saved.id],
            )
            .unwrap();
        assert_eq!(store.list_admin_snapshots(&a).unwrap().len(), 2);
        assert!(store.load_admin_snapshot(&a, &saved.id).is_err());
        let run = make_run(&a, &job);
        store.create_run(&run.header, &run.rows).unwrap();
        assert!(store.delete_admin_snapshot(&a, &saved.id).unwrap());
        assert!(!store.delete_admin_snapshot(&a, &saved.id).unwrap());
        assert!(store.load_run(&a, &job).unwrap().is_some());
        assert!(
            store
                .load_admin_snapshot(&a, &sibling.id)
                .unwrap()
                .is_some()
        );
        check_at_rest(
            &file,
            &[
                OLD.as_bytes(),
                NEW.as_bytes(),
                PATIENT.as_bytes(),
                WORKBOOK.as_bytes(),
                FIRST.as_bytes(),
            ],
        );
    }

    #[test]
    fn snapshot_limit_rejects_new_entries_without_evicting_and_permits_replacement() {
        let temp = tempdir().unwrap();
        let store = Store::open(&temp.path().join("jobs.sqlite3")).unwrap();
        let owner = fingerprint(b"account-a");
        let other = fingerprint(b"account-b");
        let job = Uuid::new_v4().to_string();
        let row = Uuid::new_v4().to_string();
        let details = admin_fixture("fixture");
        let first = store
            .save_admin_snapshot(&owner, &job, &row, "m3:1:2", "Form", "", &details)
            .unwrap();
        // Fill capacity without thousands of DPAPI requests. These placeholder
        // records are not valid to load; only the count is being exercised here.
        store
            .lock()
            .unwrap()
            .execute(
                "WITH RECURSIVE nums(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM nums WHERE n < ?2)
             INSERT INTO admin_snapshots(owner,id,selection,saved_us,metadata,body)
             SELECT ?1, 'fixture-'||n, 'fixture-'||n, 0, X'01', X'01' FROM nums",
                params![owner, MAX_ADMIN_SNAPSHOTS - 1],
            )
            .unwrap();
        assert_eq!(
            store
                .save_admin_snapshot(&owner, &job, &row, "m3:1:3", "Form", "", &details)
                .unwrap_err()
                .code,
            "snapshot-limit"
        );
        let refreshed = store
            .save_admin_snapshot(&owner, &job, &row, "m3:1:2", "Refreshed", "", &details)
            .unwrap();
        assert_eq!(refreshed.id, first.id);
        assert!(
            store
                .save_admin_snapshot(&other, &job, &row, "m3:1:2", "Form", "", &details)
                .is_ok()
        );
        assert!(store.delete_admin_snapshot(&owner, &first.id).unwrap());
        assert!(
            store
                .save_admin_snapshot(&owner, &job, &row, "m3:1:3", "Form", "", &details)
                .is_ok()
        );
    }

    #[test]
    fn delete_run_is_owner_scoped_cascades_rows_prunes_sources_and_keeps_snapshots() {
        let temp = tempdir().unwrap();
        let store = Store::open(&temp.path().join("jobs.sqlite3")).unwrap();
        let a = fingerprint(b"account-a");
        let b = fingerprint(b"account-b");
        let h1 = fingerprint(SOURCE);
        let h2 = fingerprint(b"other synthetic source bytes");
        let first = Uuid::new_v4().to_string();
        let second = Uuid::new_v4().to_string();
        let unique = Uuid::new_v4().to_string();
        let foreign = Uuid::new_v4().to_string();
        store.save_source(&a, &h1, SOURCE).unwrap();
        store
            .save_source(&a, &h2, b"other synthetic source bytes")
            .unwrap();
        store.save_source(&b, &h1, SOURCE).unwrap();
        let first_run = make_run(&a, &first);
        let second_run = make_run(&a, &second);
        let mut unique_run = make_run(&a, &unique);
        unique_run.header.source_hash = Some(h2.clone());
        let foreign_run = make_run(&b, &foreign);
        for run in [&first_run, &second_run, &unique_run, &foreign_run] {
            store.create_run(&run.header, &run.rows).unwrap();
        }
        let snapshot = store
            .save_admin_snapshot(
                &a,
                &first,
                &Uuid::new_v4().to_string(),
                "m3:1:2",
                PATIENT,
                WORKBOOK,
                &admin_fixture("keep-after-delete"),
            )
            .unwrap();
        assert!(store.delete_run(&a, &first).unwrap());
        assert!(!store.has_run(&a, &first).unwrap());
        assert!(store.load_run(&a, &first).unwrap().is_none());
        let rows_left: i64 = store
            .lock()
            .unwrap()
            .query_row(
                "SELECT COUNT(*) FROM run_rows WHERE owner = ?1 AND id = ?2",
                params![a, first],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(rows_left, 0);
        assert!(store.verify_source(&a, &h1).unwrap());
        assert!(
            store
                .load_admin_snapshot(&a, &snapshot.id)
                .unwrap()
                .is_some()
        );
        assert!(store.delete_run(&a, &second).unwrap());
        assert!(!store.verify_source(&a, &h1).unwrap());
        assert!(store.verify_source(&b, &h1).unwrap());
        assert!(!store.delete_run(&a, &foreign).unwrap());
        assert!(store.has_run(&b, &foreign).unwrap());
        assert!(!store.delete_run(&b, &first).unwrap());
        assert!(!store.has_run(&b, &first).unwrap());
        assert!(store.delete_run(&a, &unique).unwrap());
        assert!(!store.verify_source(&a, &h2).unwrap());
        assert!(store.delete_run("invalid-owner", &first).is_err());
        assert!(store.delete_run(&a, "invalid-id").is_err());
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
