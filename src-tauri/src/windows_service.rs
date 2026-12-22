//! Windows service integration: SCM adapter, elevated helper and the
//! scheduler loop.
//!
//! The loop keeps polling the clock while runs are active (dispatch is
//! non-blocking, see `deck_scheduler::dispatch`), and STOP reports
//! StopPending, cancels active runs and waits a bounded time before
//! Stopped. Status goes through the typed adapter in `service_ops`, so
//! a failed query is never reported as an absent service.

pub use crate::service_ops::Status;
use crate::service_ops::{self, InstallLayout, Tool, ToolOutput, Waits, SERVICE_NAME};
use deck_core::{load_deck_detailed, ScriptButton};
use deck_runner::RunManager;
use deck_scheduler::dispatch::{Dispatcher, StartedRun};
use deck_scheduler::ScheduledButton;
use deck_scheduler::Scheduler;
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, SystemTime},
};
use windows_service::{
    define_windows_service,
    service::{
        ServiceControl, ServiceControlAccept, ServiceExitCode, ServiceState as ScmState,
        ServiceStatus, ServiceType,
    },
    service_control_handler::{self, ServiceControlHandlerResult},
    service_dispatcher,
};

const CREATE_NO_WINDOW: u32 = 0x08000000;

fn hidden_command(program: &str) -> Command {
    use std::os::windows::process::CommandExt;
    let mut command = Command::new(program);
    command.creation_flags(CREATE_NO_WINDOW);
    command
}

/// Real command runner for the lifecycle operations.
pub struct RealTool;

impl Tool for RealTool {
    fn run(&self, program: &str, args: &[String]) -> Result<ToolOutput, String> {
        let output = hidden_command(program)
            .args(args)
            .output()
            .map_err(|e| format!("Не удалось запустить {program}: {e}"))?;
        Ok(ToolOutput {
            success: output.status.success(),
            code: output.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        })
    }

    /// Production never parses `sc.exe` console text: it is localized
    /// (Russian Windows prints «СОСТОЯНИЕ» instead of "STATE", which
    /// used to fail the install with "нет строки STATE"). The service
    /// control manager API returns the same numeric state codes.
    fn query_state(&self) -> Result<service_ops::ServiceState, String> {
        query_state_api()
    }
}

/// Asks SCM directly. `ERROR_SERVICE_DOES_NOT_EXIST` (1060, the same code
/// `sc.exe query` reports) means the service is absent — an error
/// querying is still an error, never `Missing`.
fn query_state_api() -> Result<service_ops::ServiceState, String> {
    use crate::service_ops::ServiceState;
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_SERVICE_DOES_NOT_EXIST};
    use windows_sys::Win32::System::Services::{
        CloseServiceHandle, OpenSCManagerW, OpenServiceW, QueryServiceStatus, SC_MANAGER_CONNECT,
        SERVICE_QUERY_STATUS, SERVICE_STATUS,
    };

    unsafe {
        let manager = OpenSCManagerW(std::ptr::null(), std::ptr::null(), SC_MANAGER_CONNECT);
        if manager.is_null() {
            return Err(format!("OpenSCManagerW failed: {}", GetLastError()));
        }
        let name: Vec<u16> = SERVICE_NAME.encode_utf16().chain(Some(0)).collect();
        let service = OpenServiceW(manager, name.as_ptr(), SERVICE_QUERY_STATUS);
        if service.is_null() {
            let error = GetLastError();
            CloseServiceHandle(manager);
            return if error == ERROR_SERVICE_DOES_NOT_EXIST {
                Ok(ServiceState::Missing)
            } else {
                Err(format!("OpenServiceW failed: {error}"))
            };
        }
        let mut status: SERVICE_STATUS = std::mem::zeroed();
        let ok = QueryServiceStatus(service, &mut status);
        let error = GetLastError();
        CloseServiceHandle(service);
        CloseServiceHandle(manager);
        if ok == 0 {
            return Err(format!("QueryServiceStatus failed: {error}"));
        }
        ServiceState::from_sc_code(status.dwCurrentState as u8).ok_or_else(|| {
            format!(
                "Неизвестный код состояния службы: {}",
                status.dwCurrentState
            )
        })
    }
}

pub fn status(root: &Path) -> Status {
    // service_status is polled every two seconds; never let sc.exe
    // flash a console window.
    let base = service_ops::status_with(&RealTool);
    match InstallLayout::program_files() {
        Ok(layout) => {
            let base = service_ops::note_other_root(&layout, root, base);
            service_ops::note_version_mismatch(&layout, base)
        }
        Err(_) => base,
    }
}

pub fn request_elevation(root: &Path, install: bool) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let verb: Vec<u16> = "runas\0".encode_utf16().collect();
    let exe_w: Vec<u16> = exe.as_os_str().encode_wide().chain(Some(0)).collect();
    let op = if install {
        "--install-service"
    } else {
        "--uninstall-service"
    };
    let params = format!("{op} --root \"{}\"", root.display());
    let params_w: Vec<u16> = params.encode_utf16().chain(Some(0)).collect();
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            exe_w.as_ptr(),
            params_w.as_ptr(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if (result as isize) <= 32 {
        return Err(
            "Запрос прав администратора отменён или не удалось запустить установщик службы".into(),
        );
    }
    Ok(())
}

/// Runs in the elevated helper process (`--install-service` /
/// `--uninstall-service`).
pub fn elevated_action(should_install: bool, root: &Path) -> Result<(), String> {
    let layout = InstallLayout::program_files()?;
    let source = std::env::current_exe().map_err(|e| e.to_string())?;
    // The root comes from a command line, and this process runs elevated:
    // it is only accepted when it is the folder of the running copy.
    let app_dir = source
        .parent()
        .ok_or_else(|| "Не удалось определить папку приложения".to_string())?;
    service_ops::verify_elevated_root(app_dir, root)?;
    if should_install {
        service_ops::install(&RealTool, root, &source, &layout, Waits::default())
    } else {
        service_ops::uninstall(&RealTool, root, &layout, Waits::default())
    }
}

pub fn report_elevated_result(result: &Result<(), String>) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        MessageBoxW, MB_ICONERROR, MB_ICONINFORMATION, MB_OK,
    };
    let service = service_ops::SERVICE_NAME;
    let (title, message, icon) = match result {
        Ok(()) => (
            format!("ScriptDeck — служба {service}"),
            format!(
                "Служба \"{service}\" установлена и запущена.\n\n\
                 Проверить состояние: sc queryex {service}\n\
                 Остановить: sc stop {service}\n\
                 Удалить: sc delete {service}"
            ),
            MB_ICONINFORMATION,
        ),
        Err(error) => (
            format!("ScriptDeck — ошибка службы {service}"),
            format!("{error}\n\nСлужба: {service}. Проверить состояние: sc queryex {service}"),
            MB_ICONERROR,
        ),
    };
    let title: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
    let message: Vec<u16> = message.encode_utf16().chain(Some(0)).collect();
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            message.as_ptr(),
            title.as_ptr(),
            MB_OK | icon,
        );
    }
}

pub fn run_service() -> Result<(), String> {
    service_dispatcher::start(SERVICE_NAME, ffi_service_main)
        .map_err(|e| format!("Не удалось подключить службу к SCM: {e}"))
}

define_windows_service!(ffi_service_main, service_main);

fn service_main(_arguments: Vec<OsString>) {
    if let Err(error) = service_entry() {
        write_service_log(&format!("Service startup failed: {error}"));
    }
}

fn service_entry() -> Result<(), String> {
    let stopping = Arc::new(AtomicBool::new(false));
    let stop_flag = stopping.clone();
    let status_handle =
        service_control_handler::register(SERVICE_NAME, move |control| match control {
            ServiceControl::Stop | ServiceControl::Shutdown => {
                stop_flag.store(true, Ordering::SeqCst);
                ServiceControlHandlerResult::NoError
            }
            ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
            _ => ServiceControlHandlerResult::NotImplemented,
        })
        .map_err(|e| format!("Не удалось зарегистрировать обработчик SCM: {e}"))?;
    // The handler is registered before anything can fail, so SCM always
    // gets a state. StartPending goes out before the slow preparation,
    // and an early failure is reported as Stopped with a service-specific
    // exit code instead of "error 1053" with the reason only in the log.
    let report = |state: ScmState, checkpoint: u32, hint: Duration, code: ServiceExitCode| {
        status_handle.set_service_status(ServiceStatus {
            service_type: ServiceType::OWN_PROCESS,
            current_state: state,
            controls_accepted: ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN,
            exit_code: code,
            checkpoint,
            wait_hint: hint,
            process_id: None,
        })
    };
    report(
        ScmState::StartPending,
        1,
        Duration::from_secs(15),
        ServiceExitCode::Win32(0),
    )
    .map_err(|e| e.to_string())?;

    let root = match prepare_root() {
        Ok(root) => root,
        Err(error) => {
            write_service_log(&format!("Service startup failed: {error}"));
            let _ = report(
                ScmState::Stopped,
                0,
                Duration::ZERO,
                ServiceExitCode::ServiceSpecific(1),
            );
            return Err(error);
        }
    };

    report(
        ScmState::Running,
        0,
        Duration::ZERO,
        ServiceExitCode::Win32(0),
    )
    .map_err(|e| e.to_string())?;
    write_service_log("Scheduler service started");
    let manager = Arc::new(RunManager::default());
    let mut scheduler = Scheduler::default();
    let mut dispatcher = Dispatcher::new(4);
    // The journal is encrypted with the key the application sealed for this
    // machine (the user's password never reaches the service). The sealed
    // file changes when the user resets the journal, hence the stamp: the
    // store is reopened on the next tick instead of writing rows nobody can
    // read.
    let mut journal_stamp = journal_stamp_now(&root);
    let mut history = open_journal(&root);
    if history.is_none() {
        write_service_log(
            "Journal disabled: no sealed journal key. Set the journal password in ScriptDeck \
             and reinstall the service to record scheduled runs.",
        );
    }
    let deck_path = root.join("config/deck.json");
    let mut last_deck_error: Option<String> = None;
    // The panel is re-read only when the file actually changed: parsing
    // every expression once a second is wasted work. The stamp is
    // modification time plus size, which catches an atomic replace.
    let mut cached: Option<PanelCache> = None;
    // Панель, прочитанная из `.bak`, может содержать уже выключенные кнопки
    // пользователя (N-07): служба не запускает по ней расписания, пока
    // пользователь не сохранит исправный `deck.json`.
    let mut panel_recovered = false;

    while !stopping.load(Ordering::SeqCst) {
        // A reset of the journal in the application replaces the sealed key;
        // pick it up before the next run writes a row.
        let current_journal_stamp = journal_stamp_now(&root);
        if current_journal_stamp != journal_stamp {
            journal_stamp = current_journal_stamp;
            history = open_journal(&root);
            write_service_log(if history.is_some() {
                "Journal key changed: reopened"
            } else {
                "Journal key changed: journal unavailable"
            });
        }
        let stamp = file_stamp(&deck_path);
        let current = match &cached {
            // Ошибка чтения может быть временной (антивирус, чужая блокировка):
            // из кэша берётся только успешный разбор, иначе расписание встаёт
            // до следующего изменения файла.
            Some((known, result)) if *known == stamp && result.is_ok() => result.clone(),
            _ => {
                let result = load_deck_detailed(&deck_path);
                cached = Some((stamp, result.clone()));
                result
            }
        };
        match current {
            Ok(loaded) if loaded.recovered => {
                if !panel_recovered {
                    write_service_log(
                        "Панель восстановлена из резервной копии: расписания не запускаются, \
                         пока панель не сохранена пользователем",
                    );
                    panel_recovered = true;
                }
                last_deck_error = None;
                // Забыть уже накопленные слоты, чтобы после сохранения старые
                // расписания не всплыли в окне догона.
                scheduler.poll(&[], chrono::Local::now());
            }
            Ok(loaded) => {
                if panel_recovered {
                    write_service_log("Панель сохранена пользователем: расписания снова активны");
                    panel_recovered = false;
                }
                let deck = loaded.deck;
                last_deck_error = None;
                let now = chrono::Local::now();
                let buttons: Vec<ScheduledButton> = deck
                    .buttons
                    .iter()
                    .filter_map(|button| {
                        button.cron.as_ref().map(|cron| ScheduledButton {
                            id: button.id,
                            cron: cron.clone(),
                            enabled: button.enabled,
                        })
                    })
                    .collect();
                let due = scheduler.poll(&buttons, now);
                let deck = Arc::new(deck);
                let report = dispatcher.dispatch(&due, |id, cancel| {
                    let deck = deck.clone();
                    let manager = manager.clone();
                    let root = root.clone();
                    let history = history.clone();
                    let finished = Arc::new(AtomicBool::new(false));
                    let flag = finished.clone();
                    let handle = thread::spawn(move || {
                        // `cancel` belongs to the dispatcher and is set on STOP.
                        let Some(button) = deck
                            .buttons
                            .iter()
                            .find(|button| button.id == id && button.enabled)
                        else {
                            flag.store(true, Ordering::SeqCst);
                            return;
                        };
                        // A scheduled button cannot ask for elevation: the
                        // service has no interactive token, and a UAC prompt
                        // nobody sees would hang the run until the timeout.
                        // The panel refuses such a combination on save, this
                        // is the second line of defence.
                        if button.elevated {
                            write_service_log(&format!(
                                "Scheduled run refused, elevated button: {} ({id})",
                                button.name
                            ));
                            record_failure(
                                &history,
                                button,
                                "Расписание",
                                "Запуск от администратора невозможен по расписанию: служба не может показать запрос UAC",
                            );
                            flag.store(true, Ordering::SeqCst);
                            return;
                        }
                        write_service_log(&format!("Scheduled run: {} ({id})", button.name));
                        // The dispatcher owns the cancel flag: a STOP then
                        // also reaches a run that is still starting.
                        match manager.run_with_cancel(&root, button, cancel) {
                            Ok(result) => {
                                write_service_log(&format!(
                                    "Run ended {}: code={:?}, timeout={}, cancelled={}",
                                    button.name,
                                    result.exit_code,
                                    result.timed_out,
                                    result.cancelled
                                ));
                                if let Some(history) = &history {
                                    let record = crate::run_record(
                                        &result,
                                        button,
                                        "Расписание",
                                    );
                                    if let Err(error) = history.record(&record) {
                                        write_service_log(&format!(
                                            "History write failed: {error}"
                                        ));
                                    }
                                }
                            }
                            Err(error) => {
                                write_service_log(&format!("Run failed {}: {error}", button.name));
                                record_failure(&history, button, "Расписание", &error.to_string());
                            }
                        }
                        flag.store(true, Ordering::SeqCst);
                    });
                    StartedRun { finished, handle }
                });
                if !report.busy.is_empty() {
                    write_service_log(&format!(
                        "Skipped {} due run(s): button already running",
                        report.busy.len()
                    ));
                    // A skipped occurrence is a run that did not happen; the
                    // journal is the only place where it can be noticed.
                    for id in &report.busy {
                        if let Some(button) = deck.buttons.iter().find(|button| button.id == *id) {
                            record_failure(
                                &history,
                                button,
                                "Расписание",
                                "Пропущено: кнопка уже выполняется",
                            );
                        }
                    }
                }
                if !report.overflow.is_empty() {
                    write_service_log(&format!(
                        "Skipped {} due run(s): concurrency limit",
                        report.overflow.len()
                    ));
                }
                if !report.stopped.is_empty() {
                    write_service_log(&format!(
                        "Skipped {} due run(s): service stopping",
                        report.stopped.len()
                    ));
                }
            }
            Err(error) => {
                // Report a broken panel once, not on every poll tick.
                if last_deck_error.as_deref() != Some(error.as_str()) {
                    write_service_log(&format!("Panel unavailable: {error}"));
                    last_deck_error = Some(error);
                }
            }
        }
        dispatcher.reap_finished();
        for _ in 0..10 {
            if stopping.load(Ordering::SeqCst) {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }

    // STOP: acknowledge with StopPending, close the intake, cancel the
    // active runs, wait a bounded time, then report Stopped.
    let _ = status_handle.set_service_status(ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state: ScmState::StopPending,
        controls_accepted: ServiceControlAccept::empty(),
        exit_code: ServiceExitCode::Win32(0),
        checkpoint: 1,
        wait_hint: Duration::from_secs(15),
        process_id: None,
    });
    // The dispatcher sets the very flag every run observes, so a run that
    // is still starting is cancelled too; the manager needs no second pass.
    dispatcher.stop();
    let finished = dispatcher.wait_finished(Duration::from_secs(10));
    status_handle
        .set_service_status(ServiceStatus {
            service_type: ServiceType::OWN_PROCESS,
            current_state: ScmState::Stopped,
            controls_accepted: ServiceControlAccept::empty(),
            exit_code: ServiceExitCode::Win32(0),
            checkpoint: 0,
            wait_hint: Duration::ZERO,
            process_id: None,
        })
        .map_err(|e| e.to_string())?;
    write_service_log(if finished {
        "Scheduler service stopped"
    } else {
        "Scheduler service stopped with runs still terminating"
    });
    Ok(())
}

/// Modification time plus size of the panel file, or `None` when it is
/// absent. The pair catches an atomic replace, which rotates both.
fn file_stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta.modified().ok()?;
    Some((modified, meta.len()))
}

/// Resolves the data root the service was registered with. Kept separate
/// so a failure here can be reported to SCM before the loop starts.
fn prepare_root() -> Result<PathBuf, String> {
    let args: Vec<OsString> = std::env::args_os().collect();
    let root_arg = args
        .windows(2)
        .find(|pair| pair[0] == "--root")
        .map(|pair| PathBuf::from(&pair[1]))
        .ok_or("Не передан каталог данных службы")?;
    let root = deck_core::plain_path(
        root_arg
            .canonicalize()
            .map_err(|e| format!("Невозможно открыть каталог данных: {e}"))?,
    );
    Ok(root)
}

/// Opens the journal with the key sealed for the service. A missing or
/// unreadable key disables the journal for this process; the service keeps
/// running, because a broken journal must not stop the schedule.
fn open_journal(root: &Path) -> Option<Arc<deck_history::HistoryStore>> {
    let key = match crate::journal_secret::read(root) {
        Ok(key) => key,
        Err(error) => {
            write_service_log(&format!("Journal key unavailable: {error}"));
            return None;
        }
    };
    // N-20: база и её -wal живут в `data/history/` (единственная папка внутри
    // `data/`, где у службы есть `M`), а не рядом с профилем WebView2.
    for note in deck_core::migrate_legacy_history_in(&root.join("data")) {
        write_service_log(&note);
    }
    let db_path = root
        .join(deck_core::HISTORY_DIR_RELATIVE)
        .join("history.db");
    match deck_history::HistoryStore::open(&db_path, key) {
        Ok(store) => Some(Arc::new(store)),
        Err(error) => {
            write_service_log(&format!("Journal disabled: {error}"));
            None
        }
    }
}

/// Stamp of the sealed key: modification time and size, so a replaced key is
/// noticed without reading and unprotecting it on every tick.
fn journal_stamp_now(root: &Path) -> Option<(SystemTime, u64)> {
    file_stamp(&crate::journal_secret::path(root))
}

/// Writes the journal row of a run that did not produce a result. The
/// service has its own error path, so a nightly task that fails every time
/// is visible in the UI journal, not only in log/service.log.
fn record_failure(
    history: &Option<Arc<deck_history::HistoryStore>>,
    button: &ScriptButton,
    source: &str,
    error: &str,
) {
    let Some(history) = history else {
        return;
    };
    if let Err(problem) = history.record(&crate::failed_record(button, source, error)) {
        write_service_log(&format!("History write failed: {problem}"));
    }
}

/// Appends one line to the service log. Concurrent run threads
/// serialize on the lock so lines never interleave.
/// Last known file stamp (modification time and size) and the parse result
/// that belongs to it. Clippy objected to the inline tuple: it is a named
/// concept, not an accident.
type PanelStamp = Option<(SystemTime, u64)>;
type PanelCache = (PanelStamp, Result<deck_core::Loaded, String>);

fn write_service_log(message: &str) {
    static LOG_LOCK: Mutex<()> = Mutex::new(());
    // The root never changes for the life of the process: parsing the
    // command line on every line was pure overhead.
    static ROOT: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    let root = ROOT.get_or_init(|| {
        std::env::args_os()
            .collect::<Vec<OsString>>()
            .windows(2)
            .find(|pair| pair[0] == "--root")
            .map(|pair| PathBuf::from(&pair[1]))
    });
    let Some(root) = root.as_deref() else { return };
    let _guard = LOG_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    // Every line names the service: the log is read right before running
    // `sc queryex`, and a line without the name would not say which service
    // to look at.
    let _ = crate::append_log(
        &root.join("log/service.log"),
        &format!("[{}] {message}", service_ops::SERVICE_NAME),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_command_targets_the_requested_program_without_a_console() {
        // The status poll runs every two seconds; without
        // CREATE_NO_WINDOW every `sc.exe query` would flash a console
        // window. The flag is applied inside hidden_command through
        // CommandExt::creation_flags — std exposes no getter — so this
        // test pins the constant and the command shape instead.
        assert_eq!(CREATE_NO_WINDOW, 0x08000000);
        let command = hidden_command("sc.exe");
        assert_eq!(command.get_program(), "sc.exe");
        assert_eq!(command.get_args().count(), 0);
    }
}
