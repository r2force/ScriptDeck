# ScriptDeck · воспроизводимые проверки

Команды по отдельности из корня репозитория в PowerShell. Проверять `$LASTEXITCODE` сразу после каждой внешней команды; при ошибке остановить соответствующую последовательность. Записать `git rev-parse HEAD`, `git status --short`, ОС, `node -v`, `npm -v`, для native — `rustc -Vv` и `cargo -V`. Для полной проверки: Windows x64, MSVC Build Tools, Windows SDK, Rust stable с rustfmt/clippy, актуальный Node 22.x (для зависимостей использовать 22.22.2 или новее в ветке 22), WebView2 для dev/smoke. Не устанавливать службы на машине разработки.

## G · один общий прогон

```powershell
./scripts/check.ps1
```

```bash
./scripts/check.sh
```

Скрипт останавливается на первой ошибке. Частные шаги F/R/W ниже нужны для точечной отладки. Область скриптов разная: `check.sh` (Linux/macOS) выполняет `harness_check`, fmt, тесты и clippy только кросс-платформенных crates (`deck-core`, `deck-runner`, `deck-scheduler`, `deck-history`), затем frontend ci/test/build и, если установлен target `x86_64-pc-windows-gnu`, clippy по workspace для `cfg(windows)`-кода (без target печатает BLOCKED по windows-коду). `check.ps1` (Windows) выполняет `harness_check`, fmt, frontend ci/test/build, `cargo test --workspace --locked` и clippy по всему workspace.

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

CI состоит из шести jobs: `harness` (проверка целостности harness и отсутствия прямых `confirm`/`alert`), `format`, `audit`, `checks`, `visual` (юнит-тесты `scripts/visual-check.test.mjs` и контракт вёрстки в headless Chromium — не WebView2) и `vm-acceptance` (windows-2025: разбор `scripts/vm-acceptance.ps1` парсером PowerShell 5.1, `Plan`, `SelfTest` и негативный шаг — отказ `Run` на GitHub-hosted с кодом 2 без создания тестового корня — код 2 проверяется у дочерних запусков `powershell.exe -File scripts/vm-acceptance.ps1` (контракт скрипта), а сам шаг CI завершается явным `exit 0`/`exit 1`: обёртка `shell: powershell` исполняет файл шага через `powershell.exe -command`, и этот вход приводит выходные коды скрипта кроме 0/1 к 1 (проверено на раннере), так что «зелёность» шага нельзя выводить из exit-кода дочернего процесса напрямую; реальная установка службы в CI запрещена предохранителем). `format` работает на ubuntu-latest: ставит компонент `rustfmt` для активного тулчейна и выполняет `cargo fmt --all -- --check`; при расхождении чек красный, а шаг `publish the formatting diff` повторяет diff аннотацией `::error title=rustfmt::` рядом с чеком (аннотации не отменялись: их же использует `.github/workflows/lockfile.yml` — `::error title=Cargo.lock::` при рассинхроне lock-файла и force-push ветки `lock/<branch>` для подхвата maintainer'ом; разбирать расхождение всё равно локально теми же командами и `git diff`). `audit` (ubuntu-latest) прогоняет `npm audit --audit-level=high`; в YAML нет `continue-on-error`, поэтому падение audit делает job красным наравне с остальными — комментарий в YAML про «allowed to fail without blocking the build» описывает замысел F-17, а не фактическое свойство workflow; про обязательность чеков для слияния решает владелец репозитория, это не настройка workflow. `checks` (windows-2025) гоняет тесты четырёх crates и `cargo test -p scriptdeck --lib --locked`, frontend ci/test/build, clippy по всему workspace c `-D warnings`, `cargo check -p scriptdeck`, `npm exec --prefix frontend -- tauri build --no-bundle`, smoke-запуск EXE (проверяет папки `config`, `data`, `log`, `tmp`) и выгружает staging-артефакт `ScriptDeck-win-x64-<sha>`. Все actions закреплены полными SHA;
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

Smoke в отдельной чистой папке: скопировать только собранный `target/release/ScriptDeck.exe`, запустить обычным пользователем на Windows с WebView2. Проверить через 8 секунд процесс и созданные папки `config`, `data` (внутри `data/history` и `data/webview`), `log`, `tmp` — папки `images` и `scripts` больше не создаются (F-19), их отсутствие не дефект — и закрыть тестовую копию. Не использовать каталог с реальными данными. Это не доказательство работоспособности окна или ZIP.

## S / P · отдельные приёмки

- S: [служба](../.agents/skills/scriptdeck-service-check/SKILL.md). Для диагностики в PowerShell использовать `sc.exe query ScriptDeck`, не `sc`.
- P: [portable](../.agents/skills/scriptdeck-portable-check/SKILL.md). Нужен точный дистрибутив, а не Actions staging.
- Ручная приёмка на изолированной Windows VM со снимками (UAC Secure Desktop, системные диалоги, перезагрузка, сон, перевод часов/DST, перенос каталога, официальный ZIP): [vm-acceptance](vm-acceptance.md). Автоматический `Mode Run` там же — основа для S, но не заменяет шаги с человеком.

Если среды нет, вернуть BLOCKED и назвать конкретные непроверенные сценарии. Не включать содержимое пользовательских команд, логи вывода и локальные персональные пути в доказательства.
