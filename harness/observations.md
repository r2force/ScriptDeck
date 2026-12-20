# Наблюдения, отклонения и грабли

## Отклонения от плана (согласованные)

| # | Отклонение | Причина |
| --- | --- | --- |
| 1 | **Нет `packages.lock.json` / `--locked-mode`** (§8 требует). Restore в CI идёт обычный. | В авторском окружении нет доступа к nuget.org — lock-файлы не сгенерировать. TODO: после первой успешной сборки CI сгенерировать lock (`dotnet restore --use-lock-file`) и вернуть `--locked-mode` в workflow + `RestorePackagesWithLockFile=true`. |
| 2 | **Триггеры logoff/shutdown отсутствуют** (план §7 допускал). | Явное решение пользователя: не выполнять; в списке только ручной запуск, cron, вход, загрузка. |
| 3 | **Запуск через `bootstrap.ps1`-обёртку** (§4 говорит «прогоняем файл как есть»). | `powershell -File` + пользовательский UTF-8 без BOM: чтобы Cyrillic и коды выхода были корректны на любой локали, Runner пишет во временный каталог `bootstrap.ps1` (кодировка UTF-8 BOM, принудительная UTF-8-консоль, `$global:LASTEXITCODE=0; & 'script.ps1'; exit $LASTEXITCODE`), а пользовательский скрипт — отдельным `script.ps1`. На логику запуска не влияет. |
| 4 | **Доступ к каналу — managed ACL** (`NamedPipeServerStreamAcl`), а не P/Invoke SDDL из плана. | Проще и безопаснее; fallback-рецепт (SDDL `D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;IU)` + `PIPE_REJECT_REMOTE_CLIENTS` через `SafePipeHandle`) описан ниже, если типов не хватит. |
| 5 | **`ProgramStateDir` (`ProgramData\ScriptDeck\state`)** — отдельный подкаталог под буферы состояния службы (маркер загрузки, schedule_state SQLite). | Корень ProgramData должен быть RX для службы; запись — только в `state\`. |
| 6 | **Служба без `SessionLogoff/Shutdown`** (ServiceBase без `CanStop`-событий на logoff). | См. отклонение 2; `OnSessionChange` обрабатывает только `SessionLogon`. |
| 7 | **Консольные режимы `--smoke`/`--console`** сверх плана. | Нужны CI-проверке «приложение вообще стартует» без ручного клика. |
| 8 | **ServiceLogger: ротация 512 КБ → `.old`**, только метаданные. | Защита от разрастания; тела скриптов/вывод не логируются вовсе. |
| 9 | **`-ExecutionPolicy Bypass` при запуске `bootstrap.ps1`** (план §4 и прежний SECURITY.md запрещали флаг). | Пользовательский ноутбук с `Restricted`/`AllSigned` не запускал ни одну кнопку (ошибка «выполнение сценариев отключено»). Bypass действует только на процесс запуска; GPO по-прежнему главнее. Интеграционный тест переписан под эту модель. |

## CI-итерации

- **Локальной сборки нет**: нет dotnet SDK, nuget.org недоступен (allowed hosts:
  github.com, api.github.com, codeload.github.com, registry.npmjs.org, pypi.org,
  files.pythonhosted.org). Единственный способ проверить компиляцию — push → Actions.
- **Сырые логи Actions НЕЧИТАЕМЫ из песочницы**: `gh run view --log` и артефакты
  редиректятся на blob.core.windows.net (заблокирован). Единственные окна в ошибки:
  1) **annotations** check-run через `gh api .../annotations` — но GitHub обрезает их
     (наблюдалось ~10 failure на шаг);
  2) **`::error::`-аннотации**, которые воркфлоу печатает сам из вывода `dotnet`
     (регэксп ошибок CS/MSB/NETSDK/NU и строк Failed); подробности падений тестов
     склеиваются через `%0A` в одно сообщение — основной рабочий способ;
  3) **GITHUB_STEP_SUMMARY** дамп хвоста вывода — НЕ читается без логина на github.com,
     поэтому не полагаться.
- Цикл: комит → `git push` → `gh pr checks N --watch` → смотреть annotations →
  чинить → повтор. `--watch` может висеть часами на зависшем шаге — ставить
  watchdog'и в сами шаги/приложение (грабли №26).
- Тесты: TRX в артефакте `test-results-<sha>`.
- Таймауты: интеграционные тесты спят по 5–30 с (тайм-аут/отмена/мьютекс) —
  шаг «Windows integration tests» идёт ~1 мин; весь зелёный прогон ~2 мин.
- Артефакт зелёного прогона: `ScriptDeck-win-x64-<shortsha>` (~67 MB).

## Пинверсий и SHA (проверено через api.github.com, 2026-12)

| Что | Значение |
| --- | --- |
| actions/checkout | `3d3c42e5aac5ba805825da76410c181273ba90b1` # v7.0.1 |
| actions/setup-dotnet | `0f4a354dd5547a28c70b7853dbd95d5b67886e73` # v6.1.0 |
| actions/upload-artifact | `cf430e030ddbb5b0abf93d22962f4752f3646cd9` # v7.0.2 |
| softprops/action-gh-release | `b8fc24e13ab96efed5a0dd7ec0e96411a26065e3` # v3.1.0 |
| .NET SDK (global.json) | 10.0.100, rollForward latestPatch; в CI `dotnet-version: 10.0.100` |
| CommunityToolkit.Mvvm | 8.4.2 — **ручные `ObservableObject`/`RelayCommand`, source-gen НЕ подключён** |
| Cronos | 0.13.0 (`CronExpression.Parse`, `GetNextOccurrence(DateTimeOffset, TimeZoneInfo)`; local `DateTime` — исключение по дизайну) |
| Microsoft.Data.Sqlite | 10.0.0 |
| System.ServiceProcess.ServiceController | 10.0.0 |
| xunit 2.9.2 / runner.visualstudio 2.8.2 / Test.Sdk 17.11.1 | VSTest-стек (см. TODO про xunit v3) |
| lucide-static | 1.94.0, ISC → THIRD-PARTY-NOTICES |

## Грабли C# / WPF / .NET (не повторять!)

1. **Нет локальной сборки** — не пытаться `dotnet build`/`restore` в песочнице.
2. **`ref`-параметры нельзя захватывать лямбдами/локальными функциями (CS1628)** —
   выносить состояние в отдельный класс (`ScriptRunner.PumpState`).
3. **Не выдумывать имена API** — всегда открывать реальный файл
   (`CronExpressionAlias`, `RunRecord.Manual/Service`, `HistoryStore.GetRecent(buttonId:…)`,
   `DefinitionExport.IsInSync(json, json)` — были выдуманы и заменены на реальные).
4. **Локальные значения XAML бьют DataTrigger** — подсветка выделения в `SizeWindow`
   «не работала», пока `BorderBrush/Background` стояли как атрибуты на элементе;
   держать значения в Style-сеттерах.
5. **`Style` и `Button.Style`-элемент одновременно = ошибка дублирования свойства.**
6. **`UniformGrid.Rows` не биндится в голом виде** — только
   `{Binding Deck.Rows, RelativeSource={RelativeSource AncestorType=ItemsControl}}`.
7. **`ItemContainerGenerator.ContainerFromItem` = null до первого layout** —
   выборку ячеек делать и в `Loaded`.
8. **WPF `DialogResult=true` уже закрывает окно** — второй `Close()` лишний.
9. **`92vh` в WPF невалиден** — только числа (пиксели/DIP).
10. **Клик после перетаскивания срабатывал как запуск** — гасить Click флагом
    `_dragArmed` (см. `DashboardView.xaml.cs`).
11. **`Application.ShutdownMode=OnMainWindowClose` + отсутствие StartupUri** —
    окно нужно создавать вручную в `App.OnStartup`, иначе `--smoke` виснет вечно.
12. **XAML enum case-insensitive** (`Grid2X2` работает с `Grid2x2`), но лучше
    придерживаться PascalCase как в enum.
13. **`MessageBox` в WPF-коде без Owner** висит поверх; `DialogService` всегда
    ставит `Owner`.
14. **PowerShell ExecutionPolicy на CI** — свежий раннер windows-2025: эффективная
    политика `LocalMachine=RemoteSigned` (серверный дефолт), CurrentUser=Undefined.
    Тест `Restricted_Policy_...` ставит/возвращает `RemoteSigned` для CurrentUser;
    воркфлоу дополнительно имеет шаг «Allow script execution for integration tests».
15. **Кодировка**: OemCodec (CP_OEMCP + `WC_NO_BEST_FIT_CHARS`) в Core, unsafe P/Invoke —
    без пакета CodePages; валидатор cmd отклоняет символы, не представимые в OEM
    (эмодзи и т.п.).
16. **XML-комментарий в .csproj/.props/.xaml не может содержать `--`** (MSB4024) —
    «`--locked-mode`» в комментарии Directory.Build.props рухнул всю сборку;
    писать «locked-mode restore» без двойного дефиса.
17. **Указатели в сигнатурах P/Invoke требуют `unsafe` на самом методе**
    (CS0214): `private static extern unsafe int Foo(byte* p)` — `AllowUnsafeBlocks`
    в csproj не спасает сигнатуру.
18. **Коллекционный инициализатор `= { … }` работает только для массивов** (CS0622) —
    для `IReadOnlyList<T>`-поля писать `new List<T> { … }`.
19. **Именованный Mutex — ПОТОКОВЫЙ**: владение привязано к потоку, повторный
    `WaitOne` ТОГО ЖЕ потока проходит (рекурсия) → проверка «второй запуск = Rejected»
    молча не работала. Заменено на **именованный Semaphore(1,1)** (`Local\ScriptDeck.Run.{id}`):
    у семафора нет владельца-потока, `Release()` можно с любого потока; крах владельца
    уничтожает объект (handle close) → следующий `new Semaphore(1,1,…)` пересоздаёт со
    свободным слотом.
20. **Синхронизация поверх async на UI-потоке = вечная зависание**: `StatusPipeClient.Query`
    (`.GetAwaiter().GetResult()`) с `await` БЕЗ `ConfigureAwait(false)` — continuation
    ждёт Dispatcher, который заблокирован `GetResult()` → дедлок → окно не рендерится,
    `--smoke` висит. **Все await в библиотечном коде — с `.ConfigureAwait(false)`**;
    для GUI-коллекций продолжение возвращать на UI-поток явно (или дергать с UI).
21. **`StaticResource` внутри ControlTemplate/Style в merged-словаре ищет ключ
    ТОЛЬКО в своём словаре** (и его merged-детях), не в App.Resources →
    `XamlParseException: Cannot find resource named 'IconGeometryConverter'` на первом
    Measure. Converter, используемый шаблоном из `Styles.xaml`, регистрируется
    **внутри Styles.xaml** (дубликат в App.xaml не мешает).
22. **`CanPauseAndShutdown` не существует** у ServiceBase — есть
    `CanPauseAndContinue` и `CanShutdown` отдельно.
23. **В интерполяции тернарник с двоеточием требует скобок** (CS8361):
    `$"{(cond ? "a" : b)}"`.
24. **Имена типа и const не должны совпадать** (CS0102): const
    `JobObjectExtendedLimitInformation` vs nested struct того же имени →
    конст вынесен как `InfoClassExtendedLimit`.
25. **`Directory`/`File`/`Path` без `using System.IO`** — в WPF-проектах
    implicit usings почему-то НЕ включают System.IO (в Core — включают);
    все файлы Desktop/Admin с IO-типами имеют явный `using System.IO;`.
26. **Нет StartupUri → окно создаётся в `App.OnStartup` вручную**; для `--smoke`
    обязателен **watchdog** (60s → `Environment.Exit(1)`), иначе зависшее окно
    вечно держит CI-джоб.

27. **PowerShell 7 «отравляет» PSModulePath для powershell.exe 5.1**: CI-шаги и
    многие терминалы — это pwsh 7; унаследованный `PSModulePath` указывает на модули
    PS7, и 5.1 не может загрузить `Microsoft.PowerShell.Security`
    (`CouldNotAutoloadMatchingModule` → `Get/Set-ExecutionPolicy` падают, а на CI
    это роняло всю интеграцию). Лечится удалением `PSModulePath` из окружения
    дочернего процесса (`psi.Environment.Remove("PSModulePath")`) — 5.1 пересоберёт
    путь из реестра. Уже сделано в `ScriptRunner` и `PowerShellPolicy`.

## Наблюдения по архитектуре (факты, которые легко забыть)

- Панель хранит `deck.json` **только** в `%LOCALAPPDATA%\ScriptDeck`; повреждение →
  `deck.json.corrupt-<ISO-время>`, статус `Corrupted` → тост в UI, пример при пустом.
- Кнопки вне сетки после уменьшения **сохраняются**, но не отображаются (`DeckOps`).
- `DefinitionExport.Build` фильтрует `TriggerKind.Manual` и **сбрасывает Settings**
  (`new DeckSettings()`) — публикуются только фоновые задания.
- Admin находит пакет: сначала `..\Admin\` рядом с запускаемым exe (переносимый
  пакет), затем `C:\Program Files\ScriptDeck`.
- UAC-отказ даёт код выхода `-1` (Desktop показывает «Операция отменена»).
- Коды выхода Admin: `0` успех, `1` ошибка, `2` отмена пользователем;
  закрытие окна без действия в аргументном режиме = `1` (protocol in
  `Admin/MainWindow.xaml.cs`).
- Иконки: 50 штук, генератор `tools/gen-icons.py`, вход — распакованный
  `lucide-static` (npm tarball скачивается вручную, в CI не участвует).
- `--smoke` Desktop: стартует окно, через 3 с `Shutdown(0)`; исключение →
  `Shutdown(1)` + `Console.Error` (видно в annotations); watchdog 60 s → exit 1.
  `--smoke` Service: читает определения, считает scheduled, exit 0/1.
- **Runner вычищает `PSModulePath` из окружения дочерних powershell.exe/cmd.exe**
  (см. грабли про PS7→PS5.1; иначе на CI ломается Microsoft.PowerShell.Security).
- Гарантия одного запуска задачи = именованный Semaphore (грабли №19) + дедуп в
  SQLite со стороны службы (`TryReserve`).

## CI зелёный — статус

- [x] Первая полная зелёная сборка: run `50536977041`, артефакт
      `ScriptDeck-win-x64-cbad92b` (66.6 MB), все юнит- и интеграционные тесты прошли,
      smoke Service+Desktop зелёные.

## TODO / известные дыры

- [ ] `packages.lock.json` + `--locked-mode` (см. отклонение 1).
- [ ] После merge: включить required-reviewer на environment `release`
      (настраивается вручную в Settings → Environments — кодом не делается).
- [ ] При желании пользователя: xunit v3 (пока VSTest-стек из-за `Microsoft.NET.Test.Sdk`).
- [ ] Косметика: высота клетки могла бы зависеть от `vh` (макет `clamp(118px,10.7vh,156px)`) —
      в WPF сделана фиксированная 150 DIP.
- [ ] `harness/` дополнять по мере работы; перед merge — этот файл обновить.
- [ ] **Конфликт с планом (не согласован):** `plan/PLAN.md` стр. 24 требует соблюдать ExecutionPolicy
      и не обходить его; отклонение 9 (`-ExecutionPolicy Bypass`) решено пользователем. Решить: править план
      или откатить флаг. До решения не менять ни план, ни флаг молча.
- [ ] Кнопка «Службы»/Admin и верстка: `KeyEditorWindow.xaml`, `Admin/MainWindow.xaml`, `ScheduleView.xaml`,
      `PlanView.xaml` — проверить тесную верстку (не закрыто).
- [ ] Сборка `3e49f5f` падала на синтаксисе `DeckViewModel.cs` (лишний `\` перед `"—"`), исправлено; на CI не проверено.
