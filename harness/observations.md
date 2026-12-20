# Migration observations and status

## Status (2026-12-20)

- Current work is on `arena/42fa4554-scriptdeck`. Native Tauri UI loads/saves JSON deck data, runs manual PowerShell/cmd scripts on Windows, supports cancellation/timeouts and captures stdout/stderr. Cron execution exists only in the opt-in Windows service. JSON settings and in-memory UI history are not the planned durable SQLite history.
- Runner now sets PowerShell `$ErrorActionPreference = 'Stop'` before executing the saved command so PowerShell non-terminating errors fail instead of appearing successful. Windows runtime behavior still requires native Windows execution tests.
- README is now a user guide (Russian); examples were extracted to `frontend/src/button-examples.json`. New-button form styling explicitly exposes checkbox and dark input text.
- Verified locally: `cd frontend && npm ci && npm test -- --run && npm run build` (5 frontend tests passed; TypeScript/Vite production build passed; npm audit reported zero vulnerabilities during npm ci).
- Not verified locally: Rust tests, formatting, clippy, native Tauri build, Windows packaging or Windows runtime. `cargo` is unavailable in this environment. `npm test` before `npm ci` failed because dependencies were not installed; after `npm ci` it passed.
- Manual run details now include the generated interpreter command and args, stdout/stderr, shell, launch source, exit code, timestamp, and duration in an in-memory event record. The main panel shows the latest run detail instead of the old latest-runs table; selecting a journal entry opens the same detail view. History remains in-memory only and service-scheduled runs are not yet fed into this UI journal.
- Grid now has persisted column and row settings plus button-size scaling. Rows constrain the visible grid area; overflow is scrollable.
- Cron editor has inline five-field guidance and an example. Schedule execution remains Windows-service-only.
- Still incomplete: durable SQLite run history; output/complete run metadata in persistent history; reliable completed service-run display; WebView2 Fixed Runtime and portable ZIP; WebdriverIO/E2E; clean-VM tests; service lifecycle/security acceptance; and final release acceptance matrix.

## Portability and service boundary

`PortablePaths` resolves beside the executable and fails when it cannot create/write app directories; do not add AppData/TEMP fallback. Normal launch remains standard-user. Installing the optional Windows service is a separate explicit system change requiring UAC. Moving the app folder after installation can break the service.

## Verification rules

- Do not infer product readiness from EXE compilation or process smoke tests.
- Record Windows Actions status against exact commit SHA before reporting success.
- Do not claim portable ZIP or WebView2 clean-machine acceptance until tested on Windows.
