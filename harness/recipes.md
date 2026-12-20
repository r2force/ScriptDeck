# Recipes

## Rust workspace

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

Run from repository root. Regenerate `Cargo.lock` after changing dependencies, review it, then commit it. Windows-only APIs must have non-Windows test guards so domain tests can run cross-platform.

## Frontend

```sh
cd frontend
npm ci
npm run build
npm test
```

The mock's `localStorage` data is demo content; production must call constrained Tauri commands and handle typed errors/loading states.

## Windows portable package (not yet implemented)

Package on `windows-2025` from a clean staging directory. Build the Tauri app without installer bundling, stage the pinned WebView2 Fixed Version runtime, app licenses, and required support files; generate sorted SHA256SUMS from the allowlist; ZIP once; extract into a fresh directory and run smoke/E2E. Do not publish until clean-VM portable checks in `plan/rust/public/ScriptDeck-plan.md` have passed. Never commit staging artifacts or runtime binaries.
