#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use deck_core::{load_deck, save_deck, Deck, PortablePaths, RunRecord};
use std::sync::Mutex;
use tauri::Manager;

struct AppState { paths: PortablePaths, runs: Mutex<Vec<RunRecord>> }

#[tauri::command]
fn get_deck(state: tauri::State<'_, AppState>) -> Result<Deck, String> { load_deck(&state.paths.deck_file()) }
#[tauri::command]
fn put_deck(state: tauri::State<'_, AppState>, deck: Deck) -> Result<(), String> { save_deck(&state.paths.deck_file(), &deck) }
#[tauri::command]
fn get_runs(state: tauri::State<'_, AppState>) -> Vec<RunRecord> { state.runs.lock().map(|r| r.clone()).unwrap_or_default() }

fn main() {
    let exe = std::env::current_exe().expect("cannot resolve executable path");
    let paths = PortablePaths::beside(&exe).unwrap_or_else(|e| { eprintln!("{e}"); std::process::exit(2) });
    tauri::Builder::default()
        .manage(AppState { paths, runs: Mutex::new(Vec::new()) })
        .invoke_handler(tauri::generate_handler![get_deck, put_deck, get_runs])
        .setup(|app| {
            let window = app.get_webview_window("main").ok_or("main window missing")?;
            window.set_title("ScriptDeck")?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running ScriptDeck");
}
