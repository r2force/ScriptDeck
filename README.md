# ScriptDeck

Portable Windows x64 script dashboard — Rust + Tauri 2 + React. The product plan and UI reference are in [`plan/rust/public/ScriptDeck-plan.md`](plan/rust/public/ScriptDeck-plan.md) and [`plan/rust/`](plan/rust/).

> **Migration in progress.** The native UI now connects to portable JSON settings, manual PowerShell/cmd execution, cancellation, timeout handling and cron previews. Cron execution exists only in the opt-in Windows service, whose installation requires explicit UAC approval and is separate from ordinary portable launch. Durable SQLite history, complete UI/E2E acceptance, fixed WebView2 packaging and clean-machine validation remain incomplete. Do not use this repository build to run production scripts.

## Intended portable layout

Extract the eventual `ScriptDeck-win-x64.zip` to a user-writable folder and run `ScriptDeck.exe` as a standard user. Application-owned configuration, images, scripts, logs, SQLite and WebView2 profile must remain beside the executable. The Tauri shell creates `config`, `data`, `images`, `scripts`, `log` and `tmp` beside the executable and fails on write denial. The normal launch remains unprivileged and does not register system components. Windows users may explicitly install the optional background scheduler from Settings; that action requests administrator approval, registers a Windows service, and leaves data in the chosen application folder. Uninstalling the service also requires approval. The service runs under its own low-privilege virtual account. The WebView2 profile has not yet been proven portable; the overall data-location requirements are not fully met.

Ordinary launch remains portable: no automatic installer, UAC prompt or service registration. By default schedules are stored but do not execute. From Settings, a user may explicitly request installation of the scheduler service; Windows then prompts for administrator approval. Cron jobs execute only while that Windows service is running, not in the UI process. The service runs as the low-privilege `NT SERVICE\ScriptDeck` virtual account, reads the deck from the app folder, and starts with Windows. Removing it is also an explicit elevated action. The service path currently has CI compile/smoke coverage but has not yet passed manual install/uninstall and clean-VM security acceptance; treat it as experimental. Windows PowerShell 5.1 and cmd are system dependencies. WebView2 Fixed Version bundling and clean-machine support are pending; no offline launch claim is made yet.

## Получение проверенной CI-сборки

После успешного GitHub Actions прогона откройте **Actions → CI → нужный запуск → Artifacts** и скачайте `ScriptDeck-win-x64-<commit SHA>`. Внутри лежат `ScriptDeck.exe`, README, лицензии и `SHA256SUMS.txt`. Это тестовый EXE без установщика и без вложенного WebView2 Fixed Runtime; для запуска требуется совместимая установленная среда WebView2. Это ещё не portable ZIP из плана.

## Development

Requirements: stable Rust (rustfmt and clippy), Node.js as specified by the frontend lockfile, and on Windows the Tauri prerequisites plus WebView2 runtime.

```sh
cargo generate-lockfile       # required while Cargo.lock is not committed
cargo fmt --all
cargo test -p deck-core -p deck-runner -p deck-scheduler --locked
cd frontend
npm ci
npm run build
cd ..
cargo check -p scriptdeck --locked
cargo clippy -p deck-core -p deck-runner -p deck-scheduler --all-targets --locked -- -D warnings
npm run tauri:build           # Windows: builds the native EXE (no installer)
```

Windows-native build and package acceptance are not available in every environment. See [`AGENTS.md`](AGENTS.md), [`harness/README.md`](harness/README.md), and [`harness/observations.md`](harness/observations.md) for verified status and gaps.

## Security

Manual scripts execute with the current user's permissions; service-scheduled scripts execute under the restricted virtual service account and are not sandboxed. Never execute imported or unreviewed scripts automatically. The optional service requires its data folder to remain at the registered path and accessible to the service account.

## License

MIT. See [`LICENSE`](LICENSE). Dependency notices are tracked in [`THIRD-PARTY-NOTICES.md`](THIRD-PARTY-NOTICES.md); Rust dependency notices must be generated before distribution.
