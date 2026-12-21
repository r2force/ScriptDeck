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

/// Builds the journal row for a run that never produced a result: a busy
/// button, a missing working folder or a failed spawn. Without it those
/// outcomes existed only in the text log and a scheduled task that never
/// started left no trace in the journal.
pub fn failed_summary(
    button: &deck_core::ScriptButton,
    source: &str,
    error: &str,
) -> deck_history::RunSummary {
    deck_history::RunSummary {
        id: uuid::Uuid::new_v4(),
        button_id: button.id,
        button_name: button.name.clone(),
        shell: shell_label(button.shell),
        source: source.to_string(),
        started_at: chrono::Utc::now(),
        duration_ms: 0,
        exit_code: None,
        cancelled: false,
        timed_out: false,
        // The error text names the problem (busy, missing folder), never
        // the command or its output.
        error: Some(error.to_string()),
    }
}

fn shell_label(shell: deck_core::Shell) -> String {
    match shell {
        deck_core::Shell::Powershell => "PowerShell".to_string(),
        deck_core::Shell::Cmd => "cmd".to_string(),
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
        shell: shell_label(shell),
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
    #[test]
    fn a_failed_run_gets_a_journal_row_without_the_command() {
        let button = deck_core::ScriptButton {
            id: uuid::Uuid::new_v4(),
            name: "Ночная копия".into(),
            icon: 0,
            color: 0,
            shell: deck_core::Shell::Powershell,
            command: "Remove-Item C:\\ -Recurse".into(),
            working_dir: "missing".into(),
            timeout_seconds: 30,
            confirm: false,
            cron: None,
            enabled: true,
        };
        let summary =
            crate::failed_summary(&button, "Расписание", "Не удалось открыть рабочую папку");
        assert_eq!(summary.button_id, button.id);
        assert_eq!(summary.button_name, "Ночная копия");
        assert_eq!(summary.source, "Расписание");
        assert_eq!(summary.exit_code, None);
        assert!(!summary.timed_out && !summary.cancelled);
        let error = summary.error.unwrap_or_default();
        assert!(error.contains("рабочую папку"), "{error}");
        assert!(
            !error.contains("Remove-Item"),
            "текст команды не должен попадать в журнал: {error}"
        );
    }

    /// Tauri executes a command declared as a plain `fn` on the main
    /// thread, so a blocking body (panel lock, SQLite, SCM) freezes the
    /// window. This scan fails when a new command forgets `async` or
    /// `#[tauri::command(async)]`.
    #[test]
    fn every_command_runs_off_the_main_thread() {
        let source = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/main.rs"))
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
