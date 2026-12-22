//! Journal access for the UI process: the keyring, the unlock state and the
//! runs that finished while the journal was locked.
//!
//! The key lives in memory only between [`Journal::unlock`] and
//! [`Journal::lock`] (or the end of the process). While it is absent the
//! journal cannot be read or written, so a finished run is kept in a small
//! in-memory queue and written as soon as the user enters the password. The
//! queue is deliberately bounded and is not persisted: a run whose details
//! never reach the journal is a run the user did not unlock for.

use deck_core::PortablePaths;
use deck_history::{HistoryPage, HistoryStore, JournalKey, KeyRing, RunDetails, RunRecord};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::Mutex;
use uuid::Uuid;

/// How many finished runs wait in memory for the password. Beyond this the
/// oldest ones are dropped: the queue must never grow with a forgotten window.
pub const MAX_PENDING: usize = 50;

/// What the UI knows about the journal without touching the ciphertext.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JournalStatus {
    /// A password protects the journal.
    pub password: bool,
    /// The keyring is the pre-password raw key: the journal still opens
    /// without a password, and setting one keeps the old records.
    pub legacy: bool,
    /// The key is in memory: the journal can be listed and written.
    pub unlocked: bool,
    /// Runs that finished while the journal was locked.
    pub pending: usize,
    /// Last problem with the key or the database, if any.
    pub error: Option<String>,
}

struct Opened {
    store: Option<HistoryStore>,
    error: Option<String>,
}

pub struct Journal {
    keyring: KeyRing,
    db_path: PathBuf,
    root: PathBuf,
    opened: Mutex<Opened>,
    pending: Mutex<Vec<RunRecord>>,
}

impl Journal {
    pub fn new(paths: &PortablePaths) -> Self {
        // N-20: переносим старые `data/history.db` и `data/history.key` в
        // `data/history/`, куда выдаётся право изменения службе, не трогая
        // остальную `data/` (профиль WebView2, `journal.secret` службы).
        for note in paths.migrate_legacy_history() {
            let _ = crate::append_log(&paths.logs.join("app.log"), &note);
        }
        Self {
            keyring: KeyRing::at(&paths.history_key()),
            db_path: paths.history_db(),
            root: paths.root.clone(),
            opened: Mutex::new(Opened {
                store: None,
                error: None,
            }),
            pending: Mutex::new(Vec::new()),
        }
    }

    /// The same journal with a cheap key derivation: unit tests only, never
    /// for a journal the user will keep.
    #[doc(hidden)]
    pub fn for_tests(paths: &PortablePaths) -> Self {
        let mut journal = Self::new(paths);
        journal.keyring = KeyRing::for_tests(&paths.history_key());
        journal
    }

    pub fn status(&self) -> JournalStatus {
        let opened = self.guard(&self.opened);
        JournalStatus {
            password: self.keyring.has_password(),
            legacy: self.keyring.is_legacy(),
            unlocked: opened.store.is_some(),
            pending: self.pending_len(),
            error: opened.error.clone(),
        }
    }

    /// Opens the journal with the user's password and writes the runs that
    /// waited for it. A legacy keyring ignores the password (it has none).
    pub fn unlock(&self, password: &str) -> Result<JournalStatus, String> {
        let key = self
            .keyring
            .unlock(password)
            .map_err(|error| error.to_string())?;
        self.open(key)?;
        Ok(self.status())
    }

    /// Forgets the key. Runs that finish from now on wait in memory again.
    pub fn lock(&self) -> JournalStatus {
        // The two mutexes are taken in the order `opened` → `pending`; the
        // guard is released before `status` re-reads them, so a concurrent
        // `open` (which drains `pending` first) cannot deadlock with this.
        self.guard(&self.opened).store = None;
        self.status()
    }

    /// Sets the password of a journal that has none. A legacy raw key is
    /// wrapped as is, so records written before the password stay readable.
    pub fn set_password(&self, password: &str) -> Result<JournalStatus, String> {
        let key = self
            .keyring
            .set_password(password)
            .map_err(|error| error.to_string())?;
        self.open(key)?;
        Ok(self.status())
    }

    /// Replaces the password. The data key does not change, so the records
    /// and the copy sealed for the service stay valid.
    pub fn change_password(&self, current: &str, next: &str) -> Result<JournalStatus, String> {
        let key = self
            .keyring
            .change_password(current, next)
            .map_err(|error| error.to_string())?;
        self.open(key)?;
        Ok(self.status())
    }

    /// Forgets the old password: a fresh key is generated and every record
    /// written before becomes unreadable, so the rows are removed as well.
    /// The caller must have warned the user — this cannot be undone.
    pub fn reset(&self, password: &str) -> Result<JournalStatus, String> {
        let key = self
            .keyring
            .reset(password)
            .map_err(|error| error.to_string())?;
        // Clearing runs through a store opened with the new key: any key can
        // delete rows, and this way the old ciphertext is gone before the
        // journal is listed again.
        let store =
            HistoryStore::open(&self.db_path, key.clone()).map_err(|error| error.to_string())?;
        store.clear().map_err(|error| error.to_string())?;
        self.open(key)?;
        Ok(self.status())
    }

    /// Records a finished run. While the journal is locked the record waits
    /// in memory instead of being dropped silently.
    pub fn record(&self, record: RunRecord) {
        let recorded = {
            let mut opened = self.guard(&self.opened);
            match opened.store.as_ref().map(|store| store.record(&record)) {
                Some(Ok(())) => true,
                Some(Err(error)) => {
                    opened.error = Some(error.to_string());
                    false
                }
                None => false,
            }
        };
        if recorded {
            return;
        }
        let mut pending = self.guard(&self.pending);
        if pending.len() >= MAX_PENDING {
            pending.remove(0);
        }
        pending.push(record);
    }

    /// One page of the journal; an empty page with `locked: true` when the
    /// password has not been entered yet.
    pub fn page(&self, limit: usize) -> Result<HistoryPage, String> {
        let opened = self.guard(&self.opened);
        match &opened.store {
            Some(store) => store.list(limit).map_err(|error| error.to_string()),
            None => Ok(HistoryPage {
                rows: Vec::new(),
                skipped: 0,
                locked: true,
            }),
        }
    }

    /// Command text and output of one run, or `None` when the record carries
    /// no details (written before they were stored, or the run never started).
    pub fn details(&self, id: Uuid) -> Result<Option<RunDetails>, String> {
        let opened = self.guard(&self.opened);
        let Some(store) = &opened.store else {
            return Err(deck_history::HistoryError::Locked.to_string());
        };
        store.details(id).map_err(|error| error.to_string())
    }

    /// True when the key is in memory.
    pub fn is_unlocked(&self) -> bool {
        self.guard(&self.opened).store.is_some()
    }

    fn open(&self, key: JournalKey) -> Result<(), String> {
        let store =
            HistoryStore::open(&self.db_path, key.clone()).map_err(|error| error.to_string())?;
        // The service cannot type the password: seal the same key for this
        // machine so scheduled runs keep reaching the journal. A failure here
        // only disables that, never the user's own journal.
        let sealed = crate::journal_secret::write(&self.root, &key);
        let waiting = self.guard(&self.pending).drain(..).collect::<Vec<_>>();
        let mut problems: Vec<String> = Vec::new();
        for record in waiting {
            if let Err(error) = store.record(&record) {
                problems.push(error.to_string());
            }
        }
        let mut opened = self.guard(&self.opened);
        opened.error = problems.first().cloned();
        opened.store = Some(store);
        if let Err(error) = sealed {
            // Kept out of `error`: the journal itself works, only the
            // service copy failed.
            let _ = crate::append_log(
                &self.root.join("log").join("app.log"),
                &format!("service journal key not sealed: {error}"),
            );
        }
        Ok(())
    }

    fn pending_len(&self) -> usize {
        self.guard(&self.pending).len()
    }

    /// A poisoned lock means another thread panicked while holding it; the
    /// journal is still readable, so the state is recovered instead of
    /// turning every later call into a panic.
    fn guard<'a, T>(&self, mutex: &'a Mutex<T>) -> std::sync::MutexGuard<'a, T> {
        mutex.lock().unwrap_or_else(|error| error.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use deck_history::RunSummary;

    fn paths(dir: &std::path::Path) -> PortablePaths {
        let root = dir.to_path_buf();
        std::fs::create_dir_all(root.join("data")).unwrap();
        PortablePaths {
            config: root.join("config"),
            data: root.join("data"),
            images: root.join("images"),
            scripts: root.join("scripts"),
            logs: root.join("log"),
            temp: root.join("tmp"),
            webview: root.join("data/webview"),
            root,
        }
    }

    fn summary(name: &str) -> RunSummary {
        RunSummary {
            id: Uuid::new_v4(),
            button_id: Uuid::new_v4(),
            button_name: name.into(),
            shell: "PowerShell".into(),
            source: "Вручную".into(),
            started_at: Utc::now(),
            duration_ms: 10,
            exit_code: Some(0),
            cancelled: false,
            timed_out: false,
            error: None,
        }
    }

    fn record(name: &str, command: &str) -> RunRecord {
        RunRecord::with_details(
            summary(name),
            RunDetails {
                command: command.into(),
                executed_command: format!("powershell -Command {command}"),
                working_dir: ".".into(),
                stdout: "вывод".into(),
                stderr: String::new(),
                output_truncated: false,
            },
        )
    }

    #[test]
    fn a_fresh_journal_has_no_password_and_is_locked() {
        let dir = tempfile::tempdir().unwrap();
        let journal = Journal::for_tests(&paths(dir.path()));
        let status = journal.status();
        assert!(!status.password && !status.unlocked && !status.legacy);
        let page = journal.page(10).unwrap();
        assert!(page.locked && page.rows.is_empty());
    }

    #[test]
    fn setting_a_password_opens_the_journal_and_stores_details() {
        let dir = tempfile::tempdir().unwrap();
        let journal = Journal::for_tests(&paths(dir.path()));
        let status = journal.set_password("пароль журнала").unwrap();
        assert!(status.password && status.unlocked);
        let record = record("Бэкап", "Write-Output 'готово'");
        journal.record(record.clone());
        let page = journal.page(10).unwrap();
        assert_eq!(page.rows, vec![record.summary.clone()]);
        assert!(!page.locked);
        let details = journal.details(record.summary.id).unwrap().unwrap();
        assert_eq!(details.command, "Write-Output 'готово'");
    }

    #[test]
    fn a_locked_journal_keeps_finished_runs_in_memory_and_writes_them_on_unlock() {
        let dir = tempfile::tempdir().unwrap();
        let journal = Journal::for_tests(&paths(dir.path()));
        journal.set_password("пароль журнала").unwrap();
        journal.lock();
        let record = record("Пока закрыт", "Get-Date");
        journal.record(record.clone());
        assert_eq!(journal.status().pending, 1);
        assert!(journal.page(10).unwrap().locked);
        assert!(journal.details(record.summary.id).is_err());
        journal.unlock("пароль журнала").unwrap();
        assert_eq!(journal.status().pending, 0);
        assert_eq!(journal.page(10).unwrap().rows, vec![record.summary.clone()]);
        assert_eq!(
            journal.details(record.summary.id).unwrap().unwrap().command,
            "Get-Date"
        );
    }

    #[test]
    fn a_wrong_password_keeps_the_journal_closed() {
        let dir = tempfile::tempdir().unwrap();
        let journal = Journal::for_tests(&paths(dir.path()));
        journal.set_password("пароль журнала").unwrap();
        journal.lock();
        let error = journal.unlock("не тот пароль").unwrap_err();
        assert!(error.contains("Неверный пароль"), "{error}");
        assert!(!journal.status().unlocked);
    }

    #[test]
    fn changing_the_password_keeps_the_records() {
        let dir = tempfile::tempdir().unwrap();
        let journal = Journal::for_tests(&paths(dir.path()));
        journal.set_password("первый").unwrap();
        let record = record("До смены", "Get-Date");
        journal.record(record.clone());
        journal.change_password("первый", "второй").unwrap();
        assert_eq!(journal.page(10).unwrap().rows, vec![record.summary]);
    }

    #[test]
    fn a_reset_removes_every_record_and_needs_the_new_password() {
        let dir = tempfile::tempdir().unwrap();
        let journal = Journal::for_tests(&paths(dir.path()));
        journal.set_password("старый").unwrap();
        journal.record(record("До сброса", "Get-Date"));
        journal.reset("новый").unwrap();
        assert!(journal.page(10).unwrap().rows.is_empty());
        assert_eq!(journal.page(10).unwrap().skipped, 0);
        journal.lock();
        assert!(journal.unlock("старый").is_err());
        journal.unlock("новый").unwrap();
    }

    #[test]
    fn legacy_history_files_in_data_are_migrated_and_stay_readable() {
        let dir = tempfile::tempdir().unwrap();
        let p = paths(dir.path());
        // Имитируем базу предыдущей версии: ключ и база лежат прямо в `data/`.
        let legacy_ring = deck_history::KeyRing::for_tests(&p.data.join("history.key"));
        let legacy_key = legacy_ring.set_password("пароль").unwrap();
        {
            let store = HistoryStore::open(&p.data.join("history.db"), legacy_key).unwrap();
            store.record(&record("Старый запуск", "Get-Date")).unwrap();
        }
        // WAL-файлы при открытии/закрытии могли быть удалены checkpoint'ом;
        // миграция переносит существующие файлы целиком.
        let legacy_journal_dir = p.history_dir();
        assert!(!legacy_journal_dir.exists());
        assert!(p.data.join("history.db").exists());
        assert!(p.data.join("history.key").exists());

        let journal = Journal::for_tests(&p);
        assert!(p.history_db().exists() && p.history_key().exists());
        assert!(!p.data.join("history.db").exists());
        assert!(!p.data.join("history.key").exists());
        let status = journal.unlock("пароль").unwrap();
        assert!(status.unlocked, "{status:?}");
        assert_eq!(journal.page(10).unwrap().rows.len(), 1);
        assert_eq!(
            journal.page(10).unwrap().rows[0].button_name,
            "Старый запуск"
        );
    }

    #[test]
    fn the_pending_queue_is_bounded() {
        let dir = tempfile::tempdir().unwrap();
        let journal = Journal::for_tests(&paths(dir.path()));
        for index in 0..MAX_PENDING + 5 {
            journal.record(record(&format!("Запуск {index}"), "Get-Date"));
        }
        assert_eq!(journal.status().pending, MAX_PENDING);
    }
}
