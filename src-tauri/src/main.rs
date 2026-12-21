#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use chrono::Local;
use deck_core::{load_deck, save_deck, Deck, PortablePaths, RunRecord};
use deck_runner::{RunManager, RunOutput};
use deck_scheduler::CronExpression;
use serde::Serialize;
use std::path::Path;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Manager};
use uuid::Uuid;
use scriptdeck::windows_service;

struct AppState { paths: PortablePaths, runs: Mutex<Vec<RunRecord>>, save: Mutex<()> }

/// Ревизия записи вычисляется по содержимому файла, поэтому её видят все окна процесса.
/// Версию схемы (`Deck::version`) с ревизией не смешиваем.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DeckState { revision: String, deck: Deck }

fn deck_revision(path: &Path) -> String {
    use std::hash::{Hash, Hasher};
    match std::fs::read(path) {
        Ok(bytes) => {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            bytes.hash(&mut hasher);
            format!("{:016x}", hasher.finish())
        }
        Err(_) => "absent".to_owned(),
    }
}

#[tauri::command]
fn get_deck(state: tauri::State<'_, AppState>) -> Result<DeckState, String> {
    let path = state.paths.deck_file();
    let revision = deck_revision(&path);
    Ok(DeckState { revision, deck: load_deck(&path)? })
}

#[tauri::command]
fn put_deck(state: tauri::State<'_, AppState>, deck: Deck, expected_revision: Option<String>) -> Result<String, String> {
    let path = state.paths.deck_file();
    let _guard = state.save.lock().map_err(|error| format!("Не удалось захватить запись панели: {error}"))?;
    let current = deck_revision(&path);
    if let Some(expected) = expected_revision.as_deref() {
        if expected != current { return Err(format!("conflict:{current}")); }
    }
    save_deck(&path, &deck)?;
    Ok(deck_revision(&path))
}
#[tauri::command]
fn get_runs(state: tauri::State<'_, AppState>) -> Vec<RunRecord> { state.runs.lock().map(|r| r.clone()).unwrap_or_default() }
#[tauri::command]
fn preview_cron(expression: String, count: usize) -> Result<Vec<String>, String> {
    let cron = CronExpression::parse(&expression).map_err(|e| e.to_string())?;
    Ok(cron.upcoming(Local::now(), count.clamp(1, 10)).into_iter().map(|d| d.to_rfc3339()).collect())
}
#[tauri::command]
async fn run_button(app: AppHandle, state: tauri::State<'_, AppState>, button_id: Uuid) -> Result<RunOutput, String> {
    let deck = load_deck(&state.paths.deck_file())?;
    let button = deck.buttons.into_iter().find(|b| b.id == button_id).ok_or_else(|| "Кнопка не найдена в сохранённой панели".to_owned())?;
    // `enabled` управляет только планировщиком: ручной запуск доступен всегда.
    let root = state.paths.root.clone();
    let button_meta = button.clone();
    let manager = app.state::<Arc<RunManager>>().inner().clone();
    let result = tauri::async_runtime::spawn_blocking(move || manager.run(&root, &button).map_err(|e| e.to_string()))
        .await.map_err(|e| format!("Ошибка рабочего потока: {e}"))??;
    record_run(&app.state::<AppState>(), &button_meta, &result);
    Ok(result)
}
#[tauri::command]
fn cancel_button(app: AppHandle, button_id: Uuid) -> bool {
    app.state::<Arc<RunManager>>().cancel(button_id)
}

#[tauri::command]
fn service_status() -> windows_service::Status { windows_service::status() }

#[tauri::command]
fn install_service(state: tauri::State<'_, AppState>) -> Result<(), String> {
    windows_service::request_elevation(&state.paths.root, true)
}

#[tauri::command]
fn uninstall_service(state: tauri::State<'_, AppState>) -> Result<(), String> {
    windows_service::request_elevation(&state.paths.root, false)
}

fn record_run(state: &AppState, button: &deck_core::ScriptButton, result: &RunOutput) {
    if let (Ok(started_at), Ok(mut runs)) = (chrono::DateTime::parse_from_rfc3339(&result.started_at), state.runs.lock()) {
        runs.insert(0, RunRecord { id: Uuid::new_v4(), button_id: result.button_id, button_name: button.name.clone(), shell: format!("{:?}", button.shell), command: result.executed_command.clone(), source: "Вручную".into(), stdout: result.stdout.clone(), stderr: result.stderr.clone(), started_at: started_at.with_timezone(&chrono::Utc), duration_ms: result.duration_ms, exit_code: result.exit_code, cancelled: result.cancelled, error: result.error.clone() });
        runs.truncate(500);
    }
}


fn main() {
    #[cfg(windows)]
    {
        let args: Vec<String> = std::env::args().collect();
        if args.iter().any(|arg| arg == "--service") {
            if let Err(error) = windows_service::run_service() {
                windows_service::log_service_error(&error);
                std::process::exit(2);
            }
            return;
        }
        let install = args.iter().any(|arg| arg == "--install-service");
        let uninstall = args.iter().any(|arg| arg == "--uninstall-service");
        if install || uninstall {
            let root = args.windows(2).find(|pair| pair[0] == "--root").map(|pair| std::path::PathBuf::from(&pair[1]));
            let result = root.ok_or_else(|| "Не указан каталог данных приложения".to_owned()).and_then(|root| windows_service::elevated_action(install, &root));
            windows_service::report_elevated_result(&result);
            if result.is_err() { std::process::exit(1); }
            return;
        }
    }
    let exe = std::env::current_exe().expect("cannot resolve executable path");
    let paths = PortablePaths::beside(&exe).unwrap_or_else(|e| { eprintln!("{e}"); std::process::exit(2) });
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState { paths, runs: Mutex::new(Vec::new()), save: Mutex::new(()) })
        .manage(Arc::new(RunManager::default()))
        .invoke_handler(tauri::generate_handler![get_deck, put_deck, get_runs, preview_cron, run_button, cancel_button, service_status, install_service, uninstall_service])
        .setup(move |app| {
            let window = app.get_webview_window("main").ok_or("main window missing")?;
            window.set_title("ScriptDeck")?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running ScriptDeck");
}
