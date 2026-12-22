---
name: scriptdeck-tauri-ipc
description: Изменение IPC ScriptDeck — команды Tauri, DTO, serde, плагины и capabilities. Использовать при любой правке main.rs, ipc.ts, tauri.conf.json, capabilities или при подключении функции Tauri-плагина.
---

# Изменение IPC

Менять вместе, в одном изменении:

1. `src-tauri/src/main.rs`: `#[tauri::command(async)]` или `async fn`; имя в `generate_handler!`; блокирующий код не на главном потоке.
2. Тест `every_command_runs_off_the_main_thread` в `src-tauri/src/lib.rs` хранит число команд.
3. `frontend/src/ipc.ts`: тип и обёртка. Rust отдаёт `camelCase`, `Shell` — `lowercase`.
4. `frontend/src/ipc.contract.test.ts` сверяет команды и поля; имена аргументов он не проверяет — добавить проверку аргументов в тест UI.
5. Плагин: открыть его JS в `node_modules` и найти, какую команду он вызывает (`plugin:<имя>|<команда>`); добавить ровно это разрешение в `src-tauri/capabilities/default.json`. Без разрешения вызов отклоняется только в native.
6. Проверить `init-iife.js` плагина в `~/.cargo/registry`: плагин может подменять API браузера (dialog подменяет `window.confirm` и `window.alert`).

Rust не доверяет WebView: путь, команда и ревизия проверяются на стороне Rust.
