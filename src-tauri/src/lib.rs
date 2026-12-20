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
