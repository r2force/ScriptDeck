//! Encrypted run history stored in SQLite.
//!
//! Every record is serialized to JSON and encrypted with AES-256-GCM before
//! it is written to the database. Only the record id, the start timestamp
//! (for ordering and pruning) and the ciphertext are stored in clear text.
//! The 32-byte key lives in a separate file next to the database; losing
//! the key makes the history unreadable, which is the intended behaviour.
//!
//! Stdout/stderr are never persisted: they are shown in the UI for the
//! current session only. The command text is stored encrypted, because the
//! history is meant to answer "what was run, when and with what result".

use aes_gcm::{
    aead::{Aead, Payload},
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

const KEY_LEN: usize = 32;
const NONCE_LEN: usize = 12;

/// One finished run. This is the single summary shape shared by the UI
/// process and the scheduler service, so both sources appear in one list
/// without duplicates.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RunSummary {
    pub id: Uuid,
    pub button_id: Uuid,
    pub button_name: String,
    pub shell: String,
    pub source: String,
    pub command: String,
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

pub struct HistoryStore {
    db_path: PathBuf,
    key: [u8; KEY_LEN],
}

impl HistoryStore {
    /// Opens (or creates) the database and the key file. Safe to call from
    /// several processes: SQLite WAL mode plus a busy timeout serialize
    /// the writers, and every operation uses its own short-lived
    /// connection.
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
        let plaintext = serde_json::to_vec(summary)
            .map_err(|e| HistoryError::Crypto(e.to_string()))?;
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
        let mut conn = self.connection()?;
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
        self.prune(&mut conn)?;
        Ok(())
    }

    /// Returns the newest records first. Rows that cannot be decrypted
    /// (for example after the key file was lost) are skipped instead of
    /// failing the whole list.
    pub fn list(&self, limit: usize) -> Result<Vec<RunSummary>, HistoryError> {
        let conn = self.connection()?;
        let mut stmt = conn
            .prepare(
                "SELECT nonce, payload, id FROM runs \
                 ORDER BY started_ms DESC LIMIT ?1",
            )
            .map_err(|e| HistoryError::Db(e.to_string()))?;
        let rows = stmt
            .query_map(params![limit as i64], |row| {
                Ok((
                    row.get::<_, Vec<u8>>(0)?,
                    row.get::<_, Vec<u8>>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })
            .map_err(|e| HistoryError::Db(e.to_string()))?;
        let cipher = cipher(&self.key);
        let mut summaries = Vec::new();
        for row in rows {
            let Ok((nonce, payload, id)) = row else {
                continue;
            };
            let Ok(id) = Uuid::parse_str(&id) else {
                continue;
            };
            if nonce.len() != NONCE_LEN {
                continue;
            }
            let Ok(plaintext) = cipher.decrypt(
                Nonce::from_slice(&nonce),
                Payload {
                    msg: payload.as_slice(),
                    aad: id.as_bytes(),
                },
            ) else {
                continue;
            };
            let Ok(summary) = serde_json::from_slice::<RunSummary>(&plaintext) else {
                continue;
            };
            summaries.push(summary);
        }
        Ok(summaries)
    }

    fn connection(&self) -> Result<Connection, HistoryError> {
        if let Some(parent) = self.db_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| {
                HistoryError::Db(format!(
                    "Не удалось создать папку базы истории: {e}"
                ))
            })?;
        }
        let conn = Connection::open(&self.db_path)
            .map_err(|e| HistoryError::Db(e.to_string()))?;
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
        Ok(())
    }

    fn prune(&self, conn: &mut Connection) -> Result<(), HistoryError> {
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
}

fn cipher(key: &[u8; KEY_LEN]) -> Aes256Gcm {
    Aes256Gcm::new_from_slice(key).expect("32-byte key is valid for AES-256-GCM")
}

fn load_or_create_key(path: &Path) -> Result<[u8; KEY_LEN], HistoryError> {
    if path.exists() {
        let bytes = std::fs::read(path).map_err(|e| {
            HistoryError::Key(format!("Не удалось прочитать ключ истории: {e}"))
        })?;
        if bytes.len() == KEY_LEN {
            let mut key = [0u8; KEY_LEN];
            key.copy_from_slice(&bytes);
            return Ok(key);
        }
        return Err(HistoryError::Key(
            "Файл ключа истории повреждён: неверная длина".into(),
        ));
    }
    let mut key = [0u8; KEY_LEN];
    rand::thread_rng().fill_bytes(&mut key);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| {
            HistoryError::Key(format!(
                "Не удалось создать папку ключа истории: {e}"
            ))
        })?;
    }
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| {
            HistoryError::Key(format!("Не удалось создать ключ истории: {e}"))
        })?;
    file.write_all(&key).map_err(|e| {
        HistoryError::Key(format!("Не удалось записать ключ истории: {e}"))
    })?;
    Ok(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summary(command: &str, started_at: DateTime<Utc>) -> RunSummary {
        RunSummary {
            id: Uuid::new_v4(),
            button_id: Uuid::new_v4(),
            button_name: "Тест".into(),
            shell: "PowerShell".into(),
            source: "Вручную".into(),
            command: command.into(),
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
        let record = summary("Write-Output 'секретная команда'", Utc::now());
        store.record(&record).unwrap();
        let listed = store.list(10).unwrap();
        assert_eq!(listed, vec![record]);
    }

    #[test]
    fn command_is_not_stored_in_plaintext() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        store
            .record(&summary("Write-Output 'невидимая строка'", Utc::now()))
            .unwrap();
        drop(store);
        let mut bytes = std::fs::read(dir.path().join("history.db")).unwrap();
        let wal = dir.path().join("history.db-wal");
        if wal.exists() {
            bytes.extend_from_slice(&std::fs::read(wal).unwrap());
        }
        assert!(
            !bytes
                .windows("невидимая строка".len())
                .any(|window| window == "невидимая строка".as_bytes()),
            "command text must not appear in the database files"
        );
    }

    #[test]
    fn reopening_with_the_same_key_reads_records() {
        let dir = tempfile::tempdir().unwrap();
        let record = summary("Get-Date", Utc::now());
        store(dir.path()).record(&record).unwrap();
        let reopened = store(dir.path());
        assert_eq!(reopened.list(10).unwrap(), vec![record]);
    }

    #[test]
    fn wrong_key_yields_no_records_instead_of_an_error() {
        let dir = tempfile::tempdir().unwrap();
        store(dir.path())
            .record(&summary("Get-Date", Utc::now()))
            .unwrap();
        std::fs::remove_file(dir.path().join("history.key")).unwrap();
        let reopened = store(dir.path());
        assert!(reopened.list(10).unwrap().is_empty());
    }

    #[test]
    fn two_writers_share_one_database() {
        let dir = tempfile::tempdir().unwrap();
        let first = store(dir.path());
        let second = store(dir.path());
        let a = summary("команда A", Utc::now());
        let b = summary("команда B", Utc::now());
        first.record(&a).unwrap();
        second.record(&b).unwrap();
        let listed = first.list(10).unwrap();
        assert_eq!(listed.len(), 2);
        assert!(listed.contains(&a));
        assert!(listed.contains(&b));
    }

    #[test]
    fn old_records_are_pruned_on_write() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        let old = summary(
            "старая команда",
            Utc::now() - chrono::Duration::days(RETENTION_DAYS + 1),
        );
        store.record(&old).unwrap();
        let fresh = summary("новая команда", Utc::now());
        store.record(&fresh).unwrap();
        let listed = store.list(10).unwrap();
        assert_eq!(listed, vec![fresh]);
    }
}
