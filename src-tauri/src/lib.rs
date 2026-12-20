#[cfg(windows)]
pub mod windows_service;

#[cfg(not(windows))]
pub mod windows_service {
    #[derive(serde::Serialize)]
    #[serde(rename_all = "camelCase")]
    pub struct Status { pub installed: bool, pub running: bool }

    pub fn status() -> Status { Status { installed: false, running: false } }

    pub fn request_elevation(_: &std::path::Path, _: bool) -> Result<(), String> {
        Err("Регистрация службы поддерживается только в Windows".into())
    }
}
