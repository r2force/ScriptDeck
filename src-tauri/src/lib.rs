#[cfg(windows)]
pub mod windows_service;

#[cfg(not(windows))]
pub mod windows_service {
    #[derive(serde::Serialize)]
    #[serde(rename_all = "camelCase")]
    pub struct Status { pub installed: bool, pub running: bool, pub state: String }

    pub fn status() -> Status { Status { installed: false, running: false, state: "notInstalled".to_owned() } }

    pub fn request_elevation(_: &std::path::Path, _: bool) -> Result<(), String> {
        Err("Регистрация службы поддерживается только в Windows".into())
    }
}
