#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use chrono::Local;
use deck_core::{load_deck, save_deck, Deck, PortablePaths, RunRecord};
use deck_runner::{RunManager, RunOutput};
use deck_scheduler::{CronExpression, ScheduledButton, Scheduler};
use std::{sync::{mpsc::{sync_channel, Receiver, SyncSender, TrySendError}, Arc, Mutex}, thread, time::Duration};
use tauri::{AppHandle, Emitter, Manager};
use uuid::Uuid;
#[cfg(windows)]
mod windows_service;
#[cfg(not(windows))]
mod windows_service {
    #[derive(serde::Serialize)]
    #[serde(rename_all = "camelCase")]
    pub struct Status { pub installed: bool, pub running: bool }
    pub fn status() -> Status { Status { installed: false, running: false } }
    pub fn request_elevation(_: &std::path::Path, _: bool) -> Result<(), String> { Err("Регистрация службы поддерживается только в Windows".into()) }
}

struct AppState { paths: PortablePaths, runs: Mutex<Vec<RunRecord>> }

#[tauri::command]
fn get_deck(state: tauri::State<'_, AppState>) -> Result<Deck, String> { load_deck(&state.paths.deck_file()) }
#[tauri::command]
fn put_deck(state: tauri::State<'_, AppState>, deck: Deck) -> Result<(), String> {
    for button in &deck.buttons {
        if let Some(cron) = button.cron.as_deref() { CronExpression::parse(cron).map_err(|e| format!("{}: {e}", button.name))?; }
    }
    save_deck(&state.paths.deck_file(), &deck)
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
    if !button.enabled { return Err("Кнопка выключена".into()); }
    let root = state.paths.root.clone();
    let button_name = button.name.clone();
    let manager = app.state::<Arc<RunManager>>().inner().clone();
    let result = tauri::async_runtime::spawn_blocking(move || manager.run(&root, &button).map_err(|e| e.to_string()))
        .await.map_err(|e| format!("Ошибка рабочего потока: {e}"))??;
    record_run(&app.state::<AppState>(), &button_name, &result);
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

const QUEUE_CAPACITY: usize = 64;
const SCHEDULER_WORKERS: usize = 4;

fn record_run(state: &AppState, name: &str, result: &RunOutput) {
    if let (Ok(started_at), Ok(mut runs)) = (chrono::DateTime::parse_from_rfc3339(&result.started_at), state.runs.lock()) {
        runs.insert(0, RunRecord { id: Uuid::new_v4(), button_id: result.button_id, button_name: name.to_owned(), started_at: started_at.with_timezone(&chrono::Utc), duration_ms: result.duration_ms, exit_code: result.exit_code, cancelled: result.cancelled, error: result.error.clone() });
        runs.truncate(500);
    }
}

fn start_scheduler(app: AppHandle, root: std::path::PathBuf) {
    let (tx, rx) = sync_channel::<Uuid>(QUEUE_CAPACITY);
    let rx = Arc::new(Mutex::new(rx));
    for _ in 0..SCHEDULER_WORKERS {
        let app = app.clone();
        let root = root.clone();
        let rx = rx.clone();
        thread::spawn(move || scheduler_worker(app, root, rx));
    }
    thread::spawn(move || scheduler_loop(app, root, tx));
}

fn scheduler_loop(app: AppHandle, root: std::path::PathBuf, tx: SyncSender<Uuid>) {
    let mut scheduler = Scheduler::default();
    loop {
        if windows_service::status().running {
            thread::sleep(Duration::from_secs(1));
            continue;
        }
        if let Ok(deck) = load_deck(&root.join("config/deck.json")) {
            let now = Local::now();
            let buttons: Vec<ScheduledButton> = deck.buttons.iter().filter_map(|b| b.cron.as_ref().map(|cron| ScheduledButton { id: b.id, cron: cron.clone(), enabled: b.enabled })).collect();
            for id in scheduler.poll(&buttons, now) {
                match tx.try_send(id) {
                    Ok(()) => { let _ = app.emit("schedule-queued", id); }
                    Err(TrySendError::Full(_)) => { let _ = app.emit("schedule-skipped", id); }
                    Err(TrySendError::Disconnected(_)) => return,
                }
            }
        }
        thread::sleep(Duration::from_secs(1));
    }
}

fn scheduler_worker(app: AppHandle, root: std::path::PathBuf, rx: Arc<Mutex<Receiver<Uuid>>>) {
    loop {
        let id = match rx.lock().ok().and_then(|receiver| receiver.recv().ok()) { Some(id) => id, None => return };
        let Ok(deck) = load_deck(&root.join("config/deck.json")) else { continue; };
        let Some(button) = deck.buttons.into_iter().find(|b| b.id == id && b.enabled) else { continue; };
        let manager = app.state::<Arc<RunManager>>().inner().clone();
        match manager.run(&root, &button) {
            Ok(result) => {
                if let Some(state) = app.try_state::<AppState>() { record_run(&state, &button.name, &result); }
                let _ = app.emit("scheduled-run-finished", result);
            }
            Err(error) => { let _ = app.emit("scheduled-run-error", format!("{}: {error}", button.name)); }
        }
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
            let root = args.windows(2).find(|pair| pair[0] == "--root").map(|pair| std::path::PathBuf::from(&pair[1]));
            let result = root.ok_or_else(|| "Не указан каталог данных приложения".to_owned()).and_then(|root| windows_service::elevated_action(install, &root));
            windows_service::report_elevated_result(&result);
            if result.is_err() { std::process::exit(1); }
            return;
        }
    }
    let exe = std::env::current_exe().expect("cannot resolve executable path");
    let paths = PortablePaths::beside(&exe).unwrap_or_else(|e| { eprintln!("{e}"); std::process::exit(2) });
    let scheduler_root = paths.root.clone();
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState { paths, runs: Mutex::new(Vec::new()) })
        .manage(Arc::new(RunManager::default()))
        .invoke_handler(tauri::generate_handler![get_deck, put_deck, get_runs, preview_cron, run_button, cancel_button, service_status, install_service, uninstall_service])
        .setup(move |app| {
            let window = app.get_webview_window("main").ok_or("main window missing")?;
            window.set_title("ScriptDeck")?;
            start_scheduler(app.handle().clone(), scheduler_root.clone());
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running ScriptDeck");
}
