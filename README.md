# ScriptDeck

Portable Windows x64 script dashboard — Rust + Tauri 2 + React. The product plan and UI reference are in [`plan/rust/public/ScriptDeck-plan.md`](plan/rust/public/ScriptDeck-plan.md) and [`plan/rust/`](plan/rust/).

> **Migration in progress.** The current React screen is a visual/demo mock and does not execute scripts. Native IPC, process runner, schedules, SQLite history, fixed WebView2 packaging and Windows acceptance are not yet complete. Do not use this repository build to run production scripts.

## Intended portable layout

Extract the eventual `ScriptDeck-win-x64.zip` to a user-writable folder and run `ScriptDeck.exe` as a standard user. Application-owned configuration, images, scripts, logs, SQLite and WebView2 profile must remain beside the executable. The current Tauri shell creates `config`, `data`, `images`, `scripts`, `log` and `tmp` beside the executable and fails on write denial. However, the demo UI still uses browser `localStorage` and the WebView2 profile has not yet been proven portable; the data-location requirements are not fully met.

The intended package has no service, UAC elevation, installer, or autostart. Schedules run only while the app is running. Windows PowerShell 5.1 and cmd are system dependencies. WebView2 Fixed Version bundling and clean-machine support are pending; no offline launch claim is made yet.

## Получение проверенной CI-сборки

После успешного GitHub Actions прогона откройте **Actions → CI → нужный запуск → Artifacts** и скачайте `ScriptDeck-win-x64-<commit SHA>`. Внутри лежат `ScriptDeck.exe`, README, лицензии и `SHA256SUMS.txt`. Это тестовый EXE без установщика и без вложенного WebView2 Fixed Runtime; для запуска требуется совместимая установленная среда WebView2. Это ещё не portable ZIP из плана.

## Development

Requirements: stable Rust (rustfmt and clippy), Node.js as specified by the frontend lockfile, and on Windows the Tauri prerequisites plus WebView2 runtime.

```sh
cargo generate-lockfile       # required while Cargo.lock is not committed
cargo fmt --all
cargo test -p deck-core --locked
cd frontend
npm ci
npm run build
cd ..
cargo check -p scriptdeck --locked
cargo clippy -p deck-core --all-targets --locked -- -D warnings
npm run tauri:build           # Windows: builds the native EXE (no installer)
```

Windows-native build and package acceptance are not available in every environment. See [`AGENTS.md`](AGENTS.md), [`harness/README.md`](harness/README.md), and [`harness/observations.md`](harness/observations.md) for verified status and gaps.

## Security

Scripts execute with the current user's permissions; they are not sandboxed. Never execute imported or unreviewed scripts automatically. The present UI is demo-only and does not invoke a command runner.

## License

MIT. See [`LICENSE`](LICENSE). Dependency notices are tracked in [`THIRD-PARTY-NOTICES.md`](THIRD-PARTY-NOTICES.md); Rust dependency notices must be generated before distribution.
