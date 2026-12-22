#![cfg(windows)]
use deck_core::{ScriptButton, Shell};
use deck_runner::RunManager;
use std::{
    fs,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};
use uuid::Uuid;

fn fixture(command: &str, timeout_seconds: u32) -> (tempfile::TempDir, ScriptButton) {
    let root = tempfile::tempdir().unwrap();
    for dir in ["tmp", "config", "data", "images", "scripts", "log"] {
        fs::create_dir_all(root.path().join(dir)).unwrap();
    }
    let button = ScriptButton {
        id: Uuid::new_v4(),
        name: "Windows test".into(),
        icon: 0,
        color: 0,
        shell: Shell::Powershell,
        command: command.into(),
        working_dir: ".".into(),
        timeout_seconds,
        confirm: false,
        cron: None,
        enabled: true,
        elevated: false,
    };
    (root, button)
}

#[test]
fn executes_powershell_and_captures_cyrillic_output() {
    let (root, button) = fixture("Write-Output 'Привет ScriptDeck'", 10);
    let result = RunManager::default().run(root.path(), &button).unwrap();
    assert_eq!(result.exit_code, Some(0), "stderr: {}", result.stderr);
    assert!(
        result.stdout.contains("Привет ScriptDeck"),
        "stdout: {}",
        result.stdout
    );
    assert!(!result.timed_out && !result.cancelled);
}

#[test]
fn enforces_timeout_and_kills_process_tree() {
    let (root, button) = fixture("Start-Sleep -Seconds 8", 1);
    let started = Instant::now();
    let result = RunManager::default().run(root.path(), &button).unwrap();
    assert!(result.timed_out);
    assert!(started.elapsed() < Duration::from_secs(6));
}

#[test]
fn cancellation_is_observed_and_duplicate_run_is_rejected() {
    let (root, button) = fixture("Start-Sleep -Seconds 8", 30);
    let root_path = root.path().to_path_buf();
    let manager = Arc::new(RunManager::default());
    let worker = manager.clone();
    let id = button.id;
    let handle = thread::spawn(move || worker.run(&root_path, &button).unwrap());
    let deadline = Instant::now() + Duration::from_secs(5);
    while !manager.is_running(id) && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(10));
    }
    assert!(manager.is_running(id));
    let mut duplicate = fixture("Write-Output 'duplicate'", 5).1;
    duplicate.id = id;
    assert_eq!(
        manager
            .run(root.path(), &duplicate)
            .unwrap_err()
            .to_string(),
        "Кнопка уже выполняется"
    );
    assert!(manager.cancel(id));
    assert!(handle.join().unwrap().cancelled);
}

// R4: the direct parent exits immediately while a descendant keeps the
// output pipe open for several seconds. The run must return within the
// timeout plus the documented read grace (the pipe would otherwise wait
// for the descendant), and the Job Object must have terminated the
// descendant, so its delayed side effect never happens.
#[test]
fn descendant_holding_the_pipe_cannot_outlive_the_run() {
    let root = tempfile::tempdir().unwrap();
    for dir in ["tmp", "config", "data", "images", "scripts", "log"] {
        fs::create_dir_all(root.path().join(dir)).unwrap();
    }
    let command = "start \"\" /b cmd /c \"ping -n 5 127.0.0.1 >nul & echo leaked> leaked.txt\"";
    let button = ScriptButton {
        id: Uuid::new_v4(),
        name: "Pipe holder".into(),
        icon: 0,
        color: 0,
        shell: Shell::Cmd,
        command: command.into(),
        working_dir: ".".into(),
        timeout_seconds: 10,
        confirm: false,
        cron: None,
        enabled: true,
        elevated: false,
    };
    let started = Instant::now();
    let result = RunManager::default().run(root.path(), &button).unwrap();
    assert_eq!(result.exit_code, Some(0), "stderr: {}", result.stderr);
    assert!(!result.timed_out && !result.cancelled);
    assert!(
        started.elapsed() < Duration::from_secs(6),
        "run must finish within timeout plus read grace, took {:?}",
        started.elapsed()
    );
    // The descendant would write this file ~4s after the parent exited.
    thread::sleep(Duration::from_secs(5));
    assert!(
        !root.path().join("leaked.txt").exists(),
        "the job object must terminate descendants that outlive the parent"
    );
}

// cmd.exe receives the script path through a raw /c tail; verify the
// quoting survives a portable root whose path contains spaces.
#[test]
fn cmd_shell_runs_from_a_path_with_spaces() {
    let base = tempfile::tempdir().unwrap();
    let root = base.path().join("app with space");
    for dir in ["tmp", "config", "data", "images", "scripts", "log"] {
        fs::create_dir_all(root.join(dir)).unwrap();
    }
    let button = ScriptButton {
        id: Uuid::new_v4(),
        name: "Spaced cmd".into(),
        icon: 0,
        color: 0,
        shell: Shell::Cmd,
        command: "echo spaced-ok".into(),
        working_dir: ".".into(),
        timeout_seconds: 10,
        confirm: false,
        cron: None,
        enabled: true,
        elevated: false,
    };
    let result = RunManager::default().run(&root, &button).unwrap();
    assert_eq!(result.exit_code, Some(0), "stderr: {}", result.stderr);
    assert!(
        result.stdout.contains("spaced-ok"),
        "stdout: {}",
        result.stdout
    );
}

// F-05: `canonicalize()` returns a verbatim (`\\?\`) path. Passing it as
// the working directory made cmd.exe fall back to C:\Windows ("UNC paths
// are not supported"), so the script ran in the wrong folder.
#[test]
fn cmd_runs_in_the_configured_working_directory() {
    let (root, mut button) = fixture("echo CWD=%CD%", 10);
    button.shell = Shell::Cmd;
    let expected = deck_core::plain_path(fs::canonicalize(root.path()).unwrap());
    let result = RunManager::default().run(root.path(), &button).unwrap();
    assert_eq!(result.exit_code, Some(0), "stderr: {}", result.stderr);
    assert!(
        !result.stdout.to_lowercase().contains("unc"),
        "stdout: {}",
        result.stdout
    );
    let printed = result
        .stdout
        .lines()
        .find_map(|line| line.trim().strip_prefix("CWD="))
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    assert_eq!(
        printed,
        expected.display().to_string().to_lowercase(),
        "cmd must start in the configured folder, stdout: {}",
        result.stdout
    );
}

// F-05 acceptance for PowerShell: `Get-Location` must not show a verbatim
// path, which breaks relative paths in native tools.
#[test]
fn powershell_sees_a_plain_working_directory() {
    let (root, button) = fixture("(Get-Location).Path", 10);
    let result = RunManager::default().run(root.path(), &button).unwrap();
    assert_eq!(result.exit_code, Some(0), "stderr: {}", result.stderr);
    assert!(
        !result.stdout.contains(r"\\?\"),
        "stdout: {}",
        result.stdout
    );
}

// F-08: the process used to be started first and assigned to the Job
// Object afterwards, so a descendant spawned immediately could escape the
// job and survive the timeout. The child is now created suspended and
// resumed only after assignment.
#[test]
fn a_descendant_started_at_launch_is_still_killed_by_the_timeout() {
    let root = tempfile::tempdir().unwrap();
    for dir in ["tmp", "config", "data", "images", "scripts", "log"] {
        fs::create_dir_all(root.path().join(dir)).unwrap();
    }
    // The descendant starts at once (~3 s later it would write the file),
    // while the parent keeps running past its one-second timeout.
    let command = "start \"\" /b cmd /c \"ping -n 4 127.0.0.1 >nul & echo leaked> escaped.txt\" & ping -n 9 127.0.0.1 >nul";
    let button = ScriptButton {
        id: Uuid::new_v4(),
        name: "Immediate descendant".into(),
        icon: 0,
        color: 0,
        shell: Shell::Cmd,
        command: command.into(),
        working_dir: ".".into(),
        timeout_seconds: 1,
        confirm: false,
        cron: None,
        enabled: true,
        elevated: false,
    };
    let started = Instant::now();
    let result = RunManager::default().run(root.path(), &button).unwrap();
    assert!(result.timed_out, "the run must time out");
    assert!(
        started.elapsed() < Duration::from_secs(6),
        "took {:?}",
        started.elapsed()
    );
    thread::sleep(Duration::from_secs(4));
    assert!(
        !root.path().join("escaped.txt").exists(),
        "a descendant started at launch must die with the job"
    );
}

// F-10: `powershell -File` returns 0 even when the last native command
// failed, so a failing script used to look successful. The wrapper script
// propagates $LASTEXITCODE (N-16).
#[test]
fn a_failing_native_command_makes_the_run_fail() {
    let (root, button) = fixture("cmd /c exit 3", 10);
    let result = RunManager::default().run(root.path(), &button).unwrap();
    assert_eq!(
        result.exit_code,
        Some(3),
        "stdout: {} stderr: {}",
        result.stdout,
        result.stderr
    );
    assert!(!result.timed_out && !result.cancelled);
}

// N-16: `param()` должен стоять первым оператором `.ps1` файла — в отдельном
// user-файле, без дописанных перед ним строк обёртки.
#[test]
fn powershell_param_block_in_user_file_is_first_and_works() {
    let (root, button) = fixture(
        "param([string]$Name = 'Виктор')\nWrite-Output \"Парам:$Name\"",
        15,
    );
    let result = RunManager::default().run(root.path(), &button).unwrap();
    assert_eq!(
        result.exit_code,
        Some(0),
        "stdout: {} stderr: {}",
        result.stdout,
        result.stderr
    );
    assert!(
        result.stdout.contains("Парам:Виктор"),
        "stdout: {}",
        result.stdout
    );
}

// N-16: `exit` внутри пользовательского файла, вызванного через `&` из
// обёртки, завершает запуск с указанным кодом выхода.
#[test]
fn exit_inside_user_file_exits_with_given_code() {
    let (root, button) = fixture("Write-Output 'до выхода'\nexit 7", 15);
    let result = RunManager::default().run(root.path(), &button).unwrap();
    assert_eq!(
        result.exit_code,
        Some(7),
        "stdout: {} stderr: {}",
        result.stdout,
        result.stderr
    );
    assert!(
        result.stdout.contains("до выхода"),
        "stdout: {}",
        result.stdout
    );
}

// N-16: `$PSScriptRoot` в user-файле — каталог `tmp` рядом с приложением, а
// после завершения удаляются ОБА временных файла (wrapper и user).
#[test]
fn ps_script_root_is_tmp_and_both_temp_scripts_are_removed() {
    let (root, button) = fixture("Write-Output (Split-Path -Leaf $PSScriptRoot)", 15);
    let result = RunManager::default().run(root.path(), &button).unwrap();
    assert_eq!(result.exit_code, Some(0), "stderr: {}", result.stderr);
    assert!(
        result.stdout.lines().any(|line| line.trim() == "tmp"),
        "stdout: {}",
        result.stdout
    );
    let left_scripts: Vec<_> = fs::read_dir(root.path().join("tmp"))
        .unwrap()
        .flatten()
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "ps1"))
        .collect();
    assert!(
        left_scripts.is_empty(),
        "остались .ps1 файлы: {left_scripts:?}"
    );
}

// F-10: a long output must keep its last lines, where the outcome lives.
/// Not run in CI: an elevated run waits for the UAC prompt, which a build
/// agent cannot answer. Run it by hand on a workstation:
/// `cargo test -p deck-runner --test windows_runner -- --ignored elevated`
#[test]
#[ignore = "требует интерактивного подтверждения UAC"]
fn an_elevated_button_shows_the_uac_prompt_and_captures_output() {
    let (root, mut button) = fixture("Write-Output 'admin-run'", 60);
    button.elevated = true;
    let manager = RunManager::default();
    let output = manager
        .run(root.path(), &button)
        .expect("elevated run failed");
    assert!(output.stdout.contains("admin-run"), "{}", output.stdout);
    assert!(
        output
            .executed_command
            .starts_with("(от имени администратора)"),
        "{}",
        output.executed_command
    );
}

#[test]
fn long_output_keeps_the_last_lines() {
    let (root, button) = fixture(
        "1..40000 | ForEach-Object { \"line $_\" }; Write-Output 'THE-END'",
        60,
    );
    let result = RunManager::default().run(root.path(), &button).unwrap();
    assert_eq!(result.exit_code, Some(0), "stderr: {}", result.stderr);
    assert!(result.output_truncated, "output must be reported truncated");
    // PowerShell writes CRLF, so only the beginning of the first line is
    // stable across versions.
    assert!(result.stdout.starts_with("line 1"), "head lost");
    assert!(
        result.stdout.contains("THE-END"),
        "the tail of the output must survive"
    );
}
