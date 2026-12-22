#!/usr/bin/env bash
# Общий прогон перед сдачей. Linux/macOS: Windows-тесты не выполняются.
set -euo pipefail
cd "$(dirname "$0")/.."
python3 scripts/harness_check.py
cargo fmt --all -- --check
cargo test -p deck-core -p deck-runner -p deck-scheduler -p deck-history --locked
cargo clippy -p deck-core -p deck-runner -p deck-scheduler -p deck-history --all-targets --locked -- -D warnings
npm --prefix frontend ci
npm --prefix frontend test
npm --prefix frontend run build
if rustup target list --installed 2>/dev/null | grep -qx x86_64-pc-windows-gnu; then
  cargo clippy --workspace --all-targets --locked --target x86_64-pc-windows-gnu -- -D warnings
else
  echo "BLOCKED: нет target x86_64-pc-windows-gnu — cfg(windows) код не проверен"
fi
