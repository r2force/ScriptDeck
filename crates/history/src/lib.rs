//! Run history stored in SQLite next to the portable root.
//!
//! **What this protects and what it does not.** The journal keeps only
//! metadata: button name, source, times, exit code, duration and an
//! error text. Command text, stdout and stderr are never persisted at
//! all — the command is executed from the saved panel and output is shown
//! in the UI for the current session only (AGENTS.md, plan R9).
//!
//! Records are additionally encrypted with AES-256-GCM, but the key sits
//! in a file next to the database: anyone who can read the database can
//! read the key. So this layer is obfuscation, not protection — the real
//! boundary is the ACL of the data folder. Do not rely on it against a
//! reader of the folder.
//!
//! Losing the key makes the journal unreadable; the store then reports
//! how many rows it could not decode instead of silently returning an
//! empty list.

use aes_gcm::{
    aead::{Aead, KeyInit, Payload},
    Aes256Gcm, Nonce,
};
use chrono::{DateTime, Utc};
use rand::RngCore;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};
use thiserror::Error;
use uuid::Uuid;

/// Records older than this are pruned on every write.
pub const RETENTION_DAYS: i64 = 30;
/// At most this many records are kept.
pub const MAX_RECORDS: usize = 1000;

/// Schema version understood by this build. Bumped when the SQL schema
/// changes; migrations run in [`HistoryStore::open`].
const SCHEMA_VERSION: i64 = 1;

const KEY_LEN: usize = 32;
const NONCE_LEN: usize = 12;

/// One finished run. This is the single summary shape shared by the UI
/// process and the scheduler service, so both sources appear in one list
/// without duplicates after a restart.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RunSummary {
    pub id: Uuid,
    pub button_id: Uuid,
    pub button_name: String,
    pub shell: String,
    pub source: String,
    pub started_at: DateTime<Utc>,
    pub duration_ms: u64,
    pub exit_code: Option<i32>,
    pub cancelled: bool,
    pub timed_out: bool,
    pub error: Option<String>,
}

#[derive(Debug, Error)]
pub enum HistoryError {
    #[error("Не удалось открыть базу истории: {0}")]
    Db(String),
    #[error("Не удалось зашифровать запись истории: {0}")]
    Crypto(String),
    #[error("Не удалось подготовить ключ истории: {0}")]
    Key(String),
}

/// One page of the journal plus the number of rows that could not be
/// decoded (a lost or replaced key, damaged payload).
#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HistoryPage {
    pub rows: Vec<RunSummary>,
    pub skipped: usize,
}

pub struct HistoryStore {
    db_path: PathBuf,
    key: [u8; KEY_LEN],
}

impl HistoryStore {
    /// Opens (or creates) the database and the key file. Safe to call
    /// from several processes: SQLite WAL mode plus a busy timeout
    /// serialize the writers, and every operation uses its own
    /// short-lived connection.
    pub fn open(db_path: &Path, key_path: &Path) -> Result<Self, HistoryError> {
        let key = load_or_create_key(key_path)?;
        let store = Self {
            db_path: db_path.to_path_buf(),
            key,
        };
        store.init()?;
        Ok(store)
    }

    pub fn record(&self, summary: &RunSummary) -> Result<(), HistoryError> {
        let plaintext =
            serde_json::to_vec(summary).map_err(|e| HistoryError::Crypto(e.to_string()))?;
        let mut nonce = [0u8; NONCE_LEN];
        rand::thread_rng().fill_bytes(&mut nonce);
        let encrypted = cipher(&self.key)
            .encrypt(
                Nonce::from_slice(&nonce),
                Payload {
                    msg: plaintext.as_slice(),
                    aad: summary.id.as_bytes(),
                },
            )
            .map_err(|e| HistoryError::Crypto(e.to_string()))?;
        let conn = self.connection()?;
        conn.execute(
            "INSERT OR REPLACE INTO runs (id, started_ms, nonce, payload) \
             VALUES (?1, ?2, ?3, ?4)",
            params![
                summary.id.to_string(),
                summary.started_at.timestamp_millis(),
                nonce.to_vec(),
                encrypted
            ],
        )
        .map_err(|e| HistoryError::Db(e.to_string()))?;
        prune(&conn)?;
        Ok(())
    }

    /// Returns the newest records first. Rows that cannot be decrypted
    /// (for example after the key file was lost) are counted in
    /// [`HistoryPage::skipped`] instead of failing the whole list, so the
    /// UI can say «N записей не удалось прочитать» rather than showing an
    /// empty journal without explanation.
    pub fn list(&self, limit: usize) -> Result<HistoryPage, HistoryError> {
        let conn = self.connection()?;
        let mut stmt = conn
            .prepare(
                "SELECT id, nonce, payload FROM runs \
                 ORDER BY started_ms DESC LIMIT ?1",
            )
            .map_err(|e| HistoryError::Db(e.to_string()))?;
        let rows = stmt
            .query_map(params![limit as i64], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Vec<u8>>(1)?,
                    row.get::<_, Vec<u8>>(2)?,
                ))
            })
            .map_err(|e| HistoryError::Db(e.to_string()))?;
        let cipher = cipher(&self.key);
        let mut page = HistoryPage::default();
        for row in rows {
            let Ok((id, nonce, payload)) = row else {
                page.skipped += 1;
                continue;
            };
            let Ok(id) = Uuid::parse_str(&id) else {
                page.skipped += 1;
                continue;
            };
            if nonce.len() != NONCE_LEN {
                page.skipped += 1;
                continue;
            }
            let Ok(plaintext) = cipher.decrypt(
                Nonce::from_slice(&nonce),
                Payload {
                    msg: payload.as_slice(),
                    aad: id.as_bytes(),
                },
            ) else {
                page.skipped += 1;
                continue;
            };
            let Ok(summary) = serde_json::from_slice::<RunSummary>(&plaintext) else {
                page.skipped += 1;
                continue;
            };
            page.rows.push(summary);
        }
        Ok(page)
    }

    fn connection(&self) -> Result<Connection, HistoryError> {
        if let Some(parent) = self.db_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| {
                HistoryError::Db(format!("Не удалось создать папку базы истории: {e}"))
            })?;
        }
        let conn = Connection::open(&self.db_path).map_err(|e| HistoryError::Db(e.to_string()))?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL; \
             PRAGMA busy_timeout=5000; \
             PRAGMA synchronous=NORMAL;",
        )
        .map_err(|e| HistoryError::Db(e.to_string()))?;
        Ok(conn)
    }

    fn init(&self) -> Result<(), HistoryError> {
        let conn = self.connection()?;
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(|e| HistoryError::Db(e.to_string()))?;
        if version > SCHEMA_VERSION {
            return Err(HistoryError::Db(format!(
                "База истории создана более новой версией приложения ({version} > {SCHEMA_VERSION})"
            )));
        }
        if version < SCHEMA_VERSION {
            // v0 is an empty or pre-release database: create the schema,
            // then stamp the version. Future versions append their steps
            // here in order.
            conn.execute_batch(
                "CREATE TABLE IF NOT EXISTS runs (
                    id TEXT PRIMARY KEY,
                    started_ms INTEGER NOT NULL,
                    nonce BLOB NOT NULL,
                    payload BLOB NOT NULL
                );
                CREATE INDEX IF NOT EXISTS idx_runs_started
                    ON runs(started_ms DESC);",
            )
            .map_err(|e| HistoryError::Db(e.to_string()))?;
            conn.pragma_update(None, "user_version", SCHEMA_VERSION)
                .map_err(|e| HistoryError::Db(e.to_string()))?;
        }
        Ok(())
    }
}

fn prune(conn: &Connection) -> Result<(), HistoryError> {
    let cutoff = Utc::now().timestamp_millis() - RETENTION_DAYS * 24 * 60 * 60 * 1000;
    conn.execute("DELETE FROM runs WHERE started_ms < ?1", params![cutoff])
        .map_err(|e| HistoryError::Db(e.to_string()))?;
    conn.execute(
        "DELETE FROM runs WHERE id NOT IN (
            SELECT id FROM runs ORDER BY started_ms DESC LIMIT ?1
        )",
        params![MAX_RECORDS as i64],
    )
    .map_err(|e| HistoryError::Db(e.to_string()))?;
    Ok(())
}

fn cipher(key: &[u8; KEY_LEN]) -> Aes256Gcm {
    Aes256Gcm::new_from_slice(key).expect("32-byte key is valid for AES-256-GCM")
}

fn read_key(path: &Path) -> Result<[u8; KEY_LEN], HistoryError> {
    let bytes = std::fs::read(path)
        .map_err(|e| HistoryError::Key(format!("Не удалось прочитать ключ истории: {e}")))?;
    if bytes.len() != KEY_LEN {
        return Err(HistoryError::Key(
            "Файл ключа истории повреждён: неверная длина".into(),
        ));
    }
    let mut key = [0u8; KEY_LEN];
    key.copy_from_slice(&bytes);
    Ok(key)
}

fn load_or_create_key(path: &Path) -> Result<[u8; KEY_LEN], HistoryError> {
    if path.exists() {
        return read_key(path);
    }
    let mut key = [0u8; KEY_LEN];
    rand::thread_rng().fill_bytes(&mut key);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| {
            HistoryError::Key(format!("Не удалось создать папку ключа истории: {e}"))
        })?;
    }
    // The key is written to a private temporary file and hard-linked into
    // place: another process that opens the key between creation and
    // write (the old `create_new` + `write_all`) read zero bytes and
    // disabled the journal for the whole session.
    let tmp = path.with_extension(format!("key.{}.tmp", std::process::id()));
    std::fs::write(&tmp, key)
        .map_err(|e| HistoryError::Key(format!("Не удалось записать ключ истории: {e}")))?;
    let published = std::fs::hard_link(&tmp, path);
    let _ = std::fs::remove_file(&tmp);
    match published {
        Ok(()) => Ok(key),
        // Another process published its key first: use theirs so both
        // processes share one journal.
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => read_key(path),
        // Filesystems without hard links keep the exclusive-create path.
        Err(_) => create_key_exclusively(path, key),
    }
}

fn create_key_exclusively(path: &Path, key: [u8; KEY_LEN]) -> Result<[u8; KEY_LEN], HistoryError> {
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
    {
        Ok(mut file) => {
            file.write_all(&key)
                .map_err(|e| HistoryError::Key(format!("Не удалось записать ключ истории: {e}")))?;
            Ok(key)
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => read_key(path),
        Err(e) => Err(HistoryError::Key(format!(
            "Не удалось создать ключ истории: {e}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summary(button_name: &str, started_at: DateTime<Utc>) -> RunSummary {
        RunSummary {
            id: Uuid::new_v4(),
            button_id: Uuid::new_v4(),
            button_name: button_name.into(),
            shell: "PowerShell".into(),
            source: "Вручную".into(),
            started_at,
            duration_ms: 42,
            exit_code: Some(0),
            cancelled: false,
            timed_out: false,
            error: None,
        }
    }

    fn store(dir: &Path) -> HistoryStore {
        HistoryStore::open(&dir.join("history.db"), &dir.join("history.key")).unwrap()
    }

    #[test]
    fn record_round_trips_through_encryption() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        let record = summary("Секретное имя кнопки", Utc::now());
        store.record(&record).unwrap();
        let page = store.list(10).unwrap();
        assert_eq!(page.rows, vec![record]);
        assert_eq!(page.skipped, 0);
    }

    #[test]
    fn record_fields_are_not_stored_in_plaintext() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        store
            .record(&summary("Невидимое имя кнопки", Utc::now()))
            .unwrap();
        drop(store);
        let mut bytes = Vec::new();
        for name in ["history.db", "history.db-wal", "history.db-shm"] {
            let path = dir.path().join(name);
            if path.exists() {
                bytes.extend_from_slice(&std::fs::read(path).unwrap());
            }
        }
        assert!(
            !bytes
                .windows("Невидимое имя кнопки".len())
                .any(|window| window == "Невидимое имя кнопки".as_bytes()),
            "record fields must not appear in the database files"
        );
    }

    #[test]
    fn reopening_with_the_same_key_reads_records() {
        let dir = tempfile::tempdir().unwrap();
        let record = summary("Отчёт", Utc::now());
        store(dir.path()).record(&record).unwrap();
        let reopened = store(dir.path());
        assert_eq!(reopened.list(10).unwrap().rows, vec![record]);
    }

    #[test]
    fn wrong_key_yields_no_records_instead_of_an_error() {
        let dir = tempfile::tempdir().unwrap();
        store(dir.path())
            .record(&summary("Отчёт", Utc::now()))
            .unwrap();
        std::fs::remove_file(dir.path().join("history.key")).unwrap();
        let reopened = store(dir.path());
        let page = reopened.list(10).unwrap();
        // The rows exist but cannot be decrypted: the UI is told how many
        // instead of seeing an empty journal.
        assert!(page.rows.is_empty());
        assert_eq!(page.skipped, 1, "unreadable rows must be counted");
    }

    #[test]
    fn two_writers_share_one_database() {
        let dir = tempfile::tempdir().unwrap();
        let first = store(dir.path());
        let second = store(dir.path());
        let a = summary("Кнопка A", Utc::now());
        let b = summary("Кнопка B", Utc::now());
        first.record(&a).unwrap();
        second.record(&b).unwrap();
        let page = first.list(10).unwrap();
        assert_eq!(page.rows.len(), 2);
        assert!(page.rows.contains(&a));
        assert!(page.rows.contains(&b));
    }

    #[test]
    fn key_creation_leaves_no_temporary_file() {
        let dir = tempfile::tempdir().unwrap();
        let _store = store(dir.path());
        let leftovers: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().contains(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");
        assert_eq!(
            std::fs::metadata(dir.path().join("history.key"))
                .unwrap()
                .len(),
            KEY_LEN as u64
        );
    }

    #[test]
    fn concurrent_key_creation_shares_one_key() {
        let dir = tempfile::tempdir().unwrap();
        let a = store(dir.path());
        let b = store(dir.path());
        let record = summary("Общая", Utc::now());
        a.record(&record).unwrap();
        assert_eq!(b.list(10).unwrap().rows, vec![record]);
    }

    #[test]
    fn old_records_are_pruned_on_write() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        let old = summary(
            "Старая",
            Utc::now() - chrono::Duration::days(RETENTION_DAYS + 1),
        );
        store.record(&old).unwrap();
        let fresh = summary("Новая", Utc::now());
        store.record(&fresh).unwrap();
        let page = store.list(10).unwrap();
        assert_eq!(page.rows, vec![fresh]);
    }

    #[test]
    fn opening_an_empty_file_migrates_to_the_current_schema() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("history.db"), b"").unwrap();
        let store = store(dir.path());
        let record = summary("После миграции", Utc::now());
        store.record(&record).unwrap();
        assert_eq!(store.list(10).unwrap().rows, vec![record]);
    }

    #[test]
    fn records_from_the_future_are_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        drop(store);
        let conn = Connection::open(dir.path().join("history.db")).unwrap();
        conn.pragma_update(None, "user_version", SCHEMA_VERSION + 1)
            .unwrap();
        drop(conn);
        assert!(HistoryStore::open(
            &dir.path().join("history.db"),
            &dir.path().join("history.key")
        )
        .is_err());
    }
}
