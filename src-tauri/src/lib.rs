pub mod service_ops;

#[cfg(windows)]
pub mod windows_service;

#[cfg(not(windows))]
pub mod windows_service {
    pub use crate::service_ops::Status;

    pub fn status() -> Status {
        Status::error("Служба поддерживается только в Windows")
    }

    pub fn request_elevation(_: &std::path::Path, _: bool) -> Result<(), String> {
        Err("Регистрация службы поддерживается только в Windows".into())
    }
}

/// Builds the shared history row from a finished run. The command text
/// and stdout/stderr are never copied into the summary: history is
/// encrypted at rest and must not contain them (AGENTS.md, plan R9).
pub fn run_summary(
    result: &deck_runner::RunOutput,
    button_name: &str,
    source: &str,
    shell: deck_core::Shell,
) -> deck_history::RunSummary {
    let started_at = chrono::DateTime::parse_from_rfc3339(&result.started_at)
        .map(|dt| dt.with_timezone(&chrono::Utc))
        .unwrap_or_else(|_| chrono::Utc::now());
    deck_history::RunSummary {
        id: result.run_id,
        button_id: result.button_id,
        button_name: button_name.to_string(),
        shell: match shell {
            deck_core::Shell::Powershell => "PowerShell".to_string(),
            deck_core::Shell::Cmd => "cmd".to_string(),
        },
        source: source.to_string(),
        started_at,
        duration_ms: result.duration_ms,
        exit_code: result.exit_code,
        cancelled: result.cancelled,
        timed_out: result.timed_out,
        error: result.error.clone(),
    }
}

#[cfg(test)]
mod tests {
    /// Tauri executes a command declared as a plain `fn` on the main
    /// thread, so a blocking body (panel lock, SQLite, SCM) freezes the
    /// window. This scan fails when a new command forgets `async` or
    /// `#[tauri::command(async)]`.
    #[test]
    fn every_command_runs_off_the_main_thread() {
        let source =
            std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/main.rs"))
                .expect("main.rs must be readable");
        let lines: Vec<&str> = source.lines().collect();
        let mut commands = 0;
        for (index, line) in lines.iter().enumerate() {
            let declaration = line.trim();
            if !declaration.starts_with("#[tauri::command") {
                continue;
            }
            commands += 1;
            let blocking = declaration.contains("(async)");
            let next = lines.get(index + 1).copied().unwrap_or_default();
            assert!(
                blocking || next.trim_start().starts_with("async fn"),
                "строка {}: команда выполняется на главном потоке — добавьте \
                 #[tauri::command(async)] или сделайте функцию async: {next}",
                index + 2
            );
        }
        assert_eq!(commands, 9, "список команд изменился, проверьте тест");
    }
}
