# ScriptDeck: результат ревью (база 12abc32)

- `overlay/` — новые и обновлённые файлы harness, скиллы, скрипты, CI и отчёт. Копировать в корень репозитория.
- `patches/0001-code-fixes.patch` — исправления кода с тестами.

## Как применить

```bash
git switch -c review-fixes
git apply --check patches/0001-code-fixes.patch   # пути: там, куда распакован архив
git apply patches/0001-code-fixes.patch
cp -a overlay/. .
git rm -r -q --cached node_modules
git add -A
scripts/check.sh          # Windows: scripts\check.ps1
```

PowerShell вместо `cp`: `Copy-Item -Recurse -Force <архив>\overlay\* .`, затем убедиться, что скопированы `.agents`, `.github`, `.gitignore`, `.ignore`.

`overlay` заменяет `AGENTS.md`, `harness/*`, `.gitignore`, `.github/workflows/ci.yml`: если `main` ушёл вперёд от 12abc32, переносите их через diff.

Начните с отчёта: `overlay/review/REVIEW-2026-12-22.md`. Отдельно нужно ваше решение по лицензии (N-02) и ручная проверка подтверждений в собранном приложении (N-01).

## Сторонние скиллы (не вложены, мной не проверялись)

- https://github.com/leonardomso/rust-skills — правила идиоматичного Rust.
- https://github.com/full-stack-skills/tauri-skills — набор по Tauri 2.

Перед подключением прочитайте содержимое и лицензию, берите только нужное: лишние скиллы расходуют контекст агента. Правила проекта из `AGENTS.md` важнее их советов.
