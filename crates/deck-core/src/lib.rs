use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::{fs, path::{Path, PathBuf}};
use uuid::Uuid;

pub const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ScriptButton {
    pub id: Uuid,
    pub name: String,
    pub icon: u8,
    pub color: u8,
    pub shell: Shell,
    pub command: String,
    pub working_dir: String,
    pub timeout_seconds: u32,
    pub confirm: bool,
    pub cron: Option<String>,
    pub enabled: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Shell { Powershell, Cmd }

impl ScriptButton {
    /// Пустая строка в старых панелях означает «без расписания», а не ошибку.
    pub fn cron_expression(&self) -> Option<&str> {
        self.cron.as_deref().map(str::trim).filter(|expression| !expression.is_empty())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Deck { pub version: u32, pub columns: u8, #[serde(default = "default_rows")] pub rows: u8, #[serde(default = "default_button_size")] pub button_size: u8, pub buttons: Vec<ScriptButton> }
fn default_rows() -> u8 { 2 }
fn default_button_size() -> u8 { 100 }
impl Default for Deck { fn default() -> Self { Self { version: SCHEMA_VERSION, columns: 4, rows: 2, button_size: 100, buttons: vec![] } } }

impl Deck {
    /// Строгая проверка для записи: расписание тоже должно разбираться.
    pub fn validate(&self) -> Result<(), String> { self.validate_with(true) }

    /// Загрузка не отбрасывает старую панель из-за одного неразборчивого расписания:
    /// UI покажет ошибку в поле cron и не даст сохранить её без исправления.
    fn validate_with(&self, check_schedule: bool) -> Result<(), String> {
        if self.version != SCHEMA_VERSION { return Err(format!("Неподдерживаемая версия панели: {}", self.version)); }
        if !(1..=8).contains(&self.columns) { return Err("Число столбцов должно быть от 1 до 8".into()); }
        if !(1..=8).contains(&self.rows) { return Err("Число строк должно быть от 1 до 8".into()); }
        if !(70..=150).contains(&self.button_size) { return Err("Размер кнопок должен быть от 70 до 150 процентов".into()); }
        if self.buttons.len() > 64 { return Err("Панель не может содержать больше 64 кнопок".into()); }
        let mut ids = std::collections::HashSet::new();
        for b in &self.buttons {
            if b.name.trim().is_empty() || b.name.chars().count() > 42 { return Err("Название кнопки обязательно и должно быть короче 43 символов".into()); }
            if b.command.trim().is_empty() { return Err(format!("У кнопки «{}» нет команды", b.name)); }
            if b.timeout_seconds == 0 || b.timeout_seconds > 86_400 { return Err("Тайм-аут должен быть от 1 до 86400 секунд".into()); }
            if !ids.insert(b.id) { return Err("Идентификаторы кнопок должны быть уникальны".into()); }
            let schedule = if check_schedule { b.cron_expression() } else { None };
            if let Some(cron) = schedule { deck_scheduler::CronExpression::parse(cron).map_err(|error| format!("Некорректное выражение cron у «{}»: {error}", b.name))?; }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunRecord { pub id: Uuid, pub button_id: Uuid, pub button_name: String, pub shell: String, pub command: String, pub source: String, pub stdout: String, pub stderr: String, pub started_at: DateTime<Utc>, pub duration_ms: u64, pub exit_code: Option<i32>, pub cancelled: bool, pub error: Option<String> }

pub struct PortablePaths { pub root: PathBuf, pub config: PathBuf, pub data: PathBuf, pub images: PathBuf, pub scripts: PathBuf, pub logs: PathBuf, pub temp: PathBuf, pub webview: PathBuf }
impl PortablePaths {
    pub fn beside(executable: &Path) -> Result<Self, String> {
        let root = executable.parent().ok_or("Не удалось определить папку приложения")?.to_path_buf();
        let p = Self { config: root.join("config"), data: root.join("data"), images: root.join("images"), scripts: root.join("scripts"), logs: root.join("log"), temp: root.join("tmp"), webview: root.join("data/webview"), root };
        for dir in [&p.config, &p.data, &p.images, &p.scripts, &p.logs, &p.temp, &p.webview] { fs::create_dir_all(dir).map_err(|e| format!("Не удаётся создать {}: {e}", dir.display()))?; }
        let probe = p.temp.join(".write-test"); fs::write(&probe, b"ok").map_err(|e| format!("Папка приложения должна быть доступна для записи: {e}"))?; let _ = fs::remove_file(probe);
        Ok(p)
    }
    pub fn deck_file(&self) -> PathBuf { self.config.join("deck.json") }
}

pub fn load_deck(path: &Path) -> Result<Deck, String> {
    if !path.exists() { return Ok(Deck::default()); }
    let bytes = fs::read(path).map_err(|e| format!("Не удалось прочитать панель: {e}"))?;
    let deck: Deck = serde_json::from_slice(&bytes).map_err(|e| { let broken = path.with_extension(format!("json.corrupt-{}", Utc::now().format("%Y%m%d%H%M%S"))); let _ = fs::write(broken, &bytes); format!("Файл панели повреждён; исходный файл сохранён. {e}") })?;
    deck.validate_with(false)?; Ok(deck)
}

pub fn save_deck(path: &Path, deck: &Deck) -> Result<(), String> {
    deck.validate()?;
    let bytes = serde_json::to_vec_pretty(deck).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp"); let backup = path.with_extension("json.bak");
    fs::write(&tmp, bytes).map_err(|e| format!("Не удалось записать временный файл: {e}"))?;
    if path.exists() { fs::copy(path, &backup).map_err(|e| format!("Не удалось создать резервную копию: {e}"))?; }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH};
        let from: Vec<u16> = tmp.as_os_str().encode_wide().chain(Some(0)).collect();
        let to: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        let ok = unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH) };
        if ok == 0 { return Err(format!("Не удалось атомарно заменить файл панели: {}", std::io::Error::last_os_error())); }
    }
    #[cfg(not(windows))]
    fs::rename(&tmp, path).map_err(|e| format!("Не удалось атомарно сохранить панель: {e}"))?;
    Ok(())
}

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn empty_deck_is_valid_and_versioned() { let d=Deck::default(); assert_eq!(d.version, SCHEMA_VERSION); assert!(d.validate().is_ok()); }
    #[test] fn rejects_invalid_grid() { let d=Deck { columns: 0, ..Deck::default() }; assert!(d.validate().is_err()); }
    #[test] fn round_trip_persists_and_creates_backup() { let dir=tempfile::tempdir().unwrap(); let path=dir.path().join("deck.json"); let d=Deck::default(); save_deck(&path,&d).unwrap(); assert_eq!(load_deck(&path).unwrap(),d); save_deck(&path,&d).unwrap(); assert!(path.with_extension("json.bak").exists()); }
    fn sample_button(cron: Option<&str>) -> ScriptButton {
        ScriptButton { id: Uuid::new_v4(), name: "Тест".into(), icon: 0, color: 0, shell: Shell::Powershell, command: "Get-Date".into(), working_dir: ".".into(), timeout_seconds: 30, confirm: false, cron: cron.map(str::to_owned), enabled: true }
    }
    #[test] fn validates_cron_with_the_same_parser_as_the_scheduler() {
        let deck = Deck { buttons: vec![sample_button(Some("0 20 * * *"))], ..Deck::default() };
        assert!(deck.validate().is_ok());
        let invalid = Deck { buttons: vec![sample_button(Some("0 99 * * *"))], ..Deck::default() };
        assert!(invalid.validate().is_err());
    }
    #[test] fn legacy_blank_schedule_stays_valid() {
        let deck = Deck { buttons: vec![sample_button(Some("   "))], ..Deck::default() };
        assert!(deck.validate().is_ok(), "пустое расписание из старых данных должно оставаться допустимым");
        assert_eq!(deck.buttons[0].cron_expression(), None);
    }
    #[test] fn loading_keeps_unparsable_schedule_for_the_user_to_fix() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("deck.json");
        let deck = Deck { buttons: vec![sample_button(Some("каждый день"))], ..Deck::default() };
        fs::write(&path, serde_json::to_vec_pretty(&deck).unwrap()).unwrap();
        let loaded = load_deck(&path).expect("старая панель должна загружаться");
        assert_eq!(loaded.buttons[0].cron.as_deref(), Some("каждый день"));
        assert!(save_deck(&path, &deck).is_err(), "запись неразборчивого расписания запрещена");
    }
    #[test] fn broken_json_is_preserved() { let dir=tempfile::tempdir().unwrap(); let path=dir.path().join("deck.json"); fs::write(&path,b"{").unwrap(); assert!(load_deck(&path).is_err()); assert_eq!(fs::read(path).unwrap(),b"{"); assert_eq!(fs::read_dir(dir.path()).unwrap().count(),2); }
}
