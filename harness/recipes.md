# ScriptDeck · воспроизводимые проверки

Команды по отдельности из корня репозитория в PowerShell. Проверять `$LASTEXITCODE` сразу после каждой внешней команды; при ошибке остановить соответствующую последовательность. Записать `git rev-parse HEAD`, `git status --short`, ОС, `node -v`, `npm -v`, для native — `rustc -Vv` и `cargo -V`. Для полной проверки: Windows x64, MSVC Build Tools, Windows SDK, Rust stable с rustfmt/clippy, актуальный Node 22.x (для зависимостей использовать 22.22.2 или новее в ветке 22), WebView2 для dev/smoke. Не устанавливать службы на машине разработки.

## F · frontend

```powershell
npm --prefix frontend ci
npm --prefix frontend test
npm --prefix frontend run build
```

Выполнять F до проверки Tauri: `frontend/dist` — вход для production app. `npm --prefix frontend run dev` даёт browser demo, не native IPC. Native dev после установки frontend — `npm run tauri:dev` из корня. `npm --prefix frontend audit` — отдельный сетевой отчёт, не функциональный тест. Не применять автоисправления зависимостей попутно.

## R · Rust

Подготовка lock один раз для R и W: проверить `git ls-files -- Cargo.lock`. Если отслеживаемый файл отсутствует на диске — остановиться, не перегенерировать его. Если в этой ревизии lock ещё не под контролем версий и его нет на диске, для локальной проверки повторить нынешний bootstrap CI: `cargo generate-lockfile`. Записать факт незакреплённого разрешения и `Get-FileHash Cargo.lock`. Не перетирать существующий lock. После принятия lock в Git генерация не нужна. Изменять lock только в согласованной задаче зависимостей.

```powershell
cargo fmt --all -- --check
cargo test -p deck-core -p deck-runner -p deck-scheduler -p deck-history --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
```

Если fmt уже красный на базе, отметить отдельно и выполнить независимые тесты; не переформатировать весь проект в функциональном PR. CI проверяет формат через `--check` и поднимает clippy по всему workspace c `-D warnings`; lock закоммичен, `cargo generate-lockfile` выполняется только когда файла нет. На других ОС не считать пропущенные cfg(windows) тесты выполненными.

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
