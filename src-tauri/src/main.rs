#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use chrono::Local;
use deck_core::{load_deck, save_deck, Deck, PortablePaths};
use deck_history::{HistoryPage, RunDetails};
use deck_runner::{RunManager, RunOutput};
use deck_scheduler::CronExpression;
use scriptdeck::journal::{Journal, JournalStatus};
use scriptdeck::{failed_record, run_record, windows_service};
use std::sync::Arc;
use tauri::{AppHandle, Manager};
use uuid::Uuid;

/// Every IPC command runs on the blocking pool (`#[tauri::command(async)]`):
/// a command without it executes on the main thread, so a panel lock held by
/// another window (up to four seconds), a SQLite read or an SCM query would
/// freeze the window. `run_button` is a real `async fn` for the same reason.
struct AppState {
    paths: PortablePaths,
    journal: Journal,
}

#[tauri::command(async)]
fn get_deck(state: tauri::State<'_, AppState>) -> Result<deck_core::Loaded, String> {
    deck_core::load_deck_detailed(&state.paths.deck_file())
        .map(|loaded| {
            if loaded.recovered {
                log_app(
                    &state.paths,
                    "deck.json unreadable: serving panel from backup (recovered)",
                );
            }
            loaded
        })
        .map_err(|error| {
            log_app(&state.paths, &format!("deck load failed: {error}"));
            error
        })
}

/// Persists the panel, checking the expected revision and returning the
/// new one so the UI can confirm what was actually written.
#[tauri::command(async)]
fn put_deck(state: tauri::State<'_, AppState>, deck: Deck) -> Result<u64, String> {
    match save_deck(&state.paths.deck_file(), &deck) {
        Ok(revision) => {
            log_app(&state.paths, &format!("deck saved, revision {revision}"));
            Ok(revision)
        }
        Err(error) => {
            log_app(&state.paths, &format!("deck save failed: {error}"));
            Err(error)
        }
    }
}

#[tauri::command(async)]
fn get_runs(state: tauri::State<'_, AppState>) -> Result<HistoryPage, String> {
    state.journal.page(200)
}

/// Command text and output of one run. The UI asks for them when a record is
/// expanded, so the journal list stays cheap and the ciphertext is only
/// decrypted for what is on screen.
#[tauri::command(async)]
fn get_run_details(
    state: tauri::State<'_, AppState>,
    run_id: Uuid,
) -> Result<Option<RunDetails>, String> {
    state.journal.details(run_id)
}

#[tauri::command(async)]
fn journal_status(state: tauri::State<'_, AppState>) -> JournalStatus {
    state.journal.status()
}

/// The password itself is never logged: only the outcome.
#[tauri::command(async)]
fn journal_unlock(
    state: tauri::State<'_, AppState>,
    password: String,
) -> Result<JournalStatus, String> {
    match state.journal.unlock(&password) {
        Ok(status) => {
            log_app(&state.paths, "journal unlocked");
            Ok(status)
        }
        Err(error) => {
            log_app(&state.paths, &format!("journal unlock failed: {error}"));
            Err(error)
        }
    }
}

#[tauri::command(async)]
fn journal_lock(state: tauri::State<'_, AppState>) -> JournalStatus {
    log_app(&state.paths, "journal locked by the user");
    state.journal.lock()
}

#[tauri::command(async)]
fn journal_set_password(
    state: tauri::State<'_, AppState>,
    password: String,
) -> Result<JournalStatus, String> {
    state.journal.set_password(&password).map_err(|error| {
        log_app(&state.paths, &format!("journal password failed: {error}"));
        error
    })
}

#[tauri::command(async)]
fn journal_change_password(
    state: tauri::State<'_, AppState>,
    current: String,
    next: String,
) -> Result<JournalStatus, String> {
    state
        .journal
        .change_password(&current, &next)
        .map_err(|error| {
            log_app(&state.paths, &format!("journal password failed: {error}"));
            error
        })
}

/// Forgets the old password: the journal starts over with a fresh key. The
/// old records are deleted, because their key is gone for good.
#[tauri::command(async)]
fn journal_reset(
    state: tauri::State<'_, AppState>,
    password: String,
) -> Result<JournalStatus, String> {
    match state.journal.reset(&password) {
        Ok(status) => {
            log_app(&state.paths, "journal reset: records removed");
            Ok(status)
        }
        Err(error) => {
            log_app(&state.paths, &format!("journal reset failed: {error}"));
            Err(error)
        }
    }
}

#[tauri::command(async)]
fn preview_cron(expression: String, count: usize) -> Result<Vec<String>, String> {
    let cron = CronExpression::parse(&expression).map_err(|e| e.to_string())?;
    Ok(cron
        .upcoming(Local::now(), count.clamp(1, 10))
        .into_iter()
        .map(|d| d.to_rfc3339())
        .collect())
}

#[tauri::command]
async fn run_button(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    button_id: Uuid,
    expected_revision: Option<u64>,
) -> Result<RunOutput, String> {
    // The read is a blocking file operation: it belongs on the blocking
    // pool, not in the async runtime thread that serves the UI (F-19).
    let deck_path = state.paths.deck_file();
    let deck = tauri::async_runtime::spawn_blocking(move || load_deck(&deck_path))
        .await
        .map_err(|error| format!("Не удалось прочитать панель: {error}"))??;
    // `expected_revision` — ревизия, которую видит окно. Запускать кнопку из
    // другой версии панели нельзя: исполнилась бы не та команда, что на экране.
    if expected_revision.is_some_and(|expected| deck.revision != expected) {
        return Err("Панель изменилась после последнего сохранения; повторите запуск".into());
    }
    let button = deck
        .buttons
        .into_iter()
        .find(|b| b.id == button_id)
        .ok_or_else(|| "Кнопка не найдена в сохранённой панели".to_owned())?;
    // `enabled` управляет только планировщиком (черновик расписания), поэтому
    // приостановленное расписание не блокирует ручной запуск из панели.
    let root = state.paths.root.clone();
    let button_meta = button.clone();
    let manager = app.state::<Arc<RunManager>>().inner().clone();
    log_app(
        &state.paths,
        &format!("run requested: {}", button_meta.name),
    );
    let result = match tauri::async_runtime::spawn_blocking(move || {
        manager.run(&root, &button).map_err(|e| e.to_string())
    })
    .await
    {
        Ok(Ok(output)) => output,
        Ok(Err(error)) => {
            log_app(
                &state.paths,
                &format!("run failed: {}: {error}", button_meta.name),
            );
            record_failure(&state, &button_meta, "Вручную", &error);
            return Err(error);
        }
        Err(error) => {
            let message = format!("Ошибка рабочего потока: {error}");
            log_app(
                &state.paths,
                &format!("run failed: {}: {message}", button_meta.name),
            );
            record_failure(&state, &button_meta, "Вручную", &message);
            return Err(message);
        }
    };
    // The log gets neither the command text nor the output — only the
    // outcome (AGENTS.md). The journal keeps them, encrypted.
    log_app(
        &state.paths,
        &format!(
            "run finished: {} — exit {:?}, {} ms, cancelled {}, timed out {}",
            button_meta.name,
            result.exit_code,
            result.duration_ms,
            result.cancelled,
            result.timed_out
        ),
    );
    // The journal keeps the whole record — command, executed command and
    // output — encrypted with the user's journal password. While the journal
    // is locked the record waits in memory instead of being dropped.
    state
        .journal
        .record(run_record(&result, &button_meta, "Вручную"));
    let pending = state.journal.status().pending;
    if pending > 0 {
        log_app(
            &state.paths,
            &format!("journal locked: {pending} run(s) waiting for the password"),
        );
    }
    Ok(result)
}

#[tauri::command(async)]
fn cancel_button(app: AppHandle, button_id: Uuid) -> bool {
    let cancelled = app.state::<Arc<RunManager>>().cancel(button_id);
    let state = app.state::<AppState>();
    log_app(&state.paths, &format!("cancel requested: {button_id}"));
    cancelled
}

#[tauri::command(async)]
fn service_status(state: tauri::State<'_, AppState>) -> windows_service::Status {
    windows_service::status(&state.paths.root)
}

#[tauri::command(async)]
fn install_service(state: tauri::State<'_, AppState>) -> Result<(), String> {
    // The service cannot ask for the journal password, so it must not be
    // installed before the journal has one: install writes the sealed key the
    // service reads. The settings page hides the button until then; this is
    // the check that actually holds.
    if !state.journal.status().password {
        let message =
            "Сначала задайте пароль журнала в настройках: служба пишет журнал и должна уметь его читать";
        log_app(
            &state.paths,
            &service_log_line("install refused: journal password is not set"),
        );
        return Err(message.to_string());
    }
    log_app(&state.paths, &service_log_line("install requested"));
    windows_service::request_elevation(&state.paths.root, true).map_err(|error| {
        log_app(
            &state.paths,
            &service_log_line(&format!("install elevation failed: {error}")),
        );
        error
    })
}

#[tauri::command(async)]
fn uninstall_service(state: tauri::State<'_, AppState>) -> Result<(), String> {
    log_app(&state.paths, &service_log_line("uninstall requested"));
    windows_service::request_elevation(&state.paths.root, false).map_err(|error| {
        log_app(
            &state.paths,
            &service_log_line(&format!("uninstall elevation failed: {error}")),
        );
        error
    })
}

// Windows 11 paints the native title bar with the application
// palette, so the caption and its minimize/maximize/close controls
// match the dark UI. Windows 10 does not know these attributes,
// ignores the calls and keeps the system caption.
#[cfg(windows)]
#[link(name = "dwmapi")]
extern "system" {
    fn DwmSetWindowAttribute(hwnd: isize, attribute: u32, value: *const u32, size: u32) -> i32;
}

#[cfg(windows)]
fn style_titlebar(window: &tauri::WebviewWindow) {
    const DWMWA_CAPTION_COLOR: u32 = 35;
    const DWMWA_TEXT_COLOR: u32 = 36;
    const DWMWA_BORDER_COLOR: u32 = 39;
    let Ok(hwnd) = window.hwnd() else { return };
    // COLORREF is 0x00BBGGRR: rail #16171d, text #f4f5f8, border #26282f.
    let caption: u32 = 0x001d1716;
    let text: u32 = 0x00f8f5f4;
    let border: u32 = 0x002f2826;
    let hwnd = hwnd.0 as isize;
    unsafe {
        DwmSetWindowAttribute(hwnd, DWMWA_CAPTION_COLOR, &caption, 4);
        DwmSetWindowAttribute(hwnd, DWMWA_TEXT_COLOR, &text, 4);
        DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, &border, 4);
    }
}

/// A run that never started (busy button, missing folder, failed spawn)
/// also lands in the journal, so the failure survives a restart instead of
/// living only in log/app.log.
fn record_failure(state: &AppState, button: &deck_core::ScriptButton, source: &str, error: &str) {
    state.journal.record(failed_record(button, source, error));
}

/// Every service-related log line carries the Windows service name: the log is
/// what the user reads before running `sc queryex`, and a line without the
/// name would not say which service is meant.
fn service_log_line(message: &str) -> String {
    format!(
        "service {} ({message})",
        scriptdeck::service_ops::SERVICE_NAME
    )
}

fn log_app(paths: &PortablePaths, message: &str) {
    let _ = scriptdeck::append_log(&paths.logs.join("app.log"), message);
}

/// `windows_subsystem = "windows"` swallows `eprintln!`, so a startup
/// failure used to look like "the app does not start at all". The user gets
/// the reason in a message box instead (F-19).
#[cfg(windows)]
fn fatal(message: &str) -> ! {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
    eprintln!("{message}");
    let text: Vec<u16> = message.encode_utf16().chain(Some(0)).collect();
    let caption: Vec<u16> = "ScriptDeck".encode_utf16().chain(Some(0)).collect();
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            caption.as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
    std::process::exit(2)
}

#[cfg(not(windows))]
fn fatal(message: &str) -> ! {
    eprintln!("{message}");
    std::process::exit(2)
}

fn main() {
    #[cfg(windows)]
    {
        let args: Vec<String> = std::env::args().collect();
        if args.iter().any(|arg| arg == "--service") {
            if let Err(error) = windows_service::run_service() {
                windows_service::report_elevated_result(&Err(error));
                std::process::exit(2);
            }
            return;
        }
        let install = args.iter().any(|arg| arg == "--install-service");
        let uninstall = args.iter().any(|arg| arg == "--uninstall-service");
        if install || uninstall {
            let root = args
                .windows(2)
                .find(|pair| pair[0] == "--root")
                .map(|pair| std::path::PathBuf::from(&pair[1]));
            let op = if install {
                "install-service"
            } else {
                "uninstall-service"
            };
            let result = match &root {
                Some(root) => windows_service::elevated_action(install, root),
                None => Err("Не указан каталог данных приложения".to_owned()),
            };
            // N-10: elevated-процесс НЕ вызывает PortablePaths::beside и НЕ
            // пишет в log/app.log папки приложения (от пользователя: там можно
            // подменить `tmp`/`log` ссылкой или занятым файлом). Лог helper —
            // только в `%ProgramData%\ScriptDeck\install.log` с правами
            // записи только для SYSTEM и Администраторов.
            let outcome = match &result {
                Ok(()) => "ok".to_owned(),
                Err(error) => error.clone(),
            };
            if let Some(program_data) = std::env::var_os("ProgramData") {
                let dir = scriptdeck::service_ops::helper_log_dir(&program_data);
                let _ = scriptdeck::service_ops::write_helper_log(
                    &windows_service::RealTool,
                    &dir,
                    &format!(
                        "elevated {op} for service {}: {outcome}",
                        scriptdeck::service_ops::SERVICE_NAME
                    ),
                );
            }
            windows_service::report_elevated_result(&result);
            if result.is_err() {
                std::process::exit(1);
            }
            return;
        }
    }
    // The panel is a singleton per portable folder (N-18): two windows over one
    // deck.json fight over revisions, while another folder runs its own copy.
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(error) => fatal(&format!("Не удалось определить путь к приложению: {error}")),
    };
    let paths = match PortablePaths::beside(&exe) {
        Ok(paths) => paths,
        Err(error) => fatal(&error),
    };
    if !scriptdeck::single_instance::acquire(&paths.root, &paths.temp) {
        return;
    }
    #[cfg(windows)]
    {
        // WebView2: pin the portable profile (and the bundled fixed
        // runtime, when present) before the first WebView is created.
        std::env::set_var("WEBVIEW2_USER_DATA_FOLDER", &paths.webview);
        let fixed_runtime = paths.root.join("runtime").join("WebView2");
        if fixed_runtime.join("msedgewebview2.exe").exists() {
            std::env::set_var("WEBVIEW2_BROWSER_EXECUTABLE_FOLDER", &fixed_runtime);
        }
    }
    // The journal opens only after the user enters its password (or, on a
    // journal written before the password existed, right away). Until then
    // `Journal` holds finished runs in memory and reports `locked: true`.
    let journal = Journal::new(&paths);
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState { paths, journal })
        .manage(Arc::new(RunManager::default()))
        .invoke_handler(tauri::generate_handler![
            get_deck,
            put_deck,
            get_runs,
            get_run_details,
            journal_status,
            journal_unlock,
            journal_lock,
            journal_set_password,
            journal_change_password,
            journal_reset,
            preview_cron,
            run_button,
            cancel_button,
            service_status,
            install_service,
            uninstall_service
        ])
        .setup(move |app| {
            let window = app
                .get_webview_window("main")
                .ok_or("main window missing")?;
            window.set_title("ScriptDeck")?;
            #[cfg(windows)]
            style_titlebar(&window);
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running ScriptDeck");
}
