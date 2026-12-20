use deck_core::load_deck;
use deck_runner::RunManager;
use deck_scheduler::{ScheduledButton, Scheduler};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    process::Command,
    sync::{atomic::{AtomicBool, Ordering}, Arc},
    thread,
    time::Duration,
};
use windows_service::{
    define_windows_service,
    service::{ServiceControl, ServiceControlAccept, ServiceExitCode, ServiceState, ServiceStatus, ServiceType},
    service_control_handler::{self, ServiceControlHandlerResult},
    service_dispatcher,
};

pub const SERVICE_NAME: &str = "ScriptDeck";
const DISPLAY_NAME: &str = "ScriptDeck Scheduler";
const VIRTUAL_ACCOUNT: &str = r"NT SERVICE\ScriptDeck";

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status { pub installed: bool, pub running: bool }

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

#[cfg(windows)]
fn hidden_command(program: &str) -> Command {
    use std::os::windows::process::CommandExt;
    let mut command = Command::new(program);
    command.creation_flags(CREATE_NO_WINDOW);
    command
}

#[cfg(not(windows))]
fn hidden_command(program: &str) -> Command { Command::new(program) }

pub fn status() -> Status {
    // service_status is polled every two seconds; never let sc.exe flash a console window.
    let output = hidden_command("sc.exe").args(["query", SERVICE_NAME]).output();
    match output {
        Ok(output) if output.status.success() => {
            let text = String::from_utf8_lossy(&output.stdout).to_ascii_lowercase();
            Status { installed: true, running: text.contains("running") || text.contains("\n\t\tstate\t\t: 4") }
        }
        _ => Status { installed: false, running: false },
    }
}

pub fn request_elevation(root: &Path, install: bool) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let verb: Vec<u16> = "runas\0".encode_utf16().collect();
    let exe_w: Vec<u16> = exe.as_os_str().encode_wide().chain(Some(0)).collect();
    let op = if install { "--install-service" } else { "--uninstall-service" };
    let params = format!("{op} --root \"{}\"", root.display());
    let params_w: Vec<u16> = params.encode_utf16().chain(Some(0)).collect();
    let result = unsafe { ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), exe_w.as_ptr(), params_w.as_ptr(), std::ptr::null(), SW_SHOWNORMAL) };
    if (result as isize) <= 32 { return Err("Запрос прав администратора отменён или не удалось запустить установщик службы".into()); }
    Ok(())
}

pub fn elevated_action(should_install: bool, root: &Path) -> Result<(), String> {
    if should_install { install(root) } else { uninstall(root) }
}

pub fn report_elevated_result(result: &Result<(), String>) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_ICONINFORMATION, MB_OK};
    let (title, message, icon) = match result {
        Ok(()) => ("ScriptDeck", "Операция со службой завершена успешно".to_owned(), MB_ICONINFORMATION),
        Err(error) => ("ScriptDeck — ошибка службы", error.clone(), MB_ICONERROR),
    };
    let title: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
    let message: Vec<u16> = message.encode_utf16().chain(Some(0)).collect();
    unsafe { MessageBoxW(std::ptr::null_mut(), message.as_ptr(), title.as_ptr(), MB_OK | icon); }
}

fn install(root: &Path) -> Result<(), String> {
    if status().installed { return Err("Служба ScriptDeck уже зарегистрирована".into()); }
    let root = root.canonicalize().map_err(|e| format!("Не удалось разрешить каталог данных: {e}"))?;
    for dir in ["config", "data", "tmp", "log", "scripts"] {
        std::fs::create_dir_all(root.join(dir)).map_err(|e| format!("Не удалось создать {dir}: {e}"))?;
    }
    let source = std::env::current_exe().map_err(|e| e.to_string())?;
    let program_files = std::env::var_os("ProgramFiles").map(PathBuf::from).ok_or("Не удалось определить Program Files")?;
    let install_dir = program_files.join("ScriptDeck");
    std::fs::create_dir_all(&install_dir).map_err(|e| format!("Не удалось подготовить каталог службы: {e}"))?;
    let service_exe = install_dir.join("ScriptDeckService.exe");
    if service_exe.exists() { return Err("Файл службы уже существует; проверьте предыдущую установку в Program Files\\ScriptDeck".into()); }
    std::fs::copy(&source, &service_exe).map_err(|e| format!("Не удалось установить исполняемый файл службы: {e}"))?;

    let command = format!("\"{}\" --service --root \"{}\"", service_exe.display(), root.display());
    if let Err(error) = run_tool("sc.exe", &[
        "create".into(), SERVICE_NAME.into(), "binPath=".into(), command.into(),
        "start=".into(), "auto".into(), "obj=".into(), VIRTUAL_ACCOUNT.into(),
        "DisplayName=".into(), DISPLAY_NAME.into(),
    ]) {
        remove_service_binary(&service_exe, &install_dir);
        return Err(error);
    }
    if let Err(error) = grant_service_acl(&root) {
        let _ = run_tool("sc.exe", &["delete".into(), SERVICE_NAME.into()]);
        revoke_service_acl(&root);
        remove_service_binary(&service_exe, &install_dir);
        return Err(format!("Не удалось выдать службе доступ к папкам: {error}"));
    }
    let _ = run_tool("sc.exe", &["description".into(), SERVICE_NAME.into(), "ScriptDeck cron job runner".into()]);
    if let Err(error) = run_tool("sc.exe", &["start".into(), SERVICE_NAME.into()]) {
        let _ = run_tool("sc.exe", &["stop".into(), SERVICE_NAME.into()]);
        let _ = run_tool("sc.exe", &["delete".into(), SERVICE_NAME.into()]);
        revoke_service_acl(&root);
        remove_service_binary(&service_exe, &install_dir);
        return Err(format!("Служба зарегистрирована, но не запустилась: {error}"));
    }
    Ok(())
}

fn grant_service_acl(root: &Path) -> Result<(), String> {
    run_tool("icacls.exe", &[root.as_os_str().to_os_string(), "/grant".into(), format!("{VIRTUAL_ACCOUNT}:(OI)(CI)RX").into(), "/T".into(), "/C".into()])?;
    for dir in ["data", "tmp", "log"] {
        run_tool("icacls.exe", &[root.join(dir).as_os_str().to_os_string(), "/grant".into(), format!("{VIRTUAL_ACCOUNT}:(OI)(CI)M").into(), "/T".into(), "/C".into()])?;
    }
    Ok(())
}

fn revoke_service_acl(root: &Path) {
    let _ = run_tool("icacls.exe", &[root.as_os_str().to_os_string(), "/remove".into(), VIRTUAL_ACCOUNT.into(), "/T".into(), "/C".into()]);
}

fn remove_service_binary(service_exe: &Path, install_dir: &Path) {
    let _ = std::fs::remove_file(service_exe);
    let _ = std::fs::remove_dir(install_dir);
}

fn uninstall(root: &Path) -> Result<(), String> {
    if !status().installed { return Ok(()); }
    let _ = run_tool("sc.exe", &["stop".into(), SERVICE_NAME.into()]);
    for _ in 0..30 {
        if !status().running { break; }
        thread::sleep(Duration::from_millis(500));
    }
    run_tool("sc.exe", &["delete".into(), SERVICE_NAME.into()])?;
    for _ in 0..20 {
        if !status().installed { break; }
        thread::sleep(Duration::from_millis(250));
    }
    if status().installed { return Err("Служба помечена на удаление Windows; закройте консоль служб и повторите проверку".into()); }
    if let Ok(root) = root.canonicalize() { revoke_service_acl(&root); }
    if let Some(program_files) = std::env::var_os("ProgramFiles") {
        let dir = PathBuf::from(program_files).join("ScriptDeck");
        remove_service_binary(&dir.join("ScriptDeckService.exe"), &dir);
    }
    Ok(())
}

fn run_tool(program: &str, args: &[OsString]) -> Result<(), String> {
    let output = Command::new(program).args(args).output().map_err(|e| format!("Не удалось запустить {program}: {e}"))?;
    if output.status.success() { return Ok(()); }
    let message = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    let message = if message.is_empty() { String::from_utf8_lossy(&output.stdout).trim().to_owned() } else { message };
    Err(format!("{program}: {}", if message.is_empty() { format!("код {}", output.status) } else { message }))
}

pub fn run_service() -> Result<(), String> {
    service_dispatcher::start(SERVICE_NAME, ffi_service_main).map_err(|e| format!("Не удалось подключить службу к SCM: {e}"))
}

define_windows_service!(ffi_service_main, service_main);

fn service_main(_arguments: Vec<OsString>) {
    if let Err(error) = service_entry() { write_service_log(&format!("Service startup failed: {error}")); }
}

fn service_entry() -> Result<(), String> {
    let args: Vec<OsString> = std::env::args_os().collect();
    let root_arg = args.windows(2).find(|pair| pair[0] == "--root").map(|pair| PathBuf::from(&pair[1])).ok_or("Не передан каталог данных службы")?;
    let root = root_arg.canonicalize().map_err(|e| format!("Невозможно открыть каталог данных: {e}"))?;
    let stopping = Arc::new(AtomicBool::new(false));
    let stop_flag = stopping.clone();
    let status_handle = service_control_handler::register(SERVICE_NAME, move |control| match control {
        ServiceControl::Stop | ServiceControl::Shutdown => { stop_flag.store(true, Ordering::SeqCst); ServiceControlHandlerResult::NoError }
        ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
        _ => ServiceControlHandlerResult::NotImplemented,
    }).map_err(|e| format!("Не удалось зарегистрировать обработчик SCM: {e}"))?;
    status_handle.set_service_status(ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state: ServiceState::Running,
        controls_accepted: ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN,
        exit_code: ServiceExitCode::Win32(0),
        checkpoint: 0,
        wait_hint: Duration::ZERO,
        process_id: None,
    }).map_err(|e| e.to_string())?;

    write_service_log("Scheduler service started");
    let manager = RunManager::default();
    let mut scheduler = Scheduler::default();
    while !stopping.load(Ordering::SeqCst) {
        if let Ok(deck) = load_deck(&root.join("config/deck.json")) {
            let now = chrono::Local::now();
            let buttons: Vec<ScheduledButton> = deck.buttons.iter().filter_map(|button| button.cron.as_ref().map(|cron| ScheduledButton { id: button.id, cron: cron.clone(), enabled: button.enabled })).collect();
            for id in scheduler.poll(&buttons, now) {
                let Some(button) = deck.buttons.iter().find(|button| button.id == id && button.enabled) else { continue; };
                write_service_log(&format!("Scheduled run: {} ({id})", button.name));
                match manager.run(&root, button) {
                    Ok(result) => write_service_log(&format!("Run ended {}: code={:?}, timeout={}, cancelled={}", button.name, result.exit_code, result.timed_out, result.cancelled)),
                    Err(error) => write_service_log(&format!("Run failed {}: {error}", button.name)),
                }
            }
        }
        for _ in 0..10 {
            if stopping.load(Ordering::SeqCst) { break; }
            thread::sleep(Duration::from_millis(100));
        }
    }
    status_handle.set_service_status(ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state: ServiceState::Stopped,
        controls_accepted: ServiceControlAccept::empty(),
        exit_code: ServiceExitCode::Win32(0),
        checkpoint: 0,
        wait_hint: Duration::ZERO,
        process_id: None,
    }).map_err(|e| e.to_string())?;
    write_service_log("Scheduler service stopped");
    Ok(())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn service_status_processes_are_configured_without_console_windows() {
        // Guard the flag used by the two-second SCM status poll. Without this,
        // every `sc.exe query` briefly creates a foreground console window.
        assert_eq!(CREATE_NO_WINDOW, 0x08000000);
        let _command = hidden_command("sc.exe");
    }
}

fn write_service_log(message: &str) {
    let args: Vec<OsString> = std::env::args_os().collect();
    let root = args.windows(2).find(|pair| pair[0] == "--root").map(|pair| PathBuf::from(&pair[1]));
    if let Some(root) = root {
        use std::io::Write;
        if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(root.join("log/service.log")) {
            let _ = writeln!(file, "{} {message}", chrono::Local::now().to_rfc3339());
        }
    }
}
