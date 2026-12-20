use deck_core::{ScriptButton, Shell};
use serde::Serialize;
use std::{
    collections::HashMap,
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
    sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex},
};
#[cfg(windows)]
use std::process::{Command, Stdio};
use thiserror::Error;
use uuid::Uuid;
#[cfg(windows)]
use std::{thread, time::{Duration, Instant}};

#[cfg(windows)]
const POLL_INTERVAL: std::time::Duration = std::time::Duration::from_millis(40);

#[derive(Debug, Error)]
pub enum RunError {
    #[error("Кнопка уже выполняется")]
    AlreadyRunning,
    #[error("Не удалось подготовить сценарий: {0}")]
    Prepare(String),
    #[error("Не удалось запустить интерпретатор: {0}")]
    Spawn(String),
    #[error("Выполнение поддерживается только в Windows")]
    UnsupportedPlatform,
    #[error("Не удалось получить состояние дочернего процесса: {0}")]
    Wait(String),
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunOutput {
    pub button_id: Uuid,
    pub started_at: String,
    pub duration_ms: u64,
    pub exit_code: Option<i32>,
    pub cancelled: bool,
    pub timed_out: bool,
    pub stdout: String,
    pub stderr: String,
    pub executed_command: String,
    pub output_truncated: bool,
    pub error: Option<String>,
}

#[derive(Default)]
pub struct RunManager { active: Mutex<HashMap<Uuid, Arc<AtomicBool>>> }

impl RunManager {
    pub fn cancel(&self, id: Uuid) -> bool {
        self.active.lock().ok().and_then(|active| active.get(&id).cloned()).is_some_and(|flag| {
            flag.store(true, Ordering::SeqCst);
            true
        })
    }

    pub fn is_running(&self, id: Uuid) -> bool {
        self.active.lock().map(|active| active.contains_key(&id)).unwrap_or(false)
    }

    pub fn run(&self, root: &Path, button: &ScriptButton) -> Result<RunOutput, RunError> {
        let cancel = Arc::new(AtomicBool::new(false));
        {
            let mut active = self.active.lock().map_err(|e| RunError::Prepare(e.to_string()))?;
            if active.contains_key(&button.id) { return Err(RunError::AlreadyRunning); }
            active.insert(button.id, cancel.clone());
        }
        let result = self.run_inner(root, button, cancel);
        if let Ok(mut active) = self.active.lock() { active.remove(&button.id); }
        result
    }

    fn run_inner(&self, root: &Path, button: &ScriptButton, cancel: Arc<AtomicBool>) -> Result<RunOutput, RunError> {
        #[cfg(not(windows))]
        { let _ = (root, button, cancel); return Err(RunError::UnsupportedPlatform); }
        #[cfg(windows)]
        run_windows(root, button, cancel)
    }
}

#[cfg(windows)]
fn run_windows(root: &Path, button: &ScriptButton, cancel: Arc<AtomicBool>) -> Result<RunOutput, RunError> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;

    let root = root.canonicalize().map_err(|e| RunError::Prepare(format!("Не удалось разрешить папку приложения: {e}")))?;
    let workdir = resolve_workdir(&root, &button.working_dir)?;
    let ext = match button.shell { Shell::Powershell => "ps1", Shell::Cmd => "cmd" };
    let script = root.join("tmp").join(format!("scriptdeck-{}.{}", button.id, ext));
    write_script(&script, button).map_err(RunError::Prepare)?;

    let system_root = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let executable = match button.shell { Shell::Powershell => system_root.join(r"System32\WindowsPowerShell\v1.0\powershell.exe"), Shell::Cmd => system_root.join(r"System32\cmd.exe") };
    let executed_command = match button.shell {
        Shell::Powershell => format!("\"{}\" -NoLogo -NoProfile -NonInteractive -ExecutionPolicy Bypass -File \"{}\"", executable.display(), script.display()),
        Shell::Cmd => format!("\"{}\" /d /s /c \"\\\"{}\\\"\"", executable.display(), script.display()),
    };
    let mut command = match button.shell {
        Shell::Powershell => {
            let system = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
            let executable = system.join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
            let mut c = Command::new(executable);
            c.args(["-NoLogo", "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"]).arg(&script);
            c
        }
        Shell::Cmd => {
            let system = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
            let executable = system.join(r"System32\cmd.exe");
            let mut c = Command::new(executable);
            c.args(["/d", "/s", "/c"]).arg(format!("\"{}\"", script.display()));
            c
        }
    };
    command.current_dir(&workdir).creation_flags(CREATE_NO_WINDOW).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let started = chrono::Local::now();
    let clock = Instant::now();
    let mut child = command.spawn().map_err(|e| { let _ = fs::remove_file(&script); RunError::Spawn(e.to_string()) })?;
    let pid = child.id();
    let (stdout, out_truncated) = drain(child.stdout.take().expect("stdout was piped"));
    let (stderr, err_truncated) = drain(child.stderr.take().expect("stderr was piped"));
    let limit = Duration::from_secs(button.timeout_seconds.max(1) as u64);
    let mut timed_out = false;
    let mut cancelled = false;

    let exit = loop {
        if let Some(status) = child.try_wait().map_err(|e| RunError::Wait(e.to_string()))? { break Some(status); }
        if cancel.load(Ordering::SeqCst) { cancelled = true; terminate_tree(&mut child, pid); break child.wait().ok(); }
        if clock.elapsed() >= limit { timed_out = true; terminate_tree(&mut child, pid); break child.wait().ok(); }
        thread::sleep(POLL_INTERVAL);
    };
    let stdout = collect(stdout);
    let stderr = collect(stderr);
    let _ = fs::remove_file(&script);
    Ok(RunOutput {
        button_id: button.id, started_at: started.to_rfc3339(), duration_ms: clock.elapsed().as_millis() as u64,
        exit_code: exit.and_then(|s| s.code()), cancelled, timed_out, stdout, stderr, executed_command,
        output_truncated: out_truncated.load(Ordering::Relaxed) || err_truncated.load(Ordering::Relaxed),
        error: timed_out.then(|| format!("Превышен тайм-аут {} с", button.timeout_seconds)),
    })
}

fn resolve_workdir(root: &Path, configured: &str) -> Result<PathBuf, RunError> {
    let configured = if configured.trim().is_empty() { "." } else { configured };
    let path = Path::new(configured);
    let resolved = if path.is_absolute() { path.to_path_buf() } else { root.join(path) };
    let resolved = resolved.canonicalize().map_err(|e| RunError::Prepare(format!("Не удалось открыть рабочую папку {}: {e}", resolved.display())))?;
    if !resolved.is_dir() { return Err(RunError::Prepare(format!("Рабочая папка не является каталогом: {}", resolved.display()))); }
    Ok(resolved)
}

fn write_script(path: &Path, button: &ScriptButton) -> Result<(), String> {
    if !path.parent().is_some_and(Path::exists) { return Err("Каталог tmp приложения не создан".into()); }
    let mut file = File::create(path).map_err(|e| e.to_string())?;
    match button.shell {
        Shell::Powershell => {
            file.write_all(&[0xEF, 0xBB, 0xBF]).map_err(|e| e.to_string())?;
            file.write_all(b"$ErrorActionPreference = 'Stop'\r\n$OutputEncoding = [Console]::OutputEncoding = New-Object System.Text.UTF8Encoding $false\r\n").map_err(|e| e.to_string())?;
        }
        Shell::Cmd => { file.write_all(b"@echo off\r\nchcp 65001 >nul\r\n").map_err(|e| e.to_string())?; }
    }
    file.write_all(button.command.as_bytes()).map_err(|e| e.to_string())?;
    file.flush().map_err(|e| e.to_string())
}

#[cfg(windows)]
fn terminate_tree(child: &mut std::process::Child, pid: u32) {
    use std::os::windows::process::CommandExt;
    let system = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let taskkill = system.join(r"System32\taskkill.exe");
    let killed = Command::new(taskkill).args(["/PID", &pid.to_string(), "/T", "/F"]).creation_flags(0x08000000).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success());
    if !killed { let _ = child.kill(); }
}

#[cfg(windows)]
fn drain<R: std::io::Read + Send + 'static>(mut reader: R) -> (thread::JoinHandle<String>, Arc<std::sync::atomic::AtomicBool>) {
    let truncated = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let flag = truncated.clone();
    let handle = thread::spawn(move || {
        let mut stored = Vec::with_capacity(4096);
        let mut buf = [0u8; 4096];
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(count) => {
                    let room = 120usize.saturating_mul(1024).saturating_sub(stored.len());
                    stored.extend_from_slice(&buf[..count.min(room)]);
                    if count > room { flag.store(true, Ordering::Relaxed); }
                }
            }
        }
        String::from_utf8_lossy(&stored).into_owned()
    });
    (handle, truncated)
}

#[cfg(windows)]
fn collect(handle: thread::JoinHandle<String>) -> String { handle.join().unwrap_or_else(|_| "[ошибка чтения потока]".into()) }

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn rejects_missing_working_directory() {
        let dir = tempfile::tempdir().unwrap();
        assert!(resolve_workdir(dir.path(), "does-not-exist").is_err());
    }

    #[test]
    fn writes_powershell_with_utf8_bom() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.ps1");
        let button = ScriptButton { id: Uuid::new_v4(), name:"Тест".into(), icon:0, color:0, shell:Shell::Powershell, command:"Write-Output 'Привет'".into(), working_dir:".".into(), timeout_seconds:300, confirm:false, cron:None, enabled:true };
        write_script(&path, &button).unwrap();
        assert!(fs::read(path).unwrap().starts_with(&[0xEF,0xBB,0xBF]));
    }
}
