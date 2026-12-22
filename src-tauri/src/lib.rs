pub mod journal;
pub mod journal_secret;
pub mod service_ops;

#[cfg(windows)]
pub mod windows_service;

#[cfg(not(windows))]
pub mod windows_service {
    pub use crate::service_ops::Status;

    pub fn status(_: &std::path::Path) -> Status {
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
///
/// Such a run has no output, but the command text is kept: the user still
/// needs to know which command did not start.
pub fn failed_record(
    button: &deck_core::ScriptButton,
    source: &str,
    error: &str,
) -> deck_history::RunRecord {
    let summary = failed_summary(button, source, error);
    let details = deck_history::RunDetails {
        command: button.command.clone(),
        executed_command: String::new(),
        working_dir: button.working_dir.clone(),
        stdout: String::new(),
        stderr: String::new(),
        output_truncated: false,
    };
    deck_history::RunRecord::with_details(summary, details)
}

fn failed_summary(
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

/// Builds the shared journal record from a finished run: the summary plus
/// the details (command, executed command, working folder, stdout/stderr).
/// The whole record is encrypted at rest with the journal key, so the
/// command and its output never touch the disk in the clear.
pub fn run_record(
    result: &deck_runner::RunOutput,
    button: &deck_core::ScriptButton,
    source: &str,
) -> deck_history::RunRecord {
    let summary = run_summary(result, &button.name, source, button.shell);
    let details = deck_history::RunDetails {
        command: button.command.clone(),
        executed_command: result.executed_command.clone(),
        working_dir: button.working_dir.clone(),
        stdout: result.stdout.clone(),
        stderr: result.stderr.clone(),
        output_truncated: result.output_truncated,
    };
    deck_history::RunRecord::with_details(summary, details)
}

fn run_summary(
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
    /// F-19: a 2 MiB log is renamed instead of growing forever, and the
    /// single old generation is replaced rather than accumulated.
    #[test]
    fn a_full_log_is_rotated_and_only_one_old_copy_is_kept() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("log/app.log");
        std::fs::create_dir_all(log.parent().unwrap()).unwrap();
        let chunk = vec![b'x'; (crate::LOG_LIMIT as usize) + 1];
        for _ in 0..3 {
            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&log)
                .unwrap();
            file.write_all(&chunk).unwrap();
            crate::append_log(&log, "after rotation").unwrap();
        }
        let rotated = log.with_extension("log.1");
        assert!(
            rotated.exists(),
            "the full file must be kept as one old copy"
        );
        let current = std::fs::metadata(&log).unwrap().len();
        assert!(current < crate::LOG_LIMIT, "rotated log is {current} bytes");
        let text = std::fs::read_to_string(&log).unwrap();
        assert!(text.contains("after rotation"));
    }

    #[test]
    fn a_failed_run_keeps_its_command_only_in_the_details() {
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
            elevated: false,
        };
        let record =
            crate::failed_record(&button, "Расписание", "Не удалось открыть рабочую папку");
        let summary = record.summary;
        assert_eq!(summary.button_id, button.id);
        assert_eq!(summary.button_name, "Ночная копия");
        assert_eq!(summary.source, "Расписание");
        assert_eq!(summary.exit_code, None);
        assert!(!summary.timed_out && !summary.cancelled);
        let error = summary.error.unwrap_or_default();
        assert!(error.contains("рабочую папку"), "{error}");
        assert!(
            !error.contains("Remove-Item"),
            "текст команды не должен попадать в текст ошибки: {error}"
        );
        // The command itself is stored, but only inside the details that the
        // journal encrypts; the failure row has no output.
        let details = record.details.expect("details are stored for failures");
        assert_eq!(details.command, "Remove-Item C:\\ -Recurse");
        assert!(details.stdout.is_empty() && details.stderr.is_empty());
    }

    /// Tauri executes a command declared as a plain `fn` on the main
    /// thread, so a blocking body (panel lock, SQLite, SCM) freezes the
    /// window. This scan fails when a new command forgets `async` or
    /// `#[tauri::command(async)]`.
    /// F-15: the second instance must be detected inside one process too,
    /// which is exactly what the named mutex does.
    #[cfg(windows)]
    #[test]
    fn a_second_instance_is_refused() {
        assert!(crate::single_instance::acquire(), "the first launch wins");
        assert!(
            !crate::single_instance::acquire(),
            "a second launch must not open a second window"
        );
    }

    #[test]
    fn every_command_runs_off_the_main_thread() {
        let source = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/main.rs"))
            .expect("main.rs must be readable");
        let lines: Vec<&str> = source.lines().collect();
        let mut handlers: Vec<String> = Vec::new();
        for (index, line) in lines.iter().enumerate() {
            let declaration = line.trim();
            if !declaration.starts_with("#[tauri::command") {
                continue;
            }
            let blocking = declaration.contains("(async)");
            let next = lines.get(index + 1).copied().unwrap_or_default();
            assert!(
                blocking || next.trim_start().starts_with("async fn"),
                "строка {}: команда выполняется на главном потоке — добавьте \
                 #[tauri::command(async)] или сделайте функцию async: {next}",
                index + 2
            );
            let name = next
                .split("fn ")
                .nth(1)
                .and_then(|rest| rest.split('(').next())
                .map(str::trim)
                .unwrap_or_default();
            assert!(
                !name.is_empty(),
                "строка {}: у команды не найдено имя: {next}",
                index + 2
            );
            handlers.push(name.to_string());
        }
        handlers.sort();
        // The list is written out on purpose: a command added to main.rs has
        // to be registered here as well, and a command removed from the file
        // must not linger in the UI's IPC layer unnoticed.
        let expected = [
            "cancel_button",
            "get_deck",
            "get_run_details",
            "get_runs",
            "install_service",
            "journal_change_password",
            "journal_lock",
            "journal_reset",
            "journal_set_password",
            "journal_status",
            "journal_unlock",
            "preview_cron",
            "put_deck",
            "run_button",
            "service_status",
            "uninstall_service",
        ];
        let found: Vec<&str> = handlers.iter().map(String::as_str).collect();
        assert_eq!(found, expected, "список команд изменился, проверьте тест");
    }
}

/// Log files are append-only and the service runs for months, so a file that
/// reaches this size is renamed to `<name>.1` (one old generation, older one
/// is replaced). Without this, `log/app.log` and `log/service.log` grow
/// forever (F-19).
pub const LOG_LIMIT: u64 = 2 * 1024 * 1024;

/// Appends one timestamped line, rotating the file first when it is full.
pub fn append_log(path: &std::path::Path, message: &str) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let full = std::fs::metadata(path).is_ok_and(|meta| meta.len() >= LOG_LIMIT);
    if full {
        let previous = path.with_extension("log.1");
        let _ = std::fs::remove_file(&previous);
        let _ = std::fs::rename(path, &previous);
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    writeln!(file, "{} {message}", chrono::Local::now().to_rfc3339())
}

/// One window per user session. Two windows over one `deck.json` make every
/// save a conflict (the revision check exists for that reason, but the
/// desktop app has no legitimate second window), so the second launch
/// focuses the first one and exits.
pub mod single_instance {
    /// Kept for the life of the process: the mutex is the instance marker.
    #[cfg(windows)]
    static INSTANCE: std::sync::OnceLock<isize> = std::sync::OnceLock::new();

    #[cfg(windows)]
    const MUTEX_NAME: &str = "Local\\ScriptDeckPanelInstance";

    /// Returns `true` when this process is the first instance. On Windows a
    /// named mutex decides it; the first window is brought to the front
    /// otherwise.
    #[cfg(windows)]
    pub fn acquire() -> bool {
        use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
        use windows_sys::Win32::System::Threading::CreateMutexW;
        let name: Vec<u16> = MUTEX_NAME.encode_utf16().chain(Some(0)).collect();
        let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
        if handle.is_null() {
            // Without a mutex the app must still start.
            return true;
        }
        let already_running = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        if already_running {
            focus_existing_window();
            return false;
        }
        // Leaked on purpose: the handle has to live as long as the process.
        let _ = INSTANCE.set(handle as isize);
        true
    }

    #[cfg(windows)]
    fn focus_existing_window() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            FindWindowW, SetForegroundWindow, ShowWindow, SW_RESTORE,
        };
        let title: Vec<u16> = "ScriptDeck".encode_utf16().chain(Some(0)).collect();
        unsafe {
            let window = FindWindowW(std::ptr::null(), title.as_ptr());
            if !window.is_null() {
                ShowWindow(window, SW_RESTORE);
                SetForegroundWindow(window);
            }
        }
    }

    /// No single-instance guard outside Windows: the panel is a Windows app.
    #[cfg(not(windows))]
    pub fn acquire() -> bool {
        true
    }
}
