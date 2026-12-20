# AGENTS.md — инструкции для агентов в ScriptDeck

ScriptDeck — приложение для Windows (WPF + служба + администрирование). Проект пишется на C# (.NET 10).
Сборка и тесты настроены под Windows-раннер GitHub Actions. Перед работой прочитайте `harness/README.md`.

## Состав проекта

| Путь | Что это |
| --- | --- |
| `src/Desktop` | `ScriptDeck.exe` — панель кнопок (WPF) |
| `src/Service` | `ScriptDeck.Service.exe` — служба Windows, фоновые запуски по расписанию |
| `src/Admin` | `ScriptDeck.Admin.exe` — администрирование: установка/удаление службы, публикация расписания (UAC) |
| `src/Core` | общая модель, хранилище, публикация, cron |
| `src/Runner` | запуск скриптов (`ScriptRunner`), генерация `bootstrap.ps1` во временном каталоге |
| `tests/Unit`, `tests/WindowsIntegration` | юнит- и интеграционные тесты (интеграционные — только Windows) |
| `build/Pack.ps1` | публикация трёх exe, `SHA256SUMS.txt`, ZIP-пакет |
| `plan/PLAN.md` | спецификация проекта; `plan/src/*` — веб-макет, источник правды по вёрстке |
| `harness/` | память проекта: рецепты, грабли, отклонения от плана, TODO |

## Сборка

Локально нужен .NET 10 SDK на Windows (в окружении агента SDK может отсутствовать — см. «Проверка результата»).

```powershell
dotnet restore ScriptDeck.sln --locked-mode
dotnet build ScriptDeck.sln -c Release --no-restore
dotnet test tests/Unit/Unit.csproj -c Release --no-build
dotnet test tests/WindowsIntegration/WindowsIntegration.csproj -c Release --no-build   # только Windows
powershell -ExecutionPolicy Bypass -File .\build\Pack.ps1           # публикация в staging/ScriptDeck
powershell -ExecutionPolicy Bypass -File .\build\Pack.ps1 -Smoke    # плюс --smoke для Service и Desktop
```

Упаковка публикует `Desktop`, `Admin` и `Service` (`win-x64`, self-contained) в `staging/ScriptDeck` и пишет `SHA256SUMS.txt`.
Подпись включается переменной `ScriptDeckPublisherThumbprint`; `-RequireSignature` без неё завершится ошибкой.
Каталог `staging/` и `*.zip` в Git не коммитятся.

## Проверка результата сборки

Сборка считается успешной только если выполнено всё ниже:

1. `dotnet build ... -c Release` завершился с кодом 0 **и** в выводе нет `error CS`/`error MSB`.
2. Юнит-тесты проходят; интеграционные тесты проходят на Windows.
3. CI-прогон (единственная полная сборка, если локального SDK нет):
   ```bash
   git push origin <текущая ветка>
   gh workflow run ci.yml --ref <текущая ветка>          # либо дождаться push/PR-прогона
   gh run list --branch <текущая ветка> --limit 3
   gh run view <run-id> --log-failed                     # если упало
   gh api repos/r2force/ScriptDeck/check-runs/<job-id>/annotations --jq '.[].message'
   ```
   Зелёным считается job `build / test / package` со статусом `success` на нужном `headSha`
   (сверяйте `headSha` с `git rev-parse HEAD`, иначе вы смотрите старый прогон).
4. Для ошибок компиляции первая строка с `error CS…` — главная; остальные часто являются каскадом.
   Синтаксические ошибки (`CS1026`, `CS1056`, `CS1039`) компилятор показывает раньше семантических — исправляйте их первыми.

## Правила для агента

- **Не обходить ExecutionPolicy молча.** Запуск PowerShell панелью идёт через
  `powershell -NoProfile -NonInteractive -ExecutionPolicy Bypass -File <bootstrap>` (коммит `6b2fa7b`, по явному решению пользователя).
  Групповые политики этот флаг не переопределяют.
- **Конфликт с планом.** `plan/PLAN.md` стр. 24 требует соблюдать ExecutionPolicy. Это расходится с флагом `Bypass`.
  Конфликт не согласован (см. `harness/observations.md` → TODO). Не меняйте план и флаг без решения пользователя.
- **Проверять харнес на актуальность.** Перед тем как опираться на `harness/`, `SECURITY.md` или `README.md`,
  сверьте упомянутые имена (методы, файлы, сигнатуры) с кодом через `grep`. Например, `RunAsync` в `ScriptRunner`
  принимает `output` и `cancellationToken`; `RunWindow` больше не используется для ручного запуска.
  Если нашли расхождение — исправьте документ в том же коммите.
- **Новые грабли — в `harness/observations.md`** (раздел «Грабли»), планы и отклонения — там же.
- **Не выдумывайте API.** Проверяйте имена через `grep` в `src/` и тестах перед использованием.
- **Экранирование строк.** В интерполированных строках C# кавычки внутри `$"…"` пишутся как `"`, а не `\"`
  (`\"` внутри `{...}` — ошибка CS1056). Не генерируйте C# через вложенные heredoc без проверки результата.
- **Вёрстка.** Проверяйте тесную верстку во всех окнах и видах (`*.xaml`), а не только в одном месте.
- **Git.** Работайте только в текущей ветке, PR создавайте из неё. Не коммитьте `staging/`, `TestResults/`, секреты.
