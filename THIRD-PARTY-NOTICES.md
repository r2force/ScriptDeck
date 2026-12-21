# Third-party notices

The frontend uses the packages pinned in `frontend/package-lock.json`, including
React, Vite, TypeScript, Lucide React icons, Onest Variable font, Tailwind CSS
and Tauri JavaScript APIs/CLI. The Rust workspace pins roughly 440 crates in
`Cargo.lock` (Tauri 2, `windows-sys`, `serde`, `chrono`, `rusqlite`, `aes-gcm`,
`cron`); their licenses are recorded only in the lockfile today.

This file is **not yet a complete distribution notice**. To produce one from the
exact lockfiles:

```bash
cargo install cargo-about --locked
cargo about generate about.hbs -o THIRD-PARTY-NOTICES.md   # cargo config: crates/*, src-tauri
npx license-checker --production --json > frontend-licenses.json
```

Until that runs in CI and its output is committed, do not ship a release: the
listing above is not a license inventory, and the WebView2 Fixed Version runtime
license and hash are not recorded either. See `plan/rust/REVIEW.md` (F-18) for
the remaining checklist.
