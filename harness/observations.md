# Migration observations and status

## Status (2026-12-20)

- The repository was advanced on `main` to include `plan/rust/public/ScriptDeck-plan.md` and `plan/rust` UI reference/mock. The mock contains demo-only state in browser localStorage and explicitly does not run commands or schedules. Do not call it a finished app.
- Replaced the C# project tree with a Rust workspace scaffold: `deck-core` models/validation/portable JSON persistence and a Tauri command shell. This is an incomplete migration, not release-ready.
- `cargo`/`rustc` are not available in the current authoring environment. Never claim cargo checks passed unless run in CI/Windows.
- Windows Tauri builds require `src-tauri/icons/icon.ico` even when installer bundling is disabled because `tauri-build` generates a Windows resource file. The first app compile check exposed this; a small project icon is now included.
- CI's `cargo generate-lockfile` must be invoked without `--workspace`; Cargo does not accept that option for this subcommand. Initial Windows CI caught this command error; verify the subsequent run through Actions before trusting the toolchain/test setup.
- Remaining blockers: connect React state to Tauri IPC; actual process execution, cancellation/job object, cron scheduler, SQLite history, safe image import, tray lifecycle, WebView2 fixed runtime inclusion/portable ZIP, Windows acceptance, and release workflow. Frontend mock currently remains demonstrative.

## Important portability note

`PortablePaths` resolves beside the executable and fails when it cannot create/write app directories. This is intentional: do not add AppData/TEMP fallback. Validate behavior on Windows, including atomic replacement (Windows rename semantics differ), permissions, paths with spaces/Cyrillic, and WebView2 runtime/profile location.

## Verification status

- Windows CI on commit `e40dc12` passed `cargo test -p deck-core`, `npm ci`, `npm run build`, and `cargo check -p scriptdeck`; the latter initially required `frontend/dist` to exist before Tauri macro expansion. Commit `ca60af0` passed all these plus `cargo clippy -p deck-core --all-targets -- -D warnings`.
- Tauri's build CLI must run from repository root, while npm dependencies live in `frontend/`; root scripts use `npm exec --prefix frontend -- tauri ...`. Starting the CLI from `frontend/` made it fail to find the Tauri project.
- Windows workflow run `50621672060` on commit `f2b57c7` passed: frontend `npm ci` + production build, four `deck-core` tests, Tauri `cargo check`, Release EXE build (`tauri build --no-bundle`), launch for 8 seconds, portable-folder creation, and core Clippy. This verifies build and basic process startup, not app features or packaging.
- CI now stages the tested EXE plus README/license notices and SHA256SUMS, then publishes an Actions artifact named `ScriptDeck-win-x64-<commit SHA>` (after a green job). It does not include WebView2 Fixed Runtime and is explicitly a test binary, not the final portable ZIP.
- No portable ZIP, WebView2 Fixed Version staging, WebdriverIO/E2E interaction, script execution, schedule, persistence-through-UI, or clean-VM acceptance has been implemented/run. The UI is still explicitly demo-only.
- CI currently generates `Cargo.lock` transiently (and uploads it); it is not committed. Make the lockfile reproducible in source before considering release.
- The current authoring environment has no local Rust toolchain; use Windows CI as the native compile verifier. Cargo.lock is generated in CI but is not yet committed; this must be fixed for reproducible locked builds before release.

Do not claim the whole app is accepted until the latest workflow is green and the portable Windows acceptance matrix in the plan has been exercised.
