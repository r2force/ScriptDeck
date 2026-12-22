//! Windows service lifecycle operations with an injectable command
//! runner.
//!
//! Everything here is plain file/process logic behind the [`Tool`]
//! trait, so the fake-SCM tests can script query errors, failed starts,
//! stuck transitions and cleanup failures without touching a real SCM.
//! No failure is ever reported as success: query errors surface as the
//! `error` state («неизвестное состояние» in the UI), and partial
//! rollbacks are spelled out so the operator can retry.

use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

pub const SERVICE_NAME: &str = "ScriptDeck";
pub const DISPLAY_NAME: &str = "ScriptDeck Scheduler";
pub const VIRTUAL_ACCOUNT: &str = r"NT SERVICE\ScriptDeck";

/// Bounded waits for state transitions; tests pass tiny budgets so
/// stuck-transition scenarios stay fast.
#[derive(Debug, Clone, Copy)]
pub struct Waits {
    pub start_attempts: u32,
    pub stop_attempts: u32,
    pub delete_attempts: u32,
    pub delay_ms: u64,
}

impl Default for Waits {
    fn default() -> Self {
        Self {
            start_attempts: 40,
            stop_attempts: 60,
            delete_attempts: 20,
            delay_ms: 250,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceState {
    Missing,
    Stopped,
    StartPending,
    StopPending,
    Running,
    ContinuePending,
    PausePending,
    Paused,
}

impl ServiceState {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Missing => "missing",
            Self::Stopped => "stopped",
            Self::StartPending => "startPending",
            Self::StopPending => "stopPending",
            Self::Running => "running",
            Self::ContinuePending => "continuePending",
            Self::PausePending => "pausePending",
            Self::Paused => "paused",
        }
    }

    pub fn from_sc_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::Stopped),
            2 => Some(Self::StartPending),
            3 => Some(Self::StopPending),
            4 => Some(Self::Running),
            5 => Some(Self::ContinuePending),
            6 => Some(Self::PausePending),
            7 => Some(Self::Paused),
            _ => None,
        }
    }
}

/// Status reported to the UI. `state` is the single source of truth:
/// `installed`/`running` are derived conveniences, and `error` means
/// the query itself failed, which the UI shows as an unknown state.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub state: String,
    pub installed: bool,
    pub running: bool,
    pub message: Option<String>,
    /// The Windows service name the panel queries. It travels to the UI and
    /// into the logs so the user can manage exactly this service from
    /// PowerShell or `cmd` (`sc queryex ScriptDeck`).
    pub name: String,
}

impl Status {
    pub fn error(message: impl Into<String>) -> Self {
        Self {
            state: "error".into(),
            installed: false,
            running: false,
            message: Some(message.into()),
            name: SERVICE_NAME.to_string(),
        }
    }

    pub fn from_state(state: ServiceState) -> Self {
        Self {
            state: state.as_str().into(),
            installed: state != ServiceState::Missing,
            running: state == ServiceState::Running,
            message: None,
            name: SERVICE_NAME.to_string(),
        }
    }
}

pub struct ToolOutput {
    pub success: bool,
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

/// Injectable replacement for spawning `sc.exe`/`icacls.exe`.
pub trait Tool {
    fn run(&self, program: &str, args: &[String]) -> Result<ToolOutput, String>;

    /// Current service state. The default reads `sc.exe query`, whose
    /// text is localized (a Russian Windows prints «СОСТОЯНИЕ», not
    /// "STATE"); production overrides this with the service control
    /// manager API, tests keep the scripted text output.
    fn query_state(&self) -> Result<ServiceState, String> {
        let output = self.run("sc.exe", &["query".to_string(), SERVICE_NAME.to_string()])?;
        parse_sc_query(&output)
    }
}

/// Interprets `sc.exe query` output. A missing service (FAILED 1060)
/// is distinct from a failed query: access errors and other failures
/// become `Err`, never `Missing`.
pub fn parse_sc_query(output: &ToolOutput) -> Result<ServiceState, String> {
    let lowered = output.stdout.to_ascii_lowercase();
    if output.code == 1060 || lowered.contains("failed 1060") {
        return Ok(ServiceState::Missing);
    }
    if output.success {
        for line in output.stdout.lines() {
            let line = line.trim();
            if !line.to_ascii_lowercase().starts_with("state") {
                continue;
            }
            let Some((_, rest)) = line.split_once(':') else {
                continue;
            };
            let code = rest
                .split_whitespace()
                .next()
                .and_then(|token| token.parse::<u8>().ok())
                .ok_or_else(|| "sc.exe query: не удалось разобрать состояние службы".to_string())?;
            return ServiceState::from_sc_code(code)
                .ok_or_else(|| format!("sc.exe query: неизвестный код состояния {code}"));
        }
        return Err("sc.exe query: в выводе нет строки STATE".into());
    }
    let detail = first_line(&output.stderr).or_else(|| first_line(&output.stdout));
    Err(match detail {
        Some(detail) => format!("sc.exe query завершился с кодом {}: {detail}", output.code),
        None => format!("sc.exe query завершился с кодом {}", output.code),
    })
}

fn first_line(text: &str) -> Option<String> {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_owned)
}

pub fn query_state<T: Tool>(tool: &T) -> Result<ServiceState, String> {
    tool.query_state()
}

pub fn status_with<T: Tool>(tool: &T) -> Status {
    match query_state(tool) {
        Ok(state) => Status::from_state(state),
        Err(error) => Status::error(error),
    }
}

/// Polls the state until `accept` holds or the attempt budget runs out;
/// the last observed state is returned so the caller decides whether
/// that is good enough. A query failure propagates immediately.
fn poll_state<T: Tool>(
    tool: &T,
    attempts: u32,
    delay_ms: u64,
    accept: impl Fn(&ServiceState) -> bool,
) -> Result<ServiceState, String> {
    let mut last = ServiceState::Missing;
    for attempt in 0..attempts.max(1) {
        last = query_state(tool)?;
        if accept(&last) {
            return Ok(last);
        }
        if attempt + 1 < attempts.max(1) && delay_ms > 0 {
            thread::sleep(Duration::from_millis(delay_ms));
        }
    }
    Ok(last)
}

fn run_tool<T: Tool>(tool: &T, program: &str, args: &[&str]) -> Result<(), String> {
    let owned: Vec<String> = args.iter().map(|arg| (*arg).to_string()).collect();
    let output = tool.run(program, &owned)?;
    if output.success {
        return Ok(());
    }
    let detail = first_line(&output.stderr)
        .or_else(|| first_line(&output.stdout))
        .unwrap_or_else(|| format!("код {}", output.code));
    Err(format!("{program}: {detail}"))
}

/// Where the elevated helper keeps its copy of the service binary and
/// the marker recording which data root the service is bound to.
pub struct InstallLayout {
    pub install_dir: PathBuf,
}

impl InstallLayout {
    pub fn program_files() -> Result<Self, String> {
        let program_files =
            std::env::var_os("ProgramFiles").ok_or("Не удалось определить Program Files")?;
        Ok(Self {
            install_dir: PathBuf::from(program_files).join("ScriptDeck"),
        })
    }

    pub fn service_exe(&self) -> PathBuf {
        self.install_dir.join("ScriptDeckService.exe")
    }

    /// Records `CARGO_PKG_VERSION` of the binary installed into Program Files
    /// (N-17: Program Files keeps a copy from install time even after the
    /// portable folder's EXE is updated).
    pub fn version_file(&self) -> PathBuf {
        self.install_dir.join("version.txt")
    }

    fn marker(&self) -> PathBuf {
        self.install_dir.join("root.txt")
    }
}

fn read_marker(layout: &InstallLayout) -> Option<PathBuf> {
    let text = fs::read_to_string(layout.marker()).ok()?;
    let text = text.trim();
    if text.is_empty() {
        None
    } else {
        Some(PathBuf::from(text))
    }
}

/// Returns the data folder the installed service is bound to when that
/// folder differs from `root` (N-09: after moving the portable folder the
/// SCM status is still «работает», while the schedule is read from the old
/// folder).
pub fn bound_elsewhere(layout: &InstallLayout, root: &Path) -> Option<PathBuf> {
    read_marker(layout).filter(|registered| !same_path(registered, root))
}

/// Adds the «Служба обслуживает другую папку: …» note to `Status.message`,
/// preserving any message already there.
pub fn note_other_root(layout: &InstallLayout, root: &Path, mut status: Status) -> Status {
    if let Some(other) = bound_elsewhere(layout, root) {
        let note = format!("Служба обслуживает другую папку: {}", other.display());
        status.message = Some(match status.message.take() {
            Some(existing) if !existing.is_empty() => format!("{existing}. {note}"),
            _ => note,
        });
    }
    status
}

/// Appends «Переустановите службу (v{old} → v{new})» when `version.txt` next
/// to the installed service binary differs from this binary's version (N-17).
pub fn note_version_mismatch(layout: &InstallLayout, mut status: Status) -> Status {
    let installed = fs::read_to_string(layout.version_file())
        .ok()
        .map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty());
    let current = env!("CARGO_PKG_VERSION");
    if let Some(old) = installed.filter(|old| old != current) {
        let note = format!("Переустановите службу (v{old} → v{current})");
        status.message = Some(match status.message.take() {
            Some(existing) if !existing.is_empty() => format!("{existing}. {note}"),
            _ => note,
        });
    }
    status
}

/// Path comparison that survives canonicalisation differences and the
/// case-insensitivity of Windows paths.
pub fn same_path(a: &Path, b: &Path) -> bool {
    let a = a.canonicalize().unwrap_or_else(|_| a.to_path_buf());
    let b = b.canonicalize().unwrap_or_else(|_| b.to_path_buf());
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

/// The elevated helper must not act on an arbitrary `--root`: it runs with
/// administrator rights, so accepting any folder would let a process that
/// can merely show the ScriptDeck UAC prompt grant a service account
/// access to a directory of its choice (`icacls /T` walks the whole tree).
/// The requested root has to be the folder the running executable is in.
pub fn verify_elevated_root(app_dir: &Path, requested: &Path) -> Result<(), String> {
    if same_path(app_dir, requested) {
        return Ok(());
    }
    Err(format!(
        "Каталог данных {} не совпадает с каталогом приложения {}; операция отклонена",
        requested.display(),
        app_dir.display()
    ))
}

fn remove_installed_files(layout: &InstallLayout) -> Result<(), String> {
    let mut problems = Vec::new();
    if layout.service_exe().exists() {
        if let Err(e) = fs::remove_file(layout.service_exe()) {
            problems.push(format!(
                "не удалось удалить {}: {e}",
                layout.service_exe().display()
            ));
        }
    }
    if layout.marker().exists() {
        if let Err(e) = fs::remove_file(layout.marker()) {
            problems.push(format!(
                "не удалось удалить {}: {e}",
                layout.marker().display()
            ));
        }
    }
    if layout.version_file().exists() {
        if let Err(e) = fs::remove_file(layout.version_file()) {
            problems.push(format!(
                "не удалось удалить {}: {e}",
                layout.version_file().display()
            ));
        }
    }
    // Only removes the directory when it is empty; anything else in
    // there is not ours to delete.
    let _ = fs::remove_dir(&layout.install_dir);
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("; "))
    }
}

fn grant_service_acl<T: Tool>(tool: &T, root: &Path) -> Result<(), String> {
    // N-10: отклоняем reparse points/symlink/junction ДО любого вызова icacls:
    // иначе `icacls /T` и сами правки ACL уйдут по ссылке пользователя в чужой
    // каталог. `/L` в icacls дополнительно запрещает переход по ссылкам.
    for rel in ["", deck_core::HISTORY_DIR_RELATIVE, "tmp", "log"] {
        ensure_no_reparse_in_tree(root, Path::new(rel))?;
    }
    // N-20: только чтение на корень без `/T` — иначе `icacls` обходит весь
    // `data/webview` (профиль WebView2 с занятыми файлами работающего окна).
    // `(OI)(CI)` наследуется дочерними папками и файлами (`config/deck.json`,
    // `data/service/journal.secret`) при обычном наследовании NTFS.
    let root_s = root.to_string_lossy().into_owned();
    run_tool(
        tool,
        "icacls.exe",
        &[
            root_s.as_str(),
            "/grant",
            &format!("{VIRTUAL_ACCOUNT}:(OI)(CI)RX"),
            "/C",
            "/L",
        ],
    )?;
    // `M` — только истории в `data/history`, `tmp` и `log`, но НЕ всей `data`.
    for dir in [deck_core::HISTORY_DIR_RELATIVE, "tmp", "log"] {
        let dir_path = root.join(dir);
        fs::create_dir_all(&dir_path)
            .map_err(|e| format!("Не удалось подготовить папку {}: {e}", dir_path.display()))?;
        ensure_no_reparse_in_tree(&dir_path, Path::new(""))?;
        let dir_s = dir_path.to_string_lossy().into_owned();
        run_tool(
            tool,
            "icacls.exe",
            &[
                dir_s.as_str(),
                "/grant",
                &format!("{VIRTUAL_ACCOUNT}:(OI)(CI)M"),
                "/T",
                "/C",
                "/L",
            ],
        )?;
    }
    Ok(())
}

fn revoke_service_acl<T: Tool>(tool: &T, root: &Path) -> Result<(), String> {
    ensure_no_reparse_in_tree(root, Path::new(""))?;
    let root_s = root.to_string_lossy().into_owned();
    run_tool(
        tool,
        "icacls.exe",
        &[
            root_s.as_str(),
            "/remove",
            VIRTUAL_ACCOUNT,
            "/T",
            "/C",
            "/L",
        ],
    )
}

/// Returns `Err` if `root` or any existing prefix of `root.join(relative)`
/// is a symlink / junction / reparse point. Non-existing tail components are
/// fine (they will be created normally inside an already verified parent).
fn ensure_no_reparse_in_tree(root: &Path, relative: &Path) -> Result<(), String> {
    use std::path::Component;
    reject_reparse_point(root)?;
    let mut current = root.to_path_buf();
    for component in relative.components() {
        match component {
            Component::CurDir => {}
            Component::Normal(part) => {
                current.push(part);
                reject_reparse_point(&current)?;
            }
            _ => return Err("Недопустимый относительный путь для проверки прав".into()),
        }
    }
    Ok(())
}

fn reject_reparse_point(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(meta) if is_reparse_or_symlink(&meta) => Err(format!(
            "Папка является ссылкой (junction/symlink), изменение прав запрещено: {}",
            path.display()
        )),
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("Не удалось проверить {}: {e}", path.display())),
    }
}

fn is_reparse_or_symlink(meta: &fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        return meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0;
    }
    #[allow(unreachable_code)]
    false
}

/// Where the elevated helper (`--install-service` / `--uninstall-service`)
/// keeps its log (N-10). It is deliberately OUTSIDE the portable folder: there
/// the elevated process never calls `PortablePaths::beside`, never touches
/// `tmp/` and never writes `log/app.log`.
pub fn helper_log_dir(program_data: &std::ffi::OsStr) -> PathBuf {
    PathBuf::from(program_data).join("ScriptDeck")
}

/// Creates the helper log directory with an ACL giving Full Control only to
/// SYSTEM (`*S-1-5-18`) and BUILTIN\Administrators (`*S-1-5-32-544`) and
/// removing inherited rights, then appends `line` to `install.log`.
pub fn write_helper_log<T: Tool>(tool: &T, dir: &Path, line: &str) -> Result<(), String> {
    if let Some(parent) = dir.parent() {
        ensure_no_reparse_in_tree(parent, Path::new(""))?;
    }
    ensure_no_reparse_in_tree(dir, Path::new(""))?;
    fs::create_dir_all(dir).map_err(|e| format!("Не удалось создать {}: {e}", dir.display()))?;
    ensure_no_reparse_in_tree(dir, Path::new(""))?;
    let dir_s = dir.to_string_lossy().into_owned();
    run_tool(
        tool,
        "icacls.exe",
        &[
            dir_s.as_str(),
            "/inheritance:r",
            "/grant",
            "*S-1-5-18:(OI)(CI)F",
            "*S-1-5-32-544:(OI)(CI)F",
            "/C",
            "/L",
        ],
    )?;
    crate::append_log(&dir.join("install.log"), line)
        .map_err(|e| format!("Не удалось записать install.log: {e}"))
}

/// Registers and starts the service, rolling back on every failure.
/// The registered root is recorded in a marker so a later install or
/// uninstall can compare it with the current copy of the app.
pub fn install<T: Tool>(
    tool: &T,
    root: &Path,
    source_exe: &Path,
    layout: &InstallLayout,
    waits: Waits,
) -> Result<(), String> {
    // A verbatim path must not reach `sc.exe`/`icacls.exe` or the
    // registered root: the service would start with `\\?\` paths.
    let root = deck_core::plain_path(
        root.canonicalize()
            .map_err(|e| format!("Невозможно открыть каталог данных: {e}"))?,
    );
    match query_state(tool)? {
        ServiceState::Missing => {
            // A leftover binary from an interrupted uninstall blocks the
            // next install; remove it first and report if that fails.
            if layout.service_exe().exists() {
                fs::remove_file(layout.service_exe()).map_err(|e| {
                    format!(
                        "Остался файл предыдущей установки {}, удалить не удалось: {e}. \
                         Удалите его и повторите установку.",
                        layout.service_exe().display()
                    )
                })?;
                let _ = fs::remove_dir(&layout.install_dir);
            }
        }
        _ => {
            let registered = read_marker(layout);
            return match registered {
                Some(registered) if same_path(&registered, &root) => {
                    Err("Служба ScriptDeck уже установлена".into())
                }
                Some(registered) => Err(format!(
                    "Служба ScriptDeck уже установлена и привязана к каталогу {}. \
                     Удалите её из старого каталога перед переустановкой.",
                    registered.display()
                )),
                None => Err(
                    "Служба ScriptDeck уже установлена, но зарегистрированный каталог \
                     неизвестен; удалите её и повторите установку"
                        .into(),
                ),
            };
        }
    }

    // The service writes the journal with the key the application sealed for
    // this machine; that key exists only after the user sets a journal
    // password. Installing earlier would produce a service that runs the
    // schedule but cannot record anything — refuse and say why.
    if !crate::journal_secret::exists(&root) {
        return Err("Сначала задайте пароль журнала в настройках ScriptDeck: \
                    служба записывает журнал и должна уметь его читать"
            .into());
    }

    fs::create_dir_all(&layout.install_dir)
        .map_err(|e| format!("Не удалось подготовить каталог службы: {e}"))?;
    if let Err(e) = fs::copy(source_exe, layout.service_exe()) {
        let _ = remove_installed_files(layout);
        return Err(format!(
            "Не удалось установить исполняемый файл службы: {e}"
        ));
    }
    if let Err(e) = fs::write(layout.marker(), root.to_string_lossy().as_bytes()) {
        let _ = remove_installed_files(layout);
        return Err(format!("Не удалось записать маркер каталога службы: {e}"));
    }
    if let Err(e) = fs::write(layout.version_file(), env!("CARGO_PKG_VERSION")) {
        let _ = remove_installed_files(layout);
        return Err(format!("Не удалось записать версию службы: {e}"));
    }

    let service_exe = layout.service_exe().display().to_string();
    let command = format!("\"{service_exe}\" --service --root \"{}\"", root.display());
    if let Err(error) = run_tool(
        tool,
        "sc.exe",
        &[
            "create",
            SERVICE_NAME,
            "binPath=",
            command.as_str(),
            "start=",
            "auto",
            "obj=",
            VIRTUAL_ACCOUNT,
            "DisplayName=",
            DISPLAY_NAME,
        ],
    ) {
        let _ = remove_installed_files(layout);
        return Err(error);
    }
    // A service that dies otherwise stops the schedule silently until the
    // next reboot: restart it twice, then give up.
    if let Err(error) = run_tool(
        tool,
        "sc.exe",
        &[
            "failure",
            SERVICE_NAME,
            "reset=",
            "86400",
            "actions=",
            "restart/60000/restart/60000/none/0",
        ],
    ) {
        let _ = run_tool(tool, "sc.exe", &["delete", SERVICE_NAME]);
        let _ = remove_installed_files(layout);
        return Err(format!("Не удалось настроить перезапуск службы: {error}"));
    }
    // An SCM process gets SeImpersonatePrivilege by default — the classic
    // route to SYSTEM — and every shell the scheduler spawns inherits the
    // token. The service only needs to read the panel and write history,
    // so the token is cut down to the minimum. Layered defence: it does
    // not close the writable-config hole, it limits what follows from it.
    if let Err(error) = run_tool(
        tool,
        "sc.exe",
        &[
            "privs",
            SERVICE_NAME,
            "SeChangeNotifyPrivilege/SeCreateGlobalPrivilege",
        ],
    ) {
        let _ = run_tool(tool, "sc.exe", &["delete", SERVICE_NAME]);
        let _ = remove_installed_files(layout);
        return Err(format!(
            "Не удалось ограничить привилегии службы: {error}. Установка отменена, \
             чтобы служба с полным набором привилегий не исполняла пользовательские команды."
        ));
    }
    if let Err(error) = grant_service_acl(tool, &root) {
        let _ = run_tool(tool, "sc.exe", &["delete", SERVICE_NAME]);
        let _ = revoke_service_acl(tool, &root);
        let _ = remove_installed_files(layout);
        return Err(format!("Не удалось выдать службе доступ к папкам: {error}"));
    }
    if let Err(error) = run_tool(tool, "sc.exe", &["start", SERVICE_NAME]) {
        let _ = run_tool(tool, "sc.exe", &["stop", SERVICE_NAME]);
        let _ = run_tool(tool, "sc.exe", &["delete", SERVICE_NAME]);
        let _ = revoke_service_acl(tool, &root);
        let _ = remove_installed_files(layout);
        return Err(format!(
            "Служба зарегистрирована, но не запустилась: {error}"
        ));
    }
    // A successful start request is not proof of Running: confirm the
    // final state within a bounded budget and roll back otherwise.
    let final_state = poll_state(tool, waits.start_attempts, waits.delay_ms, |state| {
        *state == ServiceState::Running
    })?;
    if final_state != ServiceState::Running {
        let _ = run_tool(tool, "sc.exe", &["stop", SERVICE_NAME]);
        let _ = run_tool(tool, "sc.exe", &["delete", SERVICE_NAME]);
        let _ = revoke_service_acl(tool, &root);
        let mut message = format!(
            "Служба зарегистрирована, но не перешла в Running за отведённое время \
             (состояние: {}); выполнен откат регистрации.",
            final_state.as_str()
        );
        if let Err(cleanup) = remove_installed_files(layout) {
            message.push_str(&format!(
                " Откат неполный: {cleanup}; повторите удаление службы."
            ));
        }
        return Err(message);
    }
    Ok(())
}

/// Stops and removes the service, then cleans up ACLs and files.
/// Query errors are never treated as "nothing to do", and cleanup
/// failures are reported so a retry can finish the job.
pub fn uninstall<T: Tool>(
    tool: &T,
    root: &Path,
    layout: &InstallLayout,
    waits: Waits,
) -> Result<(), String> {
    let state = query_state(tool)?;
    let registered = read_marker(layout);
    // Revoke from the root the service was actually granted, which is
    // the registered one; the passed root is only a fallback.
    let acl_root = registered
        .as_deref()
        .and_then(|path| path.canonicalize().ok())
        .unwrap_or_else(|| root.to_path_buf());

    if state == ServiceState::Missing {
        let exe_leftover = layout.service_exe().exists();
        let marker_leftover = layout.marker().exists();
        let version_leftover = layout.version_file().exists();
        if !exe_leftover && !marker_leftover && !version_leftover {
            return Ok(());
        }
        let mut problems = Vec::new();
        if marker_leftover {
            if let Err(e) = revoke_service_acl(tool, &acl_root) {
                problems.push(format!("права: {e}"));
            }
        }
        if let Err(e) = remove_installed_files(layout) {
            problems.push(e);
        }
        return if problems.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "Служба не установлена, но очистка неполная: {}. Повторите удаление.",
                problems.join("; ")
            ))
        };
    }

    if state != ServiceState::Stopped {
        let _ = run_tool(tool, "sc.exe", &["stop", SERVICE_NAME]);
    }
    let state = poll_state(tool, waits.stop_attempts, waits.delay_ms, |state| {
        matches!(state, ServiceState::Stopped | ServiceState::Missing)
    })?;
    if !matches!(state, ServiceState::Stopped | ServiceState::Missing) {
        return Err(format!(
            "Служба не остановилась за отведённое время (состояние: {}); \
             удаление отложено, повторите.",
            state.as_str()
        ));
    }
    if state == ServiceState::Stopped {
        run_tool(tool, "sc.exe", &["delete", SERVICE_NAME])?;
        let state = poll_state(tool, waits.delete_attempts, waits.delay_ms, |state| {
            *state == ServiceState::Missing
        })?;
        if state != ServiceState::Missing {
            return Err(
                "Служба помечена на удаление Windows; закройте консоль служб \
                 и повторите проверку"
                    .into(),
            );
        }
    }
    let mut problems = Vec::new();
    if let Err(e) = revoke_service_acl(tool, &acl_root) {
        problems.push(format!("права: {e}"));
    }
    if let Err(e) = remove_installed_files(layout) {
        problems.push(e);
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "Служба удалена, но очистка неполная: {}. Повторите удаление.",
            problems.join("; ")
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::collections::HashMap;
    use std::rc::Rc;

    /// Scripted tool: records every invocation and answers from a
    /// responder over a mutable state map.
    /// Signature of the scripted answers a FakeTool gives.
    type Responder =
        Box<dyn Fn(&str, &[String], &HashMap<String, String>) -> Result<ToolOutput, String>>;

    struct FakeTool {
        calls: RefCell<Vec<String>>,
        state: RefCell<HashMap<String, String>>,
        responder: Responder,
    }

    impl FakeTool {
        fn new(
            responder: impl Fn(&str, &[String], &HashMap<String, String>) -> Result<ToolOutput, String>
                + 'static,
        ) -> Self {
            Self {
                calls: RefCell::new(Vec::new()),
                state: RefCell::new(HashMap::new()),
                responder: Box::new(responder),
            }
        }

        fn set(&self, key: &str, value: &str) {
            self.state
                .borrow_mut()
                .insert(key.to_string(), value.to_string());
        }

        fn calls(&self) -> Vec<String> {
            self.calls.borrow().clone()
        }
    }

    impl Tool for FakeTool {
        fn run(&self, program: &str, args: &[String]) -> Result<ToolOutput, String> {
            self.calls
                .borrow_mut()
                .push(format!("{} {}", program, args.join(" ")));
            let state = self.state.borrow();
            (self.responder)(program, args, &state)
        }
    }

    fn sc_query_output(state: &str) -> ToolOutput {
        match state {
            "missing" => ToolOutput {
                success: false,
                code: 1060,
                stdout: "FAILED 1060:\r\n".into(),
                stderr: String::new(),
            },
            "error" => ToolOutput {
                success: false,
                code: 5,
                stdout: String::new(),
                stderr: "FAILED 5: ACCESS_DENIED\r\n".into(),
            },
            other => {
                let code = match other {
                    "startPending" => 2,
                    "stopPending" => 3,
                    "running" => 4,
                    "paused" => 7,
                    _ => 1,
                };
                ToolOutput {
                    success: true,
                    code: 0,
                    stdout: format!("SERVICE_NAME: ScriptDeck\r\n STATE : {code}  X\r\n"),
                    stderr: String::new(),
                }
            }
        }
    }

    fn ok_output() -> ToolOutput {
        ToolOutput {
            success: true,
            code: 0,
            stdout: String::new(),
            stderr: String::new(),
        }
    }

    fn test_layout(dir: &Path) -> InstallLayout {
        InstallLayout {
            install_dir: dir.join("Program Files").join("ScriptDeck"),
        }
    }

    /// The install path requires the sealed journal key (the service writes
    /// the journal). Its content is irrelevant here: only the presence is
    /// checked before the service is registered.
    fn with_journal_key(root: &Path) {
        let path = crate::journal_secret::path(root);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"sealed").unwrap();
    }

    fn fast_waits() -> Waits {
        Waits {
            start_attempts: 3,
            stop_attempts: 3,
            delete_attempts: 3,
            delay_ms: 0,
        }
    }

    /// Default responder: `sc query` reads the scripted state, `sc
    /// delete` can be scripted to fail, everything else succeeds.
    fn scripted_tool() -> FakeTool {
        FakeTool::new(|program, args, map| {
            let get = |key: &str| map.get(key).cloned().unwrap_or_else(|| "missing".into());
            if program == "sc.exe" && args.first().map(String::as_str) == Some("query") {
                return Ok(sc_query_output(&get("query")));
            }
            if program == "sc.exe"
                && args.first().map(String::as_str) == Some("delete")
                && get("delete") == "fail"
            {
                return Ok(ToolOutput {
                    success: false,
                    code: 1072,
                    stdout: String::new(),
                    stderr: "FAILED 1072: MARKED_FOR_DELETE".into(),
                });
            }
            Ok(ok_output())
        })
    }

    /// The UI and the logs must name the service, otherwise the user cannot
    /// tell `sc queryex` which service to look at.
    #[test]
    fn the_reported_status_names_the_windows_service() {
        let tool = scripted_tool();
        tool.set("query", "STATE : 4  RUNNING");
        let status = status_with(&tool);
        assert_eq!(status.name, SERVICE_NAME);
        assert_eq!(status.name, "ScriptDeck");
        // The state itself is covered by the parsing tests; here only the name
        // matters, and it is reported even when the query fails.
        assert_eq!(Status::error("boom").name, SERVICE_NAME);
    }

    #[test]
    fn query_error_is_reported_as_unknown_state_not_as_missing() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        fs::create_dir_all(&root).unwrap();
        let source = dir.path().join("ScriptDeck.exe");
        fs::write(&source, b"exe").unwrap();
        let layout = test_layout(dir.path());
        let tool = scripted_tool();
        tool.set("query", "error");

        let status = status_with(&tool);
        assert_eq!(status.state, "error");
        assert!(!status.installed, "a query failure must not read as absent");
        assert!(status
            .message
            .as_deref()
            .unwrap_or("")
            .contains("ACCESS_DENIED"));

        let err = install(&tool, &root, &source, &layout, fast_waits()).unwrap_err();
        assert!(
            err.contains("ACCESS_DENIED") || err.contains("sc.exe"),
            "{err}"
        );
        assert!(
            !tool.calls().iter().any(|call| call.contains("create")),
            "no side effects when the state is unknown: {:?}",
            tool.calls()
        );
        assert!(!layout.service_exe().exists());
    }

    #[test]
    fn failed_start_rolls_back_registration_and_files() {
        let dir = tempfile::tempdir().unwrap();
        with_journal_key(dir.path());
        let source = dir.path().join("ScriptDeck.exe");
        fs::write(&source, b"exe").unwrap();
        let layout = test_layout(dir.path());
        let tool = FakeTool::new(|program, args, _| {
            if program == "sc.exe" && args.first().map(String::as_str) == Some("query") {
                // Still missing: sc create never really took effect.
                return Ok(sc_query_output("missing"));
            }
            if program == "sc.exe" && args.first().map(String::as_str) == Some("start") {
                return Ok(ToolOutput {
                    success: false,
                    code: 1053,
                    stdout: String::new(),
                    stderr: "FAILED 1053".into(),
                });
            }
            Ok(ok_output())
        });
        let err = install(&tool, dir.path(), &source, &layout, fast_waits()).unwrap_err();
        assert!(err.contains("не запустилась"), "{err}");
        let calls = tool.calls();
        assert!(
            calls.iter().any(|call| call.contains("sc.exe create")),
            "{calls:?}"
        );
        assert!(
            calls.iter().any(|call| call.contains("sc.exe delete")),
            "rollback must unregister: {calls:?}"
        );
        assert!(
            !layout.service_exe().exists(),
            "rollback must remove the copied binary"
        );
        assert!(!layout.marker().exists());
    }

    #[test]
    fn start_accepted_but_never_running_rolls_back() {
        let dir = tempfile::tempdir().unwrap();
        with_journal_key(dir.path());
        let source = dir.path().join("ScriptDeck.exe");
        fs::write(&source, b"exe").unwrap();
        let layout = test_layout(dir.path());
        let counter = Rc::new(Cell::new(0u32));
        let counter_for_tool = counter.clone();
        let tool = FakeTool::new(move |program, args, _| {
            if program == "sc.exe" && args.first().map(String::as_str) == Some("query") {
                counter_for_tool.set(counter_for_tool.get() + 1);
                // 1st query: not installed yet; afterwards the service
                // is registered but stuck in Stopped.
                return Ok(sc_query_output(if counter_for_tool.get() == 1 {
                    "missing"
                } else {
                    "stopped"
                }));
            }
            Ok(ok_output())
        });
        let err = install(&tool, dir.path(), &source, &layout, fast_waits()).unwrap_err();
        assert!(err.contains("Running"), "{err}");
        assert!(err.contains("откат"), "{err}");
        assert!(!layout.service_exe().exists());
        assert!(!layout.marker().exists());
    }

    #[test]
    fn install_refuses_when_already_registered_to_this_root() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("data-root");
        fs::create_dir_all(&root).unwrap();
        let layout = test_layout(dir.path());
        fs::create_dir_all(&layout.install_dir).unwrap();
        fs::write(layout.marker(), root.to_string_lossy().as_bytes()).unwrap();
        let tool = scripted_tool();
        tool.set("query", "stopped");
        let err = install(&tool, &root, Path::new("/app.exe"), &layout, fast_waits()).unwrap_err();
        assert!(err.contains("уже установлена"), "{err}");
        assert!(!tool.calls().iter().any(|call| call.contains("create")));
    }

    #[test]
    fn install_refuses_without_a_journal_password() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("ScriptDeck.exe");
        fs::write(&source, b"exe").unwrap();
        let layout = test_layout(dir.path());
        let tool = scripted_tool();
        tool.set("query", "missing");
        let err = install(&tool, dir.path(), &source, &layout, fast_waits()).unwrap_err();
        assert!(err.contains("пароль журнала"), "{err}");
        assert!(
            !tool.calls().iter().any(|call| call.contains("create")),
            "nothing is registered without a journal key: {:?}",
            tool.calls()
        );
    }

    #[test]
    fn install_refuses_a_different_registered_root() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("current-root");
        fs::create_dir_all(&root).unwrap();
        let old_root = dir.path().join("old-root");
        fs::create_dir_all(&old_root).unwrap();
        let layout = test_layout(dir.path());
        fs::create_dir_all(&layout.install_dir).unwrap();
        fs::write(layout.marker(), old_root.to_string_lossy().as_bytes()).unwrap();
        let tool = scripted_tool();
        tool.set("query", "running");
        let err = install(&tool, &root, Path::new("/app.exe"), &layout, fast_waits()).unwrap_err();
        assert!(err.contains("старого каталога"), "{err}");
    }

    #[test]
    fn clean_install_reports_success_only_after_running() {
        let dir = tempfile::tempdir().unwrap();
        with_journal_key(dir.path());
        let source = dir.path().join("ScriptDeck.exe");
        fs::write(&source, b"exe").unwrap();
        let layout = test_layout(dir.path());
        let counter = Rc::new(Cell::new(0u32));
        let counter_for_tool = counter.clone();
        let tool = FakeTool::new(move |program, args, _| {
            if program == "sc.exe" && args.first().map(String::as_str) == Some("query") {
                counter_for_tool.set(counter_for_tool.get() + 1);
                // Not installed, then registered, then Running.
                return Ok(sc_query_output(match counter_for_tool.get() {
                    1 => "missing",
                    2..=3 => "stopped",
                    _ => "running",
                }));
            }
            Ok(ok_output())
        });
        install(&tool, dir.path(), &source, &layout, fast_waits()).unwrap();
        assert!(layout.service_exe().exists());
        assert!(layout.marker().exists());
        let calls = tool.calls();
        assert!(calls.iter().any(|call| call.contains("sc.exe create")));
        assert!(calls.iter().any(|call| call.contains("sc.exe start")));
        assert!(calls.iter().any(|call| call.contains("icacls.exe")));
        assert!(
            calls
                .iter()
                .any(|call| call.contains("sc.exe failure") && call.contains("restart/60000")),
            "a crash must restart the service: {calls:?}"
        );
    }

    #[test]
    fn uninstall_stops_deletes_and_cleans_up() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("data-root");
        fs::create_dir_all(&root).unwrap();
        let layout = test_layout(dir.path());
        fs::create_dir_all(&layout.install_dir).unwrap();
        fs::write(layout.service_exe(), b"exe").unwrap();
        fs::write(layout.marker(), root.to_string_lossy().as_bytes()).unwrap();
        let counter = Rc::new(Cell::new(0u32));
        let counter_for_tool = counter.clone();
        let tool = FakeTool::new(move |program, args, _| {
            if program == "sc.exe" && args.first().map(String::as_str) == Some("query") {
                counter_for_tool.set(counter_for_tool.get() + 1);
                return Ok(sc_query_output(match counter_for_tool.get() {
                    1 => "running",
                    2 => "stopped",
                    _ => "missing",
                }));
            }
            Ok(ok_output())
        });
        uninstall(&tool, &root, &layout, fast_waits()).unwrap();
        assert!(!layout.service_exe().exists());
        assert!(!layout.marker().exists());
        let calls = tool.calls();
        assert!(
            calls.iter().any(|call| call.contains("sc.exe stop")),
            "{calls:?}"
        );
        assert!(
            calls.iter().any(|call| call.contains("sc.exe delete")),
            "{calls:?}"
        );
    }

    #[test]
    fn uninstall_reports_a_stuck_stop_instead_of_success() {
        let dir = tempfile::tempdir().unwrap();
        let layout = test_layout(dir.path());
        fs::create_dir_all(&layout.install_dir).unwrap();
        fs::write(layout.service_exe(), b"exe").unwrap();
        let tool = scripted_tool();
        tool.set("query", "running"); // never leaves Running
        let err = uninstall(&tool, dir.path(), &layout, fast_waits()).unwrap_err();
        assert!(err.contains("не остановилась"), "{err}");
        assert!(
            layout.service_exe().exists(),
            "nothing may be deleted after a failed stop"
        );
    }

    #[test]
    fn uninstall_reports_delete_failure_and_allows_retry() {
        let dir = tempfile::tempdir().unwrap();
        let layout = test_layout(dir.path());
        fs::create_dir_all(&layout.install_dir).unwrap();
        fs::write(layout.service_exe(), b"exe").unwrap();
        let tool = FakeTool::new(|program, args, _| {
            if program == "sc.exe" && args.first().map(String::as_str) == Some("query") {
                return Ok(sc_query_output("stopped"));
            }
            if program == "sc.exe" && args.first().map(String::as_str) == Some("delete") {
                return Ok(ToolOutput {
                    success: false,
                    code: 1072,
                    stdout: String::new(),
                    stderr: "FAILED 1072".into(),
                });
            }
            Ok(ok_output())
        });
        let err = uninstall(&tool, dir.path(), &layout, fast_waits()).unwrap_err();
        assert!(err.contains("1072"), "{err}");
        // The binary stays so a retry can finish the job.
        assert!(layout.service_exe().exists());
    }

    #[test]
    fn uninstall_on_a_clean_system_is_a_noop_without_touching_scm() {
        let dir = tempfile::tempdir().unwrap();
        let layout = test_layout(dir.path());
        let tool = scripted_tool();
        tool.set("query", "missing");
        uninstall(&tool, dir.path(), &layout, fast_waits()).unwrap();
        let calls = tool.calls();
        assert_eq!(calls.len(), 1, "{calls:?}");
        assert!(calls[0].contains("query"));
    }

    #[test]
    fn uninstall_cleans_leftovers_when_the_service_is_already_gone() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("data-root");
        fs::create_dir_all(&root).unwrap();
        let layout = test_layout(dir.path());
        fs::create_dir_all(&layout.install_dir).unwrap();
        fs::write(layout.service_exe(), b"exe").unwrap();
        fs::write(layout.marker(), root.to_string_lossy().as_bytes()).unwrap();
        let tool = scripted_tool();
        tool.set("query", "missing");
        uninstall(&tool, &root, &layout, fast_waits()).unwrap();
        assert!(!layout.service_exe().exists());
        assert!(!layout.marker().exists());
        assert!(tool.calls().iter().any(|call| call.contains("icacls.exe")));
    }

    #[test]
    fn uninstall_partial_cleanup_failure_is_reported_for_retry() {
        let dir = tempfile::tempdir().unwrap();
        let layout = test_layout(dir.path());
        fs::create_dir_all(&layout.install_dir).unwrap();
        // A directory in place of the exe: remove_file fails.
        fs::create_dir_all(layout.service_exe()).unwrap();
        let tool = scripted_tool();
        tool.set("query", "missing");
        let err = uninstall(&tool, dir.path(), &layout, fast_waits()).unwrap_err();
        assert!(err.contains("неполная"), "{err}");
        assert!(err.contains("Повторите"), "{err}");
    }

    #[test]
    fn an_elevated_root_outside_the_application_folder_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("ScriptDeck");
        fs::create_dir_all(&app).unwrap();
        let other = dir.path().join("Some Dir");
        fs::create_dir_all(&other).unwrap();
        assert!(verify_elevated_root(&app, &app).is_ok());
        // A trailing separator is the same folder.
        assert!(verify_elevated_root(&app, &app.join("")).is_ok());
        let err = verify_elevated_root(&app, &other).unwrap_err();
        assert!(err.contains("не совпадает"), "{err}");
        assert!(err.contains("операция отклонена"), "{err}");
    }

    #[test]
    fn service_bound_to_an_old_folder_is_reported_even_while_running() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("NewPortable");
        let old_root = dir.path().join("OldPortable");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&old_root).unwrap();
        let layout = test_layout(dir.path());
        fs::create_dir_all(&layout.install_dir).unwrap();
        fs::write(layout.marker(), old_root.to_string_lossy().as_bytes()).unwrap();

        assert_eq!(bound_elsewhere(&layout, &root), Some(old_root.clone()));

        let tool = scripted_tool();
        tool.set("query", "running");
        let status = note_other_root(&layout, &root, status_with(&tool));
        assert!(status.running, "служба в SCM действительно работает");
        let message = status.message.unwrap_or_default();
        assert!(
            message.contains(&format!(
                "Служба обслуживает другую папку: {}",
                old_root.display()
            )),
            "{message}"
        );

        // Тот же каталог (с другим завершающим слэшем / регистром в пути) — не «другая папка».
        assert_eq!(bound_elsewhere(&layout, &old_root), None);
        assert_eq!(
            bound_elsewhere(&layout, &old_root.join("")).map(|p| p.to_string_lossy().into_owned()),
            None
        );
        let status = note_other_root(&layout, &old_root, status_with(&tool));
        assert_eq!(status.message, None);

        // Без маркера каталог привязки неизвестен — не выдумываем чужой путь.
        fs::remove_file(layout.marker()).unwrap();
        assert_eq!(bound_elsewhere(&layout, &root), None);
    }

    #[test]
    fn version_file_tracks_installed_binary_and_uninstall_removes_it() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("data-root");
        fs::create_dir_all(&root).unwrap();
        with_journal_key(&root);
        let source = dir.path().join("ScriptDeck.exe");
        fs::write(&source, b"exe").unwrap();
        let layout = test_layout(dir.path());
        assert!(!layout.version_file().exists());

        let counter = Rc::new(Cell::new(0u32));
        let counter_for_tool = counter.clone();
        let tool = FakeTool::new(move |program, args, _| {
            if program == "sc.exe" && args.first().map(String::as_str) == Some("query") {
                counter_for_tool.set(counter_for_tool.get() + 1);
                return Ok(sc_query_output(match counter_for_tool.get() {
                    1 => "missing",
                    _ => "running",
                }));
            }
            Ok(ok_output())
        });
        install(&tool, &root, &source, &layout, fast_waits()).unwrap();
        assert_eq!(
            fs::read_to_string(layout.version_file()).unwrap(),
            env!("CARGO_PKG_VERSION")
        );

        let current = env!("CARGO_PKG_VERSION");
        let same = note_version_mismatch(&layout, status_with(&tool));
        assert!(!same
            .message
            .unwrap_or_default()
            .contains("Переустановите службу"));

        // Обновили portable-EXE, а копия в Program Files осталась старой.
        fs::write(layout.version_file(), "0.9.0\n").unwrap();
        tool.set("query", "STATE : 4  RUNNING");
        let status = note_version_mismatch(&layout, status_with(&tool));
        assert_eq!(
            status.message.as_deref(),
            Some(format!("Переустановите службу (v0.9.0 → v{current})").as_str())
        );

        // Откат установки тоже не оставляет version.txt (иначе remove_dir пустого
        // каталога не сработает).
        assert!(remove_installed_files(&layout).is_ok());
        assert!(!layout.version_file().exists());

        // Uninstall после обычной установки тоже удаляет version.txt, даже когда
        // SCM уже считает службу Missing.
        fs::create_dir_all(&layout.install_dir).unwrap();
        fs::write(layout.version_file(), current).unwrap();
        let missing_tool = FakeTool::new(|_, _, _| Ok(sc_query_output("missing")));
        uninstall(&missing_tool, &root, &layout, fast_waits()).unwrap();
        assert!(!layout.version_file().exists());
        assert!(!layout.install_dir.exists());
    }

    #[test]
    fn service_modify_rights_go_to_history_tmp_log_and_not_to_data_or_webview() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Portable");
        fs::create_dir_all(root.join("data/webview")).unwrap();
        fs::write(root.join("data/history.key"), b"user-keyring").unwrap();
        let tool = FakeTool::new(|_, _, _| Ok(ok_output()));

        grant_service_acl(&tool, &root).unwrap();
        assert!(root.join("data/history").is_dir());

        let calls = tool.calls();
        let icacls: Vec<&String> = calls
            .iter()
            .filter(|call| call.contains("icacls.exe"))
            .collect();
        assert!(!icacls.is_empty());

        let data_s = root.join("data").to_string_lossy().into_owned();
        let history_s = root
            .join(deck_core::HISTORY_DIR_RELATIVE)
            .to_string_lossy()
            .into_owned();
        let tmp_s = root.join("tmp").to_string_lossy().into_owned();
        let log_s = root.join("log").to_string_lossy().into_owned();

        let mut m_targets = Vec::new();
        for call in &icacls {
            let parts: Vec<&str> = call.split(' ').collect();
            // FakeTool сохраняет `program args` строкой; программа — первый токен.
            assert_eq!(parts.first().copied(), Some("icacls.exe"), "{call}");
            if parts.iter().any(|p| p.contains(":(OI)(CI)M")) {
                m_targets.push(parts[1].to_string());
            }
        }
        m_targets.sort();
        let mut expected_m = vec![history_s.clone(), tmp_s.clone(), log_s.clone()];
        expected_m.sort();
        assert_eq!(m_targets, expected_m);
        assert!(
            !m_targets.contains(&data_s),
            "M не должен выдаваться на data"
        );
        assert!(
            icacls
                .iter()
                .any(|call| call.contains(&root.to_string_lossy().into_owned())
                    && call.contains("RX")
                    && !call.split(' ').any(|p| p == "/T")),
            "RX на корень должен идти без /T: {icacls:?}"
        );
        for call in &icacls {
            assert!(
                call.split(' ').any(|p| p == "/L"),
                "в icacls должен быть /L: {call}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn icacls_refuses_symlinked_tmp_data_or_log_before_running_any_command() {
        use std::os::unix::fs::symlink;

        for rel in ["tmp", "log", "data"] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().join("Portable");
            let victim = dir.path().join("Victim");
            fs::create_dir_all(&root).unwrap();
            fs::create_dir_all(&victim).unwrap();
            fs::write(victim.join("sentinel"), b"untouched").unwrap();
            symlink(&victim, root.join(rel)).unwrap();

            let tool = FakeTool::new(|_, _, _| Ok(ok_output()));
            let err = grant_service_acl(&tool, &root).unwrap_err();
            assert!(err.contains("ссылкой"), "{rel}: {err}");
            assert!(
                tool.calls().is_empty(),
                "ни одного icacls/sc вызова при symlink на {rel}: {:?}",
                tool.calls()
            );
            assert_eq!(
                fs::read_dir(&victim).unwrap().count(),
                1,
                "в цель ссылки ничего не создано ({rel})"
            );
        }
    }

    #[test]
    fn helper_log_goes_to_programdata_acl_only_admins_and_symlinks_refused() {
        let dir = tempfile::tempdir().unwrap();
        let program_data = dir.path().join("ProgramData");
        fs::create_dir_all(&program_data).unwrap();
        let helper_dir = helper_log_dir(program_data.as_os_str());
        assert_eq!(helper_dir, program_data.join("ScriptDeck"));
        assert!(!helper_dir.starts_with(dir.path().join("Portable")));

        let tool = FakeTool::new(|_, _, _| Ok(ok_output()));
        write_helper_log(&tool, &helper_dir, "elevated install-service: ok").unwrap();
        write_helper_log(&tool, &helper_dir, "elevated uninstall-service: ok").unwrap();

        let content = fs::read_to_string(helper_dir.join("install.log")).unwrap();
        assert!(content.contains("elevated install-service: ok"));
        assert!(content.contains("elevated uninstall-service: ok"));

        let calls = tool.calls();
        assert_eq!(calls.len(), 2, "один icacls на каждый вызов: {calls:?}");
        for call in &calls {
            let tokens: Vec<&str> = call.split(' ').collect();
            assert!(tokens.contains(&"/inheritance:r"));
            assert!(tokens.contains(&"*S-1-5-18:(OI)(CI)F"), "SYSTEM F: {call}");
            assert!(
                tokens.contains(&"*S-1-5-32-544:(OI)(CI)F"),
                "Administrators F: {call}"
            );
            assert!(tokens.contains(&"/L"));
            assert!(
                !tokens.iter().any(|t| t.contains("S-1-5-32-545")),
                "обычным пользователям права не выдаются: {call}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn helper_log_refuses_symlinked_helper_dir_and_writes_nothing_into_target() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let program_data = dir.path().join("ProgramData");
        let victim = dir.path().join("Victim");
        fs::create_dir_all(&program_data).unwrap();
        fs::create_dir_all(&victim).unwrap();
        let helper_dir = helper_log_dir(program_data.as_os_str());
        symlink(&victim, &helper_dir).unwrap();

        let tool = FakeTool::new(|_, _, _| Ok(ok_output()));
        assert!(write_helper_log(&tool, &helper_dir, "boom").is_err());
        assert!(tool.calls().is_empty());
        assert!(!victim.join("install.log").exists());
    }

    #[test]
    fn elevated_main_branch_does_not_call_portable_paths_beside() {
        let main_src = include_str!("main.rs");
        let start = main_src
            .find("if install || uninstall {")
            .expect("блок --install-service в main.rs");
        let end = main_src[start..]
            .find("if !scriptdeck::single_instance::acquire(")
            .map(|rel| start + rel)
            .expect("конец блока helper");
        let code: Vec<&str> = main_src[start..end]
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .collect();
        let code = code.join("\n");
        assert!(
            !code.contains("PortablePaths::beside"),
            "elevated helper не должен вызывать PortablePaths::beside"
        );
        assert!(
            !code.contains("log_app("),
            "elevated helper не должен писать в log/app.log папки приложения"
        );
        assert!(code.contains("write_helper_log"));
    }

    #[test]
    fn install_restricts_the_service_token_privileges() {
        let dir = tempfile::tempdir().unwrap();
        with_journal_key(dir.path());
        let source = dir.path().join("ScriptDeck.exe");
        fs::write(&source, b"exe").unwrap();
        let layout = test_layout(dir.path());
        let counter = Rc::new(Cell::new(0u32));
        let counter_for_tool = counter.clone();
        let tool = FakeTool::new(move |program, args, _| {
            if program == "sc.exe" && args.first().map(String::as_str) == Some("query") {
                counter_for_tool.set(counter_for_tool.get() + 1);
                return Ok(sc_query_output(match counter_for_tool.get() {
                    1 => "missing",
                    _ => "running",
                }));
            }
            Ok(ok_output())
        });
        install(&tool, dir.path(), &source, &layout, fast_waits()).unwrap();
        let calls = tool.calls();
        let privs = calls
            .iter()
            .find(|call| call.contains("sc.exe privs"))
            .unwrap_or_else(|| panic!("privileges were not restricted: {calls:?}"));
        assert!(privs.contains("SeChangeNotifyPrivilege"), "{privs}");
        assert!(
            !privs.contains("SeImpersonatePrivilege"),
            "SeImpersonatePrivilege must not be granted: {privs}"
        );
    }

    #[test]
    fn parse_sc_query_accepts_all_documented_states() {
        for (name, expected) in [
            ("stopped", ServiceState::Stopped),
            ("startPending", ServiceState::StartPending),
            ("stopPending", ServiceState::StopPending),
            ("running", ServiceState::Running),
            ("paused", ServiceState::Paused),
        ] {
            let output = sc_query_output(name);
            assert_eq!(parse_sc_query(&output).unwrap(), expected, "{name}");
        }
        assert_eq!(
            parse_sc_query(&sc_query_output("missing")).unwrap(),
            ServiceState::Missing
        );
        assert!(parse_sc_query(&sc_query_output("error")).is_err());
    }
}
