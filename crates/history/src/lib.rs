//! Run history stored in SQLite next to the portable root.
//!
//! **What is stored.** One row per finished run: the summary (button, source,
//! times, exit code, duration, error) *and* the details of that run — the
//! command text, the executed command, the working folder and the captured
//! stdout/stderr. Details are part of the encrypted payload, so a reader of
//! the database sees nothing but ciphertext.
//!
//! **How it is protected.** Every record is encrypted with AES-256-GCM and a
//! random 96-bit nonce; the record id is used as associated data, so a row
//! cannot be swapped with another one. The data key itself is stored in a
//! keyring file that is *wrapped with a key derived from the user's password*
//! (Argon2id, 19 MiB, two passes, random salt). Without the password the
//! keyring is a handful of random bytes and the journal cannot be read —
//! including a copy of the folder taken to another machine. Keyrings written
//! by the first build with a password (PBKDF2-HMAC-SHA256) still open: see
//! [`kdf`].
//!
//! **What this does not protect against.** While the application is unlocked
//! the data key lives in its memory. The scheduler service cannot type the
//! password, so the application seals the same data key for this machine
//! (DPAPI, machine scope) and the service reads it from there: an
//! administrator of the machine, and any process that can read that file, can
//! read the journal without the password. The real boundary stays the ACL of
//! the data folder; the password protects offline copies and other accounts.
//!
//! **Compatibility.** Journals written before the password existed use a raw
//! 32-byte key file. Such a keyring still opens (without a password) and
//! [`KeyRing::set_password`] wraps the *same* key, so old records stay
//! readable. Rows written before details were stored simply carry none.

use aes_gcm::{
    aead::{Aead, KeyInit, Payload},
    Aes256Gcm, Nonce,
};
use argon2::{Algorithm, Argon2, Params, Version};
use chrono::{DateTime, Utc};
use rand::RngCore;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};
use thiserror::Error;
use uuid::Uuid;

mod kdf;

/// Records older than this are pruned on every write.
pub const RETENTION_DAYS: i64 = 30;
/// At most this many records are kept.
pub const MAX_RECORDS: usize = 1000;
/// A single captured stream is stored up to this size; both ends are kept
/// (the start says what ran, the end says how it failed) with a note about
/// the dropped middle. The runner already bounds live output, this bounds
/// the journal: 1000 records × 64 KiB ≈ 64 MiB of the worst case.
pub const MAX_STORED_OUTPUT: usize = 64 * 1024;
/// How much of a truncated stream the head keeps; the rest of the budget
/// belongs to the tail, where the outcome lives.
const STORED_HEAD: usize = 8 * 1024;

/// Schema version understood by this build. Bumped when the SQL schema
/// changes; migrations run in [`HistoryStore::open`].
const SCHEMA_VERSION: i64 = 1;

const KEY_LEN: usize = 32;
const NONCE_LEN: usize = 12;
/// Version of the keyring file format.
const KEYRING_VERSION: u32 = 1;
/// Associated data of the wrapped data key: a wrapped key cannot be replayed
/// as a record payload or as another keyring.
const KEY_AAD: &[u8] = b"scriptdeck-journal-key-v1";
/// Cost of the password derivation: Argon2id with 19 MiB of memory and two
/// passes, the OWASP baseline. The parameters travel with each keyring, so
/// raising them later keeps old journals readable. [`KeyRing::for_tests`]
/// lowers them for unit tests — never in shipped code.
pub const KDF_MEMORY_KIB: u32 = 19 * 1024;
pub const KDF_ITERATIONS: u32 = 2;
pub const KDF_PARALLELISM: u32 = 1;
/// Parameters used by tests, where a second per key is pointless.
const KDF_FOR_TESTS: KdfParams = KdfParams {
    memory_kib: 8,
    iterations: 1,
    parallelism: 1,
};

/// One finished run as the journal lists it. This is the single summary shape
/// shared by the UI process and the scheduler service, so both sources appear
/// in one list without duplicates after a restart.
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

/// Everything else the journal knows about a run: what was executed, where,
/// and what it printed. Shown only after the journal is unlocked.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RunDetails {
    /// The command exactly as the user saved it.
    pub command: String,
    /// Command line handed to the interpreter (the elevated prefix included).
    pub executed_command: String,
    pub working_dir: String,
    pub stdout: String,
    pub stderr: String,
    /// True when the middle of a stream was dropped — by the runner while
    /// capturing, or by the journal while storing.
    pub output_truncated: bool,
}

/// A stored run: the summary plus, for runs recorded with details enabled,
/// the command and its output. Serde flattens the summary, so rows written by
/// an older build (a bare `RunSummary` object) still deserialize — with
/// `details: None`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunRecord {
    pub summary: RunSummary,
    pub details: Option<RunDetails>,
}

impl RunRecord {
    /// A run we know nothing about beyond the summary — a busy button, a
    /// missing working folder, a failed spawn.
    pub fn summary_only(summary: RunSummary) -> Self {
        Self {
            summary,
            details: None,
        }
    }

    pub fn with_details(summary: RunSummary, mut details: RunDetails) -> Self {
        let mut truncated = details.output_truncated;
        details.stdout = cap_stream(&details.stdout, &mut truncated);
        details.stderr = cap_stream(&details.stderr, &mut truncated);
        details.output_truncated = truncated;
        Self {
            summary,
            details: Some(details),
        }
    }
}

impl Serialize for RunRecord {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let summary =
            serde_json::to_value(&self.summary).map_err(<S::Error as serde::ser::Error>::custom)?;
        let serde_json::Value::Object(mut map) = summary else {
            return Err(<S::Error as serde::ser::Error>::custom(
                "summary is not an object",
            ));
        };
        if let Some(details) = &self.details {
            let details =
                serde_json::to_value(details).map_err(<S::Error as serde::ser::Error>::custom)?;
            map.insert("details".into(), details);
        }
        map.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for RunRecord {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(deserializer)?;
        let mut object = match value {
            serde_json::Value::Object(map) => map,
            _ => {
                return Err(<D::Error as serde::de::Error>::custom(
                    "record is not an object",
                ))
            }
        };
        let details = match object.remove("details") {
            Some(serde_json::Value::Null) | None => None,
            Some(value) => Some(
                serde_json::from_value(value).map_err(<D::Error as serde::de::Error>::custom)?,
            ),
        };
        let summary = serde_json::from_value(serde_json::Value::Object(object))
            .map_err(<D::Error as serde::de::Error>::custom)?;
        Ok(Self { summary, details })
    }
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum HistoryError {
    #[error("Не удалось открыть базу истории: {0}")]
    Db(String),
    #[error("Не удалось зашифровать запись истории: {0}")]
    Crypto(String),
    #[error("Не удалось подготовить ключ истории: {0}")]
    Key(String),
    #[error("Неверный пароль журнала")]
    BadPassword,
    #[error("Журнал не открыт: введите пароль журнала")]
    Locked,
    #[error("Пароль журнала не задан")]
    NoPassword,
    #[error("Пароль журнала уже задан: смените его, указав текущий пароль")]
    AlreadySet,
}

/// One page of the journal plus the number of rows that could not be decoded
/// (a replaced key, damaged payload).
#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HistoryPage {
    pub rows: Vec<RunSummary>,
    pub skipped: usize,
    /// True when the journal is closed: the page is empty because the key is
    /// not in memory, not because there is nothing to show.
    pub locked: bool,
}

/// The 32-byte data key of the journal. Kept out of `Display`/`Debug` and
/// zeroed on drop: it lives in the application memory only while unlocked.
#[derive(Clone)]
pub struct JournalKey([u8; KEY_LEN]);

impl JournalKey {
    pub fn generate() -> Self {
        let mut key = [0u8; KEY_LEN];
        rand::thread_rng().fill_bytes(&mut key);
        Self(key)
    }

    /// Adopts an existing raw key (the sealed service copy, the legacy file).
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, HistoryError> {
        if bytes.len() != KEY_LEN {
            return Err(HistoryError::Key(
                "Ключ журнала повреждён: неверная длина".into(),
            ));
        }
        let mut key = [0u8; KEY_LEN];
        key.copy_from_slice(bytes);
        Ok(Self(key))
    }

    pub fn as_bytes(&self) -> &[u8; KEY_LEN] {
        &self.0
    }
}

impl std::fmt::Debug for JournalKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The key must never reach a log line through a derived Debug.
        f.write_str("JournalKey(***)")
    }
}

impl Drop for JournalKey {
    fn drop(&mut self) {
        self.0.fill(0);
    }
}

/// Cost of one derivation, stored in the keyring so a journal written with
/// older parameters keeps opening after the defaults are raised.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct KdfParams {
    memory_kib: u32,
    iterations: u32,
    parallelism: u32,
}

impl KdfParams {
    const fn defaults() -> Self {
        Self {
            memory_kib: KDF_MEMORY_KIB,
            iterations: KDF_ITERATIONS,
            parallelism: KDF_PARALLELISM,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct KdfHeader {
    algorithm: String,
    salt: String,
    memory_kib: u32,
    iterations: u32,
    parallelism: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct KeyRingFile {
    version: u32,
    kdf: KdfHeader,
    wrapped: String,
}

/// The keyring file of the journal: the data key wrapped with the password.
pub struct KeyRing {
    path: PathBuf,
    params: KdfParams,
}

impl KeyRing {
    pub fn at(path: &Path) -> Self {
        Self {
            path: path.to_path_buf(),
            params: KdfParams::defaults(),
        }
    }

    /// The same keyring with a cheap cost. Only for tests: a journal created
    /// through it is protected by a weak derivation, and the cost is recorded
    /// in the file, not in the application.
    #[doc(hidden)]
    pub fn for_tests(path: &Path) -> Self {
        Self {
            path: path.to_path_buf(),
            params: KDF_FOR_TESTS,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn exists(&self) -> bool {
        self.path.exists()
    }

    /// True when the file is the pre-password raw key. Such a keyring opens
    /// without a password and is converted in place by [`Self::set_password`].
    pub fn is_legacy(&self) -> bool {
        std::fs::metadata(&self.path)
            .map(|meta| meta.len() as usize == KEY_LEN)
            .unwrap_or(false)
    }

    /// True when a password protects the journal.
    pub fn has_password(&self) -> bool {
        self.exists() && !self.is_legacy()
    }

    /// Opens the journal with the user's password. A legacy raw key ignores
    /// the password (it has none yet) and is returned as is, so an existing
    /// installation keeps its records until the user sets a password.
    pub fn unlock(&self, password: &str) -> Result<JournalKey, HistoryError> {
        if self.is_legacy() {
            let bytes = std::fs::read(&self.path).map_err(|e| {
                HistoryError::Key(format!("Не удалось прочитать ключ истории: {e}"))
            })?;
            return JournalKey::from_bytes(&bytes);
        }
        let file = self.read_file()?;
        let KeyRingFile { kdf, wrapped, .. } = file;
        let nonce_hex = wrapped.clone();
        let wrapper_key = derive_key(password, &kdf)?;
        let blob = from_hex(&nonce_hex)
            .ok_or_else(|| HistoryError::Key("Ключевой файл повреждён: не hex".into()))?;
        if blob.len() <= NONCE_LEN {
            return Err(HistoryError::Key(
                "Ключевой файл повреждён: обрезанный ключ".into(),
            ));
        }
        let (nonce, ciphertext) = blob.split_at(NONCE_LEN);
        let plain = Aes256Gcm::new_from_slice(wrapper_key.as_slice())
            .expect("32-byte key is valid for AES-256-GCM")
            .decrypt(
                Nonce::from_slice(nonce),
                Payload {
                    msg: ciphertext,
                    aad: KEY_AAD,
                },
            )
            .map_err(|_| HistoryError::BadPassword)?;
        JournalKey::from_bytes(&plain)
    }

    /// Protects the journal with a password. When a legacy raw key exists the
    /// same data key is wrapped, so all records stay readable; otherwise a
    /// fresh key is generated.
    pub fn set_password(&self, password: &str) -> Result<JournalKey, HistoryError> {
        if password.is_empty() {
            return Err(HistoryError::NoPassword);
        }
        if self.has_password() {
            return Err(HistoryError::AlreadySet);
        }
        let key = if self.is_legacy() {
            let bytes = std::fs::read(&self.path).map_err(|e| {
                HistoryError::Key(format!("Не удалось прочитать ключ истории: {e}"))
            })?;
            JournalKey::from_bytes(&bytes)?
        } else {
            JournalKey::generate()
        };
        self.write_wrapped(&key, password)?;
        Ok(key)
    }

    /// Re-wraps the data key with a new password. Records and the sealed
    /// service copy stay valid: the data key itself does not change.
    pub fn change_password(&self, current: &str, next: &str) -> Result<JournalKey, HistoryError> {
        if next.is_empty() {
            return Err(HistoryError::NoPassword);
        }
        let key = self.unlock(current)?;
        self.write_wrapped(&key, next)?;
        Ok(key)
    }

    /// Forgets the old password: a fresh data key is generated and wrapped
    /// with `password`, so everything written before becomes unreadable. The
    /// caller clears the rows; the old ciphertext can never be opened again.
    pub fn reset(&self, password: &str) -> Result<JournalKey, HistoryError> {
        if password.is_empty() {
            return Err(HistoryError::NoPassword);
        }
        let key = JournalKey::generate();
        self.write_wrapped(&key, password)?;
        Ok(key)
    }

    fn read_file(&self) -> Result<KeyRingFile, HistoryError> {
        let bytes = std::fs::read(&self.path)
            .map_err(|e| HistoryError::Key(format!("Не удалось прочитать ключ истории: {e}")))?;
        if bytes.len() == KEY_LEN {
            // A legacy raw key: there is no password to check. `unlock`
            // handles it before this point.
            return Err(HistoryError::NoPassword);
        }
        serde_json::from_slice(&bytes)
            .map_err(|e| HistoryError::Key(format!("Ключевой файл повреждён: {e}")))
    }

    fn write_wrapped(&self, key: &JournalKey, password: &str) -> Result<(), HistoryError> {
        self.write_protected(key, password, "argon2id", self.params)
    }

    /// Writes a keyring the way the first password-protected build did, so
    /// the compatibility path is covered by a test instead of by hope. Test
    /// only: nothing in the application produces PBKDF2 keyrings any more.
    #[cfg(test)]
    fn write_legacy_pbkdf2(&self, key: &JournalKey, password: &str) -> Result<(), HistoryError> {
        self.write_protected(
            key,
            password,
            "pbkdf2-hmac-sha256",
            KdfParams {
                memory_kib: 0,
                iterations: 1_000,
                parallelism: 0,
            },
        )
    }

    fn write_protected(
        &self,
        key: &JournalKey,
        password: &str,
        algorithm: &str,
        params: KdfParams,
    ) -> Result<(), HistoryError> {
        let mut salt = [0u8; 16];
        rand::thread_rng().fill_bytes(&mut salt);
        let kdf = KdfHeader {
            algorithm: algorithm.into(),
            salt: to_hex(&salt),
            memory_kib: params.memory_kib,
            iterations: params.iterations,
            parallelism: params.parallelism,
        };
        let wrapper_key = derive_key(password, &kdf)?;
        let mut nonce = [0u8; NONCE_LEN];
        rand::thread_rng().fill_bytes(&mut nonce);
        let ciphertext = Aes256Gcm::new_from_slice(wrapper_key.as_slice())
            .expect("32-byte key is valid for AES-256-GCM")
            .encrypt(
                Nonce::from_slice(&nonce),
                Payload {
                    msg: key.as_bytes().as_slice(),
                    aad: KEY_AAD,
                },
            )
            .map_err(|e| HistoryError::Crypto(e.to_string()))?;
        let mut blob = nonce.to_vec();
        blob.extend_from_slice(&ciphertext);
        let file = KeyRingFile {
            version: KEYRING_VERSION,
            kdf,
            wrapped: to_hex(&blob),
        };
        let json = serde_json::to_vec_pretty(&file)
            .map_err(|e| HistoryError::Key(format!("Не удалось записать ключ: {e}")))?;
        self.write_atomically(&json)
    }

    /// The keyring is written to a private temporary file and renamed into
    /// place: a second process never reads a half-written key, and a crash
    /// cannot leave the journal locked behind a truncated file.
    fn write_atomically(&self, bytes: &[u8]) -> Result<(), HistoryError> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| {
                HistoryError::Key(format!("Не удалось создать папку ключа истории: {e}"))
            })?;
        }
        let tmp = self
            .path
            .with_extension(format!("key.{}.tmp", std::process::id()));
        std::fs::write(&tmp, bytes)
            .map_err(|e| HistoryError::Key(format!("Не удалось записать ключ истории: {e}")))?;
        std::fs::rename(&tmp, &self.path).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            HistoryError::Key(format!("Не удалось сохранить ключ истории: {e}"))
        })?;
        Ok(())
    }
}

pub struct HistoryStore {
    db_path: PathBuf,
    key: JournalKey,
}

impl HistoryStore {
    /// Opens (or creates) the database with an already unwrapped data key.
    /// Safe to call from several processes: SQLite WAL mode plus a busy
    /// timeout serialize the writers, and every operation uses its own
    /// short-lived connection.
    pub fn open(db_path: &Path, key: JournalKey) -> Result<Self, HistoryError> {
        let store = Self {
            db_path: db_path.to_path_buf(),
            key,
        };
        store.init()?;
        Ok(store)
    }

    pub fn record(&self, record: &RunRecord) -> Result<(), HistoryError> {
        let summary = &record.summary;
        let plaintext =
            serde_json::to_vec(record).map_err(|e| HistoryError::Crypto(e.to_string()))?;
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
    /// (for example after the password was reset) are counted in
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
        let mut page = HistoryPage::default();
        for row in rows {
            let Ok((id, nonce, payload)) = row else {
                page.skipped += 1;
                continue;
            };
            match self.decode(&id, &nonce, &payload) {
                Some(record) => page.rows.push(record.summary),
                None => page.skipped += 1,
            }
        }
        Ok(page)
    }

    /// The command and output of one run. `None` means the record exists but
    /// carries no details (it was written before details were stored, or the
    /// run never started); [`HistoryError::Locked`]-style failures are not
    /// possible here — the store already holds the key.
    pub fn details(&self, id: Uuid) -> Result<Option<RunDetails>, HistoryError> {
        let conn = self.connection()?;
        let mut stmt = conn
            .prepare("SELECT nonce, payload FROM runs WHERE id = ?1")
            .map_err(|e| HistoryError::Db(e.to_string()))?;
        let mut rows = stmt
            .query_map(params![id.to_string()], |row| {
                Ok((row.get::<_, Vec<u8>>(0)?, row.get::<_, Vec<u8>>(1)?))
            })
            .map_err(|e| HistoryError::Db(e.to_string()))?;
        let Some(row) = rows.next() else {
            return Ok(None);
        };
        let (nonce, payload) = row.map_err(|e| HistoryError::Db(e.to_string()))?;
        Ok(self
            .decode(&id.to_string(), &nonce, &payload)
            .and_then(|record| record.details))
    }

    /// Removes every record. Used by «Сбросить журнал», where the old key is
    /// gone and the ciphertext can never be read again.
    pub fn clear(&self) -> Result<usize, HistoryError> {
        let conn = self.connection()?;
        conn.execute("DELETE FROM runs", [])
            .map_err(|e| HistoryError::Db(e.to_string()))
    }

    fn decode(&self, id: &str, nonce: &[u8], payload: &[u8]) -> Option<RunRecord> {
        let id = Uuid::parse_str(id).ok()?;
        if nonce.len() != NONCE_LEN {
            return None;
        }
        let plaintext = cipher(&self.key)
            .decrypt(
                Nonce::from_slice(nonce),
                Payload {
                    msg: payload,
                    aad: id.as_bytes(),
                },
            )
            .ok()?;
        serde_json::from_slice::<RunRecord>(&plaintext).ok()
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
            // here in order. The payload format is versioned by serde, not
            // by the schema: adding details did not need a migration.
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

/// Keeps both ends of a long stream within [`MAX_STORED_OUTPUT`].
fn cap_stream(text: &str, truncated: &mut bool) -> String {
    if text.len() <= MAX_STORED_OUTPUT {
        return text.to_string();
    }
    *truncated = true;
    // Byte slicing would panic on a multi-byte character boundary; move the
    // cuts to the nearest boundary in either direction.
    let head_end = floor_boundary(text, STORED_HEAD);
    let tail_start = ceil_boundary(text, text.len() - (MAX_STORED_OUTPUT - head_end));
    let dropped = tail_start - head_end;
    format!(
        "{}\n… [журнал сократил вывод: пропущено {} байт] …\n{}",
        &text[..head_end],
        dropped,
        &text[tail_start..]
    )
}

fn floor_boundary(text: &str, mut index: usize) -> usize {
    while index > 0 && !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

fn ceil_boundary(text: &str, mut index: usize) -> usize {
    while index < text.len() && !text.is_char_boundary(index) {
        index += 1;
    }
    index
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

fn cipher(key: &JournalKey) -> Aes256Gcm {
    Aes256Gcm::new_from_slice(key.as_bytes()).expect("32-byte key is valid for AES-256-GCM")
}

fn derive_key(password: &str, kdf: &KdfHeader) -> Result<[u8; KEY_LEN], HistoryError> {
    let salt =
        from_hex(&kdf.salt).ok_or_else(|| HistoryError::Key("Соль ключа повреждена".into()))?;
    if salt.len() < 8 {
        return Err(HistoryError::Key("Соль ключа слишком короткая".into()));
    }
    // A keyring that asks for no work must not be accepted: it would turn the
    // password into a formality if someone forged the file.
    if kdf.iterations == 0 {
        return Err(HistoryError::Key(
            "Ключевой файл требует нулевую работу: откажитесь от него".into(),
        ));
    }
    let mut out = [0u8; KEY_LEN];
    match kdf.algorithm.as_str() {
        "argon2id" => {
            if kdf.memory_kib < 8 || kdf.parallelism == 0 {
                return Err(HistoryError::Key(
                    "Параметры ключа недопустимы: слишком мало работы".into(),
                ));
            }
            let params = Params::new(
                kdf.memory_kib,
                kdf.iterations,
                kdf.parallelism,
                Some(KEY_LEN),
            )
            .map_err(|e| HistoryError::Key(format!("Параметры ключа недопустимы: {e}")))?;
            let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
            argon2
                .hash_password_into(password.as_bytes(), &salt, &mut out)
                .map_err(|e| HistoryError::Key(format!("Не удалось вывести ключ: {e}")))?;
        }
        // A journal written by the first build that had a password. Kept so an
        // intact journal does not become unreadable after an update; nothing
        // writes new keyrings this way.
        "pbkdf2-hmac-sha256" => {
            kdf::pbkdf2_hmac_sha256(password.as_bytes(), &salt, kdf.iterations, &mut out);
        }
        other => {
            return Err(HistoryError::Key(format!(
                "Неизвестный алгоритм ключа: {other}"
            )));
        }
    }
    Ok(out)
}

fn to_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(char::from_digit((byte >> 4) as u32, 16).unwrap_or('0'));
        out.push(char::from_digit((byte & 0x0f) as u32, 16).unwrap_or('0'));
    }
    out
}

fn from_hex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    let mut out = Vec::with_capacity(text.len() / 2);
    let bytes = text.as_bytes();
    for pair in bytes.chunks(2) {
        let high = (pair[0] as char).to_digit(16)?;
        let low = (pair[1] as char).to_digit(16)?;
        out.push(((high << 4) | low) as u8);
    }
    Some(out)
}

/// Writes the key file only if it is absent: two processes starting at the
/// same time end up sharing one journal instead of overwriting each other's
/// key. Kept for the legacy path (a raw key next to the database) so an
/// existing installation is migrated transparently.
pub fn write_legacy_key(path: &Path, key: &JournalKey) -> Result<(), HistoryError> {
    if path.exists() {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| HistoryError::Key(format!("Не удалось создать папку ключа: {e}")))?;
    }
    let tmp = path.with_extension(format!("key.{}.tmp", std::process::id()));
    std::fs::write(&tmp, key.as_bytes())
        .map_err(|e| HistoryError::Key(format!("Не удалось записать ключ истории: {e}")))?;
    let published = std::fs::hard_link(&tmp, path);
    let _ = std::fs::remove_file(&tmp);
    match published {
        Ok(()) => Ok(()),
        // Another process published its key first: the caller re-reads it.
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(_) => {
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path)
                .map_err(|e| HistoryError::Key(format!("Не удалось создать ключ: {e}")))?;
            file.write_all(key.as_bytes())
                .map_err(|e| HistoryError::Key(format!("Не удалось записать ключ: {e}")))
        }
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

    fn details(command: &str, stdout: &str) -> RunDetails {
        RunDetails {
            command: command.into(),
            executed_command: format!("powershell -Command {command}"),
            working_dir: "C:\\\\work".into(),
            stdout: stdout.into(),
            stderr: "ошибка в stderr".into(),
            output_truncated: false,
        }
    }

    fn password() -> &'static str {
        // The derivation is deliberately slow in production; the tests use
        // `KeyRing::for_tests`, so the phrases only need to be distinct.
        "Пароль журнала 2026"
    }

    fn keyring(dir: &Path) -> KeyRing {
        KeyRing::for_tests(&dir.join("history.key"))
    }

    fn store(dir: &Path) -> HistoryStore {
        let ring = keyring(dir);
        let key = ring.set_password(password()).unwrap();
        HistoryStore::open(&dir.join("history.db"), key).unwrap()
    }

    #[test]
    fn record_round_trips_through_encryption() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        let record = RunRecord::summary_only(summary("Секретное имя кнопки", Utc::now()));
        store.record(&record).unwrap();
        let page = store.list(10).unwrap();
        assert_eq!(page.rows, vec![record.summary]);
        assert_eq!(page.skipped, 0);
    }

    #[test]
    fn details_round_trip_and_are_reachable_by_id() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        let summary = summary("Бэкап", Utc::now());
        let record = RunRecord::with_details(
            summary.clone(),
            details("Write-Output 'готово'", "готово\r\n"),
        );
        store.record(&record).unwrap();
        let stored = store.details(summary.id).unwrap().expect("details stored");
        assert_eq!(stored, record.details.unwrap());
        assert!(store.details(Uuid::new_v4()).unwrap().is_none());
    }

    #[test]
    fn a_record_without_details_still_lists_its_summary() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        let summary = summary("Старая запись", Utc::now());
        store
            .record(&RunRecord::summary_only(summary.clone()))
            .unwrap();
        assert!(store.details(summary.id).unwrap().is_none());
        assert_eq!(store.list(10).unwrap().rows, vec![summary]);
    }

    #[test]
    fn command_and_output_are_not_stored_in_plaintext() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        store
            .record(&RunRecord::with_details(
                summary("Секрет", Utc::now()),
                details("Invoke-SecretTask -Key 42", "секретный вывод"),
            ))
            .unwrap();
        drop(store);
        let mut bytes = Vec::new();
        for name in ["history.db", "history.db-wal", "history.db-shm"] {
            let path = dir.path().join(name);
            if path.exists() {
                bytes.extend_from_slice(&std::fs::read(path).unwrap());
            }
        }
        for needle in ["Секрет", "Invoke-SecretTask", "секретный вывод"] {
            assert!(
                !bytes
                    .windows(needle.len())
                    .any(|window| window == needle.as_bytes()),
                "{needle} must not appear in the database files"
            );
        }
    }

    #[test]
    fn a_legacy_raw_key_opens_the_journal_without_a_password() {
        let dir = tempfile::tempdir().unwrap();
        let legacy_key = JournalKey::generate();
        write_legacy_key(&dir.path().join("history.key"), &legacy_key).unwrap();
        let ring = keyring(dir.path());
        assert!(ring.is_legacy());
        let key = ring.unlock("").unwrap();
        assert_eq!(key.as_bytes(), legacy_key.as_bytes());
        let store = HistoryStore::open(&dir.path().join("history.db"), key).unwrap();
        store
            .record(&RunRecord::summary_only(summary("Старое", Utc::now())))
            .unwrap();
        assert_eq!(store.list(10).unwrap().rows.len(), 1);
    }

    #[test]
    fn setting_a_password_keeps_the_records_of_a_legacy_journal() {
        let dir = tempfile::tempdir().unwrap();
        let ring = keyring(dir.path());
        let legacy_key = JournalKey::generate();
        write_legacy_key(ring.path(), &legacy_key).unwrap();
        let store =
            HistoryStore::open(&dir.path().join("history.db"), ring.unlock("").unwrap()).unwrap();
        let record = summary("До пароля", Utc::now());
        store
            .record(&RunRecord::summary_only(record.clone()))
            .unwrap();
        let key = ring.set_password(password()).unwrap();
        assert_eq!(key.as_bytes(), legacy_key.as_bytes(), "same data key");
        assert!(!ring.is_legacy());
        drop(store);
        let unlocked = ring.unlock(password()).unwrap();
        let reopened = HistoryStore::open(&dir.path().join("history.db"), unlocked).unwrap();
        assert_eq!(reopened.list(10).unwrap().rows, vec![record]);
    }

    #[test]
    fn a_wrong_password_is_rejected_instead_of_returning_an_empty_journal() {
        let dir = tempfile::tempdir().unwrap();
        let _store = store(dir.path());
        let ring = keyring(dir.path());
        assert_eq!(
            ring.unlock("не тот пароль").unwrap_err(),
            HistoryError::BadPassword
        );
        assert!(ring.has_password());
    }

    #[test]
    fn reopening_with_the_same_password_reads_records() {
        let dir = tempfile::tempdir().unwrap();
        let record = summary("Отчёт", Utc::now());
        store(dir.path())
            .record(&RunRecord::summary_only(record.clone()))
            .unwrap();
        let key = keyring(dir.path()).unlock(password()).unwrap();
        let reopened = HistoryStore::open(&dir.path().join("history.db"), key).unwrap();
        assert_eq!(reopened.list(10).unwrap().rows, vec![record]);
    }

    #[test]
    fn a_keyring_written_with_pbkdf2_still_opens() {
        let dir = tempfile::tempdir().unwrap();
        let ring = keyring(dir.path());
        let key = JournalKey::generate();
        ring.write_legacy_pbkdf2(&key, password()).unwrap();
        let file = std::fs::read_to_string(ring.path()).unwrap();
        assert!(file.contains("pbkdf2-hmac-sha256"), "{file}");
        let opened = ring.unlock(password()).unwrap();
        assert_eq!(opened.as_bytes(), key.as_bytes());
        assert_eq!(
            ring.unlock("другой пароль").unwrap_err(),
            HistoryError::BadPassword
        );
    }

    #[test]
    fn a_keyring_with_an_unknown_algorithm_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let ring = keyring(dir.path());
        ring.set_password(password()).unwrap();
        let text = std::fs::read_to_string(ring.path()).unwrap();
        std::fs::write(ring.path(), text.replace("argon2id", "rot13")).unwrap();
        let error = ring.unlock(password()).unwrap_err();
        assert!(matches!(error, HistoryError::Key(_)), "{error}");
    }

    #[test]
    fn a_reset_key_cannot_read_old_rows_and_clear_removes_them() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        store
            .record(&RunRecord::summary_only(summary("До сброса", Utc::now())))
            .unwrap();
        drop(store);
        let ring = keyring(dir.path());
        let fresh = ring.reset("новый пароль").unwrap();
        let reopened = HistoryStore::open(&dir.path().join("history.db"), fresh).unwrap();
        let page = reopened.list(10).unwrap();
        assert!(page.rows.is_empty());
        assert_eq!(page.skipped, 1, "unreadable rows must be counted");
        assert_eq!(reopened.clear().unwrap(), 1);
        assert_eq!(reopened.list(10).unwrap().skipped, 0);
    }

    #[test]
    fn a_second_set_password_is_refused_instead_of_rotating_the_key() {
        let dir = tempfile::tempdir().unwrap();
        let ring = keyring(dir.path());
        ring.set_password(password()).unwrap();
        assert_eq!(
            ring.set_password("другой пароль").unwrap_err(),
            HistoryError::AlreadySet
        );
        // The original password still opens the journal.
        assert!(ring.unlock(password()).is_ok());
    }

    #[test]
    fn changing_the_password_keeps_the_data_key() {
        let dir = tempfile::tempdir().unwrap();
        let ring = KeyRing::for_tests(&dir.path().join("history.key"));
        let first = ring.set_password("первый пароль").unwrap();
        let changed = ring
            .change_password("первый пароль", "второй пароль")
            .unwrap();
        assert_eq!(first.as_bytes(), changed.as_bytes());
        assert_eq!(
            ring.unlock("первый пароль").unwrap_err(),
            HistoryError::BadPassword
        );
        assert_eq!(
            ring.unlock("второй пароль").unwrap().as_bytes(),
            first.as_bytes()
        );
    }

    #[test]
    fn the_keyring_file_does_not_contain_the_data_key() {
        let dir = tempfile::tempdir().unwrap();
        let ring = keyring(dir.path());
        let key = ring.set_password(password()).unwrap();
        let raw = std::fs::read(ring.path()).unwrap();
        assert!(
            !raw.windows(KEY_LEN).any(|window| window == key.as_bytes()),
            "the data key must not be written to disk unwrapped"
        );
        let text = String::from_utf8(raw).unwrap();
        assert!(text.contains("argon2id"));
        assert!(text.contains("salt"));
    }

    #[test]
    fn two_writers_share_one_database() {
        let dir = tempfile::tempdir().unwrap();
        let ring = keyring(dir.path());
        let key = ring.set_password(password()).unwrap();
        let first = HistoryStore::open(&dir.path().join("history.db"), key.clone()).unwrap();
        let second = HistoryStore::open(&dir.path().join("history.db"), key).unwrap();
        let a = summary("Кнопка A", Utc::now());
        let b = summary("Кнопка B", Utc::now());
        first.record(&RunRecord::summary_only(a.clone())).unwrap();
        second.record(&RunRecord::summary_only(b.clone())).unwrap();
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
    }

    #[test]
    fn old_records_are_pruned_on_write() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        let old = summary(
            "Старая",
            Utc::now() - chrono::Duration::days(RETENTION_DAYS + 1),
        );
        store.record(&RunRecord::summary_only(old)).unwrap();
        let fresh = summary("Новая", Utc::now());
        store
            .record(&RunRecord::summary_only(fresh.clone()))
            .unwrap();
        assert_eq!(store.list(10).unwrap().rows, vec![fresh]);
    }

    #[test]
    fn a_huge_output_keeps_both_ends_and_says_what_was_dropped() {
        let mut long = String::from("НАЧАЛО\n");
        long.push_str(&"x".repeat(MAX_STORED_OUTPUT * 2));
        long.push_str("\nКОНЕЦ");
        let mut truncated = false;
        let capped = cap_stream(&long, &mut truncated);
        assert!(truncated);
        assert!(capped.len() <= MAX_STORED_OUTPUT + 200, "{}", capped.len());
        assert!(capped.starts_with("НАЧАЛО"));
        assert!(capped.ends_with("КОНЕЦ"));
        assert!(capped.contains("сократил вывод"));
    }

    #[test]
    fn a_short_output_is_kept_verbatim() {
        let mut truncated = false;
        let text = "короткий вывод";
        assert_eq!(cap_stream(text, &mut truncated), text);
        assert!(!truncated);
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
        let key = keyring(dir.path()).unlock(password()).unwrap();
        assert!(HistoryStore::open(&dir.path().join("history.db"), key).is_err());
    }
}
