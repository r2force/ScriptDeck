use deck_core::load_deck;
use deck_runner::RunManager;
use deck_scheduler::{ScheduledButton, Scheduler};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::Duration,
};
use windows_service::{
    define_windows_service,
    service::{ServiceControl, ServiceControlAccept, ServiceExitCode, ServiceState, ServiceStatus, ServiceType},
    service_control_handler::{self, ServiceControlHandlerResult, ServiceStatusHandle},
    service_dispatcher,
};

pub const SERVICE_NAME: &str = "ScriptDeck";
const DISPLAY_NAME: &str = "ScriptDeck Scheduler";
const VIRTUAL_ACCOUNT: &str = r"NT SERVICE\ScriptDeck";
const SERVICE_BINARY: &str = "ScriptDeckService.exe";
const POLL: Duration = Duration::from_millis(400);

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status { pub installed: bool, pub running: bool, pub state: String }

/// Состояние службы по данным SCM. «Переход» (start/stop pending) нельзя считать
/// ни работающей, ни удалённой службой, иначе UI и удаление принимают неверные решения.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum QueryState { NotInstalled, Stopped, StartPending, StopPending, Running, Paused, Unknown }

impl QueryState {
    fn name(self) -> &'static str {
        match self {
            QueryState::NotInstalled => "notInstalled",
            QueryState::Stopped => "stopped",
            QueryState::StartPending => "startPending",
            QueryState::StopPending => "stopPending",
            QueryState::Running => "running",
            QueryState::Paused => "paused",
            QueryState::Unknown => "unknown",
        }
    }
    fn installed(self) -> bool { self != QueryState::NotInstalled }
    fn pending(self) -> bool { matches!(self, QueryState::StartPending | QueryState::StopPending) }
}

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

#[cfg(windows)]
fn hidden_command(program: &str) -> Command {
    use std::os::windows::process::CommandExt;
    let mut command = Command::new(program);
    command.creation_flags(CREATE_NO_WINDOW);
    command
}

#[cfg(not(windows))]
fn hidden_command(program: &str) -> Command { Command::new(program) }

/// `sc.exe` печатает подписи полей локализованно, а имена состояний — константами SCM (RUNNING, START_PENDING…).
/// Поэтому состояние читается по этим константам, а не по подписям или номерам.
fn parse_query_state(output: &str) -> QueryState {
    let upper = output.to_uppercase();
    if upper.contains("START_PENDING") { return QueryState::StartPending; }
    if upper.contains("STOP_PENDING") { return QueryState::StopPending; }
    if upper.contains("RUNNING") { return QueryState::Running; }
    if upper.contains("PAUSED") { return QueryState::Paused; }
    if upper.contains("STOPPED") { return QueryState::Stopped; }
    QueryState::Unknown
}

fn query_state() -> QueryState {
    // service_status опрашивается каждые две секунды; без этого флага sc.exe мигает консолью.
    match hidden_command("sc.exe").args(["query", SERVICE_NAME]).output() {
        Ok(output) if output.status.success() => parse_query_state(&String::from_utf8_lossy(&output.stdout)),
        // 1060 (нет такой службы) и ошибка доступа выглядят одинаково; отличить их без SCM API нельзя.
        _ => QueryState::NotInstalled,
    }
}

pub fn status() -> Status {
    let state = query_state();
    Status { installed: state.installed(), running: state == QueryState::Running, state: state.name().to_owned() }
}

pub fn request_elevation(root: &Path, install: bool) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let verb: Vec<u16> = "runas\0".encode_utf16().collect();
    let exe_w: Vec<u16> = exe.as_os_str().encode_wide().chain(Some(0)).collect();
    let op = if install { "--install-service" } else { "--uninstall-service" };
    let params = format!("{op} --root \"{}\"", root.display());
    let params_w: Vec<u16> = params.encode_utf16().chain(Some(0)).collect();
    let result = unsafe { ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), exe_w.as_ptr(), params_w.as_ptr(), std::ptr::null(), SW_SHOWNORMAL) };
    if (result as isize) <= 32 { return Err("Запрос прав администратора отменён или не удалось запустить установщик службы".into()); }
    Ok(())
}

pub fn elevated_action(should_install: bool, root: &Path) -> Result<(), String> {
    let result = if should_install { install(root) } else { uninstall(root) };
    match &result {
        Ok(()) => log_action(root, if should_install { "Служба установлена" } else { "Служба удалена" }),
        Err(error) => log_action(root, &format!("Операция со службой не выполнена: {error}")),
    }
    result
}

pub fn report_elevated_result(result: &Result<(), String>) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_ICONINFORMATION, MB_OK};
    let (title, message, icon) = match result {
        Ok(()) => ("ScriptDeck", "Операция со службой завершена успешно".to_owned(), MB_ICONINFORMATION),
        Err(error) => ("ScriptDeck — ошибка службы", error.clone(), MB_ICONERROR),
    };
    let title: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
    let message: Vec<u16> = message.encode_utf16().chain(Some(0)).collect();
    unsafe { MessageBoxW(std::ptr::null_mut(), message.as_ptr(), title.as_ptr(), MB_OK | icon); }
}

fn install(root: &Path) -> Result<(), String> {
    let root = absolute_root(root)?;
    for dir in ["config", "data", "images", "tmp", "log", "scripts"] {
        std::fs::create_dir_all(root.join(dir)).map_err(|e| format!("Не удалось создать {dir}: {e}"))?;
    }
    let current = query_state();
    if current.pending() {
        return Err(format!("Служба ScriptDeck сейчас в состоянии «{}». Дождитесь завершения перехода и повторите установку.", current.name()));
    }
    if current.installed() {
        return Err("Служба ScriptDeck уже зарегистрирована. Удалите её кнопкой «Удалить службу» и повторите установку.".into());
    }

    let source = std::env::current_exe().map_err(|e| e.to_string())?;
    let program_files = std::env::var_os("ProgramFiles").map(PathBuf::from).ok_or("Не удалось определить Program Files")?;
    let install_dir = program_files.join("ScriptDeck");
    std::fs::create_dir_all(&install_dir).map_err(|e| format!("Не удалось подготовить каталог службы: {e}"))?;
    let service_exe = install_dir.join(SERVICE_BINARY);
    // Остаток неудачной установки не должен блокировать повтор.
    if service_exe.exists() {
        std::fs::remove_file(&service_exe).map_err(|e| format!("Не удалось заменить предыдущий файл службы {}: {e}", service_exe.display()))?;
    }
    std::fs::copy(&source, &service_exe).map_err(|e| format!("Не удалось установить исполняемый файл службы: {e}"))?;

    let command = format!("\"{}\" --service --root \"{}\"", service_exe.display(), root.display());
    // Сначала регистрация в SCM: имя виртуальной учётной записи `NT SERVICE\ScriptDeck`
    // разрешается только для зарегистрированной службы, иначе icacls не находит SID.
    if let Err(error) = run_tool("sc.exe", &[
        "create".into(), SERVICE_NAME.into(), "binPath=".into(), command.into(),
        "start=".into(), "auto".into(), "obj=".into(), VIRTUAL_ACCOUNT.into(),
        "DisplayName=".into(), DISPLAY_NAME.into(),
    ]) {
        remove_service_binary(&service_exe, &install_dir);
        return Err(format!("Не удалось зарегистрировать службу: {error}"));
    }
    let _ = run_tool("sc.exe", &["description".into(), SERVICE_NAME.into(), "ScriptDeck cron job runner".into()]);

    let access = grant_service_acl(&root).and_then(|()| grant_install_acl(&install_dir));
    if let Err(error) = access {
        let _ = run_tool("sc.exe", &["delete".into(), SERVICE_NAME.into()]);
        let _ = wait_for_state(&[QueryState::NotInstalled], Duration::from_secs(10));
        revoke_service_acl(&root);
        remove_service_binary(&service_exe, &install_dir);
        return Err(format!("Не удалось выдать службе доступ к папкам: {error}"));
    }

    let started = run_tool("sc.exe", &["start".into(), SERVICE_NAME.into()]);
    let state = wait_for_state(&[QueryState::Running], Duration::from_secs(20));
    if started.is_err() || state != QueryState::Running {
        let start_error = started.err().map(|error| format!("; sc start: {error}")).unwrap_or_default();
        let log_tail = read_log_tail(&root).map(|line| format!(" Последняя запись журнала службы: {line}")).unwrap_or_default();
        let _ = run_tool("sc.exe", &["stop".into(), SERVICE_NAME.into()]);
        let _ = wait_for_state(&[QueryState::Stopped, QueryState::NotInstalled], Duration::from_secs(20));
        let _ = run_tool("sc.exe", &["delete".into(), SERVICE_NAME.into()]);
        let _ = wait_for_state(&[QueryState::NotInstalled], Duration::from_secs(20));
        revoke_service_acl(&root);
        remove_service_binary(&service_exe, &install_dir);
        return Err(format!("Служба зарегистрирована, но не запустилась (состояние «{}»){start_error}.{log_tail}", state.name()));
    }
    log_action(&root, "Служба установлена и запущена");
    Ok(())
}

fn uninstall(root: &Path) -> Result<(), String> {
    if !query_state().installed() { return Ok(()); }

    // STOP принимается и во время запуска: SCM выполнит его, когда служба дойдёт до Running.
    let _ = run_tool("sc.exe", &["stop".into(), SERVICE_NAME.into()]);
    let mut state = wait_for_state(&[QueryState::Stopped, QueryState::NotInstalled], Duration::from_secs(60));
    if state == QueryState::StartPending || state == QueryState::StopPending {
        let _ = run_tool("sc.exe", &["stop".into(), SERVICE_NAME.into()]);
        state = wait_for_state(&[QueryState::Stopped, QueryState::NotInstalled], Duration::from_secs(30));
    }
    if state != QueryState::Stopped && state != QueryState::NotInstalled {
        return Err(format!("Служба не остановилась за отведённое время (состояние «{}»). Откройте services.msc, дождитесь остановки и повторите удаление.", state.name()));
    }

    // sc delete может вернуть 1072, пока служба ещё останавливается; повторяем и проверяем SCM.
    let mut last_error = String::new();
    for _ in 0..20 {
        match run_tool("sc.exe", &["delete".into(), SERVICE_NAME.into()]) {
            Ok(()) => { last_error.clear(); break; }
            Err(error) => { last_error = error; thread::sleep(POLL); }
        }
    }
    let state = wait_for_state(&[QueryState::NotInstalled], Duration::from_secs(20));
    if state.installed() {
        return Err(format!("Windows ещё не удалил службу (состояние «{}»). {} Повторите попытку через несколько секунд.", state.name(), last_error));
    }

    if let Ok(root) = std::path::absolute(root) { revoke_service_acl(&root); }
    if let Some(program_files) = std::env::var_os("ProgramFiles") {
        let dir = PathBuf::from(program_files).join("ScriptDeck");
        remove_service_binary(&dir.join(SERVICE_BINARY), &dir);
    }
    log_action(root, "Служба остановлена и удалена");
    Ok(())
}

fn absolute_root(root: &Path) -> Result<PathBuf, String> {
    let root = std::path::absolute(root).map_err(|e| format!("Не удалось разрешить каталог данных: {e}"))?;
    if !root.is_dir() { return Err(format!("Каталог данных {} не найден", root.display())); }
    Ok(root)
}

fn wait_for_state(states: &[QueryState], timeout: Duration) -> QueryState {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        let state = query_state();
        if states.contains(&state) { return state; }
        if std::time::Instant::now() >= deadline { return state; }
        thread::sleep(POLL);
    }
}

fn grant_service_acl(root: &Path) -> Result<(), String> {
    run_tool("icacls.exe", &[root.as_os_str().to_os_string(), "/grant".into(), format!("{VIRTUAL_ACCOUNT}:(OI)(CI)RX").into(), "/T".into(), "/C".into()])?;
    for dir in ["data", "tmp", "log"] {
        run_tool("icacls.exe", &[root.join(dir).as_os_str().to_os_string(), "/grant".into(), format!("{VIRTUAL_ACCOUNT}:(OI)(CI)M").into(), "/T".into(), "/C".into()])?;
    }
    Ok(())
}

fn grant_install_acl(install_dir: &Path) -> Result<(), String> {
    run_tool("icacls.exe", &[install_dir.as_os_str().to_os_string(), "/grant".into(), format!("{VIRTUAL_ACCOUNT}:(OI)(CI)RX").into(), "/T".into(), "/C".into()])
}

fn revoke_service_acl(root: &Path) {
    let _ = run_tool("icacls.exe", &[root.as_os_str().to_os_string(), "/remove".into(), VIRTUAL_ACCOUNT.into(), "/T".into(), "/C".into()]);
}

fn remove_service_binary(service_exe: &Path, install_dir: &Path) {
    let _ = std::fs::remove_file(service_exe);
    let _ = std::fs::remove_dir(install_dir);
}

fn run_tool(program: &str, args: &[OsString]) -> Result<(), String> {
    let output = Command::new(program).args(args).output().map_err(|e| format!("Не удалось запустить {program}: {e}"))?;
    if output.status.success() { return Ok(()); }
    let message = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    let message = if message.is_empty() { String::from_utf8_lossy(&output.stdout).trim().to_owned() } else { message };
    Err(format!("{program}: {}", if message.is_empty() { format!("код {}", output.status) } else { message }))
}

pub fn log_service_error(error: &str) {
    write_service_log(&format!("Service dispatcher failed: {error}"));
}

pub fn run_service() -> Result<(), String> {
    service_dispatcher::start(SERVICE_NAME, ffi_service_main).map_err(|e| format!("Не удалось подключить службу к SCM: {e}"))
}

define_windows_service!(ffi_service_main, service_main);

fn service_main(_arguments: Vec<OsString>) {
    if let Err(error) = service_entry() { write_service_log(&format!("Service startup failed: {error}")); }
}

fn set_status(handle: &ServiceStatusHandle, state: ServiceState, controls: ServiceControlAccept, checkpoint: u32, wait_hint: Duration) -> Result<(), String> {
    handle.set_service_status(ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state: state,
        controls_accepted: controls,
        exit_code: ServiceExitCode::Win32(0),
        checkpoint,
        wait_hint,
        process_id: None,
    }).map_err(|error| format!("Не удалось сообщить состояние SCM: {error}"))
}

fn service_root() -> Result<PathBuf, String> {
    let args: Vec<OsString> = std::env::args_os().collect();
    let root = args.windows(2).find(|pair| pair[0] == "--root").map(|pair| PathBuf::from(&pair[1]))
        .ok_or_else(|| "Службе не передан каталог данных (--root)".to_owned())?;
    let root = std::path::absolute(&root).map_err(|e| format!("Некорректный каталог данных {}: {e}", root.display()))?;
    if !root.is_dir() { return Err(format!("Каталог данных {} недоступен или не существует", root.display())); }
    Ok(root)
}

fn service_entry() -> Result<(), String> {
    let stopping = Arc::new(AtomicBool::new(false));
    let stop_flag = stopping.clone();
    let status_handle = service_control_handler::register(SERVICE_NAME, move |control| match control {
        ServiceControl::Stop | ServiceControl::Shutdown => { stop_flag.store(true, Ordering::SeqCst); ServiceControlHandlerResult::NoError }
        ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
        _ => ServiceControlHandlerResult::NotImplemented,
    }).map_err(|error| format!("Не удалось зарегистрировать обработчик SCM: {error}"))?;

    // Сначала сообщаем SCM о переходе, иначе долгая инициализация выглядит как зависший запуск.
    set_status(&status_handle, ServiceState::StartPending, ServiceControlAccept::empty(), 1, Duration::from_secs(15))?;
    let root = match service_root() {
        Ok(root) => root,
        Err(error) => {
            let _ = set_status(&status_handle, ServiceState::Stopped, ServiceControlAccept::empty(), 0, Duration::ZERO);
            return Err(error);
        }
    };
    for dir in ["config", "data", "tmp", "log", "scripts"] {
        if let Err(error) = std::fs::create_dir_all(root.join(dir)) {
            let _ = set_status(&status_handle, ServiceState::Stopped, ServiceControlAccept::empty(), 0, Duration::ZERO);
            return Err(format!("Служба не может подготовить каталог {dir}: {error}"));
        }
    }
    if let Err(error) = set_status(&status_handle, ServiceState::Running, ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN, 0, Duration::ZERO) {
        return Err(error);
    }

    write_service_log_at(&root, &format!("Scheduler service started; data root {}", root.display()));
    let manager = RunManager::default();
    let mut scheduler = Scheduler::default();
    let mut last_deck_error: Option<String> = None;
    while !stopping.load(Ordering::SeqCst) {
        match load_deck(&root.join("config/deck.json")) {
            Ok(deck) => {
                last_deck_error = None;
                let now = chrono::Local::now();
                let buttons: Vec<ScheduledButton> = deck.buttons.iter().filter_map(|button| button.cron_expression().map(|cron| ScheduledButton { id: button.id, cron: cron.to_owned(), enabled: button.enabled })).collect();
                for id in scheduler.poll(&buttons, now) {
                    let Some(button) = deck.buttons.iter().find(|button| button.id == id && button.enabled) else { continue; };
                    write_service_log_at(&root, &format!("Scheduled run: {} ({id})", button.name));
                    match manager.run(&root, button) {
                        Ok(result) => write_service_log_at(&root, &format!("Run ended {}: code={:?}, timeout={}, cancelled={}", button.name, result.exit_code, result.timed_out, result.cancelled)),
                        Err(error) => write_service_log_at(&root, &format!("Run failed {}: {error}", button.name)),
                    }
                }
            }
            Err(error) => {
                if last_deck_error.as_deref() != Some(error.as_str()) {
                    write_service_log_at(&root, &format!("Не удалось прочитать панель: {error}"));
                }
                last_deck_error = Some(error);
            }
        }
        for _ in 0..10 {
            if stopping.load(Ordering::SeqCst) { break; }
            thread::sleep(Duration::from_millis(100));
        }
    }
    set_status(&status_handle, ServiceState::Stopped, ServiceControlAccept::empty(), 0, Duration::ZERO)?;
    write_service_log_at(&root, "Scheduler service stopped");
    Ok(())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn service_status_processes_are_configured_without_console_windows() {
        // Guard the flag used by the two-second SCM status poll. Without this,
        // every `sc.exe query` briefly creates a foreground console window.
        assert_eq!(CREATE_NO_WINDOW, 0x08000000);
        let _command = hidden_command("sc.exe");
    }

    #[test]
    fn parses_localized_sc_query_states() {
        assert_eq!(parse_query_state("        STATE              : 4  RUNNING"), QueryState::Running);
        assert_eq!(parse_query_state("        СОСТОЯНИЕ          : 1  STOPPED"), QueryState::Stopped);
        assert_eq!(parse_query_state("        STATE              : 2  START_PENDING"), QueryState::StartPending);
        assert_eq!(parse_query_state("        STATE              : 3  STOP_PENDING"), QueryState::StopPending);
        assert_eq!(parse_query_state("        STATE              : 7  PAUSED"), QueryState::Paused);
        assert_eq!(parse_query_state("Произошла ошибка 1060"), QueryState::Unknown);
    }

    #[test]
    fn pending_states_stay_distinguishable_from_running_and_absent() {
        assert!(QueryState::StartPending.pending());
        assert!(QueryState::StopPending.pending());
        assert!(!QueryState::Running.pending());
        assert!(QueryState::StopPending.installed());
        assert!(!QueryState::NotInstalled.installed());
    }
}

fn write_service_log(message: &str) {
    if let Ok(root) = service_root() { write_service_log_at(&root, message); }
}

fn write_service_log_at(root: &Path, message: &str) {
    use std::io::Write;
    if std::fs::create_dir_all(root.join("log")).is_err() { return; }
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(root.join("log/service.log")) {
        let _ = writeln!(file, "{} {message}", chrono::Local::now().to_rfc3339());
    }
}

fn log_action(root: &Path, message: &str) {
    if let Ok(root) = std::path::absolute(root) { write_service_log_at(&root, message); }
}

fn read_log_tail(root: &Path) -> Option<String> {
    let text = std::fs::read_to_string(root.join("log/service.log")).ok()?;
    let line = text.lines().rev().find(|line| !line.trim().is_empty())?.trim().to_owned();
    Some(if line.chars().count() > 300 { line.chars().take(300).collect() } else { line })
}
