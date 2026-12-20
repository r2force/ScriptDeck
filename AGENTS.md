# Agent guide — ScriptDeck

ScriptDeck is a portable Windows x64 desktop app built with Rust, Tauri 2, React and TypeScript. Russian is the product language. The product specification is `plan/rust/public/ScriptDeck-plan.md`; UI reference assets and the demonstrative React mock are under `plan/rust/`. The mock is not production IPC or execution code.

## Current layout

- `crates/deck-core`: serializable domain types, validation, portable paths, JSON persistence.
- `src-tauri`: Tauri application and narrow IPC commands.
- `frontend`: React/Vite interface.
- `harness/`: durable implementation notes, known gaps and test recipes.
- `plan/rust/`: roadmap, reference UI and source design; do not delete these.

## Commands

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cd frontend && npm ci && npm run build && npm test
```

Windows packaging and WebView2 acceptance must be run on Windows. A successful Vite build is not evidence of a working native app. Keep secrets, user scripts, local data, runtime downloads, and release artifacts out of Git. Package only an explicitly reviewed allowlist. Do not represent the UI mock as secure script isolation: child scripts run with the current user's rights.

## Safety and portable data

All app-managed files must stay below the folder containing `ScriptDeck.exe`; derive paths from `current_exe()`, never cwd. Fail clearly if the folder cannot be written; never silently fall back to AppData or TEMP. Never execute unreviewed imported scripts automatically. IPC must accept a saved button ID for execution, not arbitrary source supplied by the WebView. Keep command output out of persistent history. Validate paths, bounds, schema versions and cron before persistence or execution.

## Workflow

Work on the active Arena branch. Record discovered build issues, deviations from the plan, and verified commands in `harness/`. Verify with Rust, frontend and Windows checks separately, and state unavailable checks explicitly. Never claim the portable ZIP or WebView2 has passed until an unpacked artifact has been exercised on a clean Windows VM.
