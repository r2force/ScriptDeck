#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use chrono::Local;
use deck_core::{load_deck, save_deck, Deck, PortablePaths};
use deck_history::{HistoryStore, RunSummary};
use deck_runner::{RunManager, RunOutput};
use deck_scheduler::CronExpression;
use scriptdeck::{run_summary, windows_service};
use std::sync::Arc;
use tauri::{AppHandle, Manager};
use uuid::Uuid;

struct AppState {
    paths: PortablePaths,
    history: Result<HistoryStore, String>,
}

#[tauri::command]
fn get_deck(state: tauri::State<'_, AppState>) -> Result<Deck, String> {
    load_deck(&state.paths.deck_file())
}

/// Persists the panel, checking the expected revision and returning the
/// new one so the UI can confirm what was actually written.
#[tauri::command]
fn put_deck(state: tauri::State<'_, AppState>, deck: Deck) -> Result<u64, String> {
    save_deck(&state.paths.deck_file(), &deck)
}

#[tauri::command]
fn get_runs(state: tauri::State<'_, AppState>) -> Result<Vec<RunSummary>, String> {
    state
        .history
        .as_ref()
        .map_err(|error| error.clone())?
        .list(200)
        .map_err(|error| error.to_string())
}

#[tauri::command]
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
) -> Result<RunOutput, String> {
    let deck = load_deck(&state.paths.deck_file())?;
    let button = deck
        .buttons
        .into_iter()
        .find(|b| b.id == button_id)
        .ok_or_else(|| "Кнопка не найдена в сохранённой панели".to_owned())?;
    if !button.enabled {
        return Err("Кнопка выключена".into());
    }
    let root = state.paths.root.clone();
    let button_meta = button.clone();
    let manager = app.state::<Arc<RunManager>>().inner().clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        manager.run(&root, &button).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("Ошибка рабочего потока: {e}"))??;
    // The journal keeps only the encrypted summary; stdout/stderr stay
    // in the response for the current window.
    if let Ok(history) = &state.history {
        let summary = run_summary(&result, &button_meta.name, "Вручную", button_meta.shell);
        if let Err(error) = history.record(&summary) {
            log_app(&state.paths, &format!("History write failed: {error}"));
        }
    }
    Ok(result)
}

#[tauri::command]
fn cancel_button(app: AppHandle, button_id: Uuid) -> bool {
    app.state::<Arc<RunManager>>().cancel(button_id)
}

#[tauri::command]
fn service_status() -> windows_service::Status {
    windows_service::status()
}

#[tauri::command]
fn install_service(state: tauri::State<'_, AppState>) -> Result<(), String> {
    windows_service::request_elevation(&state.paths.root, true)
}

#[tauri::command]
fn uninstall_service(state: tauri::State<'_, AppState>) -> Result<(), String> {
    windows_service::request_elevation(&state.paths.root, false)
}

fn log_app(paths: &PortablePaths, message: &str) {
    use std::io::Write;
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(paths.logs.join("app.log"))
    {
        let _ = writeln!(file, "{} {message}", chrono::Local::now().to_rfc3339());
    }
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
            let result = root
                .ok_or_else(|| "Не указан каталог данных приложения".to_owned())
                .and_then(|root| windows_service::elevated_action(install, &root));
            windows_service::report_elevated_result(&result);
            if result.is_err() {
                std::process::exit(1);
            }
            return;
        }
    }
    let exe = std::env::current_exe().expect("cannot resolve executable path");
    let paths = PortablePaths::beside(&exe).unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(2)
    });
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
    let history = match HistoryStore::open(&paths.history_db(), &paths.history_key()) {
        Ok(store) => Ok(store),
        Err(error) => {
            log_app(&paths, &format!("History disabled: {error}"));
            Err(error.to_string())
        }
    };
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState { paths, history })
        .manage(Arc::new(RunManager::default()))
        .invoke_handler(tauri::generate_handler![
            get_deck,
            put_deck,
            get_runs,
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
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running ScriptDeck");
}
