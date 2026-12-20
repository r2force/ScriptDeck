# Recipes

## Windows development build

Run from repository root, with stable Rust + rustfmt/clippy and Node 22 installed:

```powershell
cargo generate-lockfile       # only before Cargo.lock is committed/after dependency edits
cargo fmt --all
cargo test -p deck-core --locked
cd frontend
npm ci
npm run build
cd ..
cargo check -p scriptdeck --locked
cargo clippy -p deck-core --all-targets --locked -- -D warnings
npm run tauri:build           # Release EXE, --no-bundle; run from repository root
```

Tauri's CLI must start at repository root so it discovers `src-tauri/tauri.conf.json`; frontend commands are routed to `frontend/`. The config requires `frontend/dist`, so build the frontend before cargo checking the Tauri binary. Windows-only APIs require Windows checks; this project is currently Windows-first.

## Frontend only

```sh
cd frontend
npm ci
npm run build
npm audit
```

The mock's browser `localStorage` content is demo data, not the native deck store or execution history.

## Windows smoke and release acceptance

CI builds `target/release/ScriptDeck.exe` and smoke-launches it. This is only a process-start/portable-folder check, not a complete UI or security acceptance. The portable ZIP is not implemented yet. Before release, stage a pinned WebView2 Fixed Version runtime and reviewed licenses, generate sorted SHA256SUMS from an allowlist, ZIP once, extract into a fresh directory and run WebdriverIO/E2E on clean VMs as specified in `plan/rust/public/ScriptDeck-plan.md`. Never commit staging artifacts or runtime binaries.
