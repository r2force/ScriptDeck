//! Process execution for saved buttons.
//!
//! Each run gets a unique run id, so the temporary script name is unique
//! across processes and manual + scheduled runs of one button cannot
//! clobber each other's files. A cross-process file lock enforces one
//! active run per button. A Windows Job Object owns the process tree:
//! the tree is terminated on timeout/cancel and does not outlive the
//! run, so a descendant holding the output pipe cannot push the run
//! past its deadline. Output reading is additionally bounded by a
//! documented grace period.

use deck_core::{plain_path, ScriptButton, Shell};
use serde::Serialize;
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
#[cfg(windows)]
use std::io::Read;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use thiserror::Error;
use uuid::Uuid;

#[cfg(windows)]
use std::os::windows::io::AsRawHandle;
#[cfg(windows)]
use std::process::{Child, Command, ExitStatus, Stdio};
#[cfg(windows)]
use std::thread::{self, JoinHandle};
#[cfg(windows)]
use std::time::{Duration, Instant};

#[cfg(windows)]
const POLL_INTERVAL: Duration = Duration::from_millis(40);
/// Documented spare: after the process tree is supposed to be gone,
/// readers get this long to finish before the run returns with whatever
/// was read. Worst case a run takes `timeout + PIPE_GRACE`.
#[cfg(windows)]
const PIPE_GRACE: Duration = Duration::from_secs(2);
/// After a kill request, how long the direct child gets to exit.
#[cfg(windows)]
const TERMINATE_GRACE: Duration = Duration::from_secs(5);
/// Output keeps both ends: the first lines say what started, the last
/// ones hold the outcome of a long build. The middle is dropped with a
/// note instead of silently losing the tail.
#[cfg(windows)]
const OUTPUT_HEAD: usize = 16 * 1024;
#[cfg(windows)]
const OUTPUT_TAIL: usize = 104 * 1024;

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
    pub run_id: Uuid,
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

#[derive(Clone)]
struct ActiveRun {
    cancel: Arc<AtomicBool>,
}

#[derive(Default)]
pub struct RunManager {
    active: Mutex<HashMap<Uuid, ActiveRun>>,
}

/// Снимает запись «выполняется» при выходе из `run_with_cancel` — включая
/// раскрутку стека при панике, где обычный `active.remove` после `run_inner`
/// не выполнялся бы, и кнопка оставалась бы занятой навсегда.
struct ActiveGuard<'a>(&'a RunManager, Uuid);

impl Drop for ActiveGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut active) = self.0.active.lock() {
            active.remove(&self.1);
        }
    }
}

impl RunManager {
    pub fn cancel(&self, id: Uuid) -> bool {
        self.active
            .lock()
            .ok()
            .and_then(|active| active.get(&id).cloned())
            .is_some_and(|run| {
                run.cancel.store(true, Ordering::SeqCst);
                true
            })
    }

    pub fn is_running(&self, id: Uuid) -> bool {
        self.active
            .lock()
            .is_ok_and(|active| active.contains_key(&id))
    }

    pub fn run(&self, root: &Path, button: &ScriptButton) -> Result<RunOutput, RunError> {
        self.run_with_cancel(root, button, Arc::new(AtomicBool::new(false)))
    }

    /// Same as [`RunManager::run`] with a cancellation flag owned by the
    /// caller. The service dispatcher passes its own flag, so a STOP also
    /// reaches a run that is still starting up (the per-run flag could
    /// only be cancelled after the run was registered).
    pub fn run_with_cancel(
        &self,
        root: &Path,
        button: &ScriptButton,
        cancel: Arc<AtomicBool>,
    ) -> Result<RunOutput, RunError> {
        let run_id = Uuid::new_v4();
        {
            let mut active = self
                .active
                .lock()
                .map_err(|e| RunError::Prepare(e.to_string()))?;
            if active.contains_key(&button.id) {
                return Err(RunError::AlreadyRunning);
            }
            active.insert(
                button.id,
                ActiveRun {
                    cancel: cancel.clone(),
                },
            );
        }
        let _guard = ActiveGuard(self, button.id);
        self.run_inner(root, button, cancel, run_id)
    }

    fn run_inner(
        &self,
        root: &Path,
        button: &ScriptButton,
        cancel: Arc<AtomicBool>,
        run_id: Uuid,
    ) -> Result<RunOutput, RunError> {
        #[cfg(not(windows))]
        {
            let _ = (root, button, cancel, run_id);
            Err(RunError::UnsupportedPlatform)
        }
        #[cfg(windows)]
        {
            run_windows(root, button, cancel, run_id)
        }
    }
}

#[cfg(windows)]
fn run_windows(
    root: &Path,
    button: &ScriptButton,
    cancel: Arc<AtomicBool>,
    run_id: Uuid,
) -> Result<RunOutput, RunError> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;
    // The process is created suspended and only resumed after it is in the
    // job, so a child it spawns immediately is inside the job as well.
    const CREATE_SUSPENDED: u32 = 0x0000_0004;

    // The shell must not receive a verbatim (`\\?\`) path: `cmd.exe`
    // refuses it as a working directory and PowerShell shows it in
    // `Get-Location`, which breaks relative paths in some tools.
    let root =
        plain_path(root.canonicalize().map_err(|e| {
            RunError::Prepare(format!("Не удалось разрешить папку приложения: {e}"))
        })?);
    let workdir = resolve_workdir(&root, &button.working_dir)?;
    let ext = match button.shell {
        Shell::Powershell => "ps1",
        Shell::Cmd => "cmd",
    };
    // Unique per run: two processes (UI and service) or two rapid runs
    // never share a script file, and a crash cannot block a retry.
    let script = root
        .join("tmp")
        .join(format!("scriptdeck-{run_id}-{}.{ext}", button.id));
    // File operations keep the verbatim (\\?\) form that canonicalize
    // returns, but cmd.exe cannot parse it in a command line, so the
    // invocation and the recorded command use the plain path.
    let script_arg = {
        let shown = script.display().to_string();
        shown
            .strip_prefix(r"\\?\")
            .map(str::to_owned)
            .unwrap_or(shown)
    };
    let script_files = write_script(&script, button)?;
    let _script_guard = ScriptGuard(script_files);

    // Cross-process coordination by root + button UUID: manual and
    // scheduled runs of one button are exclusive, whoever gets the
    // lock runs; the loser reports the same busy error as an
    // in-process duplicate.
    let _run_lock = RunLock::acquire(&root.join("tmp"), button.id)?;

    let system_root = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let executable = match button.shell {
        Shell::Powershell => system_root.join(r"System32\WindowsPowerShell\v1.0\powershell.exe"),
        Shell::Cmd => system_root.join(r"System32\cmd.exe"),
    };
    let executed_command = match button.shell {
        Shell::Powershell => format!(
            "\"{}\" -NoLogo -NoProfile -NonInteractive -ExecutionPolicy Bypass -File \"{}\"",
            executable.display(),
            script_arg
        ),
        Shell::Cmd => format!(
            "\"{}\" /d /s /c \"\"{}\"\"",
            executable.display(),
            script_arg
        ),
    };
    if button.elevated {
        // UAC runs happen outside the job object and outside the pipes: the
        // elevated process cannot inherit a handle the unelevated caller
        // created, so its output is redirected into files.
        return run_elevated(&root, button, &executed_command, &workdir, cancel, run_id);
    }
    let mut command = match button.shell {
        Shell::Powershell => {
            let mut c = Command::new(&executable);
            c.args([
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
            ])
            .arg(&script_arg);
            c
        }
        Shell::Cmd => {
            let mut c = Command::new(&executable);
            c.args(["/d", "/s"]);
            // cmd.exe wants the script path wrapped in its own quote
            // pair (""path""); standard argument quoting would escape
            // the quotes to \" and cmd would fail to resolve the file.
            c.raw_arg(format!("/c \"\"{script_arg}\"\""));
            c
        }
    };
    command
        .current_dir(&workdir)
        .creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let started = chrono::Local::now();
    let clock = Instant::now();
    let mut child = command
        .spawn()
        .map_err(|e| RunError::Spawn(e.to_string()))?;
    let pid = child.id();

    // Assignment happens before the process executes a single
    // instruction, so a descendant spawned at startup cannot escape the
    // job. Resuming is mandatory on both paths: a process that is never
    // resumed would hang the run.
    // The job owns the tree: kill-on-close ends every descendant when
    // the run ends, and terminate kills the whole tree on timeout or
    // cancel. If assignment is refused (restricted environments), the
    // run still works; taskkill and the bounded read below take over.
    let job = JobObject::assign_handle(child.as_raw_handle() as _);
    resume_process(child.as_raw_handle() as _);
    let mut stdout = Reader::spawn(child.stdout.take().expect("stdout was piped"));
    let mut stderr = Reader::spawn(child.stderr.take().expect("stderr was piped"));
    let limit = Duration::from_secs(button.timeout_seconds.max(1) as u64);
    let mut timed_out = false;
    let mut cancelled = false;

    let exit: Result<Option<ExitStatus>, RunError> = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(Some(status)),
            Ok(None) => {}
            Err(e) => break Err(RunError::Wait(e.to_string())),
        }
        if cancel.load(Ordering::SeqCst) {
            cancelled = true;
            terminate_tree(&mut child, pid, &job);
            break wait_bounded(&mut child);
        }
        if clock.elapsed() >= limit {
            timed_out = true;
            terminate_tree(&mut child, pid, &job);
            break wait_bounded(&mut child);
        }
        thread::sleep(POLL_INTERVAL);
    };
    // Closing the job terminates whatever is left of the tree, which
    // closes the output pipes and lets the readers below finish
    // instead of waiting for a descendant that outlived its parent.
    drop(job);
    let exit = exit?;
    stdout.await_grace(PIPE_GRACE);
    stderr.await_grace(PIPE_GRACE);
    let (stdout_text, out_truncated) = stdout.finish();
    let (stderr_text, err_truncated) = stderr.finish();
    Ok(RunOutput {
        run_id,
        button_id: button.id,
        started_at: started.to_rfc3339(),
        duration_ms: clock.elapsed().as_millis() as u64,
        exit_code: exit.and_then(|s| s.code()),
        cancelled,
        timed_out,
        stdout: stdout_text,
        stderr: stderr_text,
        executed_command,
        output_truncated: out_truncated || err_truncated,
        error: timed_out.then(|| format!("Превышен тайм-аут {} с", button.timeout_seconds)),
    })
}

/// Parameter string for `cmd.exe` that runs an already quoted interpreter
/// command with its output redirected into `stdout`/`stderr` files. Elevated
/// runs cannot use pipes (the elevated process cannot inherit them), so the
/// redirection is the only way to see the output.
///
/// `cmd /s /c` strips the first and the last quote of the string, which is why
/// the whole command is wrapped in one more pair.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn elevation_parameters(command: &str, stdout: &Path, stderr: &Path) -> String {
    format!(
        "/d /s /c \"{command} >\"{}\" 2>\"{}\"\"",
        stdout.display(),
        stderr.display()
    )
}

/// Runs the prepared script through the UAC prompt: Windows asks the user to
/// confirm (or to type administrator credentials when the account is not an
/// administrator) and the script runs with the administrator token.
///
/// Differences from a normal run, by necessity:
/// * the process is not in a job object and is not suspended, so descendants
///   are not killed with the parent; a timeout or cancel terminates only the
///   process the shell started;
/// * output is collected from files after the process exits;
/// * cancellation while the UAC prompt is open is not possible — the prompt
///   belongs to Windows.
#[cfg(windows)]
fn run_elevated(
    root: &Path,
    button: &ScriptButton,
    executed_command: &str,
    workdir: &Path,
    cancel: Arc<AtomicBool>,
    run_id: Uuid,
) -> Result<RunOutput, RunError> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, TerminateProcess, WaitForSingleObject, INFINITE,
    };
    use windows_sys::Win32::UI::Shell::{
        ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

    /// The user pressed "No" in the UAC dialog.
    const ERROR_CANCELLED: i32 = 1223;
    const WAIT_OBJECT_0: u32 = 0;
    const WAIT_TIMEOUT: u32 = 258;

    let base = root
        .join("tmp")
        .join(format!("scriptdeck-{run_id}-{}", button.id));
    let out_path = base.with_extension("out");
    let err_path = base.with_extension("err");
    // Leftovers of a failed launch must not stay behind: the guard removes
    // them on every exit path of this function.
    struct Outputs(PathBuf, PathBuf);
    impl Drop for Outputs {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
            let _ = std::fs::remove_file(&self.1);
        }
    }
    let _outputs = Outputs(out_path.clone(), err_path.clone());

    let system_root = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let cmd = system_root.join(r"System32\cmd.exe");
    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain(Some(0)).collect() };
    let verb = wide("runas");
    let file = wide(&cmd.display().to_string());
    let parameters = wide(&elevation_parameters(
        executed_command,
        &out_path,
        &err_path,
    ));
    let directory = wide(&workdir.display().to_string());

    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC;
    info.lpVerb = verb.as_ptr();
    info.lpFile = file.as_ptr();
    info.lpParameters = parameters.as_ptr();
    info.lpDirectory = directory.as_ptr();
    info.nShow = SW_HIDE;

    let started = chrono::Local::now();
    let clock = Instant::now();
    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        let error = std::io::Error::last_os_error();
        return Err(if error.raw_os_error() == Some(ERROR_CANCELLED) {
            RunError::Prepare("Запуск отменён в запросе прав администратора (UAC)".into())
        } else {
            RunError::Spawn(format!(
                "Не удалось запустить от имени администратора: {error}"
            ))
        });
    }
    let process = info.hProcess;
    if process.is_null() {
        return Err(RunError::Spawn(
            "Windows не вернул процесс запущенной команды".into(),
        ));
    }

    let limit = Duration::from_secs(button.timeout_seconds.max(1) as u64);
    let mut cancelled = false;
    let mut timed_out = false;
    let mut wait_failed: Option<String> = None;
    loop {
        let waited = unsafe { WaitForSingleObject(process, 200) };
        if waited == WAIT_OBJECT_0 {
            break;
        }
        if waited != WAIT_TIMEOUT {
            wait_failed = Some(format!("WaitForSingleObject вернул {waited:#x}"));
            break;
        }
        if cancel.load(Ordering::SeqCst) {
            cancelled = true;
            unsafe { TerminateProcess(process, 1) };
            unsafe { WaitForSingleObject(process, INFINITE) };
            break;
        }
        if clock.elapsed() >= limit {
            timed_out = true;
            unsafe { TerminateProcess(process, 1) };
            unsafe { WaitForSingleObject(process, INFINITE) };
            break;
        }
    }
    let mut code: u32 = 0;
    let got_code = unsafe { GetExitCodeProcess(process, &mut code) } != 0;
    unsafe { CloseHandle(process) };

    let (stdout_text, out_truncated) = read_capped(&out_path);
    let (stderr_text, err_truncated) = read_capped(&err_path);
    Ok(RunOutput {
        run_id,
        button_id: button.id,
        started_at: started.to_rfc3339(),
        duration_ms: clock.elapsed().as_millis() as u64,
        exit_code: got_code.then_some(code as i32),
        cancelled,
        timed_out,
        stdout: stdout_text,
        stderr: stderr_text,
        executed_command: format!("(от имени администратора) {executed_command}"),
        output_truncated: out_truncated || err_truncated,
        error: wait_failed.or_else(|| {
            timed_out.then(|| format!("Превышен тайм-аут {} с", button.timeout_seconds))
        }),
    })
}

/// Reads a redirected output file through the same head/tail capture the pipes
/// use, so an elevated run truncates long output exactly like a normal one.
#[cfg(windows)]
fn read_capped(path: &Path) -> (String, bool) {
    let Ok(file) = std::fs::File::open(path) else {
        return (String::new(), false);
    };
    let mut capture = Capture::default();
    let mut reader = std::io::BufReader::new(file);
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        match reader.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(read) => capture.push(&buffer[..read]),
        }
    }
    capture.text()
}

// Used by the Windows-only process code below; other platforms still have to
// pass `cargo clippy --all-targets -D warnings` (F-17).
#[cfg_attr(not(windows), allow(dead_code))]
fn resolve_workdir(root: &Path, configured: &str) -> Result<PathBuf, RunError> {
    let configured = if configured.trim().is_empty() {
        "."
    } else {
        configured
    };
    let path = Path::new(configured);
    let resolved = if path.is_absolute() {
        path.to_path_buf()
    } else {
        root.join(path)
    };
    let resolved = resolved.canonicalize().map_err(|e| {
        RunError::Prepare(format!(
            "Не удалось открыть рабочую папку {}: {e}",
            resolved.display()
        ))
    })?;
    if !resolved.is_dir() {
        return Err(RunError::Prepare(format!(
            "Рабочая папка не является каталогом: {}",
            resolved.display()
        )));
    }
    // `canonicalize()` yields a verbatim path on Windows; the process is
    // started with this directory, so it has to be the plain form.
    Ok(plain_path(resolved))
}

/// Creates the script file exclusively: the caller's unique run id makes
/// collisions impossible, and create_new turns any unexpected leftover
/// into a clean preparation error instead of silently overwriting a
/// file another run may still be reading.
///
/// For PowerShell `path` is the wrapper (`scriptdeck-...ps1`), and next to it
/// a `-user.ps1` file is written containing ONLY the user's command (N-16).
/// Because user code is a separate `.ps1` script, `param(...)` stays the first
/// statement of its file, `$PSScriptRoot` inside it points at the folder of
/// the script, and `exit` ends the run with its own code. Returns all created
/// files so the cleanup guard can delete every one of them.
#[cfg_attr(not(windows), allow(dead_code))]
fn write_script(path: &Path, button: &ScriptButton) -> Result<Vec<PathBuf>, RunError> {
    if !path.parent().is_some_and(Path::exists) {
        return Err(RunError::Prepare("Каталог tmp приложения не создан".into()));
    }
    match button.shell {
        Shell::Cmd => {
            let command = button.command.replace("\r\n", "\n").replace('\n', "\r\n");
            write_new_file(path, |file| {
                file.write_all(b"@echo off\r\nchcp 65001 >nul\r\n")?;
                file.write_all(command.as_bytes())
            })?;
            Ok(vec![path.to_path_buf()])
        }
        Shell::Powershell => {
            let user_path = user_script_path(path);
            let user_name = user_path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .ok_or_else(|| RunError::Prepare("Некорректное имя файла сценария".into()))?;
            // UTF-8 с BOM: без BOM Windows PowerShell 5.1 читает кириллицу как ANSI.
            // Только текст пользователя — `param()` обязан стоять первым.
            let command = button.command.clone();
            write_new_file(&user_path, |file| {
                file.write_all(&[0xEF, 0xBB, 0xBF])?;
                file.write_all(command.as_bytes())?;
                if !command.ends_with('\n') {
                    file.write_all(b"\r\n")?;
                }
                Ok(())
            })?;

            // Обёртка не касается текста пользователя: ставит Stop для ошибок,
            // UTF-8 вывод без BOM, вызывает пользовательский файл через `&` из
            // $PSScriptRoot и передаёт наружу код завершения ($LASTEXITCODE).
            let wrapper_body = format!(
                "$ErrorActionPreference = 'Stop'\r\n\
                 [Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)\r\n\
                 & (Join-Path $PSScriptRoot '{user_name}')\r\n\
                 if ($LASTEXITCODE -is [int]) {{ exit $LASTEXITCODE }}\r\n"
            );
            if let Err(error) = write_new_file(path, |file| {
                file.write_all(&[0xEF, 0xBB, 0xBF])?;
                file.write_all(wrapper_body.as_bytes())
            }) {
                // Убираем только только что созданный нами user-файл; чужой
                // wrapper, из-за которого упал `create_new`, не трогаем.
                let _ = fs::remove_file(&user_path);
                return Err(error);
            }
            Ok(vec![path.to_path_buf(), user_path])
        }
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
fn user_script_path(wrapper: &Path) -> PathBuf {
    let name = wrapper
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let stem = name.strip_suffix(".ps1").unwrap_or(&name);
    wrapper.with_file_name(format!("{stem}-user.ps1"))
}

/// Creates a brand-new file (`create_new`) and writes into it via `write`.
/// A file that already existed is never opened or deleted. A partial file
/// created by this call is removed on a write/flush error.
#[cfg_attr(not(windows), allow(dead_code))]
fn write_new_file(
    path: &Path,
    write: impl FnOnce(&mut fs::File) -> io::Result<()>,
) -> Result<(), RunError> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| RunError::Prepare(format!("Не удалось создать файл сценария: {e}")))?;
    if let Err(error) = write(&mut file).and_then(|_| file.flush()) {
        drop(file);
        let _ = fs::remove_file(path);
        return Err(RunError::Prepare(error.to_string()));
    }
    Ok(())
}

/// Removes every temporary script of a run (wrapper and user script for
/// PowerShell, the single `.cmd` file for cmd) on every exit path.
#[cfg(windows)]
struct ScriptGuard(Vec<PathBuf>);

#[cfg(windows)]
impl Drop for ScriptGuard {
    fn drop(&mut self) {
        for path in self.0.iter().rev() {
            let _ = fs::remove_file(path);
        }
    }
}

/// Cross-process exclusion per button, held for the whole run. The lock
/// is an OS file lock: it is released automatically when the holding
/// process dies, so a crash never leaves the button permanently busy,
/// and the lock file itself is kept (unlinking it would race with a
/// waiter that already opened the same file).
#[cfg(windows)]
struct RunLock {
    _file: fs::File,
}

#[cfg(windows)]
impl RunLock {
    fn acquire(tmp: &Path, button_id: Uuid) -> Result<RunLock, RunError> {
        let path = tmp.join(format!(".scriptdeck-run-{button_id}.lock"));
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&path)
            .map_err(|e| {
                RunError::Prepare(format!("Не удалось открыть блокировку запуска: {e}"))
            })?;
        match lock_exclusive(&file) {
            Ok(true) => Ok(RunLock { _file: file }),
            Ok(false) => Err(RunError::AlreadyRunning),
            Err(e) => Err(RunError::Prepare(format!(
                "Не удалось заблокировать запуск: {e}"
            ))),
        }
    }
}

/// Non-blocking exclusive lock via LockFileEx; the lock vanishes with
/// the handle, including when the process crashes.
#[cfg(windows)]
fn lock_exclusive(file: &fs::File) -> Result<bool, String> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        LockFileEx, LOCKFILE_EXCLUSIVE_LOCK, LOCKFILE_FAIL_IMMEDIATELY,
    };
    use windows_sys::Win32::System::IO::OVERLAPPED;
    let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
    let ok = unsafe {
        LockFileEx(
            file.as_raw_handle() as _,
            LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY,
            0,
            1,
            0,
            &mut overlapped,
        )
    };
    if ok != 0 {
        return Ok(true);
    }
    let error = io::Error::last_os_error();
    if error.raw_os_error() == Some(33) {
        // ERROR_LOCK_VIOLATION: another process holds the lock.
        return Ok(false);
    }
    Err(error.to_string())
}

/// Resumes a process created with CREATE_SUSPENDED. `NtResumeProcess`
/// resumes every thread of the process, which is what a suspended child
/// started by `Command::spawn` needs.
#[cfg(windows)]
fn resume_process(process: windows_sys::Win32::Foundation::HANDLE) {
    #[link(name = "ntdll")]
    extern "system" {
        fn NtResumeProcess(process_handle: windows_sys::Win32::Foundation::HANDLE) -> i32;
    }
    unsafe {
        NtResumeProcess(process);
    }
}

/// Windows Job Object with kill-on-close: every process assigned to the
/// job (and their descendants) is terminated when the handle closes.
#[cfg(windows)]
struct JobObject(windows_sys::Win32::Foundation::HANDLE);

#[cfg(windows)]
impl JobObject {
    /// Assigns an already open process handle: the child handle from
    /// `spawn()` is used instead of reopening the process by PID, which
    /// could hit a recycled PID and fail for no reason.
    fn assign_handle(process: windows_sys::Win32::Foundation::HANDLE) -> Option<JobObject> {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
            SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        };
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return None;
            }
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let ok = SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const _,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            if ok == 0 {
                CloseHandle(job);
                return None;
            }
            if process.is_null() {
                CloseHandle(job);
                return None;
            }
            let assigned = AssignProcessToJobObject(job, process);
            if assigned == 0 {
                CloseHandle(job);
                return None;
            }
            Some(JobObject(job))
        }
    }

    fn terminate(&self) {
        use windows_sys::Win32::System::JobObjects::TerminateJobObject;
        unsafe {
            TerminateJobObject(self.0, 1);
        }
    }
}

#[cfg(windows)]
impl Drop for JobObject {
    fn drop(&mut self) {
        use windows_sys::Win32::Foundation::CloseHandle;
        unsafe {
            CloseHandle(self.0);
        }
    }
}

/// Kills the whole tree: the job owns every descendant, so taskkill is
/// only the fallback for the case where job assignment was refused (it
/// would otherwise start an extra process on every timeout and cancel).
#[cfg(windows)]
fn terminate_tree(child: &mut Child, pid: u32, job: &Option<JobObject>) {
    use std::os::windows::process::CommandExt;
    if let Some(job) = job {
        job.terminate();
        return;
    }
    let system = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let taskkill = system.join(r"System32\taskkill.exe");
    let killed = Command::new(taskkill)
        .args(["/PID", &pid.to_string(), "/T", "/F"])
        .creation_flags(0x08000000)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if !killed {
        let _ = child.kill();
    }
}

/// Waits for the child after a kill, bounded so an unkillable process
/// cannot hang the run forever; `None` means the wait budget expired.
#[cfg(windows)]
fn wait_bounded(child: &mut Child) -> Result<Option<ExitStatus>, RunError> {
    let deadline = Instant::now() + TERMINATE_GRACE;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(Some(status)),
            Ok(None) => {}
            Err(e) => return Err(RunError::Wait(e.to_string())),
        }
        if Instant::now() >= deadline {
            return Ok(None);
        }
        thread::sleep(POLL_INTERVAL);
    }
}

/// Drains one output pipe on a background thread into a bounded buffer.
/// The thread stops storing at the cap but keeps reading so the pipe
/// still reaches EOF; `await_grace` bounds how long a run waits for
/// that EOF, and `finish` never joins a thread that is still blocked.
#[cfg(windows)]
struct Reader {
    handle: Option<JoinHandle<()>>,
    done: Arc<AtomicBool>,
    capture: Arc<Mutex<Capture>>,
}

/// Bounded output buffer: `head` keeps the beginning, `tail` the end, and
/// `skipped` counts the bytes dropped in between.
#[cfg(windows)]
#[derive(Default)]
struct Capture {
    head: Vec<u8>,
    tail: std::collections::VecDeque<u8>,
    skipped: u64,
}

#[cfg(windows)]
impl Capture {
    fn push(&mut self, chunk: &[u8]) {
        let mut rest = chunk;
        if self.head.len() < OUTPUT_HEAD {
            let take = (OUTPUT_HEAD - self.head.len()).min(rest.len());
            self.head.extend_from_slice(&rest[..take]);
            rest = &rest[take..];
        }
        self.tail.extend(rest);
        while self.tail.len() > OUTPUT_TAIL {
            self.tail.pop_front();
            self.skipped += 1;
        }
    }

    fn text(&self) -> (String, bool) {
        let mut bytes = self.head.clone();
        if self.skipped > 0 {
            bytes.extend_from_slice(
                format!("\n… пропущено {} байт вывода …\n", self.skipped).as_bytes(),
            );
        }
        bytes.extend(self.tail.iter().copied());
        (
            String::from_utf8_lossy(&bytes).into_owned(),
            self.skipped > 0,
        )
    }
}

#[cfg(windows)]
impl Reader {
    fn spawn<R: Read + Send + 'static>(mut reader: R) -> Reader {
        let done = Arc::new(AtomicBool::new(false));
        let capture = Arc::new(Mutex::new(Capture::default()));
        let (thread_done, thread_capture) = (done.clone(), capture.clone());
        let handle = thread::spawn(move || {
            let mut chunk = [0u8; 4096];
            loop {
                match reader.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(count) => {
                        let mut capture = thread_capture.lock().unwrap_or_else(|p| p.into_inner());
                        capture.push(&chunk[..count]);
                    }
                }
            }
            thread_done.store(true, Ordering::Relaxed);
        });
        Reader {
            handle: Some(handle),
            done,
            capture,
        }
    }

    fn await_grace(&self, grace: Duration) {
        let deadline = Instant::now() + grace;
        while !self.done.load(Ordering::Relaxed) && Instant::now() < deadline {
            thread::sleep(POLL_INTERVAL);
        }
    }

    fn finish(&mut self) -> (String, bool) {
        if self.done.load(Ordering::Relaxed) {
            if let Some(handle) = self.handle.take() {
                let _ = handle.join();
            }
        }
        // If the grace expired the thread is still blocked on read;
        // returning the partial buffer keeps the run bounded. The job
        // kill above makes this path exceptional.
        let capture = self.capture.lock().unwrap_or_else(|p| p.into_inner());
        capture.text()
    }
}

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
    fn active_slot_is_released_on_unwind_and_only_for_its_button() {
        let manager = RunManager::default();
        let stuck = Uuid::new_v4();
        let other = Uuid::new_v4();
        {
            let mut active = manager.active.lock().unwrap();
            active.insert(
                stuck,
                ActiveRun {
                    cancel: Arc::new(AtomicBool::new(false)),
                },
            );
            active.insert(
                other,
                ActiveRun {
                    cancel: Arc::new(AtomicBool::new(false)),
                },
            );
        }
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = ActiveGuard(&manager, stuck);
            panic!("simulated panic inside run");
        }));
        assert!(result.is_err());
        assert!(
            !manager.is_running(stuck),
            "паника не должна оставлять кнопку занятой"
        );
        assert!(manager.is_running(other), "чужой запуск снимать нельзя");
    }

    #[test]
    fn writes_powershell_with_utf8_bom() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.ps1");
        let button = ScriptButton {
            id: Uuid::new_v4(),
            name: "Тест".into(),
            icon: 0,
            color: 0,
            shell: Shell::Powershell,
            command: "param([string]$Who = 'мир')\nWrite-Output 'Привет'".into(),
            working_dir: ".".into(),
            timeout_seconds: 300,
            confirm: false,
            cron: None,
            enabled: true,
            elevated: false,
        };
        let created = write_script(&path, &button).unwrap();
        assert_eq!(created.len(), 2);
        let user = dir.path().join("test-user.ps1");
        assert_eq!(created, vec![path.clone(), user.clone()]);

        // Wrapper: BOM + заголовок, вызов user-файла через $PSScriptRoot, эпилог;
        // текста пользователя в обёртке нет.
        let wrapper_bytes = fs::read(&path).unwrap();
        assert!(wrapper_bytes.starts_with(&[0xEF, 0xBB, 0xBF]));
        let wrapper_text = String::from_utf8(wrapper_bytes[3..].to_vec()).unwrap();
        assert!(wrapper_text.starts_with("$ErrorActionPreference = 'Stop'\r\n"));
        assert!(wrapper_text.contains("[Console]::OutputEncoding"));
        assert!(wrapper_text.contains("& (Join-Path $PSScriptRoot 'test-user.ps1')"));
        assert!(wrapper_text.contains("if ($LASTEXITCODE -is [int]) { exit $LASTEXITCODE }"));
        assert!(!wrapper_text.contains("Write-Output"));

        // User-файл: BOM, и сразу после него текст пользователя — `param()` первый!
        let user_bytes = fs::read(&user).unwrap();
        assert!(user_bytes.starts_with(&[0xEF, 0xBB, 0xBF]));
        let user_text = String::from_utf8(user_bytes[3..].to_vec()).unwrap();
        assert!(
            user_text.starts_with("param([string]$Who = 'мир')\nWrite-Output 'Привет'"),
            "{user_text}"
        );
        assert!(!user_text.contains("$ErrorActionPreference"));
        assert!(!user_text.contains("$LASTEXITCODE"));

        // Вызов guard'а в Windows удаляет оба пути из `created` — здесь проверяем,
        // что пути ровно те, что записаны.
        assert!(path.exists() && user.exists());
    }

    // R3: the file lock is the cross-process half of run exclusion; a
    // second handle (as another process would open) must be rejected
    // while the first is held and succeed after it is released, which
    // is also what happens when the holder dies.
    #[cfg(windows)]
    #[test]
    fn run_lock_is_exclusive_per_button_and_released_with_the_handle() {
        let dir = tempfile::tempdir().unwrap();
        let button = Uuid::new_v4();
        let other = Uuid::new_v4();
        let held = RunLock::acquire(dir.path(), button).unwrap();
        // Another button is independent.
        let independent = RunLock::acquire(dir.path(), other).unwrap();
        // The same button is busy for a second holder.
        assert!(matches!(
            RunLock::acquire(dir.path(), button),
            Err(RunError::AlreadyRunning)
        ));
        drop(independent);
        drop(held);
        // Release (or process death) makes a retry possible.
        RunLock::acquire(dir.path(), button).unwrap();
    }

    /// The elevated run goes through `cmd /s /c`, which strips the outermost
    /// quote pair; the redirection therefore has to survive one extra pair.
    #[test]
    fn elevated_parameters_wrap_the_command_with_redirection() {
        let line = elevation_parameters(
            "\"C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.exe\" -File \"C:\\app\\tmp\\a.ps1\"",
            Path::new("C:\\app\\tmp\\a.out"),
            Path::new("C:\\app\\tmp\\a.err"),
        );
        assert_eq!(
            line,
            "/d /s /c \"\"C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.exe\" -File \"C:\\app\\tmp\\a.ps1\" >\"C:\\app\\tmp\\a.out\" 2>\"C:\\app\\tmp\\a.err\"\""
        );
    }

    /// F-10: the tail of a long output is what names the failure; the old
    /// buffer kept the head and threw the rest away.
    #[cfg(windows)]
    #[test]
    fn capture_keeps_the_head_and_the_tail_of_long_output() {
        let mut capture = Capture::default();
        capture.push(&vec![b'a'; OUTPUT_HEAD]);
        capture.push(&vec![b'm'; 200 * 1024]);
        capture.push(b"LAST-LINE");
        let (text, truncated) = capture.text();
        assert!(truncated, "middle bytes must be reported as dropped");
        assert!(text.starts_with("aaa"));
        assert!(text.contains("пропущено"), "{text}");
        assert!(text.ends_with("LAST-LINE"), "tail lost: {}", &text[..80]);
        assert!(
            text.len() <= OUTPUT_HEAD + OUTPUT_TAIL + 100,
            "buffer must stay bounded, got {}",
            text.len()
        );
    }

    #[test]
    fn cmd_script_uses_crlf_line_endings_only() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lines.cmd");
        let button = ScriptButton {
            id: Uuid::new_v4(),
            name: "Тест".into(),
            icon: 0,
            color: 0,
            shell: Shell::Cmd,
            command: "echo one\necho two\r\necho three".into(),
            working_dir: ".".into(),
            timeout_seconds: 30,
            confirm: false,
            cron: None,
            enabled: true,
            elevated: false,
        };
        write_script(&path, &button).unwrap();
        let text = fs::read_to_string(path).unwrap();
        assert!(
            text.ends_with("echo one\r\necho two\r\necho three"),
            "{text:?}"
        );
        assert!(!text.replace("\r\n", "").contains(['\r', '\n']));
    }

    #[test]
    fn refuses_to_overwrite_an_existing_script_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("taken.ps1");
        let user = dir.path().join("taken-user.ps1");
        let button = ScriptButton {
            id: Uuid::new_v4(),
            name: "Тест".into(),
            icon: 0,
            color: 0,
            shell: Shell::Powershell,
            command: "Write-Output 1".into(),
            working_dir: ".".into(),
            timeout_seconds: 30,
            confirm: false,
            cron: None,
            enabled: true,
            elevated: false,
        };
        // 1) Чужой wrapper существует: он не трогается, а созданный временный
        //    user-файл убирается за собой, не оставляя обломков.
        fs::write(&path, b"foreign").unwrap();
        assert!(write_script(&path, &button).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"foreign");
        assert!(
            !user.exists(),
            "неудачная запись не должна оставлять user-файл"
        );

        // 2) Чужой user-файл существует: wrapper вообще не создаётся.
        fs::remove_file(&path).unwrap();
        fs::write(&user, b"foreign-user").unwrap();
        assert!(write_script(&path, &button).is_err());
        assert_eq!(fs::read(&user).unwrap(), b"foreign-user");
        assert!(!path.exists(), "при чужом user-файле wrapper не создаётся");
    }
}
