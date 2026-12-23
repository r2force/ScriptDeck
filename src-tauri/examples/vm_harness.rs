//! Узкий помощник для сквозной приёмки ScriptDeck на изолированной Windows VM
//! (и на эфемерном GitHub-раннере `windows-2025`) внутри `scripts/vm-acceptance.ps1`.
//!
//! Почему нужен отдельный Rust-пример, а не только PowerShell:
//!   - `service_ops::install` / `service_ops::uninstall` работают с SCM через
//!     `RealTool` (API `QueryServiceStatus`, а не парсинг локализованного текста
//!     `sc query` — на русской Windows там нет строки "STATE");
//!   - пароль журнала ставится тем же кодом, что кнопка «Задать пароль» в UI
//!     (`scriptdeck::journal::Journal::set_password`): он создаёт `history.key`
//!     под паролем и запечатывает копию ключа для службы через DPAPI в
//!     `data/service/journal.secret`;
//!   - `deck.json` и `.json.bak` сохраняются и читаются штатным `deck_core`
//!     (`save_deck`, `load_deck_detailed`) с проверкой `Deck::validate()`.
//!
//! Границы безопасности этого примера:
//!   - НЕ вызывается нигде автоматически: только из явно запущенного человеком
//!     или CI скрипта `scripts/vm-acceptance.ps1 -Mode Run -ConfirmIsolatedVm`;
//!   - НЕ показывает `MessageBoxW`, НЕ запрашивает UAC через `runas` и НЕ идёт в
//!     повышение скрытно (его запускают из уже повышенной консоли);
//!   - НЕ принимает и НЕ выполняет `--service` / `--install-service` (с флагом
//!     `--service` процесс сразу падает с кодом 2 без обращения к SCM и без окон),
//!     службой запускается ТОЛЬКО `ScriptDeck.exe`, указанный в `--source-exe`;
//!   - пароль журнала читается только из stdin (`read_password_stdin`), а не из
//!     argv — в командной строке процесса его не видно;
//!   - в stdout печатаются только строки `KEY=VALUE` без пробелов и `=` в значении:
//!     числа, булевы флаги (`0`/`1`) и маленькие фиксированные слова (`running`,
//!     `missing`, `unsupported`). Никогда не печатаются текст команды кнопки,
//!     её stdout/stderr, `RunDetails`, текст ошибок ОС/SCM/SQLite, содержимое
//!     ключей и сам пароль.
//!
//! Сборка (без новых зависимостей и без изменения Cargo.toml/Cargo.lock):
//!   cargo build -p scriptdeck --example vm_harness --locked

use std::{
    collections::HashMap,
    fs,
    io::{self, BufRead, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

use deck_core::{load_deck_detailed, save_deck, Deck, PortablePaths, ScriptButton, Shell};
use deck_history::{HistoryStore, KeyRing};
use scriptdeck::{journal::Journal, journal_secret};
use uuid::Uuid;

#[cfg(windows)]
use deck_core::plain_path;
#[cfg(windows)]
use scriptdeck::service_ops::{self, InstallLayout, Tool, Waits};

const EXIT_OK: u8 = 0;
const EXIT_USAGE: u8 = 2;
const EXIT_OP_FAILED: u8 = 3;
const EXIT_VALIDATE_REJECTED: u8 = 4;

struct Opts {
    map: HashMap<String, String>,
}

impl Opts {
    fn from_env() -> Result<Self, String> {
        let raw: Vec<String> = std::env::args().skip(1).collect();
        Self::from_pairs(&raw)
    }

    fn from_pairs(raw: &[String]) -> Result<Self, String> {
        let mut map = HashMap::new();
        let mut i = 0;
        while i < raw.len() {
            let flag = &raw[i];
            if !flag.starts_with("--") || i + 1 >= raw.len() {
                return Err("expected --key value pairs".to_owned());
            }
            map.insert(flag[2..].to_owned(), raw[i + 1].clone());
            i += 2;
        }
        Ok(Self { map })
    }

    fn req(&self, key: &str) -> Result<&str, String> {
        self.map
            .get(key)
            .map(String::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("missing --{key}"))
    }

    fn get(&self, key: &str) -> Option<&str> {
        self.map.get(key).map(String::as_str)
    }

    fn flag01(&self, key: &str, default: bool) -> Result<bool, String> {
        match self.map.get(key).map(String::as_str) {
            None => Ok(default),
            Some("1") => Ok(true),
            Some("0") => Ok(false),
            _ => Err(format!("--{key} expects 1 or 0")),
        }
    }

    fn root(&self) -> Result<PathBuf, String> {
        Ok(PathBuf::from(self.req("root")?))
    }

    fn button_id(&self) -> Result<Uuid, String> {
        Uuid::parse_str(self.req("button-id")?).map_err(|_| "invalid --button-id".to_owned())
    }
}

fn emit(key: &str, value: &str) {
    // Значение обязано оставаться одним токеном KEY=VALUE (без пробелов, `=`
    // и управляющих символов). Ничего внешнего (команды, ошибки, пароли)
    // сюда не передаётся.
    let safe: String = value
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':') {
                c
            } else {
                '_'
            }
        })
        .collect();
    println!("{key}={safe}");
}

fn emit_bool(key: &str, value: bool) {
    emit(key, if value { "1" } else { "0" });
}

fn read_password_stdin() -> Result<String, String> {
    let mut line = String::new();
    io::stdin()
        .lock()
        .read_line(&mut line)
        .map_err(|_| "stdin read failed".to_owned())?;
    while line.ends_with('\n') || line.ends_with('\r') {
        line.pop();
    }
    if line.is_empty() {
        return Err("empty password on stdin".to_owned());
    }
    Ok(line)
}

fn portable_paths_for_root(root: &Path) -> Result<PortablePaths, String> {
    if !root.is_absolute() {
        return Err("root must be an absolute path".to_owned());
    }
    fs::create_dir_all(root).map_err(|_| "create root failed".to_owned())?;
    // `beside` создаёт config/data/history/log/tmp/webview только внутри папки
    // переданного исполняемого файла. Передаём путь ВНУТРИ тестового root, а не
    // current_exe() хелпера, чтобы рядом с target/... не появлялось папок данных.
    PortablePaths::beside(&root.join("ScriptDeck.exe"))
}

/// Конструктор безопасных тестовых кнопок. Все пути внутри `command` —
/// ASCII-относительные `tmp\...` относительно `working_dir = "."` (корня),
/// поэтому команда не зависит от кодировки временного `.ps1` и кодовой страницы.
fn build_test_deck(opts: &Opts, button_id: Uuid, root: &Path) -> Result<Deck, String> {
    let mode = opts.get("mode").unwrap_or("tick");
    let tag = opts.get("tag").unwrap_or("vmphase");
    if !tag.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') || tag.len() > 24 {
        return Err("tag must be short ascii".to_owned());
    }
    let marker = opts.get("marker").unwrap_or("vm-accept.marker");
    let valid_marker = !marker.is_empty()
        && !marker.contains("..")
        && marker
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'));
    if !valid_marker {
        return Err("marker must be a plain file name".to_owned());
    }
    let sleep_seconds: u32 = opts
        .get("sleep-seconds")
        .unwrap_or("45")
        .parse::<u32>()
        .map_err(|_| "bad sleep seconds".to_owned())?;
    let timeout_seconds: u32 = opts
        .get("timeout-seconds")
        .unwrap_or("120")
        .parse::<u32>()
        .map_err(|_| "bad timeout seconds".to_owned())?;
    if !(1..=600).contains(&sleep_seconds) || !(1..=86_400).contains(&timeout_seconds) {
        return Err("sleep or timeout out of range".to_owned());
    }

    let marker_rel = format!("tmp\\{marker}");
    let command = match mode {
        "tick" => format!("Add-Content -LiteralPath '{marker_rel}' -Value '{tag}'"),
        "long" => format!(
            "Add-Content -LiteralPath '{marker_rel}' -Value 'started-{tag}'; \
             Start-Sleep -Seconds {sleep_seconds}; \
             Add-Content -LiteralPath '{marker_rel}' -Value 'finished-{tag}'"
        ),
        _ => return Err("unknown --mode (tick|long)".to_owned()),
    };

    let cron = match opts.get("cron") {
        None | Some("") | Some("none") => None,
        Some(expr) => Some(expr.to_owned()),
    };

    // Маркер-папка tmp в root должна существовать; для обычного запуска её
    // подготовит также и служба, но запишем панель в готовый корень.
    fs::create_dir_all(root.join("tmp")).map_err(|_| "create tmp failed".to_owned())?;

    let button = ScriptButton {
        id: button_id,
        name: format!("VM-{tag}"),
        icon: 0,
        color: 0,
        shell: Shell::Powershell,
        command,
        working_dir: ".".to_owned(),
        timeout_seconds,
        confirm: false,
        cron,
        enabled: opts.flag01("enabled", true)?,
        elevated: opts.flag01("elevated", false)?,
    };
    Ok(Deck {
        version: 1,
        revision: 0,
        columns: 4,
        rows: 2,
        button_size: 100,
        buttons: vec![button],
    })
}

#[cfg(windows)]
fn query_service_state_string() -> Option<String> {
    let tool = scriptdeck::windows_service::RealTool;
    tool.query_state().ok().map(|s| s.as_str().to_owned())
}

#[cfg(not(windows))]
fn query_service_state_string() -> Option<String> {
    None
}

#[cfg(windows)]
fn program_files_layout() -> Result<InstallLayout, String> {
    InstallLayout::program_files()
}

#[cfg(not(windows))]
fn run_install(_opts: &Opts) -> u8 {
    emit_bool("OK", false);
    emit_bool("UNSUPPORTED_OS", true);
    EXIT_OP_FAILED
}

#[cfg(windows)]
fn run_install(opts: &Opts) -> u8 {
    let root = match opts.root() {
        Ok(p) => p,
        Err(_) => return EXIT_USAGE,
    };
    let source_exe = match opts.get("source-exe") {
        Some(p) if !p.is_empty() => PathBuf::from(p),
        _ => return EXIT_USAGE,
    };
    let layout = match program_files_layout() {
        Ok(l) => l,
        Err(_) => {
            emit_bool("OK", false);
            return EXIT_OP_FAILED;
        }
    };
    let tool = scriptdeck::windows_service::RealTool;
    match service_ops::install(&tool, &root, &source_exe, &layout, Waits::default()) {
        Ok(()) => {
            emit_bool("OK", true);
            emit_bool("SERVICE_EXE", layout.service_exe().is_file());
            let version_ok = fs::read_to_string(layout.version_file())
                .map(|text| text.trim() == env!("CARGO_PKG_VERSION"))
                .unwrap_or(false);
            emit_bool("VERSION_MATCH", version_ok);
            let root_str = plain_path(root.canonicalize().unwrap_or(root))
                .display()
                .to_string();
            let marker_ok = fs::read_to_string(layout.install_dir.join("root.txt"))
                .map(|text| text.trim() == root_str)
                .unwrap_or(false);
            emit_bool("ROOT_MARKER_MATCH", marker_ok);
            EXIT_OK
        }
        Err(_) => {
            emit_bool("OK", false);
            if let Some(state) = query_service_state_string() {
                emit("STATE_AFTER", &state);
            }
            EXIT_OP_FAILED
        }
    }
}

#[cfg(not(windows))]
fn run_uninstall(_opts: &Opts) -> u8 {
    emit_bool("OK", false);
    emit_bool("UNSUPPORTED_OS", true);
    EXIT_OP_FAILED
}

#[cfg(windows)]
fn run_uninstall(opts: &Opts) -> u8 {
    let root = match opts.root() {
        Ok(p) => p,
        Err(_) => return EXIT_USAGE,
    };
    let layout = match program_files_layout() {
        Ok(l) => l,
        Err(_) => {
            emit_bool("OK", false);
            return EXIT_OP_FAILED;
        }
    };
    let tool = scriptdeck::windows_service::RealTool;
    match service_ops::uninstall(&tool, &root, &layout, Waits::default()) {
        Ok(()) => {
            emit_bool("OK", true);
            emit_bool("SERVICE_EXE_GONE", !layout.service_exe().exists());
            emit_bool(
                "ROOT_TXT_GONE",
                !layout.install_dir.join("root.txt").exists(),
            );
            EXIT_OK
        }
        Err(_) => {
            emit_bool("OK", false);
            if let Some(state) = query_service_state_string() {
                emit("STATE_AFTER", &state);
            }
            EXIT_OP_FAILED
        }
    }
}

fn run_self_check() -> u8 {
    let mut deck = Deck::default();
    deck.buttons.push(ScriptButton {
        id: Uuid::new_v4(),
        name: "SelfCheck".to_owned(),
        icon: 0,
        color: 0,
        shell: Shell::Powershell,
        command: "ui-visual-mock".to_owned(),
        working_dir: ".".to_owned(),
        timeout_seconds: 30,
        confirm: false,
        cron: None,
        enabled: false,
        elevated: false,
    });
    let base_ok = deck.validate().is_ok();
    if let Some(button) = deck.buttons.first_mut() {
        button.elevated = true;
        button.enabled = true;
        button.cron = Some("0 20 * * *".to_owned());
    }
    let rejected = deck.validate().is_err();
    emit_bool("SELF_CHECK", base_ok && rejected);
    emit_bool("OS_WINDOWS", cfg!(windows));
    emit_bool("BASE_DECK_VALID", base_ok);
    emit_bool("ELEVATED_CRON_RULE", rejected);
    if base_ok && rejected {
        EXIT_OK
    } else {
        EXIT_OP_FAILED
    }
}

fn run_init_journal(opts: &Opts) -> u8 {
    let root = match opts.root() {
        Ok(p) => p,
        Err(_) => return EXIT_USAGE,
    };
    let password = match read_password_stdin() {
        Ok(p) => p,
        Err(_) => {
            emit_bool("OK", false);
            emit_bool("BAD_STDIN", true);
            return EXIT_USAGE;
        }
    };
    let paths = match portable_paths_for_root(&root) {
        Ok(p) => p,
        Err(_) => {
            emit_bool("OK", false);
            return EXIT_OP_FAILED;
        }
    };
    let journal = Journal::new(&paths);
    match journal.set_password(&password) {
        Ok(status) => {
            emit_bool("OK", true);
            emit_bool("PASSWORD_SET", status.password);
            emit_bool("KEYRING_FILE", paths.history_key().is_file());
            emit_bool("SEALED_KEY", journal_secret::exists(&root));
            drop(journal);
            EXIT_OK
        }
        Err(_) => {
            emit_bool("OK", false);
            EXIT_OP_FAILED
        }
    }
}

fn run_save_deck(opts: &Opts) -> u8 {
    let root = match opts.root() {
        Ok(p) => p,
        Err(_) => return EXIT_USAGE,
    };
    let button_id = match opts.button_id() {
        Ok(id) => id,
        Err(_) => return EXIT_USAGE,
    };
    let mut deck = match build_test_deck(opts, button_id, &root) {
        Ok(d) => d,
        Err(_) => return EXIT_USAGE,
    };
    let deck_path = root.join("config").join("deck.json");
    let current_rev = load_deck_detailed(&deck_path)
        .ok()
        .filter(|loaded| !loaded.recovered)
        .map(|loaded| loaded.deck.revision)
        .unwrap_or(0);
    deck.revision = current_rev;

    if deck.validate().is_err() {
        emit_bool("OK", false);
        emit_bool("VALIDATE_REJECT", true);
        return EXIT_VALIDATE_REJECTED;
    }
    match save_deck(&deck_path, &deck) {
        Ok(rev) => {
            emit_bool("OK", true);
            emit("REV", &rev.to_string());
            emit("BUTTONS", &deck.buttons.len().to_string());
            EXIT_OK
        }
        Err(_) => {
            emit_bool("OK", false);
            emit_bool("SAVE_REJECT", true);
            EXIT_OP_FAILED
        }
    }
}

fn run_read_deck(opts: &Opts) -> u8 {
    let root = match opts.root() {
        Ok(p) => p,
        Err(_) => return EXIT_USAGE,
    };
    let deck_path = root.join("config").join("deck.json");
    let bak_path = deck_path.with_extension("json.bak");
    match load_deck_detailed(&deck_path) {
        Ok(loaded) => {
            let enabled_cron = loaded
                .deck
                .buttons
                .iter()
                .filter(|b| b.enabled && b.cron.is_some())
                .count();
            let elevated_cron = loaded
                .deck
                .buttons
                .iter()
                .filter(|b| b.elevated && b.enabled && b.cron.is_some())
                .count();
            emit_bool("OK", true);
            emit_bool("RECOVERED", loaded.recovered);
            emit("REV", &loaded.deck.revision.to_string());
            emit("BUTTONS", &loaded.deck.buttons.len().to_string());
            emit("ENABLED_CRON", &enabled_cron.to_string());
            emit("ELEVATED_CRON", &elevated_cron.to_string());
            emit_bool("BAK_EXISTS", bak_path.is_file());
            EXIT_OK
        }
        Err(_) => {
            emit_bool("OK", false);
            emit_bool("RECOVERED", false);
            emit_bool("BAK_EXISTS", bak_path.is_file());
            EXIT_OP_FAILED
        }
    }
}

fn run_corrupt_deck(opts: &Opts) -> u8 {
    let root = match opts.root() {
        Ok(p) => p,
        Err(_) => return EXIT_USAGE,
    };
    let deck_path = root.join("config").join("deck.json");
    if !deck_path.is_file() {
        emit_bool("OK", false);
        emit_bool("MISSING_INPUT", true);
        return EXIT_OP_FAILED;
    }
    // Портим синтаксис в том же пути, файл `.bak` не трогаем (как N-07).
    let payload = format!("{{broken json at {}", std::process::id());
    match fs::write(&deck_path, payload.as_bytes()) {
        Ok(()) => {
            emit_bool("OK", true);
            emit("BYTES", &payload.len().to_string());
            EXIT_OK
        }
        Err(_) => {
            emit_bool("OK", false);
            EXIT_OP_FAILED
        }
    }
}

fn run_journal_summary(opts: &Opts) -> u8 {
    let root = match opts.root() {
        Ok(p) => p,
        Err(_) => return EXIT_USAGE,
    };
    let filter_id = match opts.get("button-id") {
        None | Some("any") => None,
        Some(raw) => match Uuid::parse_str(raw) {
            Ok(id) => Some(id),
            Err(_) => return EXIT_USAGE,
        },
    };
    let since_unix: Option<i64> = match opts.get("since-unix") {
        Some(raw) if !raw.is_empty() => match raw.parse::<i64>() {
            Ok(v) => Some(v),
            Err(_) => return EXIT_USAGE,
        },
        _ => None,
    };
    let password = match read_password_stdin() {
        Ok(p) => p,
        Err(_) => return EXIT_USAGE,
    };
    let key_path = root
        .join(deck_core::HISTORY_DIR_RELATIVE)
        .join("history.key");
    let key = match KeyRing::at(&key_path).unlock(&password) {
        Ok(k) => k,
        Err(_) => {
            emit_bool("OK", false);
            emit_bool("UNLOCK", false);
            return EXIT_VALIDATE_REJECTED;
        }
    };
    let db_path = root
        .join(deck_core::HISTORY_DIR_RELATIVE)
        .join("history.db");
    emit_bool("DB_EXISTS", db_path.is_file());
    if !db_path.is_file() {
        emit_bool("OK", true);
        emit_bool("UNLOCK", true);
        emit_bool("LOCKED", false);
        emit("SKIPPED", "0");
        for key_name in [
            "MATCH",
            "OK_CODE0",
            "CANCELLED",
            "TIMED_OUT",
            "NONZERO",
            "SRC_SCHED",
            "NEWEST_OK_TS",
        ] {
            emit(key_name, "0");
        }
        return EXIT_OK;
    }
    let store = match HistoryStore::open(&db_path, key) {
        Ok(s) => s,
        Err(_) => {
            emit_bool("OK", false);
            emit_bool("DB_OPEN", false);
            return EXIT_OP_FAILED;
        }
    };
    let page = match store.list(5000) {
        Ok(p) => p,
        Err(_) => {
            emit_bool("OK", false);
            emit_bool("DB_READ", false);
            return EXIT_OP_FAILED;
        }
    };
    let filtered: Vec<_> = page
        .rows
        .iter()
        .filter(|row| filter_id.map(|id| row.button_id == id).unwrap_or(true))
        .filter(|row| {
            since_unix
                .map(|s| row.started_at.timestamp() >= s)
                .unwrap_or(true)
        })
        .collect();
    let ok_code0 = filtered
        .iter()
        .filter(|r| r.exit_code == Some(0) && !r.cancelled && !r.timed_out && r.error.is_none())
        .count();
    let cancelled = filtered.iter().filter(|r| r.cancelled).count();
    let timed_out = filtered.iter().filter(|r| r.timed_out).count();
    let nonzero = filtered
        .iter()
        .filter(|r| r.exit_code.map(|c| c != 0).unwrap_or(false))
        .count();
    let src_sched = filtered.iter().filter(|r| r.source == "Расписание").count();
    // Самые свежие по started_at из отфильтрованных успешных запусков (только число секунд от эпохи UTC).
    let newest_ok_ts = filtered
        .iter()
        .filter(|r| r.exit_code == Some(0) && !r.cancelled && !r.timed_out)
        .map(|r| r.started_at.timestamp())
        .max()
        .unwrap_or(0);

    emit_bool("OK", true);
    emit_bool("UNLOCK", true);
    emit_bool("LOCKED", page.locked);
    emit("SKIPPED", &page.skipped.to_string());
    emit("MATCH", &filtered.len().to_string());
    emit("OK_CODE0", &ok_code0.to_string());
    emit("CANCELLED", &cancelled.to_string());
    emit("TIMED_OUT", &timed_out.to_string());
    emit("NONZERO", &nonzero.to_string());
    emit("SRC_SCHED", &src_sched.to_string());
    emit("NEWEST_OK_TS", &newest_ok_ts.to_string());
    EXIT_OK
}

fn flush_stdout() {
    let _ = io::stdout().flush();
}

fn dispatch(opts: &Opts) -> u8 {
    let op = match opts.get("op") {
        Some(op) => op,
        None => return EXIT_USAGE,
    };
    // Жёстко не принимаем флаги службы/установщика приложения: их показывают
    // окно MessageBoxW или ждут ручного UAC. Приёмка идёт через функции библиотеки.
    for forbidden in ["service", "install-service", "uninstall-service"] {
        if opts.map.contains_key(forbidden) {
            emit_bool("OK", false);
            emit_bool("FORBIDDEN_FLAG", true);
            return EXIT_USAGE;
        }
    }
    match op {
        "self-check" => run_self_check(),
        "query-state" => {
            if let Some(state) = query_service_state_string() {
                emit_bool("QUERY_OK", true);
                emit("STATE", &state);
            } else {
                emit_bool("QUERY_OK", false);
                emit("STATE", "unsupported");
            }
            EXIT_OK
        }
        "init-journal" => run_init_journal(opts),
        "save-deck" => run_save_deck(opts),
        "read-deck" => run_read_deck(opts),
        "corrupt-deck" => run_corrupt_deck(opts),
        "journal-summary" => run_journal_summary(opts),
        "install" => run_install(opts),
        "uninstall" => run_uninstall(opts),
        _ => EXIT_USAGE,
    }
}

fn main() -> ExitCode {
    let code = match Opts::from_env() {
        Ok(opts) => dispatch(&opts),
        Err(_) => {
            emit_bool("OK", false);
            emit_bool("USAGE_ERROR", true);
            EXIT_USAGE
        }
    };
    flush_stdout();
    ExitCode::from(code)
}
