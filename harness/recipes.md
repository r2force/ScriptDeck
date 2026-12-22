# ScriptDeck · воспроизводимые проверки

Команды по отдельности из корня репозитория в PowerShell. Проверять `$LASTEXITCODE` сразу после каждой внешней команды; при ошибке остановить соответствующую последовательность. Записать `git rev-parse HEAD`, `git status --short`, ОС, `node -v`, `npm -v`, для native — `rustc -Vv` и `cargo -V`. Для полной проверки: Windows x64, MSVC Build Tools, Windows SDK, Rust stable с rustfmt/clippy, актуальный Node 22.x (для зависимостей использовать 22.22.2 или новее в ветке 22), WebView2 для dev/smoke. Не устанавливать службы на машине разработки.

## G · один общий прогон

```powershell
./scripts/check.ps1
```

```bash
./scripts/check.sh
```

Скрипт останавливается на первой ошибке. Частные шаги F/R/W ниже нужны для точечной отладки.

### Проверка Windows-кода с Linux

`cfg(windows)` можно типизировать и линтовать без Windows (нужны `mingw-w64` и target):

```bash
rustup target add x86_64-pc-windows-gnu
npm --prefix frontend run build
cargo clippy --workspace --all-targets --locked --target x86_64-pc-windows-gnu -- -D warnings
```

Это только компиляция: тесты `windows_runner`, SCM и UI не выполняются, для них статус BLOCKED. GNU — не релизный target (MSVC), Windows CI не заменяется.

## F · frontend

```powershell
npm --prefix frontend ci
npm --prefix frontend test
npm --prefix frontend run build
```

Выполнять F до проверки Tauri: `frontend/dist` — вход для production app. `npm --prefix frontend run dev` даёт browser demo, не native IPC. Native dev после установки frontend — `npm run tauri:dev` из корня. `npm --prefix frontend audit` — отдельный сетевой отчёт, не функциональный тест. Не применять автоисправления зависимостей попутно.

## R · Rust

Подготовка lock один раз для R и W: проверить `git ls-files -- Cargo.lock` — файл отслеживается и лежит в Git (принят в `e0a0b81`). В CI нет шага генерации: все проверки идут с `--locked`. Локально при отсутствии файла на диске — восстановить из Git, не перегенерировать. Изменять lock только в согласованной задаче зависимостей.

```powershell
cargo fmt --all -- --check
cargo test -p deck-core -p deck-runner -p deck-scheduler -p deck-history --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
```

Если fmt уже красный на базе, отметить отдельно и выполнить независимые тесты; не переформатировать весь проект в функциональном PR.

CI состоит из jobs `harness` (проверка целостности harness и отсутствия прямых `confirm`/`alert`), `format`, `audit` и `checks`. `format` работает на
ubuntu-latest: `rustup show` (версию берёт из `rust-toolchain.toml`) и затем
`cargo fmt --all -- --check`. При расхождении это обычный красный чек с логом
rustfmt, патч аннотациями больше не отправляется: расхождение разбирается
локально теми же двумя командами и `git diff`. `audit` прогоняет `npm audit
--audit-level=high`. `checks` (windows-2025) поднимает clippy по всему
workspace c `-D warnings` после frontend build и сохраняет
`cargo test -p scriptdeck --lib --locked`. Все actions закреплены полными SHA;
версия Node задаётся в `frontend/package.json` (`engines`) и `.nvmrc`, версия
Rust — в `rust-toolchain.toml` и `[workspace.package] rust-version`. На других
ОС не считать пропущенные cfg(windows) тесты выполненными.

## W · Windows, Tauri и библиотека службы

После F и подготовки lock из R:

```powershell
cargo test -p scriptdeck --lib --locked
cargo check -p scriptdeck --locked
npm run tauri:build
```

Не запускать Tauri CLI из `frontend`: корневой npm script находит `src-tauri/tauri.conf.json`. Clippy по workspace (`cargo clippy --workspace --all-targets --locked -- -D warnings`) входит в CI. Проверить `git diff --check` и `git status --short`, в том числе lock. При изменениях Tauri сверить имена команд и сериализацию, проверить успешный и ошибочный путь в native-режиме.

Smoke в отдельной чистой папке: скопировать только собранный `target/release/ScriptDeck.exe`, запустить обычным пользователем на Windows с WebView2. Проверить через 8 секунд процесс и `config,data,images,scripts,log,tmp`, закрыть тестовую копию. Не использовать каталог с реальными данными. Это не доказательство работоспособности окна или ZIP.

## S / P · отдельные приёмки

- S: [служба](../.agents/skills/scriptdeck-service-check/SKILL.md). Для диагностики в PowerShell использовать `sc.exe query ScriptDeck`, не `sc`.
- P: [portable](../.agents/skills/scriptdeck-portable-check/SKILL.md). Нужен точный дистрибутив, а не Actions staging.

Если среды нет, вернуть BLOCKED и назвать конкретные непроверенные сценарии. Не включать содержимое пользовательских команд, логи вывода и локальные персональные пути в доказательства.
