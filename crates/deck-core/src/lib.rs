//! Panel schema, validation and atomic persistence.
//!
//! Reading never touches the disk: a corrupted file is diagnosed without
//! creating copies, and recovery falls back to the backup written by the
//! previous successful save. Writing goes through a short cross-process
//! lock and an expected-revision check so two windows cannot silently
//! overwrite each other.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};
use uuid::Uuid;

pub const SCHEMA_VERSION: u32 = 1;

/// Максимальная длина текста команды одной кнопки в байтах UTF-8 (32 КиБ).
/// План восстановления при превышении: чтение не меняет файл на диске, а берёт
/// `.json.bak`; при следующей записи старый `deck.json` сохраняется рядом как
/// `.json.corrupt`, откуда команду можно вернуть вручную, сократив её.
pub const MAX_COMMAND_BYTES: usize = 32 * 1024;

/// Максимальный размер файла `deck.json` (8 МиБ). 64 кнопки с командами до
/// 32 КиБ занимают около 2 МиБ в обычном тексте; 8 МиБ оставляют запас на
/// JSON-экранирование. `save_deck_within` проверяет размер сериализованного
/// файла до записи, поэтому сохранённая панель всегда читается обратно.
pub const MAX_DECK_FILE_BYTES: u64 = 8 * 1024 * 1024;

/// How long a save may wait for another process holding the panel lock.
pub const LOCK_WAIT: Duration = Duration::from_secs(4);
const LOCK_POLL: Duration = Duration::from_millis(40);

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ScriptButton {
    pub id: Uuid,
    pub name: String,
    pub icon: u8,
    pub color: u8,
    pub shell: Shell,
    pub command: String,
    pub working_dir: String,
    pub timeout_seconds: u32,
    pub confirm: bool,
    pub cron: Option<String>,
    pub enabled: bool,
    /// Run through the UAC prompt under the administrator token. Windows
    /// shows the consent dialog (or asks for credentials when the user is not
    /// an administrator), so the run cannot be silent and cannot be
    /// scheduled: the service has no interactive token.
    #[serde(default)]
    pub elevated: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Shell {
    Powershell,
    Cmd,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Deck {
    pub version: u32,
    /// Data revision of this panel copy, bumped by every successful save.
    /// `version` is the schema version and must not be confused with it.
    #[serde(default)]
    pub revision: u64,
    pub columns: u8,
    #[serde(default = "default_rows")]
    pub rows: u8,
    #[serde(default = "default_button_size")]
    pub button_size: u8,
    pub buttons: Vec<ScriptButton>,
}

fn default_rows() -> u8 {
    2
}
fn default_button_size() -> u8 {
    100
}

impl Default for Deck {
    fn default() -> Self {
        Self {
            version: SCHEMA_VERSION,
            revision: 0,
            columns: 4,
            rows: 2,
            button_size: 100,
            buttons: vec![],
        }
    }
}

impl Deck {
    pub fn validate(&self) -> Result<(), String> {
        if self.version != SCHEMA_VERSION {
            return Err(format!("Неподдерживаемая версия панели: {}", self.version));
        }
        if !(1..=8).contains(&self.columns) {
            return Err("Число столбцов должно быть от 1 до 8".into());
        }
        if !(1..=8).contains(&self.rows) {
            return Err("Число строк должно быть от 1 до 8".into());
        }
        if !(70..=150).contains(&self.button_size) {
            return Err("Размер кнопок должен быть от 70 до 150 процентов".into());
        }
        if self.buttons.len() > 64 {
            return Err("Панель не может содержать больше 64 кнопок".into());
        }
        let mut ids = std::collections::HashSet::new();
        for b in &self.buttons {
            if b.name.trim().is_empty() || b.name.chars().count() > 42 {
                return Err("Название кнопки обязательно и должно быть короче 43 символов".into());
            }
            if b.command.trim().is_empty() {
                return Err(format!("У кнопки «{}» нет команды", b.name));
            }
            if b.command.len() > MAX_COMMAND_BYTES {
                return Err(format!(
                    "Команда кнопки «{}» слишком длинная: больше 32 КБ",
                    b.name
                ));
            }
            if b.timeout_seconds == 0 || b.timeout_seconds > 86_400 {
                return Err("Тайм-аут должен быть от 1 до 86400 секунд".into());
            }
            if !ids.insert(b.id) {
                return Err("Идентификаторы кнопок должны быть уникальны".into());
            }
            // A scheduled task runs inside the service; the service cannot
            // answer a UAC prompt, so an elevated button must stay manual.
            if b.elevated && b.enabled && b.cron.is_some() {
                return Err(format!(
                    "Кнопку «{}» нельзя запускать от администратора по расписанию: служба не может показать запрос UAC",
                    b.name
                ));
            }
            // One validator for reads and writes: a full cron parse, not
            // just a field count, so IPC and disk agree on what is valid.
            if let Some(cron) = &b.cron {
                deck_scheduler::CronExpression::parse(cron)
                    .map_err(|e| format!("Некорректное выражение cron у «{}»: {e}", b.name))?;
            }
        }
        Ok(())
    }
}

/// Windows `canonicalize()` returns a verbatim path (`\\?\C:\…`).
/// `cmd.exe` refuses such a path as its working directory ("UNC paths are not
/// supported") and PowerShell shows it verbatim in `Get-Location`, so every
/// path handed to a shell is converted back to the plain form. The `dunce`
/// crate does the same; this keeps the dependency list unchanged.
pub fn plain_path(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        let text = path.to_string_lossy();
        // A lossy conversion would corrupt unusual file names: keep the
        // verbatim path in that case instead of producing a wrong one.
        if text.contains('\u{FFFD}') {
            return path;
        }
        if let Some(plain) = strip_verbatim(&text) {
            return PathBuf::from(plain);
        }
    }
    path
}

/// Moves pre-N-20 journal files from `data_dir` (`data/`) into
/// `data_dir/history`. Never overwrites an entry already present at the target
/// and never deletes a legacy file it did not move. Sidecars `-wal`/`-shm` are
/// moved only together with `history.db`, so a WAL of another database cannot
/// be attached to a different file.
pub fn migrate_legacy_history_in(data_dir: &Path) -> Vec<String> {
    let target_dir = data_dir.join("history");
    let mut notes = Vec::new();
    let mut dir_ready = false;

    let mut move_one = |name: &str| -> bool {
        let from = data_dir.join(name);
        if fs::symlink_metadata(&from).is_err() {
            return false;
        }
        let to = target_dir.join(name);
        if fs::symlink_metadata(&to).is_ok() {
            return false;
        }
        if !dir_ready {
            if let Err(e) = fs::create_dir_all(&target_dir) {
                notes.push(format!(
                    "Не удалось создать папку журнала {}: {e}",
                    target_dir.display()
                ));
                dir_ready = true;
                return false;
            }
            dir_ready = true;
        }
        match fs::rename(&from, &to) {
            Ok(()) => true,
            Err(e) => {
                notes.push(format!(
                    "Не удалось перенести {} в {}: {e}",
                    from.display(),
                    to.display()
                ));
                false
            }
        }
    };

    let db_moved = move_one("history.db");
    if db_moved {
        move_one("history.db-wal");
        move_one("history.db-shm");
    }
    move_one("history.key");
    notes
}

/// Splits a verbatim Windows path into its plain form.
#[cfg_attr(not(windows), allow(dead_code))]
fn strip_verbatim(text: &str) -> Option<String> {
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        return Some(format!(r"\\{rest}"));
    }
    text.strip_prefix(r"\\?\").map(str::to_owned)
}

/// Directory (relative to the application root) holding the journal database
/// (N-20). Kept separate from the rest of `data/` so `M` rights for the
/// scheduler service do not reach `data/webview` (WebView2 profile) or
/// `data/service`. The user keyring `history.key` lives alongside the DB.
pub const HISTORY_DIR_RELATIVE: &str = "data/history";

pub struct PortablePaths {
    pub root: PathBuf,
    pub config: PathBuf,
    pub data: PathBuf,
    pub images: PathBuf,
    pub scripts: PathBuf,
    pub logs: PathBuf,
    pub temp: PathBuf,
    pub webview: PathBuf,
}

impl PortablePaths {
    pub fn beside(executable: &Path) -> Result<Self, String> {
        let root = executable
            .parent()
            .ok_or("Не удалось определить папку приложения")?
            .to_path_buf();
        let p = Self {
            config: root.join("config"),
            data: root.join("data"),
            images: root.join("images"),
            scripts: root.join("scripts"),
            logs: root.join("log"),
            temp: root.join("tmp"),
            webview: root.join("data/webview"),
            root,
        };
        // `images`/`scripts` stay in the struct (old installs have the
        // folders and the model may grow import/export later) but are no
        // longer created: nothing reads or writes them (F-19).
        let history_dir = p.history_dir();
        for dir in [
            &p.config,
            &p.data,
            &history_dir,
            &p.logs,
            &p.temp,
            &p.webview,
        ] {
            fs::create_dir_all(dir)
                .map_err(|e| format!("Не удаётся создать {}: {e}", dir.display()))?;
        }
        let probe = p.temp.join(".write-test");
        fs::write(&probe, b"ok")
            .map_err(|e| format!("Папка приложения должна быть доступна для записи: {e}"))?;
        let _ = fs::remove_file(&probe);
        p.prune_stale_scripts();
        Ok(p)
    }

    pub fn deck_file(&self) -> PathBuf {
        self.config.join("deck.json")
    }

    pub fn history_dir(&self) -> PathBuf {
        self.data.join("history")
    }

    pub fn history_db(&self) -> PathBuf {
        self.history_dir().join("history.db")
    }

    pub fn history_key(&self) -> PathBuf {
        self.history_dir().join("history.key")
    }

    /// Moves pre-N-20 `history.db` (with its `-wal`/`-shm` sidecars) and
    /// `history.key` from `data/` into `data/history/`. Existing files in
    /// `data/history/` are never overwritten or deleted. Returns messages
    /// describing any move that failed so the caller can write them to its log.
    pub fn migrate_legacy_history(&self) -> Vec<String> {
        migrate_legacy_history_in(&self.data)
    }

    /// Removes leftover run scripts older than a week (a crashed process
    /// cannot run its cleanup guard). Recent files are never touched, so
    /// a run of another process is safe; unique run names already make
    /// retries possible without this pass.
    fn prune_stale_scripts(&self) {
        let Ok(entries) = fs::read_dir(&self.temp) else {
            return;
        };
        let now = Utc::now();
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            // Run scripts are `scriptdeck-<uuid>.ps1`; the per-button lock
            // files are `.scriptdeck-run-<id>.lock` and used to be missed by
            // this filter.
            if !name.starts_with("scriptdeck-") && !name.starts_with(".scriptdeck-run-") {
                continue;
            }
            let Ok(meta) = entry.metadata() else { continue };
            let Ok(modified) = meta.modified() else {
                continue;
            };
            let Ok(age) = now
                .signed_duration_since(DateTime::<Utc>::from(modified))
                .to_std()
            else {
                continue;
            };
            if age > Duration::from_secs(7 * 24 * 3600) {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

/// Parses and validates a panel file. Pure read: no copies, no writes.
fn read_valid(path: &Path) -> Option<Deck> {
    if !fs::metadata(path).is_ok_and(|meta| meta.len() <= MAX_DECK_FILE_BYTES) {
        return None;
    }
    let text = fs::read_to_string(path).ok()?;
    let deck: Deck = serde_json::from_str(&text).ok()?;
    deck.validate().ok()?;
    Some(deck)
}

/// Explains why a panel file was rejected without echoing file contents
/// (AGENTS.md: no command text in diagnostics). serde_json errors carry
/// only a category and a position; validation messages carry names, not
/// commands.
fn read_error(path: &Path) -> String {
    if fs::metadata(path).is_ok_and(|meta| meta.len() > MAX_DECK_FILE_BYTES) {
        return "Файл панели повреждён: размер больше 8 МБ".into();
    }
    match fs::read_to_string(path) {
        Err(e) => format!("Не удалось прочитать панель: {e}"),
        Ok(text) => match serde_json::from_str::<Deck>(&text) {
            Err(e) => format!(
                "Файл панели повреждён: ошибка данных (строка {}, колонка {})",
                e.line(),
                e.column()
            ),
            Ok(deck) => format!(
                "Файл панели повреждён: {}",
                deck.validate()
                    .err()
                    .unwrap_or_else(|| "неизвестная ошибка".into())
            ),
        },
    }
}

/// Результат чтения панели: сама панель и признак того, что `deck.json` был
/// повреждён и панель прочитана из резервной копии `.json.bak` (N-07).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Loaded {
    pub deck: Deck,
    pub recovered: bool,
}

pub fn load_deck(path: &Path) -> Result<Deck, String> {
    load_deck_detailed(path).map(|loaded| loaded.deck)
}

/// Читает панель и сообщает, восстановлена ли она из резервной копии.
/// Восстановление ничего не пишет на диск: служба и окно должны увидеть
/// признак `recovered`, чтобы не запускать устаревшие расписания молча.
pub fn load_deck_detailed(path: &Path) -> Result<Loaded, String> {
    if !path.exists() {
        return Ok(Loaded {
            deck: Deck::default(),
            recovered: false,
        });
    }
    if let Some(deck) = read_valid(path) {
        return Ok(Loaded {
            deck,
            recovered: false,
        });
    }
    // The stored JSON is invalid: recover from the backup written by the
    // previous successful save, without touching the disk.
    read_valid(&path.with_extension("json.bak"))
        .map(|deck| Loaded {
            deck,
            recovered: true,
        })
        .ok_or_else(|| read_error(path))
}

/// Saves the panel atomically under a cross-process lock and checks the
/// expected revision, returning the new revision. Two windows loading
/// the same revision cannot both succeed: the loser gets an explicit
/// conflict instead of silently dropping the other window's changes.
pub fn save_deck(path: &Path, deck: &Deck) -> Result<u64, String> {
    save_deck_within(path, deck, LOCK_WAIT)
}

/// Same as [`save_deck`] with an explicit lock budget. Tests use a short
/// budget instead of waiting the production four seconds.
pub fn save_deck_within(path: &Path, deck: &Deck, wait: Duration) -> Result<u64, String> {
    deck.validate()?;
    with_panel_lock(path, wait, || {
        let current = read_valid(path);
        if let Some(current) = &current {
            if current.revision != deck.revision {
                return Err("Панель изменена в другом окне; обновите её перед сохранением".into());
            }
        }
        let mut saved = deck.clone();
        saved.revision = deck.revision + 1;
        let bytes = serde_json::to_vec_pretty(&saved).map_err(|e| e.to_string())?;
        if bytes.len() as u64 > MAX_DECK_FILE_BYTES {
            return Err("Панель слишком большая для сохранения: больше 8 МБ".into());
        }
        let parent = path
            .parent()
            .ok_or_else(|| "Путь к панели не может быть пустым".to_string())?;
        fs::create_dir_all(parent).map_err(|e| format!("Не удалось создать папку панели: {e}"))?;

        // The temporary file is flushed to the device before the rename:
        // otherwise a power loss can leave a truncated panel while the
        // backup has already been rotated.
        let tmp = path.with_extension("json.tmp");
        {
            let mut file = fs::File::create(&tmp)
                .map_err(|e| format!("Не удалось записать временный файл: {e}"))?;
            file.write_all(&bytes)
                .map_err(|e| format!("Не удалось записать временный файл: {e}"))?;
            file.sync_all()
                .map_err(|e| format!("Не удалось сбросить данные на диск: {e}"))?;
        }

        let backup = path.with_extension("json.bak");
        if current.is_some() {
            // Only a file that passed validate() may become the backup.
            fs::copy(path, &backup)
                .map_err(|e| format!("Не удалось создать резервную копию: {e}"))?;
        } else if path.exists() {
            // An unreadable file is kept for diagnostics under its own
            // name, never on top of a good backup.
            let corrupt = path.with_extension("json.corrupt");
            let _ = fs::remove_file(&corrupt);
            let _ = fs::rename(path, &corrupt);
        }
        replace_file(&tmp, path)
            .map_err(|e| format!("Не удалось атомарно сохранить панель: {e}"))?;
        Ok(saved.revision)
    })
}

/// Serializes writers through an OS lock on a file beside the panel.
/// The lock is owned by the kernel and vanishes with the handle, so a
/// crashed writer never blocks a retry and there are no "stale lock"
/// heuristics to race with. The lock file itself is kept: unlinking it
/// would race with a waiter that already opened the same file.
fn with_panel_lock<T>(
    target: &Path,
    wait: Duration,
    f: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    let lock_path = target.with_extension("json.lock");
    if let Some(parent) = lock_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let file = fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(&lock_path)
        .map_err(|e| format!("Не удалось открыть блокировку панели: {e}"))?;
    let started = Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => break,
            Err(fs::TryLockError::WouldBlock) => {
                if started.elapsed() >= wait {
                    return Err("Панель сохраняется другим окном; повторите позже".into());
                }
                thread::sleep(LOCK_POLL);
            }
            Err(fs::TryLockError::Error(e)) => {
                return Err(format!("Не удалось заблокировать панель: {e}"))
            }
        }
    }
    // The guard releases the lock when it is dropped, including on the
    // error paths above.
    let _guard = PanelLock(file);
    f()
}

/// Releases the OS lock on drop; the file stays on disk on purpose.
struct PanelLock(fs::File);

impl Drop for PanelLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

#[cfg(not(windows))]
fn replace_file(from: &Path, to: &Path) -> io::Result<()> {
    fs::rename(from, to)
}

#[cfg(windows)]
fn replace_file(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
    };
    let from_wide: Vec<u16> = from
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let to_wide: Vec<u16> = to
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    // MOVEFILE_REPLACE_EXISTING replaces a target another process may
    // hold open for reading: the file becomes shared with delete.
    // MOVEFILE_WRITE_THROUGH makes the rename reach the device before the
    // call returns, so the panel cannot be lost while the backup is gone.
    let ok = unsafe {
        MoveFileExW(
            from_wide.as_ptr(),
            to_wide.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if ok != 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn valid_deck() -> Deck {
        let mut d = Deck::default();
        d.buttons.push(ScriptButton {
            id: Uuid::new_v4(),
            name: "Тест".into(),
            icon: 0,
            color: 0,
            shell: Shell::Powershell,
            command: "Write-Output 1".into(),
            working_dir: ".".into(),
            timeout_seconds: 30,
            confirm: false,
            cron: None,
            enabled: true,
            elevated: false,
        });
        d
    }

    #[test]
    fn empty_deck_is_valid_and_versioned() {
        let d = Deck::default();
        assert_eq!(d.version, SCHEMA_VERSION);
        assert_eq!(d.revision, 0);
        assert!(d.validate().is_ok());
    }

    #[test]
    fn rejects_invalid_grid() {
        let d = Deck {
            columns: 0,
            ..Deck::default()
        };
        assert!(d.validate().is_err());
    }

    #[test]
    fn round_trip_persists_and_creates_backup() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("deck.json");
        let mut d = valid_deck();
        let rev = save_deck(&path, &d).unwrap();
        assert_eq!(rev, 1);
        d.revision = 1;
        assert_eq!(load_deck(&path).unwrap(), d);
        let rev = save_deck(&path, &d).unwrap();
        assert_eq!(rev, 2);
        // The second save backs up the first version. The lock file is
        // kept on purpose: it is the carrier of the OS lock, not a marker
        // that has to be cleaned up.
        assert!(path.with_extension("json.bak").exists());
        assert!(dir.path().join("deck.json.lock").exists());
    }

    #[test]
    fn legacy_json_without_revision_loads_and_saves() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("deck.json");
        // Pre-revision panel file: no `revision` field at all.
        fs::write(
            &path,
            br#"{"version":1,"columns":3,"rows":2,"buttonSize":100,"buttons":[]}"#,
        )
        .unwrap();
        let mut deck = load_deck(&path).unwrap();
        assert_eq!(deck.revision, 0);
        assert_eq!(deck.columns, 3);
        deck.columns = 4;
        assert_eq!(save_deck(&path, &deck).unwrap(), 1);
        assert_eq!(load_deck(&path).unwrap().columns, 4);
    }

    /// An elevated button runs through a UAC prompt, so the service cannot
    /// execute it on a schedule: the panel refuses to save that combination
    /// instead of silently never running it.
    #[test]
    fn an_elevated_button_cannot_be_scheduled() {
        let mut deck = valid_deck();
        let button = &mut deck.buttons[0];
        button.elevated = true;
        button.enabled = true;
        button.cron = Some("0 20 * * *".into());
        let error = deck.validate().expect_err("scheduled elevation is refused");
        assert!(error.contains("администратора"), "{error}");

        // Manual elevation stays valid, and so does a disabled schedule.
        deck.buttons[0].enabled = false;
        assert!(deck.validate().is_ok());
        deck.buttons[0].enabled = true;
        deck.buttons[0].cron = None;
        assert!(deck.validate().is_ok());
    }

    /// Panels written before the flag existed load as "not elevated".
    #[test]
    fn a_panel_without_the_elevated_field_loads() {
        let mut deck = valid_deck();
        deck.buttons[0].cron = None;
        let json = serde_json::to_string(&deck).unwrap();
        let legacy = json.replace(",\"elevated\":false", "");
        assert!(
            !legacy.contains("elevated"),
            "the field is removed on purpose"
        );
        let parsed: Deck = serde_json::from_str(&legacy).unwrap();
        assert!(!parsed.buttons[0].elevated);
        assert!(parsed.validate().is_ok());
    }

    /// F-19: the lock file of a deleted button used to live forever,
    /// because the sweep only looked at `scriptdeck-*` names.
    #[test]
    fn a_stale_button_lock_is_removed_and_a_fresh_one_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("ScriptDeck.exe");
        fs::write(&exe, b"stub").unwrap();
        let paths = PortablePaths::beside(&exe).unwrap();
        let stale = paths.temp.join(".scriptdeck-run-11111111.lock");
        let fresh = paths.temp.join(".scriptdeck-run-22222222.lock");
        fs::write(&stale, b"").unwrap();
        fs::write(&fresh, b"").unwrap();
        let old = std::time::SystemTime::now() - Duration::from_secs(30 * 24 * 3600);
        fs::OpenOptions::new()
            .write(true)
            .open(&stale)
            .unwrap()
            .set_modified(old)
            .unwrap();

        let _ = PortablePaths::beside(&exe).unwrap();

        assert!(!stale.exists(), "a month-old lock must be swept");
        assert!(fresh.exists(), "a lock of a live run must stay");
    }

    #[test]
    fn stale_revision_is_rejected_as_a_conflict() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("deck.json");
        let deck = Deck::default();
        save_deck(&path, &deck).unwrap(); // disk revision becomes 1
        let err = save_deck(&path, &deck).unwrap_err(); // sender still says 0
        assert!(err.contains("изменена в другом окне"), "{err}");
        let mut fresh = deck;
        fresh.revision = 1;
        assert_eq!(save_deck(&path, &fresh).unwrap(), 2);
    }

    #[test]
    fn broken_json_is_diagnosed_without_copies() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("deck.json");
        fs::write(&path, b"{").unwrap();
        let before: Vec<_> = fs::read_dir(dir.path()).unwrap().collect();
        for _ in 0..100 {
            let err = load_deck(&path).unwrap_err();
            assert!(err.contains("повреждён"), "{err}");
            // Reading must not echo file contents (no command text).
            assert!(!err.contains('{'), "{err}");
        }
        let after: Vec<_> = fs::read_dir(dir.path()).unwrap().collect();
        assert_eq!(before.len(), after.len(), "reading must not create copies");
        assert_eq!(fs::read(&path).unwrap(), b"{");
    }

    #[test]
    fn backup_is_used_when_the_panel_is_corrupted() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("deck.json");
        let mut deck = valid_deck();
        save_deck(&path, &deck).unwrap(); // creates deck.json (rev 1)
        deck.revision = 1;
        save_deck(&path, &deck).unwrap(); // creates deck.json.bak (rev 1)
        fs::write(&path, b"{broken json").unwrap();
        let recovered = load_deck(&path).unwrap();
        assert_eq!(recovered.revision, 1);
        assert_eq!(recovered.buttons.len(), deck.buttons.len());
        // Recovery must not leave timestamped copies behind.
        let copies: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().contains("corrupt"))
            .collect();
        assert!(copies.is_empty());
        deck.revision = recovered.revision;
        deck.buttons = recovered.buttons;
        assert!(
            save_deck(&path, &deck).is_ok(),
            "valid panel must save again"
        );
    }

    #[test]
    fn reading_a_valid_file_never_changes_the_backup() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("deck.json");
        let mut deck = Deck::default();
        save_deck(&path, &deck).unwrap();
        deck.revision = 1;
        save_deck(&path, &deck).unwrap(); // second save creates the backup
        let backup = path.with_extension("json.bak");
        let bak_before = fs::read(&backup).unwrap();
        let listing_before = fs::read_dir(dir.path()).unwrap().count();
        for _ in 0..100 {
            load_deck(&path).unwrap();
        }
        assert_eq!(fs::read(&backup).unwrap(), bak_before);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), listing_before);
    }

    #[test]
    fn invalid_five_field_cron_is_explicitly_diagnosed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("deck.json");
        let mut deck = valid_deck();
        deck.buttons[0].cron = Some("90 * * * *".into());
        let save_err = save_deck(&path, &deck).unwrap_err();
        assert!(
            save_err.contains("Некорректное выражение cron"),
            "{save_err}"
        );
        assert!(save_err.contains("Тест"), "{save_err}");
        // The same validator rejects the file on read.
        fs::create_dir_all(dir.path()).unwrap();
        let mut ok = valid_deck();
        ok.revision = 0;
        save_deck(&path, &ok).unwrap();
        let mut bytes = fs::read(&path).unwrap();
        let text = String::from_utf8_lossy(&bytes).to_string();
        let text = text.replace(
            "\"command\": \"Write-Output 1\"",
            "\"command\": \"Write-Output 1\", \"cron\": \"90 * * * *\"",
        );
        bytes = text.into_bytes();
        fs::write(&path, &bytes).unwrap();
        let load_err = load_deck(&path).unwrap_err();
        assert!(
            load_err.contains("Некорректное выражение cron") || load_err.contains("повреждён"),
            "{load_err}"
        );
    }

    #[test]
    fn saving_over_a_corrupt_file_keeps_the_good_backup() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("deck.json");
        let mut deck = valid_deck();
        save_deck(&path, &deck).unwrap();
        deck.revision = 1;
        save_deck(&path, &deck).unwrap();
        let backup = path.with_extension("json.bak");
        assert!(read_valid(&backup).is_some(), "the backup must be readable");
        // The panel file is damaged after the save; the backup is the only
        // good copy left.
        fs::write(&path, b"{ broken").unwrap();
        let recovered = load_deck(&path).unwrap();
        save_deck_within(&path, &recovered, Duration::from_millis(50)).unwrap();
        assert!(
            read_valid(&backup).is_some(),
            "a corrupt file must never overwrite a valid backup"
        );
        assert!(
            path.with_extension("json.corrupt").exists(),
            "the corrupt file is kept for diagnostics"
        );
        assert!(read_valid(&path).is_some());
    }

    #[test]
    fn detailed_load_reports_recovery_until_the_panel_is_saved_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("deck.json");
        let mut deck = valid_deck();
        save_deck(&path, &deck).unwrap(); // deck.json rev 1
        deck.revision = 1;
        save_deck(&path, &deck).unwrap(); // deck.json rev 2, deck.json.bak rev 1
        let loaded = load_deck_detailed(&path).unwrap();
        assert!(!loaded.recovered);
        assert_eq!(loaded.deck.revision, 2);

        fs::write(&path, b"{broken json").unwrap();
        let loaded = load_deck_detailed(&path).unwrap();
        assert!(
            loaded.recovered,
            "чтение из .bak должно ставить recovered=true"
        );
        assert_eq!(loaded.deck.revision, 1);
        // Старый load_deck по-прежнему возвращает читаемую копию.
        assert_eq!(load_deck(&path).unwrap(), loaded.deck);

        // Явное сохранение восстанавливает читаемый deck.json.
        save_deck(&path, &loaded.deck).unwrap();
        let after = load_deck_detailed(&path).unwrap();
        assert!(!after.recovered);
        assert_eq!(after.deck.buttons.len(), loaded.deck.buttons.len());

        // Отсутствующий deck.json — пустая новая панель, а не восстановление.
        let missing = dir.path().join("fresh.json");
        let fresh = load_deck_detailed(&missing).unwrap();
        assert!(!fresh.recovered);
        assert_eq!(fresh.deck, Deck::default());
    }

    #[test]
    fn command_length_and_file_size_limits_hold_and_old_panels_still_load() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("deck.json");
        let mut deck = valid_deck();

        // Ровно 32 КиБ команды — ещё допустимо.
        let tail = "x".repeat(MAX_COMMAND_BYTES - "Write-Output ".len());
        deck.buttons[0].command = format!("Write-Output {tail}");
        assert_eq!(deck.buttons[0].command.len(), MAX_COMMAND_BYTES);
        assert!(deck.validate().is_ok());
        save_deck(&path, &deck).unwrap();
        assert!(load_deck(&path).is_ok());

        // На один байт длиннее — отклоняется и на записи, и на чтении, без текста команды.
        deck.buttons[0].command.push('x');
        let err = deck.validate().unwrap_err();
        assert!(err.contains("слишком длинная"), "{err}");
        assert!(
            !err.contains("Write-Output"),
            "ошибка не должна цитировать команду: {err}"
        );
        assert!(save_deck(&path, &deck).is_err());

        // Если такой файл появился на диске в обход сохранения без `.bak` —
        // диагностика без текста команды; при наличии `.bak` — восстановление.
        fs::write(&path, serde_json::to_vec_pretty(&deck).unwrap()).unwrap();
        let read_err = load_deck_detailed(&path).unwrap_err();
        assert!(read_err.contains("слишком длинная"), "{read_err}");
        assert!(!read_err.contains("Write-Output"), "{read_err}");

        let mut clean = valid_deck();
        // Первое сохранение делает исправный deck.json (битый сохранится в .corrupt).
        save_deck(&path, &clean).unwrap();
        clean.revision = load_deck(&path).unwrap().revision;
        clean.buttons[0].command = "Write-Output ok".into();
        save_deck(&path, &clean).unwrap(); // deck.json и .bak теперь исправны
        let mut bad = clean.clone();
        bad.revision = load_deck(&path).unwrap().revision;
        bad.buttons[0].command = "Write-Output ".to_string() + &"x".repeat(MAX_COMMAND_BYTES);
        fs::write(&path, serde_json::to_vec_pretty(&bad).unwrap()).unwrap();
        let detailed = load_deck_detailed(&path).unwrap();
        assert!(detailed.recovered);
        assert_eq!(
            detailed.deck,
            load_deck(&path.with_extension("json.bak")).unwrap()
        );

        // Файл больше MAX_DECK_FILE_BYTES тоже не уходит в чтение целиком.
        let big_path = dir.path().join("huge.json");
        let oversized = vec![b' '; (MAX_DECK_FILE_BYTES as usize) + 1];
        fs::write(&big_path, &oversized).unwrap();
        assert!(load_deck_detailed(&big_path).is_err());
        fs::remove_file(&big_path).unwrap();

        // Старые данные: `deck.json` старого формата (без поля `elevated`,
        // обычный многострочный скрипт PowerShell) по-прежнему читается и валиден.
        let legacy_json = r#"{
  "version": 1,
  "revision": 3,
  "columns": 4,
  "rows": 2,
  "buttonSize": 100,
  "buttons": [
    {
      "id": "11111111-1111-1111-1111-111111111111",
      "name": "Ночная копия",
      "icon": 0,
      "color": 0,
      "shell": "powershell",
      "command": "Copy-Item -Path 'C:\\Data\\*' -Destination 'D:\\Backup' -Recurse -Force\nWrite-Host 'Готово'",
      "workingDir": "C:\\Scripts",
      "timeoutSeconds": 300,
      "confirm": true,
      "cron": "0 20 * * *",
      "enabled": true
    }
  ]
}"#;
        let legacy_path = dir.path().join("legacy.json");
        fs::write(&legacy_path, legacy_json).unwrap();
        let legacy = load_deck_detailed(&legacy_path).unwrap();
        assert!(!legacy.recovered);
        assert_eq!(legacy.deck.revision, 3);
        assert_eq!(legacy.deck.buttons.len(), 1);
        assert!(!legacy.deck.buttons[0].elevated);
        assert!(legacy.deck.buttons[0].command.contains("Copy-Item"));
        assert_eq!(load_deck(&legacy_path).unwrap(), legacy.deck);
    }

    #[test]
    fn a_second_writer_reports_busy_instead_of_waiting_forever() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("deck.json");
        let held = fs::OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(path.with_extension("json.lock"))
            .unwrap();
        held.lock().unwrap();
        let err = save_deck_within(&path, &Deck::default(), Duration::from_millis(60)).unwrap_err();
        assert!(err.contains("другим окном"), "{err}");
        assert!(!path.exists(), "a rejected save writes nothing");
        // Releasing the other writer lets the save through.
        held.unlock().unwrap();
        assert_eq!(
            save_deck_within(&path, &Deck::default(), Duration::from_millis(60)).unwrap(),
            1
        );
    }

    #[test]
    fn verbatim_paths_are_converted_back_to_plain_ones() {
        assert_eq!(
            strip_verbatim(r"\\?\C:\Tools\Deck").as_deref(),
            Some(r"C:\Tools\Deck")
        );
        assert_eq!(
            strip_verbatim(r"\\?\UNC\server\share").as_deref(),
            Some(r"\\server\share")
        );
        assert_eq!(strip_verbatim(r"C:\Tools\Deck"), None);
        // The public helper is a no-op where verbatim paths do not exist.
        let path = PathBuf::from("relative/deck.json");
        assert_eq!(plain_path(path.clone()), path);
    }

    #[test]
    fn history_paths_sit_in_data_history() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("ScriptDeck.exe");
        fs::write(&exe, b"").unwrap();
        let paths = PortablePaths::beside(&exe).unwrap();
        assert_eq!(paths.history_dir(), dir.path().join("data/history"));
        assert_eq!(
            paths.history_db(),
            dir.path().join("data/history/history.db")
        );
        assert_eq!(
            paths.history_key(),
            dir.path().join("data/history/history.key")
        );
        assert!(paths.history_dir().is_dir());
        assert!(!dir.path().join("images").exists());
        assert!(!dir.path().join("scripts").exists());
    }

    #[test]
    fn legacy_history_files_move_to_data_history_without_overwriting_new_ones() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        fs::create_dir_all(data.join("webview")).unwrap();
        fs::create_dir_all(data.join("service")).unwrap();
        fs::write(data.join("history.db"), b"db").unwrap();
        fs::write(data.join("history.db-wal"), b"wal").unwrap();
        fs::write(data.join("history.db-shm"), b"shm").unwrap();
        fs::write(data.join("history.key"), b"key").unwrap();
        fs::write(data.join("webview/lock"), b"profile").unwrap();
        fs::write(data.join("service/journal.secret"), b"secret").unwrap();

        let notes = migrate_legacy_history_in(&data);
        assert!(notes.is_empty(), "{notes:?}");
        for (name, expected) in [
            ("history.db", b"db".as_slice()),
            ("history.db-wal", b"wal".as_slice()),
            ("history.db-shm", b"shm".as_slice()),
            ("history.key", b"key".as_slice()),
        ] {
            assert!(!data.join(name).exists(), "{name} должен переехать");
            assert_eq!(fs::read(data.join("history").join(name)).unwrap(), expected);
        }
        // Профиль WebView2 и ключ службы не трогаются.
        assert!(data.join("webview/lock").exists());
        assert!(data.join("service/journal.secret").exists());

        // Повторный запуск — идемпотентен и не затирает новые файлы старыми.
        fs::write(data.join("history.db"), b"OLD").unwrap();
        fs::write(data.join("history.key"), b"OLDKEY").unwrap();
        let notes = migrate_legacy_history_in(&data);
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(
            fs::read(data.join("history/history.db")).unwrap(),
            b"db".to_vec()
        );
        assert_eq!(
            fs::read(data.join("history/history.key")).unwrap(),
            b"key".to_vec()
        );
        assert_eq!(fs::read(data.join("history.db")).unwrap(), b"OLD".to_vec());
    }
}
