# Рецепты

## Генерация иконок

Иконки Lucide (ISC) конвертируются в `src/Desktop/Controls/IconGeometries.cs`
(`enum LucideIcon` + словарь `PathData` для WPF `StreamGeometry`):

```bash
# SVG-исходники: распаковать lucide-static-<ver>.tgz из npm (registry.npmjs.org)
tar -xzf lucide-static-*.tgz -C /tmp/lucide
LUCIDE_ICONS_DIR=/tmp/lucide/package/icons python3 tools/gen-icons.py
```

- Скрипт принимает `LUCIDE_ICONS_DIR` и `ICON_OUT` (по умолчанию — путь в репо).
- Список иконок задан в `ICONS` внутри скрипта — новая иконка добавляется туда
  (kebab-case имя файла в `package/icons`, имя члена enum — PascalCase).
- После генерации проверить, что новых членов enum хватает всем `Kind="..."`
  в XAML: `grep -rho 'Kind="[A-Za-z0-9]*"' src/Desktop --include=*.xaml | sort -u`.
- XAML разбирает enum через `EnumConverter` (регистр не важен: `Grid2X2` ≡ `Grid2x2`).

## Как проверить изменения (CI-итерации)

```bash
git add -A && git commit -m "..." && git push origin <ветка>
gh pr create --title "..." --body "..."
gh pr checks <номер> --watch        # статус сборки/тестов
# после красного: прочитать лог → починить → комит → пуш → смотреть снова
```

Каждый прогон: `dotnet restore` → `build -c Release` → unit-тесты (TRX) →
интеграционные тесты → `dotnet publish` трёх exe → `--smoke` Service и Desktop →
SHA256SUMS → артефакт `ScriptDeck-win-x64-<shortsha>`.

## Запуск скрипта вручную (из кода)

```csharp
var outcome = await ScriptRunner.RunAsync(
    button, RunSource.Manual, defaultWorkingDirectory,
    output: progressOrNull, cancellationToken: ct);
```

Классификация статусов: `cancel → Cancelled`, тайм-аут → `Timeout`,
exit 0 → `Success`, regex по выводу (en/ru ExecutionPolicy) → `PolicyBlocked`,
иначе → `Failed`; занятый мьютекс → `Rejected`; старт невозможен (нет каталога) → `Error`.

## Cron

`CronHelper` (5 полей, Cronos):

```csharp
CronHelper.TryValidate(expr, out var error, out var cron); // false = ошибка в error
var next = CronHelper.GetNextOccurrence(expr);              // DateTimeOffset? в локальной TZ
var list = CronHelper.GetNextOccurrences(expr, 5);          // для «ближайшие запуски»
var text = CronHelper.Describe(expr);                       // человекочитаемо, "" если невалидно
```

Валидатор: `CronHelper.TryValidate` — НЕ выдумывайте другие имена API
(см. observations.md, грабли «CronExpressionAlias»).

## Публикация расписания в службу

1. Desktop: `ScheduleViewModel.PublishCommand` → `DefinitionExport.Build(deck)`
   → атомарная запись `pending-publish.json` в LocalAppData →
   `ServiceAdminController.RunAdmin("publish", <путь>)`.
2. Admin (UAC): читает конверт, показывает полный список кнопок, по согласии
   `Installer.Publish` → валидация → запись `definitions.json`/`publisher.json`
   в `%PROGRAMDATA%\ScriptDeck\definitions\` + `icacls` (inheritance:r,
   SY/BA Full, SID публикатора Read, служба Read) → копии определений.
3. Служба: `DefinitionStore` подхватывает файлы по mtime, битый JSON →
   прошлая версия + запись в `service.log`.
4. Сверка: `DefinitionExport.IsInSync(localDeck, publishedJson)` (SHA-256 канонических
   байтов) — кнопка «Синхронизировать».

## ACL ProgramData (через Admin)

```text
ProgramData\ScriptDeck            : inheritance removed, SY F, BA F,
                                    NT SERVICE\ScriptDeck (OI)(CI)RX
ProgramData\ScriptDeck\state      : SY F, BA F, служба (OI)(CI)M
definitions\definitions.json      : inheritance:r, SY F, BA F, <SID публикатора> R, служба R
```

Синтаксис: `icacls <path> /inheritance:r /grant:r *S-1-5-18:(F) ...` —
SID вместо имён в мультиязычных системах (см. `Installer.cs`).

## Именованный канал

Клиент: `StatusPipeClient` (`Core/Ipc`) — `{v:1, cmd, limit}` ≤ 64 КБ,
ответ `{status, history?}` или `{error}`.
Сервер: `StatusPipeServer` — `NamedPipeServerStreamAcl` с DACL
(SY/BA FullControl, Interactive ReadWrite), fail-closed без publisher Sid,
сравнение impersonation SID с publisher.Sid.

## Новая иконка/статус в журнале

`JournalRowViewModel.MapStatus` → `(Text, LucideIcon, Brush)` — добавить ветку
при новом `RunStatus`.

## Сборка артефакта локально (когда есть SDK)

```powershell
dotnet publish src/Desktop/Desktop.csproj -c Release -r win-x64 --self-contained true -o staging/ScriptDeck
dotnet publish src/Service/Service.csproj -c Release -r win-x64 --self-contained true -o staging/ScriptDeck
dotnet publish src/Admin/Admin.csproj     -c Release -r win-x64 --self-contained true -o staging/ScriptDeck
# SHA256SUMS.txt: Get-FileHash по всем файлам кроме самого себя, формат "<hash> *<name>"
```

## Добавление нового вида (страницы)

1. `src/Desktop/Views/<Name>View.xaml` (+ code-behind, если есть обработчики).
2. Добавить в `MainWindow.xaml` в контейнер страниц + `DataTrigger` по `CurrentPage`.
3. Добавить константу в `AppPage`, пункт в `MainViewModel.NavItems`, заголовок в `PageTitle`.
4. Подвид-VM — в `MainViewModel`, команда `NavigateCommand` не меняется.
