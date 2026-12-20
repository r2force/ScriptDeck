# Migration observations and status

## Status (2026-12-20)

- Current branch: `arena/9ae947ba-scriptdeck`. Rust/Tauri code has been advanced beyond the initial scaffold, but the product is not release-ready.
- The React/Tauri UI now loads and saves deck definitions via native IPC, runs manual PowerShell/cmd scripts on Windows, supports cancellation/timeouts and output capture, and previews five-field cron expressions. Cron execution exists only in the Windows service; opening the UI never starts a local scheduler. JSON settings and in-memory manual-run history are not equivalent to the planned SQLite history.
- Regression coverage for new-button save, removal of plan/mockup links, live green service indicator and service-status UI refresh lives in `frontend/src/Deck.test.tsx` and runs as `npm test`. The Windows CI also runs the Tauri crate tests; the service-status polling process uses `CREATE_NO_WINDOW` to avoid repeated flashing console windows and stealing keyboard focus.
- An opt-in Windows scheduler service has been added in `src-tauri/src/windows_service.rs`. Settings has an Install Service action that invokes Windows `runas` (UAC) and, only after approval, copies the executable to Program Files, registers an auto-start SCM service under `NT SERVICE\ScriptDeck`, sets ACLs, and starts it. Uninstall is also elevated. Ordinary app launch does not register a service or request elevation. The service reads config from the app folder and runs scripts under its virtual service account.
- Service registration, account ACLs, UAC cancellation, stop/delete, boot startup and script execution as the virtual account have not yet been manually exercised on a clean Windows VM. Treat the service implementation as unverified until these are tested.
- Current Windows CI run `50635002825` for commit `9d34375` has passed Rust tests, frontend build and Tauri compile check; Release Tauri build is still running at the time of this note. Do not call the full workflow green until its run status is `success`.
- Previous Windows CI `50632801030` passed all steps (including Tauri release build, smoke launch, artifact staging and Clippy) for the pre-service HEAD `d1eef6b`. It verifies the basic runner/scheduler but does not verify service installation.
- The runner kills child-process trees with `taskkill`, has a hard timeout and bounds captured output. It is not a sandbox. Manual runs use the current user; background runs use the low-privilege virtual service account. Users must review scripts and ensure the app folder stays at the registered path after service installation.
- Cron weekday values are normalized from Unix convention (Sunday=0/7) to the parser's numbering. Missed occurrences over a short grace window are skipped. DST behavior, overlap across app/service transitions and sleep/resume require further tests.
- Frontend `npm run build` and `npm audit` pass locally; `npm audit` reported zero vulnerabilities. Local `cargo`/`rustc` are unavailable, so Windows CI is the Rust compiler/test authority.
- CI generates `Cargo.lock` transiently and uploads it; it is not committed. Reproducible locked builds still need a committed lockfile.
- Still incomplete: durable SQLite run history; reliable display of completed service runs in the UI; WebView2 Fixed Runtime staging and final portable ZIP; WebdriverIO/E2E interaction; clean-VM tests; safe import/export of scripts/images; tray lifecycle; complete installer rollback and permission restoration; and final acceptance matrix.

## Portability and service boundary

`PortablePaths` resolves beside the executable and fails when it cannot create/write app directories; do not add AppData/TEMP fallback. Normal launch remains standard-user and self-contained. Installing the optional Windows service is a separate, explicit system change that requires UAC and stores a service binary under Program Files while reading the configuration from the app folder. Moving that folder after installation can break the registered service; removal must be performed explicitly from Settings.

## Verification rules

- Do not infer product readiness from EXE compilation or the process smoke test.
- Record every Windows Actions run against its exact commit SHA and check final conclusion before reporting success.
- Do not merge to `main` until the full CI job and the Windows service lifecycle/security acceptance tests pass. No PR has been created yet.
