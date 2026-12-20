# Recipes

## Windows development build

Run from repository root, with stable Rust + rustfmt/clippy and Node 22 installed:

```powershell
cargo generate-lockfile       # only before Cargo.lock is committed/after dependency edits
cargo fmt --all
cargo test -p deck-core -p deck-runner -p deck-scheduler --locked
cd frontend
npm ci
npm run build
cd ..
cargo check -p scriptdeck --locked
cargo clippy -p deck-core -p deck-runner -p deck-scheduler --all-targets --locked -- -D warnings
npm run tauri:build           # Release EXE, --no-bundle; run from repository root
```

Tauri's CLI must start at repository root so it discovers `src-tauri/tauri.conf.json`; frontend commands are routed to `frontend/`. The config requires `frontend/dist`, so build the frontend before cargo checking the Tauri binary. Windows-only APIs require Windows checks; this project is currently Windows-first.

## Frontend only

```sh
cd frontend
npm ci
npm test
npm run build
npm audit
```

When served in a browser outside Tauri, the UI falls back to demo `localStorage` state and simulated runs. In the Tauri app, definitions are stored in the portable deck JSON; execution history is currently in-memory and is not the planned durable SQLite log.

## Optional Windows service acceptance (manual, clean VM)

Use an isolated standard-user Windows VM with PowerShell 5.1 and WebView2 available. Keep a copy of the portable app folder and test with a harmless script that writes a timestamp to a test file.

1. Launch normally; verify no UAC prompt and `sc query ScriptDeck` reports service absent.
2. In Settings choose **Установить службу**; cancel UAC and verify no service was registered. Repeat and approve UAC; verify the service binary is under Program Files, service account is `NT SERVICE\\ScriptDeck`, startup is automatic, status becomes Running, and a service run writes the expected test output.
3. Close the UI and verify a scheduled task still executes. Reopen UI; ensure only one execution happens for the occurrence. Stop/start the service from SCM and check status UI refreshes.
4. Use **Удалить службу**, cancel and approve UAC in separate attempts. Verify cancellation preserves the service, approval stops/deletes it and removes the installed service binary while preserving user configuration and scripts.
5. Test a path containing spaces and Cyrillic characters. Confirm ACL changes grant only required service access and that failed installation rolls back service registration and files.

Do not run this test on a production machine until the clean-VM checks above pass.

## Windows smoke and release acceptance

CI builds `target/release/ScriptDeck.exe` and smoke-launches it. This is only a process-start/portable-folder check, not a complete UI or security acceptance. The portable ZIP is not implemented yet. Before release, stage a pinned WebView2 Fixed Version runtime and reviewed licenses, generate sorted SHA256SUMS from an allowlist, ZIP once, extract into a fresh directory and run WebdriverIO/E2E on clean VMs as specified in `plan/rust/public/ScriptDeck-plan.md`. Never commit staging artifacts or runtime binaries.
