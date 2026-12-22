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
        let dir = tempfile::tempdir().unwrap();
        let root_a = dir.path().join("PortableA");
        let tmp_a = root_a.join("tmp");
        let root_b = dir.path().join("PortableB");
        let tmp_b = root_b.join("tmp");
        assert!(
            crate::single_instance::acquire(&root_a, &tmp_a),
            "the first launch for A wins"
        );
        assert!(tmp_a.join("instance.pid").exists());
        assert!(
            crate::single_instance::acquire(&root_b, &tmp_b),
            "N-18: portable-копия из другой папки открывается независимо"
        );
        assert!(
            !crate::single_instance::acquire(&root_a, &tmp_a),
            "a second launch over the same folder must not open a second window"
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
    use std::path::{Path, PathBuf};

    /// Kept for the life of the process: the mutex is the instance marker.
    #[cfg(windows)]
    static INSTANCE: std::sync::OnceLock<isize> = std::sync::OnceLock::new();

    /// N-18: один мьютекс на папку приложения, а не один на всю сессию:
    /// portable-копии из разных каталогов работают независимо, две копии из
    /// одного каталога — нет (регистр пути на Windows не значим).
    pub fn mutex_name_for_root(root: &Path) -> String {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        root.to_string_lossy().to_lowercase().hash(&mut hasher);
        format!("Local\\ScriptDeckPanel-{:016x}", hasher.finish())
    }

    pub fn pid_file_path(temp: &Path) -> PathBuf {
        temp.join("instance.pid")
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    fn read_owner_pid(temp: &Path) -> Option<u32> {
        let text = std::fs::read_to_string(pid_file_path(temp)).ok()?;
        text.trim().parse::<u32>().ok().filter(|pid| *pid != 0)
    }

    /// Returns `true` when this process is the first instance for `root`.
    /// On Windows a per-folder named mutex decides it, `instance.pid` in
    /// `temp` records the owner's PID; on a duplicate launch only a window
    /// belonging to that PID is brought to the front.
    #[cfg(windows)]
    pub fn acquire(root: &Path, temp: &Path) -> bool {
        use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
        use windows_sys::Win32::System::Threading::CreateMutexW;
        let name: Vec<u16> = mutex_name_for_root(root)
            .encode_utf16()
            .chain(Some(0))
            .collect();
        let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
        if handle.is_null() {
            // Without a mutex the app must still start.
            return true;
        }
        let already_running = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        if already_running {
            focus_existing_window(temp);
            return false;
        }
        // Leaked on purpose: the handle has to live as long as the process.
        let _ = INSTANCE.set(handle as isize);
        let _ = std::fs::create_dir_all(temp);
        let _ = std::fs::write(
            pid_file_path(temp),
            std::process::id().to_string().into_bytes(),
        );
        true
    }

    #[cfg(windows)]
    fn focus_existing_window(temp: &Path) {
        if let Some(pid) = read_owner_pid(temp) {
            focus_window_of_process(pid);
        }
    }

    /// Finds a visible top-level window of process `pid` (by PID, never by
    /// window title — «ScriptDeck» can be an Explorer folder window).
    #[cfg(windows)]
    fn focus_window_of_process(pid: u32) {
        use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM};
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            EnumWindows, GetWindowThreadProcessId, IsWindowVisible, SetForegroundWindow,
            ShowWindow, SW_RESTORE,
        };

        struct Search {
            pid: u32,
            found: HWND,
        }

        unsafe extern "system" fn callback(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let search = &mut *(lparam as *mut Search);
            let mut window_pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, &mut window_pid);
            if window_pid == search.pid && IsWindowVisible(hwnd) != 0 {
                search.found = hwnd;
                return 0; // Окно найдено — останавливаем перебор.
            }
            1
        }

        let mut search = Search {
            pid,
            found: std::ptr::null_mut(),
        };
        unsafe {
            EnumWindows(Some(callback), (&mut search as *mut Search) as isize);
            if !search.found.is_null() {
                ShowWindow(search.found, SW_RESTORE);
                SetForegroundWindow(search.found);
            }
        }
    }

    /// No single-instance guard outside Windows: the panel is a Windows app.
    #[cfg(not(windows))]
    pub fn acquire(_root: &Path, _temp: &Path) -> bool {
        true
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn mutex_is_per_root_case_insensitive_and_not_a_plain_title() {
            let a = mutex_name_for_root(Path::new(r"C:\Apps\DeckA"));
            let a_upper = mutex_name_for_root(Path::new(r"c:\APPS\DECKA"));
            let b = mutex_name_for_root(Path::new(r"C:\Apps\DeckB"));
            assert_eq!(a, a_upper, "регистр пути на Windows не должен влиять");
            assert_ne!(a, b, "разные portable-папки — разные мьютексы");
            assert!(a.starts_with("Local\\ScriptDeckPanel-"), "{a}");
            let hex = a.trim_start_matches("Local\\ScriptDeckPanel-");
            assert_eq!(hex.len(), 16);
            assert!(hex.chars().all(|c| c.is_ascii_hexdigit()));
        }

        #[test]
        fn pid_file_lives_in_tmp_and_roundtrips() {
            let dir = tempfile::tempdir().unwrap();
            let tmp = dir.path().join("tmp");
            std::fs::create_dir_all(&tmp).unwrap();
            let path = pid_file_path(&tmp);
            assert_eq!(path, tmp.join("instance.pid"));
            std::fs::write(&path, b"12345").unwrap();
            assert_eq!(read_owner_pid(&tmp), Some(12345));
            std::fs::write(&path, b"not-a-pid").unwrap();
            assert_eq!(read_owner_pid(&tmp), None);
            assert_eq!(read_owner_pid(&dir.path().join("missing")), None);
        }

        #[test]
        fn main_computes_paths_before_single_instance_and_no_find_window_by_title() {
            let main_src = include_str!("main.rs");
            let main_code = main_src
                .lines()
                .filter(|line| !line.trim_start().starts_with("//"))
                .collect::<Vec<_>>()
                .join("\n");
            assert!(
                !main_code.contains(concat!("Find", "WindowW")),
                "окно не ищется по заголовку FindWindowW"
            );
            let beside_pos = main_src.find("PortablePaths::beside(&exe)").unwrap();
            let acquire_pos = main_src.find("single_instance::acquire(").unwrap();
            assert!(
                beside_pos < acquire_pos,
                "PortablePaths должны вычисляться ДО single_instance::acquire"
            );
            assert!(main_src.contains("single_instance::acquire(&paths.root, &paths.temp)"));
        }
    }
}
