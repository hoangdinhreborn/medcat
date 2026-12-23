//! Durable per-account workbook, run and administrative snapshot storage. Only DPAPI
//! ciphertext is bound to SQLite for workbook bytes, run headers, clinical rows and
//! snapshot labels or details. Snapshot history is independent of the run lifecycle.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use rusqlite::{
    Connection, OpenFlags, OptionalExtension, Row, TransactionBehavior, params,
    types::ValueRef,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{
    domain::AdminDetails,
    medinet::{ApiError, ApiResult},
    models::{AdminSnapshot, AdminSnapshotInfo, Phase, RunHeader, RunRow, StoredRun},
};

const MAX_SOURCE: usize = 24 * 1024 * 1024;
const MAX_HEADER: usize = 1024 * 1024;
const MAX_ROW: usize = 2 * 1024 * 1024;
const MAX_TOTAL_ROWS_BYTES: usize = 64 * 1024 * 1024;
const MAX_ROWS: usize = 20_000;
// At most this many distinct selections per account. Never silently evict snapshots.
const MAX_ADMIN_SNAPSHOTS: i64 = 5_000;
const MAX_ADMIN_METADATA: usize = 24 * 1024;
const MAX_ADMIN_DETAILS: usize = 256 * 1024;
const MAX_SETTING: usize = 24 * 1024;
const MAX_QUEUE_FILES: usize = 3;
const MAX_FILE_QUEUE: usize =
    MAX_QUEUE_FILES * (MAX_TOTAL_ROWS_BYTES + MAX_HEADER + DPAPI_OVERHEAD) + 1024 * 1024;
const DPAPI_OVERHEAD: usize = 64 * 1024;
const SQLITE_APPLICATION_ID: i32 = 0x4d54_4850; // MTHP
const SCHEMA_VERSION: i32 = 2;
const DEVICE_SCOPE: &str = "device";
const TELEMETRY_KEY: &str = "telemetry-enabled";
const RETENTION_KEY: &str = "retention-days";
const PURGE_ON_LOGOUT_KEY: &str = "purge-on-logout";
const OFFLINE_GRACE_KEY: &str = "offline-grace-hours";
const MAX_RETENTION_DAYS: u64 = 3_650;

pub struct Store {
    connection: Mutex<Connection>,
    path: PathBuf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PurgeKind {
    History,
    Snapshots,
    All,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PurgeResult {
    pub runs: u64,
    pub snapshots: u64,
    pub sources: u64,
    pub queue: bool,
    pub settings: u64,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RetentionResult {
    pub runs: u64,
    pub snapshots: u64,
    pub sources: u64,
    pub deleted_runs: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DataStats {
    pub runs: u64,
    pub rows: u64,
    pub snapshots: u64,
    pub sources: u64,
    pub owner_bytes: u64,
    pub run_bytes: u64,
    pub source_bytes: u64,
    pub snapshot_bytes: u64,
    pub settings_bytes: u64,
    pub queue_bytes: u64,
    pub database_bytes: u64,
    pub disk_bytes: u64,
    pub retention_days: u64,
    pub oldest_at: Option<i64>,
    pub newest_at: Option<i64>,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreResult {
    pub runs: u64,
    pub snapshots: u64,
    pub sources: u64,
    pub queue: bool,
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
            (0, 0) | (SQLITE_APPLICATION_ID, 1) | (SQLITE_APPLICATION_ID, 2)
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
                 CREATE TABLE IF NOT EXISTS settings (
                   scope TEXT NOT NULL,
                   key TEXT NOT NULL,
                   body BLOB NOT NULL,
                   PRIMARY KEY (scope, key)
                 ) STRICT;
                 CREATE TABLE IF NOT EXISTS file_queues (
                    owner TEXT NOT NULL PRIMARY KEY,
                    body BLOB NOT NULL
                  ) STRICT;
                  CREATE TABLE IF NOT EXISTS export_logs (
                    owner TEXT NOT NULL,
                    id TEXT NOT NULL,
                    format TEXT NOT NULL,
                    source_name TEXT NOT NULL,
                    exported_us INTEGER NOT NULL CHECK (exported_us >= 0),
                    row_count INTEGER NOT NULL CHECK (row_count >= 0),
                    PRIMARY KEY (owner, id)
                  ) STRICT;
                  CREATE INDEX IF NOT EXISTS export_logs_order ON export_logs(owner, exported_us DESC, id DESC);
                 PRAGMA application_id = {SQLITE_APPLICATION_ID};
                 PRAGMA user_version = {SCHEMA_VERSION};
                 COMMIT;"
            ))
            .map_err(|_| storage())?;
        Ok(Self {
            connection: Mutex::new(connection),
            path: path.to_path_buf(),
        })
    }

    pub fn save_source(&self, owner: &str, hash: &str, bytes: &[u8]) -> ApiResult<()> {
        check_owner(owner)?;
        check_hash(hash)?;
        if bytes.is_empty() || bytes.len() > MAX_SOURCE {
            return Err(invalid("Tệp nguồn phải khác rỗng và không vượt quá 24 MB."));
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

    /// P1 history paging/filtering. The SQL page is bounded and all filtering is
    /// performed only on compact decrypted headers, never on clinical row bodies.
    pub fn list_runs_page(
        &self,
        owner: &str,
        offset: usize,
        limit: usize,
        needle: &str,
        tool: Option<crate::domain::Tool>,
        phase: Option<Phase>,
    ) -> ApiResult<(Vec<RunHeader>, u64)> {
        check_owner(owner)?;
        if limit == 0 || limit > 200 || offset > 1_000_000 || needle.len() > 256 {
            return Err(invalid("Thông số lịch sử không hợp lệ."));
        }
        let connection = self.lock()?;
        let mut query = connection
            .prepare("SELECT id,body FROM runs WHERE owner = ?1 ORDER BY modified_us DESC,id DESC")
            .map_err(|_| storage())?;
        let mut rows = query.query(params![owner]).map_err(|_| storage())?;
        let needle = needle.trim().to_lowercase();
        let mut headers = Vec::new();
        let mut total = 0u64;
        while let Some(row) = rows.next().map_err(|_| storage())? {
            let id: String = row.get(0).map_err(|_| storage())?;
            check_id(&id).map_err(|_| storage())?;
            let header = read_header(row, 1, owner, &id)?;
            if tool.is_some_and(|tool| header.tool != tool)
                || phase.is_some_and(|phase| header.phase != phase)
            {
                continue;
            }
            if !needle.is_empty()
                && !header.source_name.to_lowercase().contains(&needle)
                && !header.id.to_lowercase().contains(&needle)
            {
                continue;
            }
            total = total.saturating_add(1);
            if headers.len() < limit && total > offset as u64 {
                headers.push(header);
            }
        }
        Ok((headers, total))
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
        let mut connection = self.lock()?;
        let tx = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|_| storage())?;
        let moved = tx
            .execute(
                "DELETE FROM admin_snapshots WHERE owner = ?1 AND id = ?2",
                params![owner, id],
            )
            .map_err(|_| storage())?;
        if moved != 1 {
            return Ok(false);
        }
        tx.commit().map_err(|_| storage())?;
        Ok(true)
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

    /// Delete one run and its encrypted rows. Administrative snapshots are separate
    /// and never touched here. The original source copy is pruned only when no run
    /// or queue of this account references it.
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
        tx.execute(
            "DELETE FROM runs WHERE owner = ?1 AND id = ?2",
            params![owner, id],
        )
        .map_err(|_| storage())?;
        if let Some(hash) = header.source_hash.as_deref()
            && !run_source_is_referenced(&tx, owner, hash)?
        {
            tx.execute(
                "DELETE FROM sources WHERE owner = ?1 AND fingerprint = ?2",
                params![owner, hash],
            )
            .map_err(|_| storage())?;
        }
        tx.commit().map_err(|_| storage())?;
        Ok(true)
    }

    /// Delete several runs in one transaction.
    pub fn delete_runs(&self, owner: &str, ids: &[String]) -> ApiResult<u64> {
        check_owner(owner)?;
        if ids.is_empty() || ids.len() > 5_000 {
            return Err(invalid("Danh sách lô cần xóa không hợp lệ."));
        }
        let mut unique = BTreeSet::new();
        for id in ids {
            check_id(id)?;
            unique.insert(id.as_str());
        }
        let mut connection = self.lock()?;
        let tx = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|_| storage())?;
        let mut moved = 0u64;
        let mut hashes = BTreeSet::new();
        for id in unique {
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
            if let Some(header) = header {
                tx.execute(
                    "DELETE FROM runs WHERE owner = ?1 AND id = ?2",
                    params![owner, id],
                )
                .map_err(|_| storage())?;
                moved += 1;
                if let Some(hash) = header.source_hash {
                    hashes.insert(hash);
                }
            }
        }
        for hash in &hashes {
            if !run_source_is_referenced(&tx, owner, hash)? {
                tx.execute(
                    "DELETE FROM sources WHERE owner = ?1 AND fingerprint = ?2",
                    params![owner, hash],
                )
                .map_err(|_| storage())?;
            }
        }
        tx.commit().map_err(|_| storage())?;
        Ok(moved)
    }

    pub fn get_setting<T: DeserializeOwned>(
        &self,
        scope: &str,
        key: &str,
    ) -> ApiResult<Option<T>> {
        let connection = self.lock()?;
        read_setting(&connection, scope, key)
    }

    pub fn set_setting<T: Serialize>(&self, scope: &str, key: &str, value: &T) -> ApiResult<()> {
        let connection = self.lock()?;
        write_setting(&connection, scope, key, value)
    }

    pub fn telemetry_enabled(&self) -> ApiResult<bool> {
        Ok(self
            .get_setting::<bool>(DEVICE_SCOPE, TELEMETRY_KEY)?
            .unwrap_or(true))
    }

    pub fn set_telemetry_enabled(&self, enabled: bool) -> ApiResult<()> {
        self.set_setting(DEVICE_SCOPE, TELEMETRY_KEY, &enabled)
    }

    pub fn retention_days(&self, owner: &str) -> ApiResult<u64> {
        check_owner(owner)?;
        let connection = self.lock()?;
        read_retention_days(&connection, owner)
    }

    pub fn set_retention_days(&self, owner: &str, days: u64) -> ApiResult<()> {
        check_owner(owner)?;
        if days > MAX_RETENTION_DAYS {
            return Err(invalid("Số ngày lưu dữ liệu không hợp lệ."));
        }
        let connection = self.lock()?;
        write_setting(&connection, owner, RETENTION_KEY, &days)
    }

    pub fn purge_on_logout(&self, owner: &str) -> ApiResult<bool> {
        check_owner(owner)?;
        let connection = self.lock()?;
        Ok(read_setting::<bool>(&connection, owner, PURGE_ON_LOGOUT_KEY)?.unwrap_or(false))
    }

    pub fn set_purge_on_logout(&self, owner: &str, enabled: bool) -> ApiResult<()> {
        check_owner(owner)?;
        let connection = self.lock()?;
        write_setting(&connection, owner, PURGE_ON_LOGOUT_KEY, &enabled)
    }

    /// Offline grace window in hours; zero disables grace. Bounded to 24–72 hours
    /// when enabled so a client setting can never extend a license indefinitely.
    pub fn offline_grace_hours(&self) -> ApiResult<u64> {
        let hours = self
            .get_setting::<u64>(DEVICE_SCOPE, OFFLINE_GRACE_KEY)?
            .unwrap_or(72);
        Ok(if hours <= 72 { hours } else { 72 })
    }

    pub fn set_offline_grace_hours(&self, hours: u64) -> ApiResult<()> {
        if hours != 0 && !(24..=72).contains(&hours) {
            return Err(invalid("Thời gian ngoại tuyến phải từ 24 đến 72 giờ."));
        }
        self.set_setting(DEVICE_SCOPE, OFFLINE_GRACE_KEY, &hours)
    }

    pub fn save_file_queue<T: Serialize>(&self, owner: &str, queue: &T) -> ApiResult<()> {
        check_owner(owner)?;
        let body = seal(queue, "file-queue", owner, "", None, MAX_FILE_QUEUE)?;
        self.lock()?
            .execute(
                "INSERT INTO file_queues(owner,body) VALUES (?1,?2)
                 ON CONFLICT(owner) DO UPDATE SET body = excluded.body",
                params![owner, body],
            )
            .map_err(|_| storage())?;
        Ok(())
    }

    /// A damaged or unreadable persisted queue is discarded, never fatal to login.
    pub fn load_file_queue<T: DeserializeOwned>(&self, owner: &str) -> ApiResult<Option<T>> {
        check_owner(owner)?;
        let connection = self.lock()?;
        let raw = {
            let mut query = connection
                .prepare("SELECT body FROM file_queues WHERE owner = ?1")
                .map_err(|_| storage())?;
            let mut rows = query.query(params![owner]).map_err(|_| storage())?;
            let Some(row) = rows.next().map_err(|_| storage())? else {
                return Ok(None);
            };
            match row.get_ref(0).map_err(|_| storage())? {
                ValueRef::Blob(bytes)
                    if !bytes.is_empty() && bytes.len() <= MAX_FILE_QUEUE + DPAPI_OVERHEAD =>
                {
                    Some(bytes.to_vec())
                }
                _ => None,
            }
        };
        let parsed = raw.and_then(|bytes| {
            let plain = unprotect(
                &bytes,
                &entropy("file-queue", owner, "", None),
                MAX_FILE_QUEUE,
            )
            .ok()?;
            serde_json::from_slice::<T>(&plain).ok()
        });
        if parsed.is_none() {
            connection
                .execute(
                    "DELETE FROM file_queues WHERE owner = ?1",
                    params![owner],
                )
                .map_err(|_| storage())?;
        }
        Ok(parsed)
    }

    pub fn clear_file_queue(&self, owner: &str) -> ApiResult<bool> {
        check_owner(owner)?;
        self.lock()?
            .execute(
                "DELETE FROM file_queues WHERE owner = ?1",
                params![owner],
            )
            .map(|changed| changed == 1)
            .map_err(|_| storage())
    }

    pub fn stats(&self, owner: &str) -> ApiResult<DataStats> {
        check_owner(owner)?;
        let connection = self.lock()?;
        let count = |sql: &str| -> ApiResult<u64> {
            connection
                .query_row(sql, params![owner], |row| row.get::<_, i64>(0))
                .map(|value| value.max(0) as u64)
                .map_err(|_| storage())
        };
        let runs = count("SELECT count(*) FROM runs WHERE owner = ?1")?;
        let rows = count("SELECT count(*) FROM run_rows WHERE owner = ?1")?;
        let snapshots = count("SELECT count(*) FROM admin_snapshots WHERE owner = ?1")?;
        let sources = count("SELECT count(*) FROM sources WHERE owner = ?1")?;
        let owner_bytes: i64 = connection
            .query_row(
                "SELECT
                   COALESCE((SELECT sum(length(body)) FROM sources WHERE owner = ?1), 0)
                 + COALESCE((SELECT sum(length(body)) FROM runs WHERE owner = ?1), 0)
                 + COALESCE((SELECT sum(length(body)) FROM run_rows WHERE owner = ?1), 0)
                 + COALESCE((SELECT sum(length(metadata) + length(body)) FROM admin_snapshots WHERE owner = ?1), 0)
                 + COALESCE((SELECT sum(length(body)) FROM settings WHERE scope = ?1), 0)
                 + COALESCE((SELECT sum(length(body)) FROM file_queues WHERE owner = ?1), 0)
                 + COALESCE((SELECT sum(length(format) + length(source_name) + length(id)) FROM export_logs WHERE owner = ?1), 0)",
                params![owner],
                |row| row.get(0),
            )
            .map_err(|_| storage())?;
        let page_count: i64 = connection
            .query_row("PRAGMA page_count", [], |row| row.get(0))
            .map_err(|_| storage())?;
        let page_size: i64 = connection
            .query_row("PRAGMA page_size", [], |row| row.get(0))
            .map_err(|_| storage())?;
        let database_bytes = (page_count.max(0) as u64).saturating_mul(page_size.max(0) as u64);
        let disk_bytes = [self.path.clone(), sidecar(&self.path, "-wal"), sidecar(&self.path, "-shm")]
            .into_iter()
            .filter_map(|path| fs::metadata(path).ok())
            .map(|meta| meta.len())
            .sum();
        let retention_days = read_retention_days(&connection, owner)?;
        let sum_bytes = |sql: &str| -> ApiResult<u64> {
            connection
                .query_row(sql, params![owner], |row| row.get::<_, i64>(0))
                .map(|value| value.max(0) as u64)
                .map_err(|_| storage())
        };
        let run_bytes = sum_bytes(
            "SELECT COALESCE((SELECT sum(length(body)) FROM runs WHERE owner = ?1),0)
             + COALESCE((SELECT sum(length(body)) FROM run_rows WHERE owner = ?1),0)",
        )?;
        let source_bytes = sum_bytes("SELECT COALESCE(sum(length(body)),0) FROM sources WHERE owner = ?1")?;
        let snapshot_bytes = sum_bytes(
            "SELECT COALESCE(sum(length(metadata)+length(body)),0)
             FROM admin_snapshots WHERE owner = ?1",
        )?;
        let settings_bytes = sum_bytes("SELECT COALESCE(sum(length(body)),0) FROM settings WHERE scope = ?1")?;
        let queue_bytes = sum_bytes("SELECT COALESCE(sum(length(body)),0) FROM file_queues WHERE owner = ?1")?;
        let oldest_at = connection
            .query_row(
                "SELECT min(modified_us)/1000 FROM runs WHERE owner = ?1",
                params![owner],
                |row| row.get::<_, Option<i64>>(0),
            )
            .map_err(|_| storage())?;
        let newest_at = connection
            .query_row(
                "SELECT max(modified_us)/1000 FROM runs WHERE owner = ?1",
                params![owner],
                |row| row.get::<_, Option<i64>>(0),
            )
            .map_err(|_| storage())?;
        Ok(DataStats {
            runs,
            rows,
            snapshots,
            sources,
            owner_bytes: owner_bytes.max(0) as u64,
            run_bytes,
            source_bytes,
            snapshot_bytes,
            settings_bytes,
            queue_bytes,
            database_bytes,
            disk_bytes,
            retention_days,
            oldest_at,
            newest_at,
        })
    }

    pub fn purge(&self, owner: &str, kind: PurgeKind) -> ApiResult<PurgeResult> {
        check_owner(owner)?;
        let mut connection = self.lock()?;
        let tx = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|_| storage())?;
        let delete_runs = matches!(kind, PurgeKind::History | PurgeKind::All);
        let delete_snapshots = matches!(kind, PurgeKind::Snapshots | PurgeKind::All);
        let runs = if delete_runs {
            tx.execute("DELETE FROM runs WHERE owner = ?1", params![owner])
                .map_err(|_| storage())? as u64
        } else {
            0
        };
        let snapshots = if delete_snapshots {
            tx.execute(
                "DELETE FROM admin_snapshots WHERE owner = ?1",
                params![owner],
            )
            .map_err(|_| storage())? as u64
        } else {
            0
        };
        let sources = if delete_runs {
            tx.execute("DELETE FROM sources WHERE owner = ?1", params![owner])
                .map_err(|_| storage())? as u64
        } else {
            0
        };
        let queue = if delete_runs {
            tx.execute(
                "DELETE FROM file_queues WHERE owner = ?1",
                params![owner],
            )
            .map_err(|_| storage())?
                == 1
        } else {
            false
        };
        if matches!(kind, PurgeKind::History | PurgeKind::All) {
            tx.execute("DELETE FROM export_logs WHERE owner = ?1", params![owner])
                .map_err(|_| storage())?;
        }
        let settings = if matches!(kind, PurgeKind::All) {
            tx.execute("DELETE FROM settings WHERE scope = ?1", params![owner])
                .map_err(|_| storage())? as u64
        } else {
            0
        };
        tx.commit().map_err(|_| storage())?;
        Ok(PurgeResult {
            runs,
            snapshots,
            sources,
            queue,
            settings,
        })
    }

    pub fn record_export(&self, owner: &str, format: &str, source_name: &str, row_count: usize) -> ApiResult<()> {
        check_owner(owner)?;
        if !matches!(format, "csv" | "xlsx" | "pdf")
            || source_name.len() > 2048
            || row_count > 100_000
        {
            return Err(invalid("Thông tin nhật ký xuất không hợp lệ."));
        }
        self.lock()?
            .execute(
                "INSERT INTO export_logs(owner,id,format,source_name,exported_us,row_count)
                 VALUES (?1,?2,?3,?4,?5,?6)",
                params![owner, Uuid::new_v4().to_string(), format, source_name, modified_us(), i64::try_from(row_count).unwrap_or(i64::MAX)],
            )
            .map_err(|_| storage())?;
        Ok(())
    }

    pub fn list_exports(&self, owner: &str) -> ApiResult<Vec<crate::models::ExportLog>> {
        check_owner(owner)?;
        let connection = self.lock()?;
        let mut query = connection
            .prepare("SELECT id,format,source_name,exported_us,row_count FROM export_logs
                      WHERE owner = ?1 ORDER BY exported_us DESC,id DESC LIMIT 1000")
            .map_err(|_| storage())?;
        let mut rows = query.query(params![owner]).map_err(|_| storage())?;
        let mut entries = Vec::new();
        while let Some(row) = rows.next().map_err(|_| storage())? {
            entries.push(crate::models::ExportLog {
                id: row.get(0).map_err(|_| storage())?,
                format: row.get(1).map_err(|_| storage())?,
                source_name: row.get(2).map_err(|_| storage())?,
                exported_at: row.get::<_, i64>(3).map_err(|_| storage())? / 1000,
                row_count: row.get::<_, i64>(4).map_err(|_| storage())?.max(0) as u64,
            });
        }
        Ok(entries)
    }

    pub fn prune_retention(&self, owner: &str, days: u64) -> ApiResult<RetentionResult> {
        check_owner(owner)?;
        if days > MAX_RETENTION_DAYS {
            return Err(invalid("Số ngày lưu dữ liệu không hợp lệ."));
        }
        if days == 0 {
            return Ok(RetentionResult::default());
        }
        let window_us = i64::try_from(days)
            .ok()
            .and_then(|days| days.checked_mul(86_400_000_000))
            .ok_or_else(|| invalid("Số ngày lưu dữ liệu không hợp lệ."))?;
        let cutoff = modified_us().saturating_sub(window_us);
        let mut connection = self.lock()?;
        let tx = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|_| storage())?;
        let mut deleted_runs = Vec::new();
        {
            let mut query = tx
                .prepare(
                    "SELECT id, body FROM runs
                     WHERE owner = ?1 AND modified_us < ?2 ORDER BY modified_us, id",
                )
                .map_err(|_| storage())?;
            let mut rows = query.query(params![owner, cutoff]).map_err(|_| storage())?;
            while let Some(row) = rows.next().map_err(|_| storage())? {
                let id: String = row.get(0).map_err(|_| storage())?;
                check_id(&id)?;
                let header = read_header(row, 1, owner, &id)?;
                if header.owner != owner || header.id != id {
                    return Err(storage());
                }
                deleted_runs.push(id);
            }
        }
        let runs = if deleted_runs.is_empty() {
            0
        } else {
            tx.execute(
                "DELETE FROM runs WHERE owner = ?1 AND modified_us < ?2",
                params![owner, cutoff],
            )
            .map_err(|_| storage())? as u64
        };
        let snapshots = tx
            .execute(
                "DELETE FROM admin_snapshots WHERE owner = ?1 AND saved_us < ?2",
                params![owner, cutoff],
            )
            .map_err(|_| storage())? as u64;
        tx.execute(
            "DELETE FROM export_logs WHERE owner = ?1 AND exported_us < ?2",
            params![owner, cutoff],
        )
        .map_err(|_| storage())?;
        let mut referenced: BTreeSet<String> = BTreeSet::new();
        {
            let mut query = tx
                .prepare("SELECT id, body FROM runs WHERE owner = ?1")
                .map_err(|_| storage())?;
            let mut rows = query.query(params![owner]).map_err(|_| storage())?;
            while let Some(row) = rows.next().map_err(|_| storage())? {
                let id: String = row.get(0).map_err(|_| storage())?;
                check_id(&id)?;
                let header = read_header(row, 1, owner, &id)?;
                if let Some(hash) = header.source_hash {
                    referenced.insert(hash);
                }
            }
        }
        referenced.extend(queued_source_hashes(&tx, owner));
        let mut sources = 0u64;
        {
            let mut query = tx
                .prepare("SELECT fingerprint FROM sources WHERE owner = ?1")
                .map_err(|_| storage())?;
            let mut rows = query.query(params![owner]).map_err(|_| storage())?;
            let mut stale = Vec::new();
            while let Some(row) = rows.next().map_err(|_| storage())? {
                let hash: String = row.get(0).map_err(|_| storage())?;
                check_hash(&hash)?;
                if !referenced.contains(&hash) {
                    stale.push(hash);
                }
            }
            for hash in stale {
                sources += tx
                    .execute(
                        "DELETE FROM sources WHERE owner = ?1 AND fingerprint = ?2",
                        params![owner, hash],
                    )
                    .map_err(|_| storage())? as u64;
            }
        }
        tx.commit().map_err(|_| storage())?;
        Ok(RetentionResult {
            runs,
            snapshots,
            sources,
            deleted_runs,
        })
    }

    pub fn backup(&self, destination: &Path, password: Option<&str>) -> ApiResult<()> {
        let destination_name = destination
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| invalid("Đường dẫn sao lưu không hợp lệ."))?;
        if destination_name.is_empty() {
            return Err(invalid("Đường dẫn sao lưu không hợp lệ."));
        }
        let destination_norm = absolute_norm(destination)?;
        for live in [
            self.path.clone(),
            sidecar(&self.path, "-wal"),
            sidecar(&self.path, "-shm"),
        ] {
            if absolute_norm(&live).is_ok_and(|path| path == destination_norm) {
                return Err(invalid("Không ghi đè cơ sở dữ liệu đang dùng."));
            }
        }
        if destination.is_dir() {
            return Err(invalid("Đường dẫn sao lưu không hợp lệ."));
        }
        let parent = destination
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let temp = parent.join(format!(".medinet-backup-{}.tmp", Uuid::new_v4()));
        let sealed_temp = parent.join(format!(".medinet-backup-{}.tmp", Uuid::new_v4()));
        let temp_str = temp
            .to_str()
            .ok_or_else(|| invalid("Đường dẫn sao lưu không hợp lệ."))?;
        let connection = self.lock()?;
        let result = (|| -> ApiResult<()> {
            connection
                .execute("VACUUM INTO ?1", params![temp_str])
                .map_err(|_| storage())?;
            validate_backup_file(&temp)?;
            let output = match password {
                Some(password) => {
                    // Remove the plaintext snapshot as soon as it is read: no clear copy
                    // may outlive this call on either the success or the failure path.
                    let plain = fs::read(&temp).map_err(|_| storage())?;
                    let _ = fs::remove_file(&temp);
                    let sealed = crate::crypto::encrypt(&plain, "medcat.sqlite3", password)?;
                    fs::write(&sealed_temp, sealed).map_err(|_| storage())?;
                    sealed_temp.as_path()
                }
                None => temp.as_path(),
            };
            if destination.exists() {
                if destination.is_dir() {
                    return Err(invalid("Đường dẫn sao lưu không hợp lệ."));
                }
                fs::remove_file(destination).map_err(|_| storage())?;
            }
            fs::rename(output, destination).map_err(|_| storage())?;
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temp);
            let _ = fs::remove_file(&sealed_temp);
        }
        result
    }

    /// Replace only the signed-in account's data from a validated backup. Device-scoped
    /// settings (telemetry choice) and other accounts are left untouched. Backups
    /// sealed with a password are decrypted to a short-lived temp database next to the
    /// live store and removed in every path; legacy plaintext backups need no password.
    pub fn restore(
        &self,
        source: &Path,
        owner: &str,
        password: Option<&str>,
    ) -> ApiResult<RestoreResult> {
        check_owner(owner)?;
        if !source.is_file() {
            return Err(invalid("Không tìm thấy tệp sao lưu."));
        }
        let source_norm = absolute_norm(source)?;
        for live in [
            self.path.clone(),
            sidecar(&self.path, "-wal"),
            sidecar(&self.path, "-shm"),
        ] {
            if absolute_norm(&live).is_ok_and(|path| path == source_norm) {
                return Err(invalid("Không khôi phục từ tệp đang mở."));
            }
        }
        let decrypted: Option<PathBuf> = match sealed_backup_bytes(source)? {
            Some(bytes) => {
                let password = password.ok_or_else(|| {
                    invalid("Tệp sao lưu này được mã hóa bằng mật khẩu; hãy nhập mật khẩu.")
                })?;
                let (plain, _) = crate::crypto::decrypt(&bytes, password)?;
                let parent = self
                    .path
                    .parent()
                    .filter(|parent| !parent.as_os_str().is_empty())
                    .unwrap_or_else(|| Path::new("."));
                let temp = parent.join(format!(".medinet-restore-{}.tmp", Uuid::new_v4()));
                fs::write(&temp, plain).map_err(|_| storage())?;
                Some(temp)
            }
            None => None,
        };
        let effective = decrypted.as_deref().unwrap_or(source);
        let source_str = effective
            .to_str()
            .filter(|path| !path.is_empty())
            .ok_or_else(|| invalid("Đường dẫn sao lưu không hợp lệ."))?;
        let mut connection = self.lock()?;
        if connection
            .execute("ATTACH DATABASE ?1 AS restore_src", params![source_str])
            .is_err()
        {
            if let Some(temp) = &decrypted {
                let _ = fs::remove_file(temp);
            }
            return Err(storage());
        }
        let result = (|| -> ApiResult<RestoreResult> {
            let application_id: i32 = connection
                .query_row("PRAGMA restore_src.application_id", [], |row| row.get(0))
                .map_err(|_| storage())?;
            let version: i32 = connection
                .query_row("PRAGMA restore_src.user_version", [], |row| row.get(0))
                .map_err(|_| storage())?;
            if application_id != SQLITE_APPLICATION_ID || !(1..=SCHEMA_VERSION).contains(&version) {
                return Err(storage());
            }
            let mut tables = vec!["sources", "runs", "run_rows", "admin_snapshots"];
            if version >= 2 {
                tables.extend(["settings", "file_queues", "export_logs"]);
            }
            for table in tables {
                let exists: i64 = connection
                    .query_row(
                        "SELECT count(*) FROM restore_src.sqlite_master
                         WHERE type = 'table' AND name = ?1",
                        params![table],
                        |row| row.get(0),
                    )
                    .map_err(|_| storage())?;
                if exists != 1 {
                    return Err(storage());
                }
            }
            let integrity: String = connection
                .query_row("PRAGMA restore_src.integrity_check", [], |row| row.get(0))
                .map_err(|_| storage())?;
            if !integrity.eq_ignore_ascii_case("ok") {
                return Err(storage());
            }
            validate_restore_owner(&connection, owner, version)?;
            let runs: i64 = connection
                .query_row(
                    "SELECT count(*) FROM restore_src.runs WHERE owner = ?1",
                    params![owner],
                    |row| row.get(0),
                )
                .map_err(|_| storage())?;
            let snapshots: i64 = connection
                .query_row(
                    "SELECT count(*) FROM restore_src.admin_snapshots WHERE owner = ?1",
                    params![owner],
                    |row| row.get(0),
                )
                .map_err(|_| storage())?;
            let sources: i64 = connection
                .query_row(
                    "SELECT count(*) FROM restore_src.sources WHERE owner = ?1",
                    params![owner],
                    |row| row.get(0),
                )
                .map_err(|_| storage())?;
            let queue = if version >= 2 {
                connection
                    .query_row(
                        "SELECT count(*) FROM restore_src.file_queues WHERE owner = ?1",
                        params![owner],
                        |row| row.get::<_, i64>(0),
                    )
                    .map_err(|_| storage())?
                    == 1
            } else {
                false
            };
            let tx = connection
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(|_| storage())?;
            tx.execute("DELETE FROM runs WHERE owner = ?1", params![owner])
                .map_err(|_| storage())?;
            tx.execute("DELETE FROM sources WHERE owner = ?1", params![owner])
                .map_err(|_| storage())?;
            tx.execute(
                "DELETE FROM admin_snapshots WHERE owner = ?1",
                params![owner],
            )
            .map_err(|_| storage())?;
            tx.execute("DELETE FROM file_queues WHERE owner = ?1", params![owner])
                .map_err(|_| storage())?;
            tx.execute("DELETE FROM settings WHERE scope = ?1", params![owner])
                .map_err(|_| storage())?;
            tx.execute("DELETE FROM export_logs WHERE owner = ?1", params![owner])
                .map_err(|_| storage())?;
            tx.execute(
                "INSERT INTO sources(owner,fingerprint,body)
                 SELECT owner,fingerprint,body FROM restore_src.sources WHERE owner = ?1",
                params![owner],
            )
            .map_err(|_| storage())?;
            tx.execute(
                "INSERT INTO runs(owner,id,modified_us,row_count,row_bytes,body)
                 SELECT owner,id,modified_us,row_count,row_bytes,body
                 FROM restore_src.runs WHERE owner = ?1",
                params![owner],
            )
            .map_err(|_| storage())?;
            tx.execute(
                "INSERT INTO run_rows(owner,id,ordinal,body)
                 SELECT owner,id,ordinal,body FROM restore_src.run_rows WHERE owner = ?1",
                params![owner],
            )
            .map_err(|_| storage())?;
            tx.execute(
                "INSERT INTO admin_snapshots(owner,id,selection,saved_us,metadata,body)
                 SELECT owner,id,selection,saved_us,metadata,body
                 FROM restore_src.admin_snapshots WHERE owner = ?1",
                params![owner],
            )
            .map_err(|_| storage())?;
            if version >= 2 {
                tx.execute(
                    "INSERT INTO file_queues(owner,body)
                     SELECT owner,body FROM restore_src.file_queues WHERE owner = ?1",
                    params![owner],
                )
                .map_err(|_| storage())?;
                tx.execute(
                    "INSERT INTO settings(scope,key,body)
                     SELECT scope,key,body FROM restore_src.settings WHERE scope = ?1",
                    params![owner],
                )
                .map_err(|_| storage())?;
                tx.execute(
                    "INSERT INTO export_logs(owner,id,format,source_name,exported_us,row_count)
                     SELECT owner,id,format,source_name,exported_us,row_count
                     FROM restore_src.export_logs WHERE owner = ?1",
                    params![owner],
                )
                .map_err(|_| storage())?;
            }
            tx.commit().map_err(|_| storage())?;
            Ok(RestoreResult {
                runs: runs.max(0) as u64,
                snapshots: snapshots.max(0) as u64,
                sources: sources.max(0) as u64,
                queue,
            })
        })();
        let detach = connection
            .execute("DETACH DATABASE restore_src", [])
            .map_err(|_| storage());
        if let Some(temp) = &decrypted {
            // The decrypted temp database must not outlive the restore attempt.
            let _ = fs::remove_file(temp);
        }
        match (result, detach) {
            (Ok(value), Ok(_)) => Ok(value),
            (Err(error), _) | (_, Err(error)) => Err(error),
        }
    }

    fn lock(&self) -> ApiResult<MutexGuard<'_, Connection>> {
        self.connection.lock().map_err(|_| storage())
    }
}

fn sidecar(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

fn run_source_is_referenced(connection: &Connection, owner: &str, hash: &str) -> ApiResult<bool> {
    check_hash(hash)?;
    let mut query = connection
        .prepare("SELECT id, body FROM runs WHERE owner = ?1")
        .map_err(|_| storage())?;
    let mut rows = query.query(params![owner]).map_err(|_| storage())?;
    while let Some(row) = rows.next().map_err(|_| storage())? {
        let id: String = row.get(0).map_err(|_| storage())?;
        check_id(&id)?;
        let header = read_header(row, 1, owner, &id)?;
        if header.source_hash.as_deref() == Some(hash) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn absolute_norm(path: &Path) -> ApiResult<String> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let name = path
        .file_name()
        .ok_or_else(|| invalid("Đường dẫn tệp không hợp lệ."))?;
    let parent = fs::canonicalize(parent).map_err(|_| invalid("Thư mục không tồn tại."))?;
    let joined = parent.join(name).to_string_lossy().to_string();
    Ok(if cfg!(windows) {
        joined.to_lowercase()
    } else {
        joined
    })
}

fn check_setting_scope(scope: &str) -> ApiResult<()> {
    if scope != DEVICE_SCOPE && !valid_hash(scope) {
        return Err(invalid("Phạm vi cài đặt không hợp lệ."));
    }
    Ok(())
}

fn check_setting_key(key: &str) -> ApiResult<()> {
    if key.is_empty()
        || key.len() > 64
        || !key
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
    {
        return Err(invalid("Khóa cài đặt không hợp lệ."));
    }
    Ok(())
}

fn read_setting<T: DeserializeOwned>(
    connection: &Connection,
    scope: &str,
    key: &str,
) -> ApiResult<Option<T>> {
    check_setting_scope(scope)?;
    check_setting_key(key)?;
    let mut query = connection
        .prepare("SELECT body FROM settings WHERE scope = ?1 AND key = ?2")
        .map_err(|_| storage())?;
    let mut rows = query
        .query(params![scope, key])
        .map_err(|_| storage())?;
    let Some(row) = rows.next().map_err(|_| storage())? else {
        return Ok(None);
    };
    let ciphertext = blob(row, 0, MAX_SETTING)?;
    unseal(ciphertext, "setting", scope, key, None, MAX_SETTING).map(Some)
}

fn write_setting<T: Serialize>(
    connection: &Connection,
    scope: &str,
    key: &str,
    value: &T,
) -> ApiResult<()> {
    check_setting_scope(scope)?;
    check_setting_key(key)?;
    let body = seal(value, "setting", scope, key, None, MAX_SETTING)?;
    connection
        .execute(
            "INSERT INTO settings(scope,key,body) VALUES (?1,?2,?3)
             ON CONFLICT(scope,key) DO UPDATE SET body = excluded.body",
            params![scope, key, body],
        )
        .map_err(|_| storage())?;
    Ok(())
}

fn read_retention_days(connection: &Connection, owner: &str) -> ApiResult<u64> {
    match read_setting::<u64>(connection, owner, RETENTION_KEY)? {
        Some(days) if days <= MAX_RETENTION_DAYS => Ok(days),
        Some(_) => Err(storage()),
        None => Ok(0),
    }
}

fn queued_source_hashes(connection: &Connection, owner: &str) -> BTreeSet<String> {
    let mut hashes = BTreeSet::new();
    let Ok(ciphertext) = connection
        .query_row(
            "SELECT body FROM file_queues WHERE owner = ?1",
            params![owner],
            |row| match row.get_ref(0) {
                Ok(ValueRef::Blob(bytes)) => Ok(Some(bytes.to_vec())),
                Ok(_) => Ok(None),
                Err(_) => Err(rusqlite::Error::InvalidQuery),
            },
        )
        .optional()
    else {
        return hashes;
    };
    let Some(Some(ciphertext)) = ciphertext else {
        return hashes;
    };
    if ciphertext.is_empty() || ciphertext.len() > MAX_FILE_QUEUE + DPAPI_OVERHEAD {
        return hashes;
    }
    let Ok(plain) = unprotect(
        &ciphertext,
        &entropy("file-queue", owner, "", None),
        MAX_FILE_QUEUE,
    ) else {
        return hashes;
    };
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(&plain) else {
        return hashes;
    };
    if let Some(runs) = value.get("runs").and_then(serde_json::Value::as_array) {
        for run in runs {
            if let Some(hash) = run
                .get("header")
                .and_then(|header| header.get("sourceHash"))
                .and_then(serde_json::Value::as_str)
                .filter(|hash| valid_hash(hash))
            {
                hashes.insert(hash.to_string());
            }
        }
    }
    hashes
}

/// Read a password-sealed MedCat backup, or `None` for a legacy plaintext SQLite file.
/// Only the header is sniffed first so plaintext backups are never loaded into memory.
fn sealed_backup_bytes(path: &Path) -> ApiResult<Option<Vec<u8>>> {
    use std::io::Read as _;
    let fail = || invalid("Không đọc được tệp sao lưu.");
    let mut file = fs::File::open(path).map_err(|_| fail())?;
    let mut header = [0u8; 64];
    let read = (&mut file)
        .take(header.len() as u64)
        .read(&mut header)
        .map_err(|_| fail())?;
    if !crate::crypto::is_encrypted(&header[..read]) {
        return Ok(None);
    }
    let mut bytes = header.to_vec();
    file.read_to_end(&mut bytes).map_err(|_| fail())?;
    Ok(Some(bytes))
}

fn validate_backup_file(path: &Path) -> ApiResult<()> {
    let connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|_| storage())?;
    let application_id: i32 = connection
        .query_row("PRAGMA application_id", [], |row| row.get(0))
        .map_err(|_| storage())?;
    let version: i32 = connection
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(|_| storage())?;
    if application_id != SQLITE_APPLICATION_ID || !(1..=SCHEMA_VERSION).contains(&version) {
        return Err(storage());
    }
    let integrity: String = connection
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .map_err(|_| storage())?;
    if !integrity.eq_ignore_ascii_case("ok") {
        return Err(storage());
    }
    Ok(())
}

fn validate_restore_owner(connection: &Connection, owner: &str, version: i32) -> ApiResult<()> {
    {
        let mut query = connection
            .prepare("SELECT fingerprint, body FROM restore_src.sources WHERE owner = ?1")
            .map_err(|_| storage())?;
        let mut rows = query.query(params![owner]).map_err(|_| storage())?;
        while let Some(row) = rows.next().map_err(|_| storage())? {
            let hash: String = row.get(0).map_err(|_| storage())?;
            check_hash(&hash)?;
            let ciphertext = blob(row, 1, MAX_SOURCE)?;
            let bytes = unprotect(
                ciphertext,
                &entropy("source", owner, &hash, None),
                MAX_SOURCE,
            )?;
            if bytes.is_empty() || bytes.len() > MAX_SOURCE || fingerprint(&bytes) != hash {
                return Err(storage());
            }
        }
    }
    let mut expected: BTreeMap<String, (u32, u32)> = BTreeMap::new();
    {
        let mut query = connection
            .prepare(
                "SELECT id, row_count, row_bytes, body FROM restore_src.runs WHERE owner = ?1",
            )
            .map_err(|_| storage())?;
        let mut rows = query.query(params![owner]).map_err(|_| storage())?;
        while let Some(row) = rows.next().map_err(|_| storage())? {
            let id: String = row.get(0).map_err(|_| storage())?;
            check_id(&id)?;
            let row_count: u32 = row.get(1).map_err(|_| storage())?;
            let row_bytes: u32 = row.get(2).map_err(|_| storage())?;
            if row_count as usize > MAX_ROWS || row_bytes as usize > MAX_TOTAL_ROWS_BYTES {
                return Err(storage());
            }
            let header = read_header(row, 3, owner, &id)?;
            if header.owner != owner || header.id != id {
                return Err(storage());
            }
            if expected.insert(id, (row_count, row_bytes)).is_some() {
                return Err(storage());
            }
        }
    }
    {
        let mut next: BTreeMap<String, usize> = BTreeMap::new();
        let mut totals: BTreeMap<String, usize> = BTreeMap::new();
        let mut query = connection
            .prepare(
                "SELECT id, ordinal, body FROM restore_src.run_rows
                 WHERE owner = ?1 ORDER BY id, ordinal",
            )
            .map_err(|_| storage())?;
        let mut rows = query.query(params![owner]).map_err(|_| storage())?;
        while let Some(row) = rows.next().map_err(|_| storage())? {
            let id: String = row.get(0).map_err(|_| storage())?;
            check_id(&id)?;
            let Some(&(expected_count, _)) = expected.get(&id) else {
                return Err(storage());
            };
            let ordinal: u32 = row.get(1).map_err(|_| storage())?;
            let position = ordinal as usize;
            if position >= expected_count as usize
                || next.get(&id).copied().unwrap_or(0) != position
            {
                return Err(storage());
            }
            let ciphertext = blob(row, 2, MAX_ROW)?;
            let total = totals
                .get(&id)
                .copied()
                .unwrap_or(0)
                .checked_add(ciphertext.len())
                .filter(|total| *total <= MAX_TOTAL_ROWS_BYTES)
                .ok_or_else(storage)?;
            let _: RunRow = unseal(ciphertext, "row", owner, &id, Some(position), MAX_ROW)?;
            next.insert(id.clone(), position + 1);
            totals.insert(id, total);
        }
        for (id, (expected_count, expected_bytes)) in &expected {
            if next.get(id).copied().unwrap_or(0) != *expected_count as usize
                || totals.get(id).copied().unwrap_or(0) != *expected_bytes as usize
            {
                return Err(storage());
            }
        }
    }
    {
        let mut query = connection
            .prepare(
                "SELECT id, selection, saved_us, metadata, body
                 FROM restore_src.admin_snapshots WHERE owner = ?1",
            )
            .map_err(|_| storage())?;
        let mut rows = query.query(params![owner]).map_err(|_| storage())?;
        while let Some(row) = rows.next().map_err(|_| storage())? {
            let (_info, key) = read_admin_snapshot_info(row, owner)?;
            let _: serde_json::Value = unseal(
                blob(row, 4, MAX_ADMIN_DETAILS)?,
                "admin-snapshot-details",
                owner,
                &key,
                None,
                MAX_ADMIN_DETAILS,
            )?;
        }
    }
    if version >= 2 {
        let mut query = connection
            .prepare("SELECT body FROM restore_src.file_queues WHERE owner = ?1")
            .map_err(|_| storage())?;
        let mut rows = query.query(params![owner]).map_err(|_| storage())?;
        if let Some(row) = rows.next().map_err(|_| storage())? {
            let ciphertext = blob(row, 0, MAX_FILE_QUEUE)?;
            let plain = unprotect(
                ciphertext,
                &entropy("file-queue", owner, "", None),
                MAX_FILE_QUEUE,
            )?;
            let _: serde_json::Value =
                serde_json::from_slice(&plain).map_err(|_| storage())?;
        }
        let mut query = connection
            .prepare(
                "SELECT id, format, source_name, exported_us, row_count FROM restore_src.export_logs WHERE owner = ?1",
            )
            .map_err(|_| storage())?;
        let mut rows = query.query(params![owner]).map_err(|_| storage())?;
        while let Some(row) = rows.next().map_err(|_| storage())? {
            let id: String = row.get(0).map_err(|_| storage())?;
            check_id(&id).map_err(|_| storage())?;
            let format: String = row.get(1).map_err(|_| storage())?;
            let source_name: String = row.get(2).map_err(|_| storage())?;
            let exported_us: i64 = row.get(3).map_err(|_| storage())?;
            let row_count: i64 = row.get(4).map_err(|_| storage())?;
            if !matches!(format.as_str(), "csv" | "xlsx" | "pdf")
                || source_name.len() > 2048
                || exported_us < 0
                || !(0..=100_000).contains(&row_count)
            {
                return Err(storage());
            }
        }
        let mut query = connection
            .prepare(
                "SELECT scope, key, body FROM restore_src.settings WHERE scope = ?1",
            )
            .map_err(|_| storage())?;
        let mut rows = query.query(params![owner]).map_err(|_| storage())?;
        while let Some(row) = rows.next().map_err(|_| storage())? {
            let scope: String = row.get(0).map_err(|_| storage())?;
            let key: String = row.get(1).map_err(|_| storage())?;
            if scope != owner {
                return Err(storage());
            }
            check_setting_key(&key)?;
            let ciphertext = blob(row, 2, MAX_SETTING)?;
            let plain = unprotect(
                ciphertext,
                &entropy("setting", &scope, &key, None),
                MAX_SETTING,
            )?;
            let value: serde_json::Value =
                serde_json::from_slice(&plain).map_err(|_| storage())?;
            if key == RETENTION_KEY
                && !serde_json::from_value::<u64>(value)
                    .is_ok_and(|days| days <= MAX_RETENTION_DAYS)
            {
                return Err(storage());
            }
        }
    }
    Ok(())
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
    fn p1_history_page_is_bounded_filterable_and_owner_scoped() {
        let temp = tempdir().unwrap();
        let store = Store::open(&temp.path().join("jobs.sqlite3")).unwrap();
        let owner = fingerprint(b"account-a");
        let foreign = fingerprint(b"account-b");
        for index in 0..8 {
            let mut run = make_run(&owner, &Uuid::new_v4().to_string());
            run.header.source_name = format!("fixture-{index}.xlsx");
            run.header.phase = if index % 2 == 0 { Phase::Finished } else { Phase::Paused };
            store.create_run(&run.header, &run.rows).unwrap();
        }
        let foreign_run = make_run(&foreign, &Uuid::new_v4().to_string());
        store.create_run(&foreign_run.header, &foreign_run.rows).unwrap();

        let (page, total) = store.list_runs_page(&owner, 0, 3, "fixture-", None, None).unwrap();
        assert_eq!(page.len(), 3);
        assert_eq!(total, 8);
        let (finished, finished_total) = store
            .list_runs_page(&owner, 0, 10, "", None, Some(Phase::Finished))
            .unwrap();
        assert_eq!(finished.len(), 4);
        assert_eq!(finished_total, 4);
        let (foreign_page, foreign_total) = store
            .list_runs_page(&foreign, 0, 10, "", None, None)
            .unwrap();
        assert_eq!(foreign_page.len(), 1);
        assert_eq!(foreign_total, 1);
        assert!(store.list_runs_page(&owner, 0, 0, "", None, None).is_err());
        assert!(store.list_runs_page(&owner, 0, 201, "", None, None).is_err());
    }

    #[test]
    fn p0_settings_queue_retention_and_stats_are_owner_scoped() {
        let temp = tempdir().unwrap();
        let file = temp.path().join("jobs.sqlite3");
        let owner = fingerprint(b"account-a");
        let foreign = fingerprint(b"account-b");
        let store = Store::open(&file).unwrap();

        store.set_telemetry_enabled(false).unwrap();
        assert!(!store.telemetry_enabled().unwrap());
        store.set_retention_days(&owner, 30).unwrap();
        assert_eq!(store.retention_days(&owner).unwrap(), 30);
        assert_eq!(store.retention_days(&foreign).unwrap(), 0);

        #[derive(Serialize, Deserialize, PartialEq, Debug)]
        struct QueueFixture { runs: Vec<String>, seen: Vec<String> }
        let queue = QueueFixture {
            runs: vec![Uuid::new_v4().to_string(), Uuid::new_v4().to_string()],
            seen: vec!["seen".into()],
        };
        store.save_file_queue(&owner, &queue).unwrap();
        assert_eq!(
            store.load_file_queue::<QueueFixture>(&owner).unwrap(),
            Some(queue)
        );
        assert!(store.load_file_queue::<QueueFixture>(&foreign).unwrap().is_none());

        let mut run = make_run(&owner, &Uuid::new_v4().to_string());
        store.create_run(&run.header, &run.rows).unwrap();
        run.header.phase = Phase::Paused;
        let stats = store.stats(&owner).unwrap();
        assert_eq!(stats.runs, 1);
        assert_eq!(stats.rows, 2);
        assert_eq!(stats.retention_days, 30);
        assert!(stats.owner_bytes > 0);
        assert!(stats.queue_bytes > 0);

        store.clear_file_queue(&owner).unwrap();
        assert!(store.load_file_queue::<QueueFixture>(&owner).unwrap().is_none());
    }

    #[test]
    fn p0_purge_and_retention_preserve_device_telemetry_but_remove_owner_data() {
        let temp = tempdir().unwrap();
        let store = Store::open(&temp.path().join("jobs.sqlite3")).unwrap();
        let owner = fingerprint(b"account-a");
        let foreign = fingerprint(b"account-b");
        let id = Uuid::new_v4().to_string();
        let run = make_run(&owner, &id);
        store.save_source(&owner, run.header.source_hash.as_ref().unwrap(), SOURCE).unwrap();
        store.create_run(&run.header, &run.rows).unwrap();

        store.set_telemetry_enabled(false).unwrap();
        store.set_retention_days(&owner, 30).unwrap();
        let retention = store.prune_retention(&owner, 365).unwrap();
        assert_eq!(retention.runs, 0);

        let purge = store.purge(&owner, PurgeKind::History).unwrap();
        assert_eq!(purge.runs, 1);
        assert!(!store.has_run(&owner, &id).unwrap());
        assert!(!store.telemetry_enabled().unwrap(), "history purge must keep device setting");

        store.save_source(&foreign, &fingerprint(SOURCE), SOURCE).unwrap();
        let foreign_id = Uuid::new_v4().to_string();
        let foreign_run = make_run(&foreign, &foreign_id);
        store.create_run(&foreign_run.header, &foreign_run.rows).unwrap();
        let all = store.purge(&owner, PurgeKind::All).unwrap();
        assert_eq!(all.runs, 0);
        assert_eq!(store.retention_days(&owner).unwrap(), 0, "All purge must reset owner retention");
        assert!(store.has_run(&foreign, &foreign_id).unwrap(), "All purge must be owner-scoped");
        assert!(!store.telemetry_enabled().unwrap(), "All purge must preserve device telemetry");
    }

    #[test]
    fn p0_backup_restore_is_owner_scoped_and_preserves_device_setting() {
        let temp = tempdir().unwrap();
        let live = temp.path().join("jobs.sqlite3");
        let backup = temp.path().join("medcat.sqlite3");
        let owner = fingerprint(b"account-a");
        let foreign = fingerprint(b"account-b");
        {
            let store = Store::open(&live).unwrap();
            store.set_telemetry_enabled(false).unwrap();
            store.set_retention_days(&owner, 45).unwrap();
            let run = make_run(&owner, &Uuid::new_v4().to_string());
            store.create_run(&run.header, &run.rows).unwrap();
            let foreign_run = make_run(&foreign, &Uuid::new_v4().to_string());
            store.create_run(&foreign_run.header, &foreign_run.rows).unwrap();
            store.backup(&backup, Some("mat-khau-hop-le")).unwrap();
        }

        let reopened = Store::open(&live).unwrap();
        let before = reopened.stats(&owner).unwrap();
        assert_eq!(before.runs, 1);
        assert_eq!(reopened.retention_days(&owner).unwrap(), 45);
        assert!(!reopened.telemetry_enabled().unwrap());

        reopened.purge(&owner, PurgeKind::History).unwrap();
        assert_eq!(reopened.stats(&owner).unwrap().runs, 0);
        let restored = reopened.restore(&backup, &owner, Some("mat-khau-hop-le")).unwrap();
        assert_eq!(restored.runs, 1);
        assert_eq!(reopened.stats(&owner).unwrap().runs, 1);
        assert_eq!(reopened.stats(&foreign).unwrap().runs, 1);
        assert_eq!(reopened.retention_days(&owner).unwrap(), 45);
        assert!(!reopened.telemetry_enabled().unwrap());
        check_at_rest(&live, &[PATIENT.as_bytes(), WORKBOOK.as_bytes(), SOURCE]);
    }

    #[test]
    fn p0_corrupt_queue_is_discarded() {
        let temp = tempdir().unwrap();
        let store = Store::open(&temp.path().join("jobs.sqlite3")).unwrap();
        let owner = fingerprint(b"account-a");
        store.lock().unwrap().execute(
            "INSERT INTO file_queues(owner,body) VALUES (?1,?2)",
            params![owner, b"not-dpapi".to_vec()],
        ).unwrap();
        assert!(store.load_file_queue::<serde_json::Value>(&owner).unwrap().is_none());
        let count: i64 = store.lock().unwrap().query_row(
            "SELECT count(*) FROM file_queues WHERE owner = ?1",
            params![owner],
            |row| row.get(0),
        ).unwrap();
        assert_eq!(count, 0);
    }

    #[test]
    fn run_storage_roundtrips_large_history_and_enforces_row_limit() {
        let temp = tempdir().unwrap();
        let store = Store::open(&temp.path().join("jobs.sqlite3")).unwrap();
        let owner = fingerprint(b"account-a");
        let id = Uuid::new_v4().to_string();
        let mut run = make_run(&owner, &id);
        run.rows = vec![make_row(PATIENT); MAX_ROWS + 1];
        run.update_counts();
        let error = store.create_run(&run.header, &run.rows).unwrap_err();
        assert!(
            error.message.contains("quá nhiều dòng"),
            "{}",
            error.message
        );
        assert!(store.list_runs(&owner).unwrap().is_empty());

        run.rows.truncate(10_001);
        run.update_counts();
        store.create_run(&run.header, &run.rows).unwrap();
        let loaded = store.load_run(&owner, &id).unwrap().unwrap();
        assert_eq!(loaded.rows.len(), 10_001);
        assert_eq!(loaded.header.id, id);
        assert_eq!(loaded.rows[10_000].record.label, PATIENT);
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
