# ScriptDeck harness

Permanent memory for agents working on the Rust migration. Read this file and `observations.md` before changing architecture.

- `observations.md`: status, known gaps, and verified observations.
- `recipes.md`: build, test, and packaging recipes.
- Product requirements: `plan/rust/public/ScriptDeck-plan.md`.
- Visual reference/mock: `plan/rust/` (demo-only; do not treat mock behavior as implementation).

Keep notes factual. Mark a check as passed only with the command/environment and result. Rust and Windows integration require a suitable toolchain/Windows runner; frontend-only checks do not validate native IPC or execution.
