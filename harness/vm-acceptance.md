# Приёмка ScriptDeck на изолированной Windows VM

Документ описывает три разных по силе уровня проверки. Не смешивать их в одно слово «принято».

1. **GitHub Actions CI (джоба `vm-acceptance`, раннер `windows-2025`)** — только синтаксический разбор в Windows PowerShell 5.1 (`[System.Management.Automation.Language.Parser]::ParseFile`), режимы `Plan` и `SelfTest` (включая `--op self-check` хелпера и проверку запрета флага `--service` в хелпере) и проверка того, что `Mode Run` на GitHub-hosted отклоняется кодом `2` и не создаёт тестовый корень. В этой джобе служба `ScriptDeck` НЕ создаётся, НЕ запускается, НЕ останавливается и НЕ удаляется.
2. **GitHub Actions CI (джоба `visual`, раннер `ubuntu-latest`)** — контракт вёрстки в **headless Chromium**, НЕ в WebView2 (`scripts/visual-check.mjs`). В нём `window.__TAURI_INTERNALS__` — синтетический мок с белым списком только читающих IPC-имён: ни Tauri-процесса, ни WebView2, ни системных диалогов, ни службы там нет.
3. **Изолированная тестовая Windows VM** — здесь проходят:
   - автоматический режим `Run` скрипта `scripts/vm-acceptance.ps1` (`-Mode Run -ConfirmIsolatedVm`) на выделенном тестовом корне с очисткой в `finally`;
   - ручные сценарии `M-01`…`M-10` по этой инструкции.

Репозиторий живёт на GitHub (`r2force/ScriptDeck`), CI — GitHub Actions (`.github/workflows/ci.yml`). GitLab CI в репозитории не настроен, файл `.gitlab-ci.yml` намеренно не создаётся.

Связанные процедуры:
- Навык S (служба): `.agents/skills/scriptdeck-service-check/SKILL.md`.
- Навык P (дистрибутив): `.agents/skills/scriptdeck-portable-check/SKILL.md`.
- Общие правила и формат строки приёмки: `harness/README.md` и `AGENTS.md`.
- Навигация и частные команды: `harness/README.md`, `harness/recipes.md`, границы доказанного: `harness/observations.md`.

---

## 1. Инварианты безопасности (не нарушать ни на одном шаге)

- **Не запускать проверки службы на рабочей машине разработчика или там, где стоит/была настоящая служба `ScriptDeck` или реальные панели.** `Run` сам отказывается, если служба `ScriptDeck` уже существует, если в `%ProgramFiles%\ScriptDeck` лежит `ScriptDeckService.exe`, если тестовый корень существует и непустой, или если корень лежит внутри `Program Files`, `Windows`, `ProgramData`, является сетевым путём или корнем диска. Эти проверки в коде — вторая линия защиты, а первая — осознанно изолированная тестовая ВМ со снимком.
- **Тестовый корень (`-Root` у `Run`) должен быть отдельной откатной лабораторией.** В конце `Run` скрипт в `finally` удаляет эту тестовую папку целиком (после того как внутри шага `A-09` доказал, что при удалении службы панель `config\deck.json` и журнал были сохранены). Не кладите в `-Root` файлы артефактов, собранные EXE или сами отчёты (`OutputDir` проверяется на непересечение с `Root`).
- **Хелпер `vm_harness.exe` — не панель и не служба.**
  - Хелпер намеренно НЕ принимает `--service`, `--install-service`, `--uninstall-service` (вернёт код `2`, `FORBIDDEN_FLAG=1`) и никогда не показывает `MessageBoxW` и не запрашивает `runas`/UAC.
  - Никогда не запускайте вручную из консоли `ScriptDeck.exe --service` (это режим диспетчера SCM) и `ScriptDeck.exe --install-service` (это внутренний повышенный помощник, который показывает итоговый `MessageBoxW` и работает через `verify_elevated_root`).
  - В `-SourceExe` передавайте только настоящий `ScriptDeck.exe` с поддержкой `--service` (скрипт проверяет имя файла строго `ScriptDeck.exe`, но это не отменяет правило: не переименовывайте хелпер в `ScriptDeck.exe`).
- **Права ACL руками не менять.** Во всех шагах выдачу и снятие прав выполняет только код `service_ops::install` / `service_ops::uninstall` (`icacls.exe` запускается внутри него, а не человеком). Человек не должен открывать свойства безопасности папки с кнопкой «Изменить» и нажимать что-то там.
- **Junction.** Все искусственные ссылки — только junction на заранее созданную синтетическую папку с файлом-маячком, лежащую внутри того же тестового корня. Никогда не направлять junction на реальные системные папки или данные. Снятие junction — только `Remove-JunctionLink` скрипта (`cmd.exe /d /c rmdir "..."` БЕЗ ключа `/s` и только при атрибуте `ReparsePoint`) и строго ДО остановки/удаления службы (потому что снятие прав сервиса `revoke_service_acl` отказывается работать, пока в корне остаётся reparse point, а обычный `Remove-Item -Recurse` на старых PowerShell опасен для ссылок). `taskkill` «на всякий случай» не используется.
- **Пароль журнала не попадает в командную строку (`argv`), переменные окружения и логи.** Автоматический скрипт пишет пароль побайтово (UTF-8) в pipe `StandardInput` дочернего процесса хелпера через `ProcessStartInfo` (`UseShellExecute = $false`, `RedirectStandardInput = $true`, `CreateNoWindow = $true`). Никогда не делайте `echo <пароль> | ...` через `cmd` и не вставляйте пароль в параметры командной строки. Для ручных проверок ниже есть готовая функция с `Read-Host -AsSecureString`.
- **Что можно записывать в отчёт/evidence (правило №4 `AGENTS.md`):**
  - Разрешено: `PASS` / `FAIL` / `BLOCKED`, `SHA`, `SHA256` файла дистрибутива, версия Windows и версия WebView2, булевы (`True`/`False`, `1`/`0`), перечисление состояния службы из API (`Running`, `Stopped` или строка `STATE=running`/`stopped`/`missing` из хелпера, которая получена вызовом Win32 `QueryServiceStatus`, а не разбором текста `sc`), счётчики из вывода хелпера (`MATCH`, `OK_CODE0`, `CANCELLED`, `TIMED_OUT`, `NONZERO`, `SRC_SCHED`, `SKIPPED`, `NEWEST_OK_TS`, `BYTES`, длина файла-маячка в байтах), номера строк внутренних сбоев скрипта, ссылки на JSON-отчёты в `-OutputDir`.
  - **Запрещено** выкладывать в отчёт, логи, CI summary и evidence: содержимое `stdout`/`stderr` запусков команд, текст команд кнопок и `executed_command`, расшифрованные записи журнала (`RunDetails`), тексты ошибок запуска скриптов, любые пароли/секреты/ключи, содержимое `history.key` или `data/service/journal.secret`, сырые сообщения `icacls`, `sc`, вывод `Get-Acl` целиком, персональные данные профиля пользователя.
  - Скриншоты делать только так, чтобы в кадр не попали пароль (поля пароля — `type="password"`, но всё равно проверяйте кадр) и содержимое пользовательских скриптов/папок. Экран UAC (Secure Desktop) снимается фактом «на Secure Desktop появился запрос: да/нет», обычный снимок экрана на Secure Desktop не требуется.

---

## 2. Эфемерный GitHub `windows-2025` против личной ВМ со снимками

Почему CI прогоняет только `Plan`/`SelfTest`, а установку, UAC, диалоги, сон и офлайн — человек на своей ВМ:

| Возможность | Эфемерный GitHub-hosted `windows-2025` | Личная снимковая ВМ (Hyper-V, VMware, VirtualBox) |
|---|---|---|
| Синтаксис PS 5.1 (`Parser.ParseFile`), `Plan`, `SelfTest` скрипта и хелпера | Да, доступно и включено в CI (`vm-acceptance`) | Да, но ручное выполнение там не заменяет CI и наоборот |
| Автотесты Rust без `#[ignore]` (`service_ops` fake SCM, `Scheduler` fake clock) | Да (`checks` в CI на `windows-2025`) | Да |
| `Mode Run` с реальной записью `ScriptDeck` в SCM и папку `%ProgramFiles%\ScriptDeck` | **Запрещено предохранителем скрипта** (`GITHUB_HOSTED_FORBIDDEN`, код 2 — есть негативный шаг в CI) и не используется в CI | Да, но только при условиях `-ConfirmIsolatedVm`, повышенной консоли, пустом/новом тестовом корне и отсутствии службы `ScriptDeck` до начала |
| UAC на живом **Secure Desktop**, клик «Да»/«Нет» человеком, ввод учётных данных администратора | Ненадёжно/невозможно гарантировать интерактивный Secure Desktop без заранее настроенного сеанса | Да: обычный пользователь в интерактивной консольной сессии (не Session 0), включённый Secure Desktop |
| Диалоги WebView2 и `tauri-plugin-dialog` (системный выбор папки, нативные `open`/`confirm` плагина; синхронный JS `window.confirm` не используется) | Здесь не проверяются (`visual` на `ubuntu-latest` использует мок без WebView2) | Да: окно Tauri реально рисуется WebView2 и вызывает нативные модальные окна Windows |
| Откат к чистому состоянию после сломанной установки/переноса папки/сброса пароля | Не нужно/недоступно как снимок: машина эфемерна и выбрасывается целиком, но человек там не наблюдает рестарт/состояние после сна | **Снимки ВМ до и после каждого деструктивного блока** с откатом в любой момент |
| Перезагрузка ВМ с закрытым окном и проверка автозапуска службы | Не выполняется нашим CI | Да (`M-06`) |
| Сон / гибернация и пробуждение ВМ | Недоступно для тестирования планировщика реального времени на CI | Да (`M-07`, через меню виртуализатора «Сон/Приостановить» или режим сна гостевой ОС) |
| Управляемый перевод часов и проверка перехода DST | Системные часы на общем CI трогать нельзя | Да (`M-08`), при **выключенной** синхронизации времени с хостом виртуализации и синхронизации `w32time` (вернуть откатом снимка) |
| Чистая ВМ **без Evergreen WebView2**, полностью **без сети**, Fixed runtime `runtime/WebView2`, точный release ZIP и `SHA256SUMS` (`P`) | Нет: GitHub-hosted образ содержит Evergreen, сеть отключить по-настоящему нельзя, CI публикует staging `--no-bundle`, а не финальный ZIP с Fixed runtime | Да (`M-10`), на отдельном офлайн-снимке без Evergreen и при наличии у владельца точного релизного ZIP с Fixed runtime |

Вывод: зелёная джоба `vm-acceptance` в CI означает только «скрипт синтаксически годен для PS 5.1, его внутренние предохранители и разбор вывода работают, хелпер собирается, `Plan` пишет план, `SelfTest` проходит, `Run` на CI не сработал». Она **не** принимает службу по S и **не** проверяет окно, UAC или ZIP.

Политика S и P остаётся в силе без послаблений:
- Жизненный цикл службы не объявляется принятым без навыка S (`scriptdeck-service-check/SKILL.md`). Автоматический `Run` — удобная и повторяемая основа для S на изолированной ВМ, но блоки S, требующие человека на Secure Desktop, открытия UI без UAC, и т.д., закрываются шагами `M-01`…`M-09` и сверкой с навыком S.
- `P` проверяется **только** на точном официальном ZIP (`ScriptDeck-win-x64.zip`), который будет опубликован, по `scriptdeck-portable-check/SKILL.md` (`M-10`). Текущий артефакт CI `ScriptDeck-win-x64-${{ github.sha }}` — распакованный staging (`ScriptDeck.exe`, документация, `SHA256SUMS.txt` в формате `"<hash>  <имя>"`), собранный через `tauri build --no-bundle`. В нём нет `.zip`-архива как целого и нет папки Fixed runtime `runtime/WebView2/msedgewebview2.exe`. Поэтому с ним сценарий `P` (и `M-10`) — **всегда BLOCKED**, пока владелец не даст настоящий релизный ZIP.

---

## 3. Подготовка на личной снимковой ВМ

### 3.1 Что поставить и как настроить снимок

1. Тестовая ВМ (Windows 10/11 x64 или Windows Server 2025 по профилю проверки; для `P` по шагу P плана и на поддерживаемых версиях Windows из плана, включая Windows 10). Внутри репозитория и `harness` специфичные номера билдов не выдумываются — запишите реальную версию `Win32_OperatingSystem` (номер build и редакцию можно записать в колонку «ОС и версии» строкой вида «Windows 11 x64, сборка …, WebView2 …» — без серийных номеров лицензии и логинов пользователей).
2. Службы `ScriptDeck` в SCM **нет** до начала. Проверка без сырого вывода `sc`:
   ```powershell
   $svc = Get-Service -Name 'ScriptDeck' -ErrorAction SilentlyContinue
   if ($null -eq $svc) { 'SERVICE_ABSENT=True' } else { 'SERVICE_ABSENT=False' }
   ```
   Ожидается `SERVICE_ABSENT=True`. Если `False` — стоп: эта ВМ не подходит для приёмки, разберитесь через снимок или пересоздайте ВМ, не удаляя чужую службу скриптами.
3. Обычный (не администратор) тестовый пользователь ВМ (`Standard user`) для интерактивной сессии в шагах `M-01`…`M-04`. Пароль администратора ВМ известен человеку, потому что нажатия на UAC делает человек.
4. В локальной политике безопасности (или параметрах UAC): UAC включён, поведение для пользователей от обычного токена показывает повышение на защищённом рабочем столе (**Secure Desktop**). Службу `ConsentPromptBehaviorUser` / Secure Desktop для проверки не ослаблять; не ставить политику «Автоматически запрашивать без подтверждения».
5. Для `P` (`M-10`): отдельная «чистая» ВМ, созданная из снимка ДО установки Evergreen WebView2 (на свежей клиентской Windows 10 без встроенного Evergreen проверить отсутствие `msedgewebview2` в системных каталогах Edge/WebView2 и в списке установленных приложений), сетевая карта ВМ отключена в настройках гипервизора **до** входа в систему и остаётся отключённой до конца `M-10`. Браузер Edge или установщик WebView2 для «помощи» не ставить: иначе тест Fixed runtime обесценивается.

### 3.2 Сборка файлов, которые переносятся на ВМ

Сборка выполняется на машине сборки с Rust toolchain из `rust-toolchain.toml` (`1.100.1`) и Node 22 (рекомендованная `22.22.2`, по `engines`):
```powershell
# Из корня checkout ScriptDeck.
npm --prefix frontend ci
npm --prefix frontend run build
npm run tauri:build
cargo build -p scriptdeck --example vm_harness --locked
```

Результат сборки (путь `target` у workspace в корне репозитория):
- `target\release\ScriptDeck.exe` — приложение с режимом `--service` (сборка `tauri build --no-bundle`). Для проверок службы в `Run` и для UI-кнопок подходит (WebView2 нужен только графическому окну; `--service` стартует сервисную ветку `main()` до создания WebView).
- `target\debug\examples\vm_harness.exe` — тестовый помощник приёмки. Подгружает код библиотеки `scriptdeck` и крейты `deck-core`, `deck-history`, без `tauri` WebView, SCM трогает только командами `query-state`/`install`/`uninstall` по явному вызову.

Перенесите на ВМ в **отдельную папку артефактов вне тестового `-Root`** (чтобы `finally` очистки `Run` их не удалил), например `C:\SD-Artifacts\` или папку в профиле тестового пользователя `%LOCALAPPDATA%\SD-Artifacts`. Оставьте в папке хелпера и панели свои отчёты — в тестовый `-Root` их не копируйте.

---

## 4. Автоматический режим `Run` на изолированной ВМ

### 4.1 Как запустить

Для `Run` нужна консоль **PowerShell 5.1**, запущенная от имени администратора на изолированной ВМ (один UAC при открытии самой консоли администратором принимает человек заранее; сам `vm-acceptance.ps1` окна UAC не открывает и `ScriptDeck.exe --install-service` не вызывает — он вызывает `service_ops::install`/`uninstall` через хелпер напрямую).

Получить `-SourceExe` можно из собранного пакета релиза CI после проверки `SHA256SUMS.txt` (`checks` собирает настоящий `ScriptDeck.exe` через `tauri build --no-bundle` — для службы и `Run` этого достаточно, но это по-прежнему не `P`), либо из локальной сборки `npm run tauri:build`. Проверка хешей набора из пакета CI (если брали артефакт Actions) — до передачи файла в `Run`.

Пример запуска в открытой повышенной консоли (переменные заданы отдельными строками специально, чтобы не смешивать скобки выражений с синтаксисом внешних программ в PS 5.1):

```powershell
# Проверка среды до запуска: мы не на GitHub-hosted и службы нет.
$onGitHub = ($env:RUNNER_ENVIRONMENT -eq 'github-hosted') -or ($env:GITHUB_ACTIONS -eq 'true')
if ($onGitHub) { throw 'Run запрещён на GitHub-hosted' }

$scriptPath = 'C:\SD-Repo\scripts\vm-acceptance.ps1'   # путь к скрипту из проверяемого checkout/SHA
$harnessExe = 'C:\SD-Artifacts\vm_harness.exe'
$sourceExe  = 'C:\SD-Artifacts\ScriptDeck.exe'         # настоящий ScriptDeck.exe, не хелпер
# Можно оставить кириллицу и пробел в пути — кнопка использует относительный ASCII tmp\<имя>,
# а хелпер передаёт root как параметр пути:
$labRoot    = Join-Path $env:LOCALAPPDATA 'SD-VM-Лаборатория тестовая'
$outDir     = 'C:\SD-Artifacts\vm-run-report'
if (Test-Path -LiteralPath $outDir) {
    # Если старая папка отчётов мешает, используйте новое имя папки для каждого прогона.
    $outDir = Join-Path 'C:\SD-Artifacts' ('vm-run-report-' + (Get-Date -Format 'HHmmss'))
}

powershell.exe -NoProfile -ExecutionPolicy Bypass -File $scriptPath -Mode Run -ConfirmIsolatedVm -HarnessExe $harnessExe -SourceExe $sourceExe -Root $labRoot -OutputDir $outDir
$runExit = $LASTEXITCODE
'RUN_EXIT_CODE=' + [string]$runExit
```

Параметры скрипта (можно передавать дополнительно в конец строки):
- `-CronWaitSeconds 150` (по умолчанию 150; допустимо снижать только зная, что cron `* * * * *` в `Scheduler` планируется строго на следующий будущий слот `next_after(now)` — то есть слот в текущую секунду, если минута уже началась, не запустится, ожидание следующей минуты занимает до ~60 с плюс время запуска процесса). Минимальное осмысленное значение для проверок расписания — от `90` секунд.
- `-StopTimeoutSeconds 30` (по умолчанию 30 — верхняя граница ожидания `STATE=stopped` после `Stop-Service`; внутри службы остановка делает `dispatcher.stop()` и `wait_finished(10s)`).
- `-Strict`: для `Run` не нужен (любой `FAIL` шага или неполная очистка уже даёт код `1`), для `Plan` проверяет только сохранность файла плана. В `SelfTest` ошибка любой самопроверки всегда даёт ненулевой код (`1`), если `-HarnessExe` явно передан, но файла не существует — `SelfTest` падает на `ST-HARNESS-EXE-MISSING`; если `-HarnessExe` вообще не передан, `SelfTest` выполняет только проверки скрипта без хелпера (строка `ST-HARNESS-SKIPPED-NOT-GIVEN` в отчёте, в CI хелпер передаётся обязательно).

### 4.2 Коды возврата и `run-report.json`

| Код выхода | Значение |
|---|---|
| `0` | Все 9 автоматических шагов `A-01`…`A-09` — `PASS`, очистка подтверждена (`Cleanup.ServiceAbsent=true`, `Cleanup.LabRootRemoved=true`, `Problems` пуст), `Verdict=PASS`. Ручные `M-01`…`M-10` в `Run` не исполняются и в отчёте помечены `NOT_RUN_IN_SCRIPT`. |
| `1` | Хотя бы один шаг `FAIL`, или возникла внутренняя ошибка (`A-UNEXPECTED` с указанием только номера строки), или очистка не смогла убрать службу / остатки тестового корня. Откатите ВМ к снимку (политика навыка S — вернуть снимок даже при неудаче). |
| `2` | `Verdict`/`Status` = `REFUSED_BY_GUARDS` — сработали предохранители до любого изменения диска или SCM. Тестовый корень `$labRoot` НЕ создаётся, служба НЕ трогается. Причины в массиве `GuardIssues` (только коды, без текстов путей/ошибок). |

Коды в массиве `GuardIssues` (`run-report.json`):

| Код | Что не так и что делать человеку |
|---|---|
| `CONFIRM_ISOLATED_VM_REQUIRED` | Не передан `-ConfirmIsolatedVm`. Передать только на изолированной тестовой ВМ. |
| `WINDOWS_REQUIRED` | Не Windows (`service_ops` и SCM рассчитаны на Windows). |
| `ADMIN_REQUIRED` | Консоль не повышена (`WindowsPrincipal` без роли Administrators). Открыть PowerShell от имени администратора на ВМ. |
| `GITHUB_HOSTED_FORBIDDEN` | Переменная `RUNNER_ENVIRONMENT=github-hosted` или `GITHUB_ACTIONS=true`. На GitHub-hosted `Run` запрещён всегда. |
| `PREEXISTING_SCRIPTDECK_SERVICE` | В SCM уже есть служба `ScriptDeck`. Стоп: не трогать её, перейти на чистый снимок ВМ. |
| `PREEXISTING_PROGRAM_FILES_INSTALL` | Уже есть `%ProgramFiles%\ScriptDeck\ScriptDeckService.exe` (например, прошлая ручная попытка вне `Run`). Не запускать `Run` поверх чужой/старой установки: очистить через свой ручной сценарий на ВМ и вернуть снимок. |
| `ROOT_NOT_EMPTY_OR_REPARSE` | `-Root` уже существует и непустой (или это reparse point). Передать новый несуществующий или пустой путь. |
| `UNSAFE_ROOT_PATH` | Корень является корнем диска, UNC-путём (`\\server\...`), содержит подстановочные `*`/`?` или лежит в `Program Files` (включая `Program Files (x86)` и `Common Program Files`), `Windows` (`windir`) или `ProgramData`, либо совпадает с ними. Указать отдельный путь в `%LOCALAPPDATA%` или `%TEMP%`. |
| `SOURCE_EXE_MUST_BE_SCRIPTDECK_EXE` | Имя файла в `-SourceExe` не `ScriptDeck.exe` (например, передали хелпер). Указать настоящий `ScriptDeck.exe`. |
| `SOURCE_EXE_NOT_FOUND` / `HARNESS_EXE_NOT_FOUND` | Файл не существует по пути. |
| `OUTPUTDIR_OVERLAPS_ROOT` | Папка отчётов лежит внутри `-Root`, равна ему или содержит `-Root` (иначе `finally` удалил бы отчёты). Вынести `-OutputDir` из `-Root`. |

### 4.3 Что именно делает каждый шаг `A-01`…`A-09` и почему ожидается именно такой результат

| ID | Что делает скрипт | Ожидается (критерий `PASS`) | Опора в исходниках (факт кода; наличие кода не означает, что шаг уже пройден на ВМ) |
|---|---|---|---|
| `A-01` | Создаёт новый пустой корень без папок данных (`journal.secret` нет) и вызывает `--op install` | Код `3`, `OK=0`; служба `missing` (`query-state` через Win32 API); `data\service\journal.secret` отсутствует; `ScriptDeckService.exe` в Program Files отсутствует; ACE виртуального аккаунта на тестовом корне — 0 (правки ACL не начинались) | Гейт `journal_secret::exists` в `service_ops::install` стоит до создания `install_dir`, копирования EXE, `sc create` и `grant_service_acl` (unit-тест `install_refuses_without_a_journal_password` в `src-tauri/src/service_ops.rs`) |
| `A-02` | Передаёт случайный пароль в `stdin` в `--op init-journal` (тот же `Journal::set_password`, что и форма «Задать пароль»); затем `journal-summary` с неправильным паролем и с правильным | `init-journal` код `0`, `OK=1`, `PASSWORD_SET=1`, `SEALED_KEY=1` (DPAPI на машине ВМ создал `data/service/journal.secret`), `KEYRING_FILE=1`; чужой пароль отвергнут (`UNLOCK=0`, ненулевой код); правильный даёт `UNLOCK=1` | `Journal::set_password` выводит ключ из пароля (`history.key`) и запечатывает копию ключа для службы через DPAPI `CRYPTPROTECT_LOCAL_MACHINE` (`src-tauri/src/journal.rs`, `src-tauri/src/journal_secret.rs`) |
| `A-03` | Удаляет пустую папку `log` внутри тестового корня, создаёт синтетическую цель `junction-synthetic-target` с `sentinel.txt` и junction `<root>\log` → на эту цель. Вызывает `install` | `install` отклоняет (`код 3`, `OK=0`) при проверке reparse; `log` удаляется первым через `rmdir` без `/s`; sentinel цели остался; после отката `install` служба `missing`, `ScriptDeckService.exe` отсутствует; ACE сервиса на корне — 0 (`icacls` до цикла проверок не дошёл) | `grant_service_acl` сначала вызывает `ensure_no_reparse_in_tree` для корня, `data/history`, `tmp` и `log` до любого `icacls`; при ошибке `grant_service_acl` в `install` отрабатывает ветка `let _ = sc delete`, `remove_installed_files` (`src-tauri/src/service_ops.rs`). Сам rollback-вызов `revoke_service_acl` из-за junction падает молча (`let _ =`), но раз `icacls` ещё не запускался, прав сервиса нигде не выдано |
| `A-04` | Вызывает `install` настоящим `ScriptDeck.exe` на тестовый корень с уже заданным паролем журнала | Код `0`, `OK=1`, `SERVICE_EXE=1`, `VERSION_MATCH=1`, `ROOT_MARKER_MATCH=1` (содержимое `version.txt` совпадает с версией пакета, `root.txt` — с каноническим путём корня); `query-state` `running` и Win32 `QueryServiceStatus` = `Running` (как в `ServiceState::as_str()`: строки `running`, `stopped`, `missing`); `StartMode` = `Auto` (`Win32_Service`); строка запуска содержит `--service`, `--root` и наш тестовый путь (проверяются только булевы, сама строка не пишется в отчёт); процесс службы принадлежит SID `S-1-80-…` виртуального сервисного аккаунта; ACL по SID: на корне, `config` и `data\service` — чтение/выполнение (`RX`) без прав записи (`0x2,0x4,0x10,0x40,0x100,0x10000` не выставлены), на папку `data` тоже нет записи, а на `data\history`, `tmp`, `log` есть запись (`M`) | `service_ops::install`, `grant_service_acl`, `InstallLayout` (`ScriptDeckService.exe`, `version.txt`, `root.txt`), тесты `clean_install_reports_success_only_after_running` и `service_modify_rights_go_to_history_tmp_log_and_not_to_data_or_webview` в `src-tauri/src/service_ops.rs` |
| `A-05` | Сохраняет панель с одной кнопкой `tick` (`Add-Content` строки метки в `tmp\<marker>` относительно рабочей папки `.` = корня, `cron` строго `* * * * *`, `elevated=0`): сначала ревизия с `enabled=0` (чтобы в `.json.bak` ушла выключенная копия!), затем через 2 с с `enabled=1`. Ждёт появления файла-маячка и читает журнал агрегатами через хелпер с паролем в stdin | Сохранения `OK`, маркер `<root>\tmp\<marker>` появился (`Test-Path`, служба смогла писать в `tmp`); `journal-summary` для этого UUID кнопки: код `0`, `UNLOCK=1`, `OK_CODE0 >= 1` и `SRC_SCHED >= 1` (запуск сделала служба по расписанию, источник `Расписание`, а не вручную из UI — окна UI вообще нет) | `build_test_deck` в `src-tauri/examples/vm_harness.rs` (relative `tmp\<name>` + `working_dir="."` важно при кириллице в пути root); цикл службы `src-tauri/src/windows_service.rs` (загрузка панели по штампу mtime+size и `scheduler.poll`, запись `run_record` в `HistoryStore` под ключом, который служба расшифровала через `journal_secret`); `crates/scheduler/src/lib.rs` |
| `A-06` | Пытается сохранить новую кнопку `elevated=1, enabled=1, cron="* * * * *"` | `save-deck` возвращает код `4` (`EXIT_VALIDATE_REJECTED`) и `VALIDATE_REJECT=1`; прежний `deck.json` на диске не изменён (`read-deck` даёт `OK=1`, `RECOVERED=0`, `ENABLED_CRON=1` от прежней кнопки `A-05`); служба остаётся `running`; у нового `button-id` `MATCH=0` в журнале. То есть панель валидатором не пускает кнопку «от администратора» в cron и служба не может устроить незримый запрос UAC в Session 0 | `Deck::validate()` в `deck_core` вызывается и в `run_save_deck` до `save_deck` (поэтому диск не трогается), и в `save_deck` (`crates/deck-core/src/lib.rs`), а в цикле службы есть вторая линия защиты `record_failure` для `button.elevated` в `src-tauri/src/windows_service.rs` |
| `A-07` | Портит `config\deck.json` (`--op corrupt-deck` — `.bak` не трогает). Ждёт строку восстановления в `log/service.log` (проверка только булевой строкой фиксированной фразы, текст лога в отчёт не попадает), проверяет `Running` и `read-deck`, затем «сохранение пользователем» через `save-deck` с `enabled=0` и `cron=none` | Служба остаётся `running`; в `log/service.log` появилась фраза `Панель восстановлена из резервной копии` (`True`); `read-deck` на битом файле: `OK=1`, `RECOVERED=1`, `BAK_EXISTS=1`, причём `ENABLED_CRON=0` (в `.bak` из `A-05` ревизия с выключенной кнопкой!). После сохранения пользователем: `OK=1`; на диске появился `config\deck.json.corrupt` (битый файл сохранён для диагностики), `deck.json` снова валиден (`RECOVERED=0`, `ENABLED_CRON=0`), `.bak` не перезаписан битым JSON (`BAK_EXISTS=1`); служба остаётся `running` | В `src-tauri/src/windows_service.rs` ветка `Ok(loaded) if loaded.recovered` пишет в лог «Панель восстановлена из резервной копии: расписания не запускаются, пока панель не сохранена пользователем» и вызывает `scheduler.poll(&[], now)` — восстановленные расписания не стартуют сами до сохранения человеком (уже в следующей ветке `Ok(loaded)` есть проверка `panel_recovered` с записью «Панель сохранена пользователем…»). В `crates/deck-core/src/lib.rs` `load_deck_detailed` читает `.bak` «без изменения диска», а `save_deck` только исправный `deck.json` копирует в `.bak`, а нечитаемый переименовывает в `deck.json.corrupt` |
| `A-08` | Сохраняет долгую кнопку `long` (`sleep 120` между двумя строками в тот же маркер, `timeout-seconds 180`, `cron "* * * * *"`, сначала `enabled=0`, затем `enabled=1`). Ждёт, пока в маркере последней строкой появится ровно `started-<tag>` (это наш синтетический маркер, не вывод пользователя — в отчёт идёт только булев `1`/`0`). Затем `Stop-Service -Force` и опрашивает `query-state`, затем агрегаты журнала | `started` обнаружен в пределах `-CronWaitSeconds`; служба перешла в `stopped` в пределах `-StopTimeoutSeconds` (по умолчанию 30 с); `journal-summary` по UUID этой длинной кнопки: код `0`, `UNLOCK=1`, `CANCELLED >= 1` (отмена зафиксирована в зашифрованном журнале). Строки «finished» не требуется (процесс снят при STOP). Время в секундах фиксируется в `Code` шага (`stopSec`) | Флаг `cancel` `RunManager` в `crates/runner/src/lib.rs` выставляет `cancelled = true` при отмене и убирает дерево процесса через Job Object (тест `cancellation_is_observed_and_duplicate_run_is_rejected` в `crates/runner/tests/windows_runner.rs`); обработчик STOP в `src-tauri/src/windows_service.rs` переводит службу в `StopPending`, отключает приём новых запусков (`dispatcher.stop()`), ждёт ограниченного завершения (`wait_finished(10s)`) и записывает результат в `history` до выхода в `Stopped` |
| `A-09` | Вызывает `--op uninstall --root <root>` хелпером (при уже остановленной в `A-08` службе ветка `Stopped` пропускает повторный `sc stop`) и проверяет остатки | Код `0`, `OK=1`, `SERVICE_EXE_GONE=1`, `ROOT_TXT_GONE=1`; `query-state` даёт `STATE=missing` (`missing`); в папке установки нет ни `ScriptDeckService.exe`, ни `version.txt`, ни `root.txt` (папка `Program Files\ScriptDeck` убирается через `remove_dir` только если она пуста — чужие файлы в ней не удаляются); в `GetAccessRules` с явным типом `SecurityIdentifier` не осталось ни одного ACE под SID сервиса на корне, `config`, `data`, `data\history`, `data\service`, `tmp`, `log`. При этом файлы `config\deck.json`, `config\deck.json.bak` и база `data\history\history.db` СОХРАНЕНЫ (это доказывается до того, как `finally` удалит всю тестовую папку для чистоты ВМ) | `service_ops::uninstall` (`src-tauri/src/service_ops.rs`): определяет `acl_root` по `root.txt` (или берёт переданный путь запасным), переводит в `Stopped` (если не `Stopped`), `sc delete`, ожидает `Missing`, снимает права через `revoke_service_acl` (`icacls /remove` с ключами `/T /C /L`) и удаляет только файлы службы, сохраняя данные пользователя. Unit-тесты `uninstall_stops_deletes_and_cleans_up`, `version_file_tracks_installed_binary_and_uninstall_removes_it` в `src-tauri/src/service_ops.rs` |

Что `Run` **не** доказывает (нужны ручные блоки ниже):
- Не открывает графическое окно Tauri/WebView2, не проверяет стили, шрифты, диалоги и вкладки окна.
- Не проверяет UAC на Secure Desktop под обычным пользователем (ни для ручной кнопки «от администратора», ни для кнопок «Установить службу»/«Удалить службу» в UI).
- Не перезагружает ВМ, не усыпляет и не будит её, не двигает системные часы и часовой пояс, не переносит каталог `root` в новое место после установки (`root.txt` и `binPath` после переноса проверяются руками в `M-09`).
- Не проверяет поставку `P` и Fixed WebView2 (для этого нужен точный финальный ZIP и чистая офлайн-ВМ без Evergreen — `M-10`).
- После `Run` не остаётся панели для ручного осмотра: она целой проверена в шаге `A-09`, а сам тестовый каталог `-Root` стирается `finally` для чистоты машины. Для проверки «после удаления службы панель осталась и открывается в UI» выполните ручной блок `M-05`.

---

## 5. Инструменты для ручных шагов (безопасный вывод, без утечек)

### 5.1 Как смотреть статус службы без `sc query` текстом и без локализации

Вариант 1 — через хелпер (Win32 `QueryServiceStatus`, строки `running`, `stopped`, `missing`):
```powershell
$hv = 'C:\SD-Artifacts\vm_harness.exe'
& $hv --op query-state
```
Вывод хелпера (`KEY=...`) безопасен сам по себе и не содержит текстов ошибок Windows.

Вариант 2 — через PowerShell cmdlet (значение перечисления состояния):
```powershell
$s = Get-Service -Name 'ScriptDeck' -ErrorAction SilentlyContinue
if ($null -eq $s) { 'STATE=missing' } else { 'SERVICE_ENUM=' + $s.Status.ToString() }
```
Выводит `STATE=missing` или `SERVICE_ENUM=Running` / `Stopped` и т.п. Не копируйте в evidence вывод команды `sc query`/`sc qc` целиком.

### 5.2 Безопасные функции для ручных шагов: пароль скрыто через stdin, на выходе только `KEY=VALUE`

Вставьте один раз в окно консоли PowerShell 5.1 на ВМ в пользовательской сессии (журнал принадлежит конкретному тестовому корню `<root>`). Функции ниже не показывают введённый пароль, не кладут его в argv, стирают расшифрованную строку в конце и печатают ТОЛЬКО строки формата `KEY=VALUE` хелпера плюс служебные `INIT_EXIT`/`HARNESS_EXIT`. Первая — `Invoke-JournalSummarySafe` — чтение счётчиков журнала:

```powershell
function Invoke-JournalSummarySafe {
    param(
        [Parameter(Mandatory = $true)][string]$HarnessPath,
        [Parameter(Mandatory = $true)][string]$TestRoot,
        [string]$ButtonId = 'any',
        [long]$SinceUnix = 0
    )
    $secure = Read-Host -Prompt 'Пароль журнала (не отображается)' -AsSecureString
    $bstr = [Runtime.InteropServices.Marshal]::SecureStringToBSTR($secure)
    $plain = $null
    $p = $null
    try {
        $plain = [Runtime.InteropServices.Marshal]::PtrToStringBSTR($bstr)
        $psi = New-Object System.Diagnostics.ProcessStartInfo
        $psi.FileName = $HarnessPath
        $argsText = ('--op journal-summary --root "{0}" --button-id "{1}"' -f $TestRoot, $ButtonId)
        if ($SinceUnix -gt 0) {
            $argsText = $argsText + ' --since-unix ' + $SinceUnix.ToString([Globalization.CultureInfo]::InvariantCulture)
        }
        $psi.Arguments = $argsText
        $psi.UseShellExecute = $false
        $psi.CreateNoWindow = $true
        $psi.RedirectStandardInput = $true
        $psi.RedirectStandardOutput = $true
        $psi.RedirectStandardError = $true
        $p = New-Object System.Diagnostics.Process
        $p.StartInfo = $psi
        [void]$p.Start()
        $outTask = $p.StandardOutput.ReadToEndAsync()
        $errTask = $p.StandardError.ReadToEndAsync()

        $bytes = [System.Text.Encoding]::UTF8.GetBytes($plain + "`n")
        $stream = $p.StandardInput.BaseStream
        $stream.Write($bytes, 0, $bytes.Length)
        $stream.Flush()
        $p.StandardInput.Close()

        $okExit = $p.WaitForExit(45000)
        if (-not $okExit) { try { $p.Kill() } catch { }; [void]$p.WaitForExit(5000) }
        $text = $outTask.GetAwaiter().GetResult()
        # stderr (errTask) намеренно отбрасываем — в консоль и evidence не переносим.
        foreach ($line in @($text -split "`r?`n")) {
            if ($line -match '^[A-Z0-9_]+=[A-Za-z0-9_.:\-]{0,64}$') { Write-Output $line }
        }
        Write-Output ('HARNESS_EXIT=' + [string]$p.ExitCode)
    } finally {
        $plain = $null
        if ($bstr -ne [IntPtr]::Zero) { [Runtime.InteropServices.Marshal]::ZeroFreeBSTR($bstr) }
        if ($null -ne $p) { $p.Dispose() }
    }
}
```

Как пользоваться:
- Для общего агрегата по кнопкам/проверки пароля: `Invoke-JournalSummarySafe -HarnessPath 'C:\SD-Artifacts\vm_harness.exe' -TestRoot $manualRoot` (`ButtonId` по умолчанию `any`).
- Для конкретного `button-id` (UUID кнопки тестовой панели) передайте `-ButtonId '<GUID>'`. Для изоляции интервала времени вычислите время начала окна в секундах Unix **один раз ДО** события:
  ```powershell
  $since = [DateTimeOffset]::UtcNow.ToUnixTimeSeconds() - 2
  # ... действие ...
  Invoke-JournalSummarySafe -HarnessPath $hv -TestRoot $manualRoot -ButtonId $btnId -SinceUnix $since
  ```
  Хелпер отбирает записи по `row.started_at.timestamp() >= since-unix` и `row.button_id == button-id` (когда передан UUID вместо `any`), берёт до 5000 последних строк через `HistoryStore::list(5000)` и считает суммарные счётчики. Поля `LOCKED` и `SKIPPED` относятся к чтению самим хелпером через `HistoryStore` под открытым ключом (`LOCKED=0`, при исправном ключе `SKIPPED=0` — зашифрованные службой строки читаемы). Если `journal.db` ещё не создан, хелпер честно выводит `DB_EXISTS=0` и нулевые счётчики при `UNLOCK=1` (разблокировка проверена по `history.key`).

Пояснение про `LOCKED` у `journal-summary` (не перепутать с блокировкой журнала в окне GUI):
- Хелпер открывает `HistoryStore` напрямую ключом, разблокированным вашим паролем через `KeyRing`, поэтому для хелпера отсутствие открытой сессии UI (`journal` в окне панели) не является препятствием.
- В окне панели понятие «Заблокировать» относится к `Journal` внутри процесса GUI: пока владелец не ввёл пароль в UI, список записей UI закрыт (`Журнал зашифрован`), а завершённые ручные запуски из GUI могут ждать в памяти (`pending` в статусе журнала). Служба читает свой отдельный `journal.secret` и ведёт журнал сама. Эти разные механизмы проверяются в разных шагах (`M-03` — в окне UI; `M-06` — служба пишет в журнал без открытия окна).

Функция `Invoke-InitJournalSafe` — задание пароля журнала тестового корня тем же кодом, что использует UI (`--op init-journal`; пароль вводится скрыто и передаётся в `stdin` хелпера, в выводе только `KEY=VALUE` и `INIT_EXIT`):

```powershell
function Invoke-InitJournalSafe {
    param([string]$HarnessPath, [string]$RootPath)
    $sec = Read-Host -Prompt 'Задайте тестовый пароль журнала (не отображается)' -AsSecureString
    $bstr = [Runtime.InteropServices.Marshal]::SecureStringToBSTR($sec)
    $plain = $null; $p = $null
    try {
        $plain = [Runtime.InteropServices.Marshal]::PtrToStringBSTR($bstr)
        $psi = New-Object System.Diagnostics.ProcessStartInfo
        $psi.FileName = $HarnessPath
        $psi.Arguments = ('--op init-journal --root "' + $RootPath + '"')
        $psi.UseShellExecute = $false; $psi.CreateNoWindow = $true
        $psi.RedirectStandardInput = $true; $psi.RedirectStandardOutput = $true; $psi.RedirectStandardError = $true
        $p = New-Object System.Diagnostics.Process; $p.StartInfo = $psi
        [void]$p.Start()
        $outT = $p.StandardOutput.ReadToEndAsync(); $errT = $p.StandardError.ReadToEndAsync()
        $bytes = [Text.Encoding]::UTF8.GetBytes($plain + "`n")
        $st = $p.StandardInput.BaseStream; $st.Write($bytes, 0, $bytes.Length); $st.Flush()
        $p.StandardInput.Close()
        [void]$p.WaitForExit(60000)
        foreach ($ln in @(($outT.GetAwaiter().GetResult()) -split "`r?`n")) {
            if ($ln -match '^[A-Z0-9_]+=[A-Za-z0-9_.:\-]{0,64}$') { Write-Output $ln }
        }
        Write-Output ('INIT_EXIT=' + [string]$p.ExitCode)
    } finally {
        $plain = $null
        if ($bstr -ne [IntPtr]::Zero) { [Runtime.InteropServices.Marshal]::ZeroFreeBSTR($bstr) }
        if ($null -ne $p) { $p.Dispose() }
    }
}
```

При успехе в выводе: `OK=1`, `PASSWORD_SET=1`, `INIT_EXIT=0`.

Функция `Get-JournalAggCounts` — те же счётчики журнала, что у `Invoke-JournalSummarySafe`, но возвращает Hashtable `Code`, `Ok`, `Match`, `Ok0`, `Src` для вычислений без ручного переписывания чисел с экрана (пароль запрашивается скрыто **один раз за вызов**; вызывайте вручную в нужные моменты и вводите пароль на скрытый запрос — автоматизации ввода паролей нет):

```powershell
function Get-JournalAggCounts {
    param([string]$HarnessPath, [string]$TestRoot, [string]$ButtonId)
    $result = @{ Code = -1; Ok = 0; Match = 0; Ok0 = 0; Src = 0 }
    $sec = Read-Host -Prompt 'Пароль журнала (не отображается)' -AsSecureString
    $bstr = [Runtime.InteropServices.Marshal]::SecureStringToBSTR($sec)
    $plain = $null; $p = $null
    try {
        $plain = [Runtime.InteropServices.Marshal]::PtrToStringBSTR($bstr)
        $psi = New-Object System.Diagnostics.ProcessStartInfo
        $psi.FileName = $HarnessPath
        $psi.Arguments = ('--op journal-summary --root "' + $TestRoot + '" --button-id "' + $ButtonId + '"')
        $psi.UseShellExecute = $false; $psi.CreateNoWindow = $true
        $psi.RedirectStandardInput = $true; $psi.RedirectStandardOutput = $true; $psi.RedirectStandardError = $true
        $p = New-Object System.Diagnostics.Process; $p.StartInfo = $psi
        [void]$p.Start()
        $outT = $p.StandardOutput.ReadToEndAsync(); $errT = $p.StandardError.ReadToEndAsync()
        $bytes = [Text.Encoding]::UTF8.GetBytes($plain + "`n")
        $st = $p.StandardInput.BaseStream; $st.Write($bytes, 0, $bytes.Length); $st.Flush()
        $p.StandardInput.Close()
        [void]$p.WaitForExit(45000)
        $result.Code = $p.ExitCode
        foreach ($ln in @(($outT.GetAwaiter().GetResult()) -split "`r?`n")) {
            if ($ln -match '^OK=1$') { $result.Ok = 1 }
            if ($ln -match '^MATCH=(\d+)$') { $result.Match = [int]$matches[1] }
            if ($ln -match '^OK_CODE0=(\d+)$') { $result.Ok0 = [int]$matches[1] }
            if ($ln -match '^SRC_SCHED=(\d+)$') { $result.Src = [int]$matches[1] }
        }
    } finally {
        $plain = $null
        if ($bstr -ne [IntPtr]::Zero) { [Runtime.InteropServices.Marshal]::ZeroFreeBSTR($bstr) }
        if ($null -ne $p) { $p.Dispose() }
    }
    return $result
}
```

Функция `Get-ServiceSidAceLeft` — считает только число оставшихся записей доступа (ACE) виртуального сервисного аккаунта `NT SERVICE\ScriptDeck` на тестовом корне и его подпапках: ни строк ACL, ни путей в выводе. SID вычисляется чистой математикой — SHA-1 от верхнего регистра имени службы в UTF-16LE, 5×uint32 little-endian (та же формула, что в `Get-ServiceSidText` скрипта `scripts/vm-acceptance.ps1`; SID не зависит от языка интерфейса Windows):

```powershell
function Get-ServiceSidAceLeft {
    param([Parameter(Mandatory = $true)][string]$RootPath)
    $bytes = [Text.Encoding]::Unicode.GetBytes('SCRIPTDECK')
    $sha1 = [Security.Cryptography.SHA1]::Create()
    $hash = $sha1.ComputeHash($bytes)
    $sha1.Dispose()
    $parts = @()
    for ($i = 0; $i -lt 20; $i += 4) { $parts += [BitConverter]::ToUInt32($hash, $i).ToString() }
    $svcSid = 'S-1-80-' + ($parts -join '-')
    $aceLeft = 0
    foreach ($rel in @('', 'config', 'data', 'data\history', 'data\service', 'tmp', 'log')) {
        $dir = if ($rel -eq '') { $RootPath } else { Join-Path $RootPath $rel }
        if (Test-Path -LiteralPath $dir) {
            $acl = [System.IO.Directory]::GetAccessControl($dir, [System.Security.AccessControl.AccessControlSections]::Access)
            $rules = $acl.GetAccessRules($true, $true, [System.Security.Principal.SecurityIdentifier])
            foreach ($r in $rules) { if ([string]$r.IdentityReference.Value -eq $svcSid) { $aceLeft = $aceLeft + 1 } }
        }
    }
    'SERVICE_SID_ACE_LEFT=' + [string]$aceLeft
}
```

Все четыре функции вставляются в консоль PowerShell 5.1 на ВМ один раз **до** первых ручных шагов, которые их вызывают; разделы ниже ссылаются на них по именам.

### 5.3 Безопасные фикстуры кнопок вручную через окно панели

Все команды фикстур ниже заранее написаны и безвредны: они создают или дописывают маленькую метку только в папку `tmp` своего тестового корня (никаких сетевых вызовов, реестра, служб, удаления файлов или `cmd /c` на системные пути). Рабочая папка кнопки — `.` (по умолчанию в панели `dir` = `.`, которая резолвится в корень данных приложения `PortablePaths.root`). Проверяем результат только фактом существования файла (`Test-Path`) и его размером (`Length`), не выкладывая текст.

Команды для редактора кнопки (PowerShell):
- Фикстура ручной обычной/проверки диалога: `Add-Content -LiteralPath 'tmp\ui-manual.marker' -Value 'manual-run'` (при включённом флаге «Подтверждать запуск» — без перезаписи старых меток дописывает строку, поэтому легко считать срабатывания по увеличению `Length` файла!).
- Фикстура кнопки с правами администратора: `Add-Content -LiteralPath 'tmp\ui-elevated.marker' -Value 'elev-ok'`.
- Фикстура долгой ручной/проверки отмены (не используется в cron!): `Add-Content -LiteralPath 'tmp\ui-long.marker' -Value 'start'; Start-Sleep -Seconds 90; Add-Content -LiteralPath 'tmp\ui-long.marker' -Value 'end'`.
- Расписание для проверок службы при закрытом UI/сон/перезагрузка/часы: cron — одно строковое 5-полевое значение `* * * * *` в поле расписания (поле `cron` — один текстовый input на 5 полей, не пять отдельных числовых полей), фикстура кнопки: `Add-Content -LiteralPath 'tmp\sched.marker' -Value 'tick'`, галочка включения в расписании включена, галочка «Запускать от имени администратора» снята. Точное название поля расписания на форме смотрите в открытом диалоге (`CronField`, шаблон `0 20 * * *`), комбинация «Запускать от имени администратора» вместе с включённым расписанием блокирует сохранение и подсвечивается предупреждением `role="alert"` («Кнопку «от администратора» нельзя включить в расписание службы…»).

### 5.4 Путь ручного тестового root и важное правило `ScriptDeck.exe` внутри root

Для ручных блоков, где вы работаете с окном панели и (в `M-02`, `M-05`) нажимаете кнопки «Установить службу»/«Удалить службу», используйте тестовый корень в профиле обычного пользователя — так обычный пользователь гарантированно может читать/писать свои файлы и видеть панель, а путь содержит кириллицу и пробелы (требование п.2 базы навыка S):

```powershell
$manualRoot = Join-Path $env:LOCALAPPDATA 'Панель VM Тест'
New-Item -ItemType Directory -Path $manualRoot -Force | Out-Null
# Скопируйте сюда СОБРАННЫЙ ScriptDeck.exe строго под этим именем и прямо в $manualRoot:
Copy-Item -LiteralPath 'C:\SD-Artifacts\ScriptDeck.exe' -Destination (Join-Path $manualRoot 'ScriptDeck.exe')
# Запустите окно панели из этой копии под обычным пользователем:
Start-Process -FilePath (Join-Path $manualRoot 'ScriptDeck.exe') -WorkingDirectory $manualRoot
```

Почему именно прямо в `$manualRoot`:
- `main()` получает `current_exe()` и строит данные через `PortablePaths::beside(&exe)` → корень данных равен **папке, в которой лежит запущенный `ScriptDeck.exe`**. Значит `config\deck.json`, `data\history`, `data\service\journal.secret` и `log` будут лежать внутри `$manualRoot`.
- Кнопки «Установить службу» и «Удалить службу» в окне вызывают IPC `install_service`/`uninstall_service` → `windows_service::request_elevation`, которая через `ShellExecuteW` с глаголом `"runas"` запускает **этот же `current_exe`** с `--install-service --root "<root>"` (или `--uninstall-service`) на Secure Desktop.
- Повышенный помощник `elevated_action` проверяет `verify_elevated_root(app_dir, root)`: папка этого `ScriptDeck.exe` обязана совпадать с `--root`, иначе операция отклонена ошибкой несовпадения каталогов (N-10). Когда `ScriptDeck.exe` лежит прямо в `$manualRoot`, условие выполнено.
- Установленная служба после этого стартует из копии `%ProgramFiles%\ScriptDeck\ScriptDeckService.exe` (сделанной из того же `ScriptDeck.exe` при установке), а окно панели всегда запускайте из копии внутри `$manualRoot`, чтобы `service.status` в «Настройках» смотрел на тот же `root`, что и `root.txt`.

Если открыть окно `ScriptDeck.exe` из **другой** папки (например, скопировать только `ScriptDeck.exe` в соседнюю папку `$otherRoot` и запустить оттуда), он будет смотреть на панель в `$otherRoot`, а статус службы добавит предупреждение `Служба обслуживает другую папку: <путь root.txt>` (функция `note_other_root` в `service_ops.rs`; также функция `note_version_mismatch` добавляет «Переустановите службу (v… → v…)», если версия EXE в папке отличается от `version.txt` установленной службы). Это проверяется в `M-09`.

---

## 6. Ручные сценарии `M-01`…`M-10`

Порядок безопасного выполнения на одной ВМ:
1. Снимок ВМ №0 «Чистая система, нет службы» должен быть сделан **до** любых тестов.
2. Удобные пары и очередность (если делаете несколько блоков на одном снимке, держите их последовательность и всегда закрывайте предыдущий блок штатно):
   - Свежий снимок → `M-01` (ручная кнопка от администратора и обычная, пароль пока можно задать в `M-03` или раньше — после открытия окна сначала задайте/проверьте пароль в `M-03` на снимке, если ещё не задан).
   - Рекомендуемая связка для одного снимка: **`M-03`** (пароль, lock/unlock) → **`M-04`** (`Обзор…`, `Подтверждать запуск`, профиль WebView2) → **`M-02`** (UAC установки службы «Да»/«Нет» — если делаете «Нет» первым на свежем снимке, а «Да» следом или после возврата к снимку).
   - На снимке, где уже установлена служба с тестовым корнем и задан паролем журнал: **`M-06`** (перезагрузка при закрытом UI) → **`M-07`** (сон/пробуждение) → **`M-08`** (перевод часов/DST, с выключенной синхронизацией времени на ВМ!) → **`M-05`** (диалог удаления службы «Отмена»/«Нет в UAC»/«Да») → **`M-09`** (перенос папки, на отдельном снимке после чистой установки).
   - **`M-10`** (`P` официальный ZIP) — выполняется на **отдельной** чистой ВМ без Evergreen и без сети (не смешивать с ВМ, где уже ставилась служба или включался Evergreen!). `M-10` тестирует работу окна и дистрибутива, службу там специально не ставить (в S и P прямо оговорено: служба проверяется отдельно по S).
3. После завершения каждого блока, установившего службу (`M-02` «Да», `M-05` исходное состояние, `M-09`), возвращайте ВМ к снимку ВМ («восстановить снимок» в гипервизоре). Даже если блок прошёл успешно и служба штатно удалена — откат снимка убирает любые следы в ProgramData, папке журнала и профиле WebView2. Правило навыка S п.6: «Вернуть снимок VM даже при неудаче».
4. Время в колонке записей: для проверок расписания по навыку S указывайте часовой пояс (`tzutil /g` можно вывести в отдельной консоли — название часового пояса не секрет, но если не хочется светить пояс — указать UTC-сдвиг), плановый слот и число фактических меток.

**Формат записи для каждого ручного блока** (строго по таблице в `harness/README.md`):
`SHA + diff | ОС и версии | команда/сценарий | ожидалось | получено | PASS/FAIL/BLOCKED | ссылка на evidence`

Правила заполнения:
- Первая колонка: `SHA` проверяемого коммита (и ссылка/пометка diff, если тестировались незакоммиченные патчи) + SHA-256 EXE, если переносили его на ВМ (`(Get-FileHash -LiteralPath '...\ScriptDeck.exe' -Algorithm SHA256).Hash` — хеш разрешён).
- В колонке «получено» — только разрешённые булевы, счётчики и статусы (например: `uacShown=true; yesClick=done; markerCreated=true; denyErrorPhraseSeen=true` — словами описанный факт без копирования текста команд/вывода/сырых ошибок ОС). Никаких вырезок `stdout`, `stderr`, команд из журнала, содержимого ACL и текста `sc`!
- `PASS` ставьте только тогда, когда выполнены **все** пункты «Ожидается» блока.
- `FAIL` — когда блок выполнен, но фактическое поведение отличается от ожидаемого. Опишите этап и остаточное состояние (без сырых сообщений об ошибках), обязательно откатите снимок.
- `BLOCKED` — если сценарий невозможно или нельзя было выполнить в данной среде (например, нет официального ZIP, нет чистого снимка без Evergreen, не хватило прав и шаг зависит от Secure Desktop, истёк бюджет времени, недоступны `tauri-driver`/`msedgedriver` для E2E). В `получено` и/или в пояснении напишите **причину BLOCKED и способ завершения** (что должно быть предоставлено/включено, чтобы прогнать). Никогда не переписывайте `BLOCKED` как «условно PASS» и не ставьте `PASS` за подготовку окружения.

Ниже под каждым блоком приведён заголовок с его идентификатором — именно его пишите в начале колонки «команда/сценарий».

---

### M-01 · UAC Secure Desktop для кнопки «Запускать от имени администратора» (ручной запуск)

Нужен снимок, службу ставить не нужно. Окно запущено под **обычным пользователем** (не «Запуск от имени администратора» для самого окна панели!) из пути `$manualRoot\ScriptDeck.exe` (`ScriptDeck.exe` лежит прямо в `$manualRoot`).

Человек делает:
1. Перед этим блоком желательно задать пароль журнала (если ещё не задан — шаг `M-03` или в Настройках форму «Задать пароль»), чтобы записи отказов точно сохранялись на диск в журнал, а не ждали пароля в памяти; если журнал оставлен заблокированным, после теста разблокируйте его верным паролем для просмотра в UI. Проверьте перед шагом, что окно не запущено с правами администратора (при `runas` окном пользователя всё равно спросит UAC).
2. Откройте окно панели из `<root>\ScriptDeck.exe` под обычным пользователем. Перейдите к редактированию новой кнопки.
3. В диалоге кнопки:
   - команда: `Add-Content -LiteralPath 'tmp\ui-elevated.marker' -Value 'elev-ok'`;
   - рабочая папка: `.`;
   - галочка «Включено в планировщик» — снята (расписание пустое);
   - галочка «Запускать от имени администратора» — **поставлена**.
   - Сохраните кнопку. Проверьте, что на карточке/диалоге нет ошибки валидации (при `cron=None` комбинация `elevated=true` допустима).
4. Закройте диалог, убедитесь, что файла `<root>\tmp\ui-elevated.marker` пока нет (или запомните его длину в байтах, если был от прошлого шага). Запомните длину в `$len0` командой `(Get-Item -LiteralPath (Join-Path $manualRoot 'tmp\ui-elevated.marker') -ErrorAction SilentlyContinue).Length` (если файла нет, выведет пустоту — `Test-Path` выдаст `False`).
5. Первый подтест — нажатие «Нет» на Secure Desktop:
   - Кликните тестовую кнопку в панели (если стоит `confirm` — здесь не ставили, он выключен по умолчанию).
   - Когда появится системный запрос прав администратора Windows (это **Secure Desktop**: фон экрана затемняется, обычные окна и панель не нажимаются, при политике «запрос учётных данных» окно просит логин/пароль администратора, при политике согласия — «Да»/«Нет»), нажмите **«Нет»** (или «Отмена»).
   - Вернитесь в окно панели.
6. Второй подтест — нажатие «Да» (с вводом учётных данных администратора на Secure Desktop, если тестовый пользователь не админ — штатный путь повышения через `runas`):
   - Снова нажмите ту же кнопку.
   - На Secure Desktop нажмите **«Да»** (или введите данные администратора и подтвердите).
   - Подождите до ~20 секунд (дочерний `cmd.exe`/PowerShell стартует отдельно от job-контейнера пользователя и пишет во временные `.out`/`.err` файлы в `<root>\tmp`, которые раннер удаляет после сбора — `Drop` гварда в `run_elevated`).
7. Проверьте только булевы результаты в консоли пользователя:
   ```powershell
   $m1 = Join-Path $manualRoot 'tmp\ui-elevated.marker'
   $existsM1 = Test-Path -LiteralPath $m1
   $lenM1 = 0
   if ($existsM1) { $lenM1 = (Get-Item -LiteralPath $m1).Length }
   "MARKER_CREATED=" + $existsM1 + "; LENGTH_BYTES=" + [string]$lenM1
   ```
8. Дополнительно (необязательная консольная приёмка того же механизма раннера на снимке, без UI): из корня checkout на ВМ выполнить специальный помеченный `#[ignore]` тест, требующий живого интерактивного UAC:
   `cargo test -p deck-runner --test windows_runner --locked -- --ignored --exact an_elevated_button_shows_the_uac_prompt_and_captures_output --nocapture`
   Этот тест на `#[ignore]` (`crates/runner/tests/windows_runner.rs`) специально пропускается обычным CI и создаёт только заранее зашитую команду `Write-Output 'admin-run'`. Если у запускающего терминала нажатие «Да» на Secure Desktop доступно, тест зелёный. В evidence запишите только итог `ok`/FAIL и SHA, не вставляя полный текстовый вывод теста с командой и путями.

Ожидается:
- **Подтест «Нет» (отказ на Secure Desktop):**
  - Во время показа запроса окно панели не реагирует на клики (работает Secure Desktop Windows, а не HTML-диалог внутри WebView).
  - Команда `Add-Content` **не выполнилась** (маркер не создан после подтеста «Нет» — проверьте до «Да»!).
  - Раннер возвращает `RunError::Prepare` с понятным текстом `Запуск отменён в запросе прав администратора (UAC)` (код Windows `ERROR_CANCELLED = 1223` от `ShellExecuteExW` с глаголом `runas`), UI показывает пользователю ошибку запуска, а не «успешно выполнено».
  - Служба и панель продолжают работать, окно не падает. В журнале (при установленном пароле или после его разблокировки на странице «Журнал запусков») есть запись неудачного запуска источника «Вручную» (`main.rs` при `Err` вызывает `record_failure(..., "Вручную", ...)` — запись без вывода и с указанием причины в зашифрованном виде), но не `exit_code=0` успешного выполнения. Сам флаг `cancelled` при этом не ставится — `cancelled=true` раннер ставит именно по отмене уже запущенного процесса (кнопка отмены/STOP службы), а не при отказе от UAC.
- **Подтест «Да»:** запуск состоялся с повышением; маркер `<root>\tmp\ui-elevated.marker` создан (`MARKER_CREATED=True`) и размер вырос (`Length` больше прежнего — `Add-Content` дописал строку). Временные `.out`/`.err` файлы этого прогона удалены из `tmp` (раннер использует `Drop` очистки). В журнале запись успешного запуска `exit_code = 0` (сверка через `Invoke-JournalSummarySafe` по `button-id` даст `OK_CODE0 >= 1` и прирост по сравнению с интервалом после «Нет»).
- **Консольный `#[ignore]` тест (если делался):** PASS — `test result: ok` для одного заданного теста; если Secure Desktop не интерактивен/не кликабелен — не ставить PASS, фиксировать `BLOCKED` с причиной среды.

Что записать (PASS/FAIL/BLOCKED):
- `PASS` только если и «Нет» (нет маркера, ошибка отказа UAC понятна, нет успешного кода 0 в журнале) и «Да» (маркер создан/вырос, `OK_CODE0` вырос, временные `.out/.err` убраны) прошли как ожидалось. В колонке «команда/сценарий» указать `M-01: elevated button manual UI Yes/No (Secure Desktop)`; в «получено» — булевы `secureDesktopShown`, `noBtnNoMarker`, `noBtnErrTextMatch`, `yesBtnMarkerGrew`, `journalOk0AfterYes`.
- `BLOCKED` с причиной «UAC на Secure Desktop недоступен/заблокирован в этой среде» и способом завершения «повторить в интерактивной сессии обычного пользователя на снимковой ВМ с включённым UAC и Secure Desktop».

---

### M-02 · UAC при установке службы из UI («Настройки» → «Установить службу») и запрет до пароля журнала

Нужен свежий снимок **без** службы `ScriptDeck` (`SERVICE_ABSENT=True`). Работаете в окне GUI обычного пользователя из `<root>\ScriptDeck.exe` (см. п. 5.4 — путь важен для `verify_elevated_root`!). Автоматический режим `Run` для этих сценариев не используется (`Run` ставит службу напрямую без UI и UAC).

Человек делает:
1. Убедитесь, что службы нет в SCM и `%ProgramFiles%\ScriptDeck` не содержит установленной службы. Запомните исходные права тестовой папки (шаг S п.2 — сравните позже отсутствие новых ACE сервиса через свойства безопасности глазами, не меняя их; записывайте только булево).
2. Запустите `%LOCALAPPDATA%\Панель VM Тест\ScriptDeck.exe` двойным кликом в проводнике (не через контекстное меню «Запуск от имени администратора») под обычным пользователем — окно обязано открыться **без** запроса UAC.
3. Откройте вкладку «Настройки». В блоке «Шифрование журнала» убедитесь, что на плашке написано «Пароль не задан» (если осталось с прошлого блока на этом снимке — откатитесь к чистому снимку, чтобы проверить настоящее отсутствие пароля).
4. Посмотрите на блок «Служба планировщика»:
   - Проверьте подсказку с пометкой `role="note"` про недоступность установки без пароля и то, что кнопка «Установить службу» неактивна (серая, клик по ней не вызывает окно UAC).
5. В форме «Новый пароль» и «Повтор пароля» введите разные строки (длиной ≥ 4 знаков, например `LabOne2026` и `LabTwo2026` — сами пароли на ВМ придумайте свои и никуда не записывайте). Убедитесь, что кнопка «Задать пароль» неактивна. Затем введите один и тот же придуманный вами пароль длиной ≥ 4 символов в оба поля и нажмите «Задать пароль». Дождитесь плашки «Пароль задан».
6. Убедитесь, что кнопка «Установить службу» стала активной. Нажмите её **один раз**.
7. Проверка шага S «оператор отменяет UAC»:
   - Появится системный запрос UAC (для обычного пользователя — ввод логина/пароля администратора или выбор администратора на **Secure Desktop**; в уведомлении панели появится текст «Открыт запрос прав администратора…» после того, как `ShellExecuteW` стартовал запрос).
   - Нажмите на Secure Desktop **«Нет» / «Нет» (отмена)** — отмените запрос!
   - Подождите ~10 секунд и проверьте статус через хелпер `--op query-state` (`STATE=missing` ожидается) и файл `%ProgramFiles%\ScriptDeck\ScriptDeckService.exe` через `Test-Path` (вернёт `False`), а также отсутствие новых ACE сервиса глазами в «Свойствах» тестового root (`Безопасность` — только смотреть!).
8. Второй заход — согласие на UAC:
   - Нажмите «Установить службу» ещё раз.
   - На Secure Desktop нажмите **«Да»** (или подтвердите пароль администратора).
   - Подождите до ~60–90 секунд (`elevated_action` в помощнике делает установку и опрос `Running` в бюджете `Waits::default()`). Панель опрашивает `service_status` каждые ~2 секунды (`windows_service::status`).
   - Проверьте статус независимо от надписи в UI (через хелпер `--op query-state`, а также `Get-Service` `.Status` и `Win32_Service` `StartMode` через булевы сравнения, не копируя `PathName` целиком в отчёт — сами для глаз можете посмотреть в свойствах службы `services.msc`, что служба настроена на запуск автоматически и бинарь в Program Files, но в отчёт пишете только булевы).
9. Проверка «Повторное открытие не создаёт новую службу» (шаг S п.3) и привязки:
   - Закройте окно панели (крестик) и откройте его снова обычным двойным кликом из `<root>\ScriptDeck.exe` (под тем же обычным пользователем).
   - Убедитесь, что запуск окна **не открыл UAC**, не выдал фатальное окно `MessageBoxW` и не создал вторую службу: в «Настройках» отображается установленная служба (`Служба: ScriptDeck — ...` со статусом работы, например `Работает` / метка из `serviceLabel` — проверьте глазами, в отчёт пишите булево и фактический ярлык состояния).

Ожидается:
- Открытие GUI `ScriptDeck.exe` не требует UAC (никакого окна UAC просто при открытии/переоткрытии окна).
- Пока пароль не задан (`password=false` в `journal_status`), кнопка «Установить службу» заблокирована (`disabled={!journalState.password}` в `SettingsPage.tsx`), рядом видно сообщение «Установка недоступна, пока не задан пароль журнала: служба пишет журнал запусков и получает тот же ключ, запечатанный для этой машины.» Со стороны бэкенда IPC `install_service` тоже делает свою проверку (`main.rs`), так что даже прямой вызов не обойдёт.
- При совпадающих паролях (`passwordReady` требует длину `>= 4` и точное совпадение полей «Новый пароль» и «Повтор пароля» — `SettingsPage.tsx`) кнопка «Задать пароль» активна, появляется `data/service/journal.secret` и плашка «Пароль задан». При несовпадающих полях или меньше 4 символов — кнопка `disabled`, `journal.secret` НЕ создаётся.
- Отмена UAC («Нет»): копия `ScriptDeckService.exe` не создана (`Test-Path` = `False`), службы в SCM нет (`query-state` → `STATE=missing`), `version.txt` и `root.txt` в `%ProgramFiles%\ScriptDeck` отсутствуют, права на папках тестового корня не были изменены учётной записью службы. Панель остаётся работать и показывает статус «не установлена» (при `ShellExecuteW` отказ даёт `ERROR_CANCELLED` → `request_elevation` возвращает понятную ошибку «Запрос прав администратора отменён или не удалось запустить установщик службы» в `catch` уведомлении `notice`; если `ShellExecuteW` вернул обработку уже в новом повышенном процессе, тот падает с кодом ошибки и пишет итог в `%ProgramData%\ScriptDeck\install.log` — не копируйте сырой текст ошибок в evidence, проверяйте фактическое отсутствие регистрации в SCM!).
  *(Уточнение по коду: `ShellExecuteW` с verb `runas` возвращает `HINSTANCE > 32` только если пользователь согласился с UAC и процесс запущен; если человек нажал «Нет» прямо в окне Secure Desktop, Windows сама возвращает отмену — `ShellExecuteW` получает `ERROR_CANCELLED`/`<=32` и панель сразу показывает `setNotice` с понятным текстом отмены; если пользователь ввёл чужие учётные данные и уже повышенный процесс стартовал, повышенный процесс сам пытается установить службу под своим контекстом, поэтому проверять надо именно итоговые `Missing` / отсутствие файлов на диске!)*
- Подтверждение («Да»): служба `ScriptDeck` в SCM существует и в состоянии `running`/`Running`; `StartMode` = `Auto`; виртуальная учётная запись сервиса (`NT SERVICE\ScriptDeck`, SID `S-1-80-…`); файл `%ProgramFiles%\ScriptDeck\ScriptDeckService.exe` существует; рядом `%ProgramFiles%\ScriptDeck\root.txt` содержит канонический путь вашего `$manualRoot` и `%ProgramFiles%\ScriptDeck\version.txt` существует. Статус в окне панели совпадает с фактическим состоянием в SCM (не врёт «Работает», если в SCM `Stopped` — см. навык S п.3: «не только верит UI»).
- Повторное открытие панели из того же `ScriptDeck.exe` не создаёт дубль службы, не запускает повторную установку и само не запрашивает UAC.

Что записать (PASS/FAIL/BLOCKED):
- В «ожидалось»: заполните кратко ключевые критерии (`pre-password btn disabled; UAC on Secure Desktop; No -> Missing & no files; Yes -> Running Auto & root.txt; reopen GUI без UAC`).
- В «получено» — булевы/состояния: `btnDisabledBeforePw`, `uacShown`, `afterNo_State=missing`, `afterNo_ServiceExeAbsent`, `afterYes_State=running`, `autoStart=true`, `rootTxtMatches`, `reopenNoUac=true`.
- `PASS` — только при выполнении всех трёх ступеней (до пароля, «Нет», «Да») и переоткрытии. `FAIL` — при любом расхождении (с указанием на каком подшаге — 4, 7 или 8 — и остаточном состоянии, после чего откат снимка). `BLOCKED` — с причиной и способом завершения, если среда не даёт интерактивного Secure Desktop.

---

### M-03 · Журнал в UI: задание пароля, защита от несовпадения, блокировка, неверный/верный пароль, сброс с подтверждением

Нужно окно панели (`$manualRoot`), службу ставить для этого шага не нужно. Сделайте вначале хотя бы один безопасный ручной запуск простой кнопки без расписания (например, кнопка с командой `Add-Content -LiteralPath 'tmp\m03-journal.marker' -Value 'm03'`, без `elevated` и без `cron`), чтобы в журнале уже была хотя бы одна запись, которую потом можно будет проверить на сохранность после «Сменить пароль» и «сбросить с «Отмена»».

Человек делает:
1. **Отказ при разных полях и коротком пароле.** Откройте «Настройки» → карточка «Шифрование журнала» (убедитесь, что статус «Пароль не задан»; если уже задан на снимке — откатитесь к чистому снимку или начните с шага 4 ниже).
   - Введите в «Новый пароль» свой тестовый пароль (≥ 4 знаков, например не меньше 8 для удобства), а в «Повтор пароля» — другой текст.
   - Проверьте кнопку «Задать пароль» — не нажимайте вслепую. Проверьте, что кнопка недоступна (серая, `disabled`).
   - Сотрите поля: поставьте в «Новый пароль» 3 символа, в «Повтор пароля» тоже те же 3 символа (совпадают, но короче 4). Кнопка остаётся недоступной!
   - Введите выбранный вами пароль (≥ 4, запомните его только в голове на время теста) одинаково в оба поля. Кнопка активна → нажмите «Задать пароль». Дождитесь плашки «Пароль задан» и надписи «Журнал защищён паролем: команда, рабочая папка и вывод каждого запуска хранятся зашифрованными.»
2. **Проверка диска и закрытости записей в закрытом/новом окне.** Закройте окно панели полностью и откройте его снова (двойной клик по `<root>\ScriptDeck.exe`, без UAC). Перейдите на вкладку «Журнал запусков».
   - Проверьте плашку/заголовок «Журнал зашифрован» и поле с подписью «Пароль журнала», кнопку «Открыть журнал».
   - Запишите в голове и позже проверите через `Invoke-JournalSummarySafe` число `MATCH` (с `ButtonId='any'`) — сколько расшифрованных записей в базе. В `Journal` внутри окна после перезапуска состояние закрыто, пока не введёте пароль (`Journal::new` открывает журнал без пароля только для старых legacy-журналов с ключом из файла, а защищённый паролем журнал закрыт по умолчанию — `main.rs` комментарий в `setup`).
3. **Неверный пароль.** Введите в «Пароль журнала» неверный пароль (не короче 1 знака, кнопка «Открыть журнал» будет активна, т.к. условие блокировки кнопки в `JournalPage.tsx` — пустой ввод только когда `password=true`) и нажмите «Открыть журнал».
   - Дождитесь отказа (`journalUnlock(...).catch` в `Deck.tsx` кладёт строку ошибки в `unlockError`).
4. **Верный пароль и «Заблокировать» (в памяти сессии).**
   - Введите в «Пароль журнала» правильный пароль и нажмите «Открыть журнал».
   - Убедитесь, что список записей виден (есть запись вашей фикстуры шага 0; запись можно НЕ разворачивать в полный текст или развернуть только чтобы глазами увидеть чтение, но в скриншот/evidence вывод и команды **не** включайте — включайте скриншот только экрана «Журнал зашифрован» с плашкой блокировки без данных или текстовый `True`/`False` по наличию элементов визуально!).
   - Нажмите кнопку «Заблокировать» в шапке страницы «Журнал запусков» → снова появляется плашка «Журнал зашифрован» и поле «Пароль журнала» (кнопки «Заблокировать» больше нет).
5. **Проверка смены пароля (`journal_change_password`) — сохраняет старые записи.**
   - Разблокируйте журнал верным паролем → идите в «Настройки» → форма «Текущий пароль», «Новый пароль», «Повтор нового пароля», кнопка «Сменить пароль» (подсказка «Не меньше 4 символов; новый пароль и его повтор должны совпадать. Старые записи останутся читаемыми.»).
   - Сначала введите неправильный «Текущий пароль» при верных «Новый пароль»/«Повтор нового пароля» → при `currentPassword` непустом и `passwordReady=true` кнопка активна, нажмите её → ожидайте отказ (сообщение в `passwordNotice` с `role="status"`), старый пароль продолжает работать.
   - Затем введите верный текущий пароль и новый придуманный пароль (запомните новый — старый больше не откроет журнал!) в поля «Новый пароль» и «Повтор нового пароля» → нажмите «Сменить пароль».
   - На странице «Журнал запусков» проверьте: закрыт (или если смена вызвала перепривязку в текущем процессе — сверьте по факту UI; `journal_change_password` в `Journal` меняет ключ шифрования, не удаляя записи) — введите новый пароль в «Открыть журнал» → записи на месте. Проверьте через `Invoke-JournalSummarySafe` (введя НОВЫЙ пароль в скрытый ввод) число записей по нужному `ButtonId`: не уменьшилось относительно числа до смены (`MATCH` не уменьшился — попытка неправильного текущего пароля и смена ничего не стёрли).
6. **Сброс через «Забыли пароль?» — сначала проверка «Отмена» в нативном confirm.**
   - В «Настройках» в блоке «Шифрование журнала» раскройте спойлер «Забыли пароль?» (`<summary>Забыли пароль?</summary>`). Прочитайте пояснение на форме: сброс создаёт новый ключ и старые записи удаляются безвозвратно.
   - Введите НОВЫЙ пароль (который вы выбрали для сброса — пусть это будет `pw3` в вашей голове) в поля «Новый пароль» и «Повтор» (проверьте при разных значениях, что кнопка «Сбросить журнал и задать пароль» заблокирована; когда совпадают и готовы — доступна).
   - Нажмите «Сбросить журнал и задать пароль» → должен появиться **системный диалог подтверждения** (не простой `alert` на странице!) с заголовком окна «ScriptDeck» и текстом `Сбросить пароль журнала? Все записи журнала будут удалены: старый ключ восстановить нельзя.` (`nativeConfirm` из `tauri-plugin-dialog` с параметрами `title: 'ScriptDeck'`, `kind: 'warning'`).
   - В этом диалоге нажмите **«Отмена»** (или закройте его кнопкой закрытия окна диалога).
   - Проверьте через `Invoke-JournalSummarySafe` (с паролем после смены, введите его на скрытый запрос) и/или разблокировкой в UI: записи НЕ удалены, прежний пароль (новый из шага 5) по-прежнему подходит! Значит `confirm` вернул `false` и `journalReset` в `Deck.tsx` не вызывался (`if (!(await ask(...))) return`).
7. Если хотите увидеть полный цикл удаления старых ключей (только на своём тестовом снимке!): повторите шаг 6, но в системном confirm нажмите **«Да»**. Запишите фактическое поведение из описания кода: `journal_reset` в `Journal` сбрасывает журнал с новым паролем, удаляя старые нечитаемые записи и запечатывая новый ключ заново (`journal_reset` docstring в `main.rs`); на плашке «Пароль задан» и в журнале старые зашифрованные старым ключом записи больше не читаются (`reset` удаляет их). После этого шага верните ВМ к снимку, если сброс не входил в финальную картину!

Ожидается:
- При разных значениях «Новый пароль»/«Повтор пароля» и при длине меньше 4 символов кнопка «Задать пароль» `disabled` (`passwordReady = newPassword.length >= 4 && newPassword === repeatPassword`), пароль не ставится.
- После успешной установки: статус «Пароль задан», в хранилище данных на диске есть `data\service\journal.secret` и `data\history\history.key`.
- После перезапуска окна журнал не отдаёт записи без пароля: видно «Журнал зашифрован» и форму с полем «Пароль журнала».
- Неверный пароль: отказ с ошибкой, содержащей текст `Неверный пароль журнала` (ошибка ключ-кольца `crates/history/src/lib.rs` пробрасывается в `unlockError`, отображается в форме — проверьте визуально эту фразу, не копируя ничего лишнего), кнопка «Журнал зашифрован» остаётся, записи не появляются, панель не падает.
- Верный пароль: «Открыть журнал» открывает записи, в шапке видна кнопка «Заблокировать»; нажатие «Заблокировать» снова закрывает список записей (плашка «Журнал зашифрован»).
- Смена пароля при неверном текущем пароле отвергается; смена при верном текущем пароле открывает новый путь расшифровки со всеми прежними записями (`MATCH` не падает).
- Сброс требует нативный `tauri-plugin-dialog` `confirm` с текстом вопроса про удаление всех записей: «Отмена» оставляет пароль и записи нетронутыми (`Match` не изменился). При выборе «Да» (если выполняли подшаг 7) старые записи удалены и журнал работает под новым паролем.

Что записать (PASS/FAIL/BLOCKED):
- В «ожидалось»: минимум 4 знака + совпадение пароля; lock/unlock; ошибка на неверный пароль; смена сохраняет записи; сброс «Отмена» сохраняет ключ и записи.
- В «получено» — булевы флаги и числа-счётчики (`mismatchBtnDisabled=true`, `short3BtnDisabled=true`, `statusPillPasswordSet=true`, `lockBtnSeen=true`, `wrongPwErrorPhraseSeen=true`, `afterWrongStillLocked=true`, `afterChangeRecordsCount` до/после (просто числа, например `M_before=2, M_after=2`), `resetConfirmShown=true`, `afterCancelRecordsCount` тот же), плюс справочно без секретов: «Пароли в evidence не записаны». Никаких скриншотов расшифрованных команд/stdout!
- `PASS` при полном совпадении критериев; `FAIL` при отклонении (например, если «Отмена» в confirm всё равно удалила записи — это сразу `FAIL` и откат снимка!); `BLOCKED` если окно на ВМ не открывается.

---

### M-04 · WebView2 и системные диалоги `tauri-plugin-dialog` («Обзор…», «Подтверждать запуск»)

Цель: убедиться, что проверяется настоящее окно Tauri на WebView2 (а не браузерный мок из джобы `visual`), что выбор папки вызывает системный диалог `open` из `tauri-plugin-dialog`, а подтверждение запуска — нативный модальный `confirm` из того же плагина. Не забывайте, что в `useRuns.ts` диалоги вызываются через `await`: синхронный вызов `window.confirm` из JS тут не используется как основной путь.

Предусловия: окно запущено под обычным пользователем из `$manualRoot\ScriptDeck.exe` (`ScriptDeck.exe` лежит прямо в `$manualRoot`, корень данных панели = `$manualRoot`).

Человек делает:

1. Запустите `$manualRoot\ScriptDeck.exe` двойным кликом под обычным пользователем. Убедитесь, что панель оформлена (CSS на месте: стилизованные кнопки, плашки, отступы — `@import 'tailwindcss/preflight' layer(base)` не ломает `deck.css`) и переключаются вкладки «Панель скриптов», «Журнал запусков», «Настройки». В `получено` запишите только булевы `cssStyled=true` и `tabsSwitch=true`.
2. Проверка системного выбора папки (`open`):
   - На «Панели скриптов» нажмите кнопку создания новой кнопки (откроется окно диалога редактирования кнопки `ButtonDialog`).
   - Найдите поле «Рабочая папка» и нажмите рядом «Обзор…». В обычной сборке (Tauri runtime) `browseDir` вызывает `open({ directory: true, multiple: false, title: 'Выберите рабочую папку' })` из `@tauri-apps/plugin-dialog`.
   - Появляется **системное окно Windows выбора папки** с заголовком «Выберите рабочую папку». Нажмите в этом системном окне **«Отмена»**.
   - Убедитесь глазами, что содержимое поля «Рабочая папка» не изменилось (в коде `browseDir` обновляет состояние только при `typeof selected === 'string' && selected.length > 0`, при отмене `open` возвращает `null`).
   - Создайте заранее (в консоли обычного пользователя, если папки ещё нет) тестовую папку `tmp` внутри `$manualRoot`:
     `New-Item -ItemType Directory -Path (Join-Path $manualRoot 'tmp') -Force | Out-Null`.
   - Нажмите «Обзор…» ещё раз, выберите в дереве системного диалога эту папку `tmp` внутри тестового root и подтвердите выбор. Убедитесь, что в поле «Рабочая папка» появился её путь.
   - Теперь нажмите «Отмена» в самом HTML-диалоге редактирования кнопки (не сохраняйте эту черновую правку — иначе рабочая папка тестовой кнопки укажет на `tmp`, а не на `.`).
3. Подготовка эталона одного срабатывания и тестовой кнопки с «Подтверждать запуск»:
   - Создайте тестовую кнопку с именем `VM-Confirm`:
     - команда: `Add-Content -LiteralPath 'tmp\ui-confirm.marker' -Value 'yes-click'`;
     - рабочая папка: `.`;
     - «Включено в планировщик»: выключено, поле cron пустое;
     - «Запускать от имени администратора»: выключено;
     - «Подтверждать запуск»: **включено**.
   - Сохраните кнопку на панели.
   - В обычной консоли пользователя посчитайте точный размер (в байтах) одной записи `Add-Content` в текущей кодировке PowerShell 5.1 по отдельному эталонному файлу и запомните исходный размер проверяемого маркера:
     ```powershell
     $tmpDir = Join-Path $manualRoot 'tmp'
     New-Item -ItemType Directory -Path $tmpDir -Force | Out-Null
     $refPath = Join-Path $tmpDir 'once-ref.txt'
     if (Test-Path -LiteralPath $refPath) { Remove-Item -LiteralPath $refPath -Force }
     Add-Content -LiteralPath $refPath -Value 'yes-click'
     $oneRunBytes = (Get-Item -LiteralPath $refPath).Length
     $mc = Join-Path $tmpDir 'ui-confirm.marker'
     $len0 = 0
     if (Test-Path -LiteralPath $mc) { $len0 = (Get-Item -LiteralPath $mc).Length }
     'ONE_RUN_BYTES=' + [string]$oneRunBytes + '; MARKER_LEN_BEFORE=' + [string]$len0
     ```
     (`$oneRunBytes` — это ровно прирост длины маркера при **одном** выполнении этой команды.)
4. Подтест «Нет» и проверка модальности:
   - Нажмите кнопку `VM-Confirm` на панели один раз.
   - Появится **нативное системное окно подтверждения Windows** (`tauri-plugin-dialog` `confirm` в `useRuns.ts` вызывается как `nativeConfirm` с текстом `Запустить «VM-Confirm»?`, заголовком `ScriptDeck` и стилем `warning`) — это окно ОС с системной рамкой и кнопками подтверждения/отказа, а не `div` внутри страницы.
   - Пока окно открыто, попробуйте кликнуть мышью по другим элементам панели позади него — окно панели заблокировано системной модальностью (не принимает ввод). Повторно вызвать второй диалог поверх первого мышью невозможно.
   - В системном диалоге нажмите кнопку отказа (API диалога — `confirm` плагина с кнопками `Ok`/`Cancel`, подписи локализованы Windows: фактическую подпись «Нет»/«Отмена»/другую запишите в «наблюдение»; закрытие крестиком даёт тот же результат, что отказ). Подождите 5 секунд.
   - Проверьте размер маркера и отсутствие записи по UUID этой кнопки в журнале (если в панели задан пароль журнала — `Invoke-JournalSummarySafe` по UUID кнопки; UUID кнопки можно прочитать без вывода остальных полей панели через хелпер `read-deck` только если панель состоит из этой одной кнопки, либо проще проверить по маркеру размером `Length`, т.к. единственное действие кнопки — дописать строку в `tmp\ui-confirm.marker`):
     ```powershell
     $lenAfterNo = 0
     if (Test-Path -LiteralPath $mc) { $lenAfterNo = (Get-Item -LiteralPath $mc).Length }
     'LEN_AFTER_NO=' + [string]$lenAfterNo + '; DELTA_AFTER_NO=' + [string]($lenAfterNo - $len0)
     ```
     Ожидается `DELTA_AFTER_NO=0` (файл не создан, если его не было, и не увеличился, если был). В `useRuns.ts` условие `if (item.ask && !(await ask(...))) return` возвращает управление ДО вызова `run_button` — команда на бэкенд даже не отправлена, значит и записи в журнале для этого запуска нет.
5. Подтест «Да»:
   - Снова нажмите `VM-Confirm` → в системном диалоге «Запустить «VM-Confirm»?» нажмите кнопку согласия (**«Да»** / «ОК» — в `nativeConfirm` плагина кнопка подтверждения `Ok`, рядом «Отмена»; запишите в отчёт просто `confirmYesClicked=true` и не путайте подтверждение с `confirm` удаления журнала).
   - Подождите ~10 секунд. Проверьте размер файла дважды — сразу и ещё через 5 секунд без повторных нажатий:
     ```powershell
     $lenYes1 = (Get-Item -LiteralPath $mc).Length
     Start-Sleep -Seconds 5
     $lenYes2 = (Get-Item -LiteralPath $mc).Length
     'DELTA_AFTER_YES=' + [string]($lenYes1 - $len0) + '; EXTRA_DELTA_5S=' + [string]($lenYes2 - $lenYes1)
     ```
     Ожидается `DELTA_AFTER_YES` = `$oneRunBytes` (ровно **одно** выполнение `Add-Content`, не два и не ноль!) и `EXTRA_DELTA_5S=0` (запуск не повторяется сам и не дублируется с задержкой). Это ловит в том числе класс ошибки из `useRuns.ts` про дублирование при синхронном подтверждении (он же проверяется unit-тестом в `frontend/src` на логику запуска).
6. Проверка профиля WebView2 внутри portable root (`data\webview`) и происхождения процесса WebView2:
   - Поработайте немного в окне панели (откройте вкладку «Настройки», «Журнал запусков»), чтобы профиль WebView2 реально писал данные.
   - Выполните в консоли пользователя безопасный подсчёт только чисел (сами пути командной строки и имена файлов профиля на экран не выводятся):
     ```powershell
     $wvDir = Join-Path (Join-Path $manualRoot 'data') 'webview'
     $wvExists = Test-Path -LiteralPath $wvDir
     $wvFiles = 0
     if ($wvExists) {
         $wvFiles = @(Get-ChildItem -LiteralPath $wvDir -File -Recurse -ErrorAction SilentlyContinue).Count
     }
     $allWv = @(Get-CimInstance Win32_Process -Filter "name='msedgewebview2.exe'" -ErrorAction SilentlyContinue)
     $fixedDir = (Join-Path $manualRoot 'runtime\WebView2').ToLowerInvariant() + '\'
     $fromFixed = 0
     foreach ($wp in $allWv) {
         if ($null -ne $wp.ExecutablePath -and ([string]$wp.ExecutablePath).ToLowerInvariant().StartsWith($fixedDir)) {
             $fromFixed = $fromFixed + 1
         }
     }
     'WV_DIR_EXISTS=' + [string]$wvExists + '; WV_PROFILE_FILES=' + [string]$wvFiles
     'MS_WEBVIEW2_PROCS_TOTAL=' + [string]$allWv.Count + '; WEBVIEW_FROM_FIXED_DIR=' + [string]$fromFixed
     ```
   - Помните: на сборке `tauri build --no-bundle` (`npm run tauri:build`) папки `runtime\WebView2` в `$manualRoot` **нет**, поэтому `main.rs` не выставляет `WEBVIEW2_BROWSER_EXECUTABLE_FOLDER` и `WEBVIEW_FROM_FIXED_DIR` здесь **равен 0** — это норма для staging-сборки! Здесь мы доказываем путь профиля (`data\webview` внутри корня приложения, где `WEBVIEW2_USER_DATA_FOLDER` выставляется до создания WebView в `main.rs`) и то, что окно рисует WebView2. А обязательное использование Fixed runtime из `runtime\WebView2` доказывается **отдельно** в блоке `M-10` (`P`), где Fixed runtime действительно входит в архив!

Ожидается:
- Окно панели открыто под обычным пользователем без UAC; стили и вёрстка WebView2 визуально исправны (не HTML без CSS). Это отличается от проверки в джобе `visual` на `ubuntu-latest`, где Chromium гоняет DOM с моком `__TAURI_INTERNALS__` и ни Tauri, ни WebView2, ни системных диалогов там нет.
- «Обзор…» открывает настоящий системный диалог выбора папки Windows с заголовком «Выберите рабочую папку»; «Отмена» в нём закрывает его и не меняет поле «Рабочая папка»; повторное открытие и выбор `tmp` подставляет путь в поле ввода.
- Кнопка с галочкой «Подтверждать запуск» вызывает нативный модальный системный диалог Windows «Запустить «VM-Confirm»?» от `tauri-plugin-dialog` (не HTML-окно). Пока он открыт, окно панели не принимает клики мыши.
  - «Нет»: `DELTA_AFTER_NO = 0` — команда не выполнилась, файла-метки нет/не увеличился. Бэкенд `run_button` не вызывался.
  - «Да»: `DELTA_AFTER_YES` равен `$oneRunBytes` (одно выполнение команды, ровно один прирост) и `EXTRA_DELTA_5S = 0` (никакого повторного срабатывания). Служба для этого запуска не нужна — запуск делает само приложение GUI (`RunManager` в процессе панели).
- Профиль WebView2 пишется в `<root>\data\webview` (`WV_DIR_EXISTS=True`, `WV_PROFILE_FILES > 0` — реальные файлы профиля внутри portable-корня приложения).

Что записать (PASS/FAIL/BLOCKED):
- В «ожидалось»: `open(Выберите рабочую папку): Cancel не меняет dir, выбор подставляет; нативный confirm «Запустить «…»?»: модален, «Нет» = 0 запусков, «Да» = ровно 1 запуск (delta == oneRunBytes, extra5s = 0); окно WebView2 без UAC; профиль пишется в data/webview внутри root (WV_PROFILE_FILES > 0).`
- В «получено»: только булевы и числа (`cssStyled`, `tabsSwitch`, `openCancelKeptDir`, `openPickUpdatedDir`, `confirmModalBlockedOwner`, `deltaNo=0`, `deltaYesOneRun=true`, `extra5s=0`, `wvDirExists`, `wvProfileFiles=<n>`, `webviewFromFixedDir=<n>` со сноской «staging --no-bundle без Fixed runtime — ожидаемо 0; Fixed runtime проверяется в M-10»).
- `PASS` — при выполнении всех условий; `FAIL` — если например после «Нет» маркер вырос (`deltaNo>0`) или «Да» дал `2` прироста (`deltaYes != oneRunBytes`) — это прямой регресс запуска с подтверждением; `BLOCKED` — с причиной (например, окно Tauri не смогло поднять WebView2 на ВМ и поставка без Fixed runtime), указанием причины и способа завершения.

---

### M-05 · Диалог удаления службы в UI (`tauri-plugin-dialog` `confirm` → UAC → удаление без потери панели)

Для этого блока нужна служба, установленная из этого тестового окна панели (`<manualRoot>\ScriptDeck.exe`, как в `M-02`, или поднятая на этом `manualRoot` штатно из UI/после шага `Run`? Не на одном root из `Run`, потому что `Run` удаляет свой `Root` — делайте на отдельном `$manualRoot` в `%LOCALAPPDATA%\Панель VM Тест` с настоящим `ScriptDeck.exe` прямо в этой папке, служба должна быть установлена на этот же `$manualRoot`). Предварительное состояние: служба в `Running`, пароль журнала задан, панель `config\deck.json` содержит вашу тестовую кнопку-метку (безопасную, `elevated=false`), а `.json.bak` существует (сохраните панель с одним небольшим изменением — например, измените имя кнопки и сохраните дважды, чтобы штатный `save_deck` создал `.bak` с валидной предыдущей ревизией!).

Подписи кнопок: вопросительный диалог — `confirm` из `tauri-plugin-dialog` (в API кнопки `Ok`/`Cancel`, подписи локализованы Windows; в `plan.json` скрипта они сокращены до «Да»/«Нет» — в «наблюдение» записывайте фактически увиденные подписи). UAC-диалог на Secure Desktop — отдельное системное окно Windows с кнопками «Да»/«Нет» либо вводом учётных данных администратора.

Человек делает:
1. Откройте окно панели из `$manualRoot\ScriptDeck.exe` (важно — `verify_elevated_root` проверяет `parent(current_exe) == root`!). Перейдите в «Настройки» → блок «Служба планировщика».
2. Убедитесь, что кнопка называется «Удалить службу» (а не «Установить службу») — `service.installed` истинно.
3. Проверка размеров панели перед удалением (только факт и размер, содержимое не читать):
   ```powershell
   $cfgDir = Join-Path $manualRoot 'config'
   $deckBefore = Test-Path -LiteralPath (Join-Path $cfgDir 'deck.json')
   $bakBefore = Test-Path -LiteralPath (Join-Path $cfgDir 'deck.json.bak')
   'DECK_BEFORE=' + [string]$deckBefore + '; BAK_BEFORE=' + [string]$bakBefore
   ```
4. **Шаг А — «Отмена» в диалоге вопроса:**
   - Нажмите «Удалить службу».
   - Должен открыться системный диалог (`ask` из `useRuns.ts` → `nativeConfirm`) с заголовком `ScriptDeck` и точным текстом вопроса:
     `Остановить и удалить фоновую службу? Панель и scripts останутся на месте.`
     (Строка взята дословно из `SettingsPage.tsx:234`; обратите внимание: в UI тексте действительно написано слово «scripts», хотя папка `scripts` у современного формата не обязательна — не исправляйте текст, а запишите, что именно увидели.)
   - Нажмите **«Отмена»**.
   - Подождите ~5 секунд. Проверьте через хелпер `& $hv --op query-state` (`STATE=running`) и что ни окно UAC, ни процесс `--uninstall-service` не появлялись. В отчёт — булево `noUacAfterCancel=True`, `stateRunningAfterCancel=True`.
5. **Шаг Б — «Да» в диалоге вопроса, но «Нет» в UAC на Secure Desktop:**
   - Нажмите «Удалить службу» ещё раз → в системном диалоге вопроса нажмите **«Да»** (кнопка подтверждения).
   - Когда появится **UAC Secure Desktop** (уведомление в панели тоже сообщит «Открыт запрос прав администратора для удаления службы.»), нажмите **«Нет»** (отмена UAC).
   - Подождите ~10 секунд и проверьте `query-state` (`STATE=running` или как минимум служба присутствует в SCM и не `missing` — после отмены UAC сама служба не останавливалась, поэтому ожидаем именно `STATE=running`!), файл `ScriptDeckService.exe` в `%ProgramFiles%\ScriptDeck` остался, `deck.json` на месте.
6. **Шаг В — «Да» в диалоге вопроса и «Да» на Secure Desktop:**
   - Нажмите «Удалить службу» → в диалоге «Остановить и удалить фоновую службу? …» нажмите «Да» → в UAC Secure Desktop нажмите **«Да»**.
   - Подождите до ~90 секунд (helper `--uninstall-service` ждёт остановки службы с бюджетом `stop_attempts` до 15 с и удаления из SCM `delete_attempts` до 5 с, потом снимает права и удаляет файлы; если Windows пометит службу «на удаление» из-за открытых дескрипторов — служба ждёт `Missing` и при истечении бюджета повтор через окно вызова — здесь при чистом снимке дескрипторы закрываются сразу).
   - По завершении помощник покажет нативный `MessageBoxW` с заголовком `ScriptDeck — служба ScriptDeck`. Внимание: его текст успеха общий для установки и удаления — «Служба "ScriptDeck" установлена и запущена.» (одна функция `report_elevated_result` на обе операции, `src-tauri/src/windows_service.rs`), поэтому после удаления он выглядит ошибочно. Итог проверяйте командами ниже (`query-state`, файлы); в «наблюдение» запишите `helperOkTextSaysInstalled=true` (общий текст помощника, не признак повторной установки).
   - Проверьте результат независимыми булевыми командами:
     ```powershell
     $hv = 'C:\SD-Artifacts\vm_harness.exe'
     & $hv --op query-state
     $pfDir = Join-Path ([Environment]::GetEnvironmentVariable('ProgramFiles')) 'ScriptDeck'
     $svcExeGone = -not (Test-Path -LiteralPath (Join-Path $pfDir 'ScriptDeckService.exe'))
     $versionGone = -not (Test-Path -LiteralPath (Join-Path $pfDir 'version.txt'))
     $rootTxtGone = -not (Test-Path -LiteralPath (Join-Path $pfDir 'root.txt'))
     $deckKept = Test-Path -LiteralPath (Join-Path (Join-Path $manualRoot 'config') 'deck.json')
     $bakKept = Test-Path -LiteralPath (Join-Path (Join-Path $manualRoot 'config') 'deck.json.bak')
     $histDir = Join-Path (Join-Path $manualRoot 'data') 'history'
     $histDbKept = Test-Path -LiteralPath (Join-Path $histDir 'history.db')
     'SVC_EXE_GONE=' + [string]$svcExeGone + '; VERSION_GONE=' + [string]$versionGone + '; ROOT_TXT_GONE=' + [string]$rootTxtGone
     'DECK_KEPT=' + [string]$deckKept + '; BAK_KEPT=' + [string]$bakKept + '; HISTORY_DB_KEPT=' + [string]$histDbKept
     ```
     Сырые `icacls` не запускайте и не вставляйте в лог! Чтобы проверить отсутствие прав сервиса без вывода ACL, вызовите функцию `Get-ServiceSidAceLeft` из раздела 5.2 (выводит только одно число `SERVICE_SID_ACE_LEFT`, ни строк ACL, ни путей):
     ```powershell
     Get-ServiceSidAceLeft -RootPath $manualRoot
     ```
   - Проверьте в «Настройках» открытого окна панели: кнопка «Удалить службу» после обновления опроса снова сменилась на «Установить службу», а сама кнопка **остаётся активной** — потому что удаление службы не трогает ключ и пароль журнала (`state.journal.status().password` остался `true`!). Откройте «Журнал запусков» (если заблокирован — введите пароль) — история прежних запусков читается как раньше.
   - После записи результатов откатите снимок ВМ (чтобы повторная установка в следующем блоке проходила на гарантированно чистом состоянии без остатков).

Ожидается:
- Шаг А («Отмена» в нативном confirm): UAC НЕ появляется; служба остаётся `running` (`Running`); никаких остановок и удалений.
- Шаг Б («Да» в confirm, «Нет» в UAC): служба в SCM НЕ удалена (`STATE=running`), `ScriptDeckService.exe` существует, права на `tmp`/`log`/`data/history` не сняты принудительно без причины (`service` не задевает права на них при отмене), `config\deck.json` на месте. В панели отображается понятное уведомление об отмене/невозможности запуска удаления (в UI виден текст про запрос прав администратора, когда UAC не прошёл — `request_elevation` при отмене возвращает понятную строку ошибки «Запрос прав администратора отменён или не удалось запустить установщик службы», либо, если отмена пришла позже в SCM, служба всё равно остаётся установленной; записывайте только факт состояния SCM).
- Шаг В («Да» + «Да»): служба исчезает из SCM (`STATE=missing`); файлы `ScriptDeckService.exe`, `version.txt` и `root.txt` удалены (`GONE=True` для всех трёх); папка `%ProgramFiles%\ScriptDeck` удалена только если пуста (`remove_installed_files` вызывает `remove_dir` — проверить булево `Test-Path` на папку тоже можно: если она осталась, она должна быть пустой от файлов службы — проверьте `@(Get-ChildItem $pfDir -Force -ErrorAction SilentlyContinue).Count -eq 0` без списка имён файлов!); число оставшихся ACE под SID виртуального сервиса (`SERVICE_SID_ACE_LEFT`) на корне, `config`, `data`, `data\history`, `data\service`, `tmp`, `log` равно **`0`**.
- Данные пользователя НЕ удалены: `DECK_KEPT=True`, `BAK_KEPT=True`, `HISTORY_DB_KEPT=True`. Панель открывается и сохраняет кнопки без ошибки (`deck.json` валиден — можно в UI изменить цвет кнопки и нажать «Сохранить»). Кнопка «Установить службу» в «Настройках» появилась снова (пароль журнала сохранился — стоит плашка «Пароль задан»).

Что записать (PASS/FAIL/BLOCKED):
- `PASS` только при выполнении всех трёх подшагов А, Б, В и всех булевых проверок файлов/панели/числа `SERVICE_SID_ACE_LEFT=0`. Записывайте: `cancelLeftRunning=true; uacAfterCancel=false; uacNoLeftRunning=true; afterYes_State=missing; svcExe/version/rootTxt gone=true/1; panel & bak & history kept=true/1; serviceSidAceLeft=0; installBtnBackWithPasswordKept=true`.
- Скриншоты: можно приложить скриншот самого нативного confirm «Остановить и удалить фоновую службу? Панель и scripts останутся на месте.» (в нём нет ни путей, ни команд — безопасный кадр!), а также ссылку на `vm_harness --op query-state` или текстовый лог только из перечисленных выше булевых команд `KEY=VALUE`. Откат снимка после блока обязателен — укажите в evidence факт «снимок возвращён: True/False».
- `BLOCKED` — если не получилось поставить службу для предусловия (опишите причину — например, пароль не был задан, тогда сначала выполнить шаги M-03, и т.д.).

---

### M-06 · Перезагрузка ВМ и автозапуск службы при закрытом окне панели

Цель: показать, что минутные тики делает Windows-служба (`ScriptDeckService.exe` под виртуальным сервисным аккаунтом `NT SERVICE\ScriptDeck` в сессии 0), а не открытое окно панели, и что служба пишет в зашифрованный журнал без ввода пароля в UI (используя ключ `data/service/journal.secret`, запечатанный для машины через DPAPI).

Предусловия: чистый тестовый снимок ВМ. В `$manualRoot` (например, `C:\VM-Roots\M06 Панель`) лежит подготовленный тестовый root с заданным паролем журнала и одной тестовой кнопкой по расписанию (`cron = '* * * * *'`, `enabled=true`, `elevated=false`, команда `Add-Content` одной строки в `tmp\reboot-sched.marker` относительно `.`). Служба ставится из повышенной консоли администратора ВМ хелпером (или через UI «Установить службу» + UAC «Да» из `$manualRoot\ScriptDeck.exe` — тогда пароль в `$manualRoot` задаётся раньше через форму «Настройки»). Проще всего через хелпер из консоли администратора ВМ — так вы не перепутаете права на `%LOCALAPPDATA%` разных пользователей; ручной UAC при установке уже проверен отдельно в `M-02`!

Подготовка в повышенной консоли PowerShell администратора ВМ (пароль придумайте на ВМ и запомните для проверки журнала; никуда не выводите и не кладите в argv):
1. Введите пути и подготовьте папку:
   ```powershell
   $hv = 'C:\SD-Artifacts\vm_harness.exe'
   $manualRoot = 'C:\VM-Roots\M06 Панель'
   New-Item -ItemType Directory -Path $manualRoot -Force | Out-Null
   ```
2. Задайте пароль журнала через `Invoke-InitJournalSafe -HarnessPath $hv -RootPath $manualRoot` (функция определена в разделе 5.2 — вставьте её в эту же консоль заранее; она читает пароль скрыто и передаёт в `stdin` хелпера, печатает только строки `KEY=VALUE` и `INIT_EXIT=0`). Убедитесь, что в выводе есть `OK=1` и `INIT_EXIT=0`.
3. Сохраните одну кнопку по расписанию (`tick` пишет строку `rboot-<tag>` в `tmp\reboot-sched.marker` и сразу завершается — без долгого `sleep`, в `tick` `sleep-seconds` не используется) — сначала выключенную, затем включённую (для существования `.bak`), сохранив UUID кнопки в переменной:
   ```powershell
   $btnReboot = [Guid]::NewGuid().ToString()
   $mkr = 'reboot-sched.marker'
   & $hv --op save-deck --root $manualRoot --button-id $btnReboot --mode tick --tag rboot --marker $mkr --cron '* * * * *' --enabled 0
   Start-Sleep -Seconds 2
   & $hv --op save-deck --root $manualRoot --button-id $btnReboot --mode tick --tag rboot --marker $mkr --cron '* * * * *' --enabled 1
   & $hv --op read-deck --root $manualRoot
   ```
   `read-deck` должен вернуть `OK=1`, `RECOVERED=0`, `BUTTONS=1`, `ENABLED_CRON=1`, `ELEVATED_CRON=0` (строки этого вывода можно сохранить в evidence — там только числа и булевы).
4. Установите службу на этот корень:
   `& $hv --op install --root $manualRoot --source-exe 'C:\SD-Artifacts\ScriptDeck.exe'`
   Ожидается `OK=1`, `ROOT_MARKER_MATCH=1`, `SERVICE_EXE=1` и `$LASTEXITCODE -eq 0`.
   Проверьте сразу, что служба обслуживает именно `$manualRoot`, и снимите начальные значения маркера и журнала (дождитесь первых 1–2 минут работы или снимите точку отсчёта прямо перед перезагрузкой):
   `& $hv --op query-state` → `STATE=running`.

Человек делает:
1. Запишите точку отсчёта **перед** перезагрузкой (в обычной или в этой консоли — переменную/значение запишите в файл на диске ВМ, потому что обычный перезапуск Windows сохраняет файлы диска ВМ; откат снимка НЕ выполняется!):
   ```powershell
   $beforeFile = 'C:\SD-Artifacts\m06-before.txt'   # папка C:\SD-Artifacts НЕ внутри $manualRoot!
   $mPath = Join-Path $manualRoot 'tmp\reboot-sched.marker'
   $lenBefore = 0
   if (Test-Path -LiteralPath $mPath) { $lenBefore = (Get-Item -LiteralPath $mPath).Length }
   $btnSaved = $btnReboot
   @(
       'BTN_ID=' + $btnSaved,
       'LEN_BEFORE=' + [string]$lenBefore,
       'WALL_UTC_BEFORE=' + [DateTimeOffset]::UtcNow.ToUnixTimeSeconds().ToString()
   ) | Set-Content -LiteralPath $beforeFile -Encoding ascii
   Get-Content -LiteralPath $beforeFile
   ```
   Запомните записанное время `WALL_UTC_BEFORE` (Unix-секунды UTC — число, не секрет).
2. **Убедитесь, что окно панели `ScriptDeck.exe` закрыто** (вы его и не открывали при установке хелпером; если открывали — закройте крестиком и проверьте):
   ```powershell
   $guiCountNow = @(Get-Process -Name 'ScriptDeck' -ErrorAction SilentlyContinue).Count
   'GUI_PROC_BEFORE_REBOOT=' + [string]$guiCountNow
   ```
   Должно быть `0` (процесс окна панели называется `ScriptDeck`, а процесс установленной службы — `ScriptDeckService`).
3. Штатно перезагрузите гостевую ОС: меню Пуск → Перезагрузка (или штатная команда виртуализатора «Перезагрузить гостевую ОС»). Не использовать «Hard Reset» и не возвращать снимок.
4. После перезагрузки ВМ **не входите сразу в пользовательский сеанс и НЕ открывайте `ScriptDeck.exe`**: подождите на экране входа около **3 минут**, а затем войдите под тестовым пользователем ВМ. Первые 3 минуты после старта службы система работает без единого интерактивного входа пользователя — это наглядное доказательство работы фоновой службы самой по себе.
5. После входа подождите ещё ~1 минуту (чтобы точно закрыть минутный слот) и **не открывая GUI панели** снимите состояние в консоли PowerShell:
   ```powershell
   & 'C:\SD-Artifacts\vm_harness.exe' --op query-state
   $svcCim = Get-CimInstance Win32_Service -Filter "Name='ScriptDeck'" -ErrorAction SilentlyContinue
   $isAuto = $false
   if ($null -ne $svcCim) { $isAuto = ($svcCim.StartMode -eq 'Auto') }
   $guiCountAfter = @(Get-Process -Name 'ScriptDeck' -ErrorAction SilentlyContinue).Count
   $mPath = 'C:\VM-Roots\M06 Панель\tmp\reboot-sched.marker'
   $lenAfter = 0
   if (Test-Path -LiteralPath $mPath) { $lenAfter = (Get-Item -LiteralPath $mPath).Length }
   'AUTO_MODE=' + [string]$isAuto + '; GUI_PROC_COUNT=' + [string]$guiCountAfter
   'MARKER_LEN_AFTER_REBOOT=' + [string]$lenAfter
   ```
   (В PowerShell, если `$manualRoot` содержит пробелы, вставьте путь в одинарных кавычках или постройте его через `Join-Path` из переменной `$manualRoot`, как сделано выше: пусть `$manualRoot = 'C:\VM-Roots\M06 Панель'` повторно задано в консоли после перезагрузки — переменные PowerShell при перезагрузке ОС сбрасываются! Поэтому заново задайте `$manualRoot` и `$btnReboot` в консоли после входа из файла `m06-before.txt`: считайте `BTN_ID` строкой `$btnReboot = ((Get-Content -LiteralPath 'C:\SD-Artifacts\m06-before.txt') | Where-Object { $_ -like 'BTN_ID=*' }) -replace '^BTN_ID=', ''` и `lenBefore` из строки `LEN_BEFORE=…`, либо используйте `Read-Host` для ввода GUID кнопки с клавиатуры. Пример чистого восстановления значений после ребута:
   ```powershell
   $beforeLines = @(Get-Content -LiteralPath 'C:\SD-Artifacts\m06-before.txt')
   $btnReboot = ''
   $lenBefore = 0
   foreach ($bl in $beforeLines) {
       if ($bl.StartsWith('BTN_ID=')) { $btnReboot = $bl.Substring(7) }
       if ($bl.StartsWith('LEN_BEFORE=')) { $lenBefore = [int]($bl.Substring(11)) }
   }
   $manualRoot = 'C:\VM-Roots\M06 Панель'
   $mPath = Join-Path (Join-Path $manualRoot 'tmp') 'reboot-sched.marker'
   $lenAfter = 0
   if (Test-Path -LiteralPath $mPath) { $lenAfter = (Get-Item -LiteralPath $mPath).Length }
   'BTN_LEN=' + [string]$btnReboot.Length + '; LEN_BEFORE=' + [string]$lenBefore + '; LEN_AFTER=' + [string]$lenAfter
   ```
   )
6. Проверьте, что служба сама записала новые строки в **зашифрованный** журнал, без ввода пароля в окно панели — через `Invoke-JournalSummarySafe` (из раздела 5.2, вставьте функцию в эту консоль), вводя пароль на скрытый запрос:
   `Invoke-JournalSummarySafe -HarnessPath 'C:\SD-Artifacts\vm_harness.exe' -TestRoot $manualRoot -ButtonId $btnReboot`
   Выпишите числа `MATCH`, `OK_CODE0`, `SRC_SCHED`, `CANCELLED`, `TIMED_OUT`, `NONZERO`, `SKIPPED` и флаги `OK`, `UNLOCK`.

Ожидается:
- До перезагрузки и после неё процесс окна панели не запущен: `GUI_PROC_BEFORE_REBOOT=0` и `GUI_PROC_COUNT=0`.
- Служба сама зарегистрирована на автоматический запуск и после перезагрузки находится в `Running`: хелпер `--op query-state` выводит `QUERY_OK=1` и `STATE=running`, а `Win32_Service.StartMode` равен `Auto` (`AUTO_MODE=True`).
- Служба запускает тик-кнопку по расписанию без открытого окна и без входа пользователя: длина файла-метки `tmp\reboot-sched.marker` выросла (`MARKER_LEN_AFTER_REBOOT > MARKER_LEN_BEFORE_REBOOT`).
- Журнал службы пишется автоматически: пароль в окно панели после ребута никто не вводил (окно вообще не запускалось), тем не менее `Invoke-JournalSummarySafe` с вашим паролем даёт `OK=1`, `UNLOCK=1`, `SKIPPED=0` (все строки базы читаемы ключом, `SKIPPED` = 0), и для этой кнопки (`-ButtonId $btnReboot`) `OK_CODE0 >= 1`, `SRC_SCHED >= 1`, а `CANCELLED = 0`, `TIMED_OUT = 0`, `NONZERO = 0` для коротких тиков. Число `MATCH` по этому `button-id` больше нуля и соответствует росту файла-маркера (каждый успешный тик и дописал строку в маркер, и записал `OK_CODE0`/`SRC_SCHED` в историю).

Что записать (PASS/FAIL/BLOCKED):
- По правилу навыка S для расписания дополнительно указать часовой пояс (UTC-смещение числом), плановые слоты окна (например, «окно ~4 минуты бодрствования после ребута — 3–4 минутных слота») и фактическое число записей (`OK_CODE0`) и меток (длина/прирост маркера).
- В «получено»: `GUI_PROC_COUNT=0; AUTO_MODE=True; query-state=running; markerGrew=true; journal OK=1, UNLOCK=1, SKIPPED=0; MATCH/OK_CODE0/SRC_SCHED = <числа>; CANCELLED=TIMED_OUT=NONZERO=0`.
- `PASS` — если всё совпало; `FAIL` — если после ребута `GUI_PROC_COUNT` оказался `> 0` (окно само открылось или автостарт панели перепутали со службой), служба не `running`/`Auto`, тики в новую папку не пишутся или `journal` не содержит записей службы при закрытом UI; `BLOCKED` — с причиной и способом завершения (например, гипервизор запрещает штатный рестарт гостевой ОС).
- В конце сессии тестов на этом снимке откатите ВМ к чистому снимку.

---

### M-07 · Сон / гибернация и пробуждение ВМ

Что обещает реальный код `Scheduler` (`crates/scheduler/src/lib.rs`) — не придумывая внешних требований:
- Планировщик держит время следующего слота (`next`) в памяти процесса службы. Цикл службы вызывает `poll(&buttons, now)` с текущим локальным временем (`now`).
- Запуск слота происходит, только если `now >= occurrence` и разница `now - occurrence` не превышает `DISPATCH_GRACE = 15 секунд`. Слоты, которые прошли более чем за 15 секунд до `now` (а во время сна длительностью 5–10 минут таких минутных слотов несколько!), не попадают в запуск: они пересчитываются через `expression.next_after(now)` — **в ближайший будущий слот после текущего времени пробуждения**.
- Следовательно, ожидается **не** «служба наверстает все пропущенные за сон минуты», а **наоборот**: пропущенные во сне слоты скипаются без лавины догона, служба остаётся работать и продолжает выполнять уже новые, будущие минутные слоты после пробуждения.

Предусловия: служба `Running` на тестовом root (`$manualRoot`), пароль журнала задан и вам известен, сохранена одна включённая кнопка `tick` с `cron = '* * * * *'`, `enabled=true`, `elevated=false` (команда добавляет короткую строку в `tmp\sleep-sched.marker`, рабочая папка `.`, длительный `sleep` выключен) и известен её UUID `$btnSleep` (`GUID`). До сна убедитесь в консоли, что служба реально выполняет эти тики: маркер `tmp\sleep-sched.marker` появился и его размер вырос за последнюю минуту, а `query-state` выдаёт `STATE=running`.

Человек делает:
1. Перед сном подготовьте в консоли PowerShell на ВМ значения счётчиков (используйте `MATCH` по UUID кнопки — общий счётчик записей этой кнопки в журнале — и длину файла-метки, чтобы ничего не зависело от сдвига системного времени):
   - Вставьте в консоль функцию `Invoke-JournalSummarySafe` из раздела 5.2 (она печатает только безопасные строки `KEY=VALUE` и `HARNESS_EXIT=…`). Чтобы получить значения переменными без ручного переписывания чисел с экрана, используйте функцию `Get-JournalAggCounts` из раздела 5.2 (пароль запрашивается скрыто **один раз за вызов**; вызывайте её вручную в три момента и вводите пароль на скрытый запрос вручную — безопасно и без автоматизации ввода паролей).
   - Снимите точку «до сна» и сохраните в файл на диске ВМ (для удобства чтения и записи сразу):
     ```powershell
     $hv = 'C:\SD-Artifacts\vm_harness.exe'
     $manualRoot = 'C:\VM-Roots\M07 Панель'   # укажите ваш тестовый root со службой!
     # Если кнопка с cron создавалась через UI, а не хелпером, укажите в $btnSleep её UUID (36 символов с дефисами).
     # Переменная $btnSleep должна содержать GUID вашей cron-кнопки: если она не задана,
     # задайте вручную: $btnSleep = Read-Host -Prompt 'Введите GUID кнопки'
     $before = Get-JournalAggCounts -HarnessPath $hv -TestRoot $manualRoot -ButtonId $btnSleep
     $mPath = Join-Path (Join-Path $manualRoot 'tmp') 'sleep-sched.marker'
     $lenBefore = 0
     if (Test-Path -LiteralPath $mPath) { $lenBefore = (Get-Item -LiteralPath $mPath).Length }
     $sleepStateFile = 'C:\SD-Artifacts\m07-sleep-state.txt'
     $wallBefore = [DateTimeOffset]::UtcNow.ToUnixTimeSeconds()
     @(
         'M_BEFORE=' + [string]$before.Match,
         'L_BEFORE=' + [string]$lenBefore,
         'W_BEFORE=' + [string]$wallBefore
     ) | Set-Content -LiteralPath $sleepStateFile -Encoding ascii
     'BEFORE_SAVED M_BEFORE=' + [string]$before.Match + ' MATCH_OR_OK0_BEFORE=' + [string]$before.Ok0
     ```
2. Засеките реальное время сна по внешним часам (часы на телефоне/часы хоста — не гостевые часы ВМ, потому что у гостя часы могут замереть во сне и «прыгнуть» после пробуждения!): засеките момент ухода в сон. Усыпьте гостевую ОС на **6–10 минут** одним из способов:
   - Пуск → Завершение работы → **Сон** (если пункт «Сон» есть в гостевой ОС — режим `Guest Sleep`);
   - или штатная **Гибернация** гостевой ОС (если включена в госте — режим `Hibernate`);
   - или меню гипервизора **«Приостановить (Suspend to disk / Pause)»**. Различайте три разных вещи и укажите в отчёте, что именно делали:
     - `Guest Sleep` — гостевая Windows перешла в сон (S3/Modern Standby);
     - `Guest Hibernate` — гостевая Windows выполнила гибернацию на диск и выключилась с сохранением памяти;
     - `Hypervisor Pause` — гипервизор просто приостановил виртуальный процессор ВМ без перехода гостевой ОС в сон (тогда процесс службы внутри ВМ просто «заморожен» — с точки зрения `poll` при возобновлении это то же самое большое скачкообразное отставание `occurrence` от `now`, и правило `DISPATCH_GRACE=15s` применяется идентично!). Запишите в отчёт точное название выбранного режима (`modeUsed=...`), не называя `Pause` гипервизора гостевым сном Windows.
   - Убедитесь визуально, что ВМ **действительно** ушла в выбранный режим (состояние в панели гипервизора — `Saved/Suspended` или экран сна) и простояла в нём 6–10 минут по внешним часам.
3. Разбудите ВМ штатно (кнопка питания гипервизора/клавиша пробуждения/«Продолжить»), войдите в сеанс тестового пользователя и **не открывайте окно GUI панели `ScriptDeck.exe`**. Нам не важно, сколько секунд занял ввод вашего пароля Windows на экране входа — мы сравниваем **накопленные общие счётчики записей этой кнопки** (`MATCH` в базе по её UUID) и размер её файла-маркера между двумя точками:
- точка «до сна» (сохранена в `m07-sleep-state.txt` перед усыплением ВМ);
- точка «через 3 минуты бодрствования после пробуждения» (после входа на рабочий стол подождите ровно 3 минуты по часам гостя).

Почему эти две точки не зависят от скорости ввода пароля при входе: если бы планировщик «наверстывал» пропущенные за сон запуски, то за окно длиной `N_sleep + ~3` минут он бы выполнил около `N_sleep + 3` запусков (все минутные слоты и во время сна, и после пробуждения). А по коду планировщика слоты, прошедшие более чем 15 секунд до `poll` (`DISPATCH_GRACE = 15s`), пропускаются и пересчитываются через `next_after(now)` на будущее — значит выполнятся **только** новые минутные слоты за ~3 минуты после пробуждения плюс максимум пара приграничных слотов на входе/выходе из сна.

Возьмите точные значения «через 3 минуты после входа на рабочий стол» (`MATCH`, `OK_CODE0` через `Get-JournalAggCounts`, длину маркера и `query-state`) и сохраните результаты в переменные `$after` (`Match`, `Ok0`, `$lenAfter3`), посчитайте разницы:
     ```powershell
     $sLines = @(Get-Content -LiteralPath 'C:\SD-Artifacts\m07-sleep-state.txt')
     $mBefore = 0; $lenBefore = 0
     foreach ($sl in $sLines) {
         if ($sl.StartsWith('M_BEFORE=')) { $mBefore = [int]$sl.Substring(9) }
         if ($sl.StartsWith('L_BEFORE=')) { $lenBefore = [int]$sl.Substring(9) }
     }
     $after = Get-JournalAggCounts -HarnessPath $hv -TestRoot $manualRoot -ButtonId $btnSleep
     $mPath = Join-Path (Join-Path $manualRoot 'tmp') 'sleep-sched.marker'
     $lenAfter = 0
     if (Test-Path -LiteralPath $mPath) { $lenAfter = (Get-Item -LiteralPath $mPath).Length }
     $dm = $after.Match - $mBefore
     $dlen = $lenAfter - $lenBefore
     'MATCH_DELTA_TOTAL=' + [string]$dm + '; LEN_DELTA_TOTAL=' + [string]$dlen
     'AFTER_CODES Code=' + [string]$after.Code + ' OK=' + [string]$after.Ok + ' SRC=' + [string]$after.Src
     & $hv --op query-state
     ```
4. Дополнительно убедитесь, что служба продолжает нормальный режим работы и записи продолжают появляться в будущие слоты (в течение этих 3 минут бодрствования выше уже наблюдали прирост `MATCH` и `OK_CODE0`, т.е. свежие слоты по новому времени выполнились, а не застыли на старом слоте). Убедитесь, что маркер лежит в `$manualRoot\tmp`, а журнал открывается (`Code = 0`, `OK = 1`).

Ожидается (строго по коду):
- Служба выживает после сна/гибернации/паузы гипервизора и продолжает работать: `query-state` после пробуждения и через 3 минуты выдаёт `STATE=running`; база журнала не повреждена (`Code=0`, `OK=1` — ключ `journal.secret` читается службой как и раньше).
- За весь промежуток «непосредственно перед сном → через ~3 минуты бодрствования после пробуждения» (окно реального времени ≈ `N_sleep + ~3` минут, где `N_sleep` = 6–10 минут сна) количество запусков этой кнопки **не равно** числу минут этого промежутка:
  - `MATCH_DELTA_TOTAL` (и рост маркера по строкам — `LEN_DELTA_TOTAL` пропорционален малому числу запусков) лежит в пределах **небольшого диапазона `>= 1` и `<= 7`** (новые минутные тики за ~3 минуты после пробуждения — это примерно `2`–`4` выполнения плюс максимум `1`–`2` пограничных слота на границе сна/пробуждения в пределах `DISPATCH_GRACE=15s`; суммарно `1..=7`, а при `N_sleep` = 8 минутах это втрое меньше, чем «догон всех пропущенных» `~11`!). Главное сравнение: `MATCH_DELTA_TOTAL` **существенно меньше** ожидаемого при полном догоне (`<< N_sleep + 3`).
  - Планировщик не «завис» в ожидании старого слота после пробуждения: свежие тики выполняются после пробуждения (`MATCH_DELTA_TOTAL >= 1` и файл-маркер вырос `LEN_DELTA_TOTAL > 0`).

Что записать (PASS/FAIL/BLOCKED):
- По правилу S для cron указать часовой пояс (UTC-смещение), тип режима сна (`Guest Sleep` / `Guest Hibernate` / `Hypervisor Pause`), плановую длительность сна `N_sleep` минут (фактическую по внешним часам), `N` плановых минутных слотов за время сна и **число фактических запусков/меток** за окно «до сна → +3 минуты после пробуждения» (`MATCH_DELTA_TOTAL`, рост размера файла `LEN_DELTA_TOTAL`), а также что служба `running` и журнал читается (`OK=1`).
- `PASS` — если служба `running`, журнал читается (`Code=0, OK=1`), тики после пробуждения продолжаются (`MATCH_DELTA_TOTAL >= 1`, маркер вырос) и массовой догонки пропусков за время сна нет (`MATCH_DELTA_TOTAL <= 7` при `N_sleep` 6–10 минут — т.е. сильно меньше `N_sleep + 3`).
- `FAIL` — если после сна служба падает в `Stopped`/`missing`, журнал перестаёт читаться/писаться (`SKIPPED>0` или ошибки открытия хранилища — зафиксированные как отказ функции по `Code != 0`), планировщик перестаёт запускать тики после пробуждения (`MATCH_DELTA_TOTAL == 0` за 3+ минуты бодрствования) или служба «заваливает» очередью все пропущенные за 6–10 минут сна запуски (`MATCH_DELTA_TOTAL` близко к `N_sleep + 3`, например `≥ 8`).
- `BLOCKED` — если на этой конфигурации гипервизора/гостевой ОС ни один из режимов сна/паузы недоступен; указать причину и способ завершения (например, «в настройках гипервизора включить поддержку ACPI sleep / snapshot pause»). После блока вернуть снимок ВМ.

---

### M-08 · Перевод системных часов вперёд и назад + переход DST

Этот блок выполняется **только на снимке ВМ**, который сразу после блока обязательно откатывается в гипервизоре. Не переводите часы на своей основной рабочей системе.

Факты из исходников планировщика (`crates/scheduler/src/lib.rs`), на которые опираются ожидания:
- Цикл службы вызывает `scheduler.poll(&deck, chrono::Local::now())` примерно раз в секунду — службу **не нужно** перезапускать после смены часов, она получает новое значение `now` в следующей итерации цикла.
- `DISPATCH_GRACE = 15` секунд: уже наступивший слот запускается, только если `now >= occurrence` и `now.signed_duration_since(occurrence) <= DISPATCH_GRACE`. Если сдвиг часов перескочил слот дальше чем на 15 секунд в прошлое, этот слот **не выполняется**, а следующее время запуска пересчитывается через `expression.next_after(now)` (ближайший будущий слот от нового времени).
- Ветка `now < *occurrence` (часы сдвинулись назад): планировщик пересчитывает слот через `expression.next_after(now)` и заменяет сохранённый, если новый рассчитанный момент **раньше** ранее сохранённого. Для cron `* * * * *` при откате часов назад на −20 минут сохранённый `occurrence` остаётся на моменте времени примерно через +20 минут относительно нового `now`, а `next_after(now)` даёт ближайшую следующую минуту от нового `now` — условие пересчёта истинно, и тики продолжают идти на новой минутной сетке, а не молчат ~20 минут.
- В репозитории есть Rust unit-тест логики на искусственных часах `moving_the_clock_back_recomputes_an_overdue_next_slot` (`crates/scheduler/src/lib.rs`). Это проверка кода на fake clock — она не заменяет живой тест службы на ВМ и не означает, что ручной сценарий `M-08` уже пройден («есть код, не проверено» на живой ВМ до вашего результата).
- Для самого часа сезонного перехода DST заранее заявленного «проверенного» числа срабатываний внутри пропущенного («несуществующего») или повторяющегося часа в документации **не утверждается**: поведение определяется взаимодействием `CronExpression::next_after` и `chrono::Local` на выбранном часовом поясе Windows («есть код, не проверено» до вашего замера). На ВМ мы записываем **измеренные** числа тиков и проверяем критерий здоровья службы, чтения журнала и возобновления обычного минутного темпа уже после завершения перехода.

Подготовка снимка (обязательна до перевода часов):
1. В настройках гипервизора для этой тестовой ВМ **отключите синхронизацию времени с хостом** (Hyper-V: Integration Services → «Time synchronization»; VMware: VM Settings → VMware Tools → «Synchronize guest time with host»; VirtualBox/Guest Additions — параметр синхронизации времени гостя с хостом). Если гипервизор технически не позволяет отключить эту синхронизацию — части A и B получают `BLOCKED` (не засчитывайте измерения, в которых хост молча вернул часы назад!).
2. В консоли PowerShell, запущенной **от имени администратора на снимке ВМ**, остановите и отключите службу времени Windows `W32Time` на время теста (после блока откат снимка вернёт `W32Time` сам):
   ```powershell
   Stop-Service -Name 'W32Time' -Force
   Set-Service -Name 'W32Time' -StartupType Disabled
   ```
3. Подготовьте тестовый корень службы `$manualRoot` с заданным паролем журнала и одной включённой кнопкой по расписанию: тег `clktick`, маркер `clock-sched.marker`, `cron` = `* * * * *`, `elevated=0`, `mode` = `tick` (хелпер соберёт команду `Add-Content -LiteralPath 'tmp\clock-sched.marker' -Value 'clktick'` с рабочей папкой `.`):
   ```powershell
   # В повышенной консоли администратора ВМ. Функция Invoke-InitJournalSafe определена в разделе 5.2.
   $hv = 'C:\SD-Artifacts\vm_harness.exe'
   $manualRoot = 'C:\VM-Roots\M08 Панель'
   New-Item -ItemType Directory -Path $manualRoot -Force | Out-Null
   Invoke-InitJournalSafe -HarnessPath $hv -RootPath $manualRoot
   $btnClock = [Guid]::NewGuid().ToString()
   & $hv --op save-deck --root $manualRoot --button-id $btnClock --mode tick --tag clktick --marker clock-sched.marker --cron '* * * * *' --enabled 0
   Start-Sleep -Seconds 2
   & $hv --op save-deck --root $manualRoot --button-id $btnClock --mode tick --tag clktick --marker clock-sched.marker --cron '* * * * *' --enabled 1
   & $hv --op read-deck --root $manualRoot
   & $hv --op install --root $manualRoot --source-exe 'C:\SD-Artifacts\ScriptDeck.exe'
   & $hv --op query-state
   ```
   Ожидается: `read-deck` → `OK=1`, `BUTTONS=1`, `ENABLED_CRON=1`, `ELEVATED_CRON=0`; `install` → `OK=1` (код возврата `0`); `query-state` → `QUERY_OK=1`, `STATE=running`. Если панель в `$manualRoot` должна быть только этой одной кнопкой — хелпер `save-deck` уже создаёт её с одной кнопкой; окно GUI панели во время `M-08` держите **закрытым**, чтобы ручные запуски из GUI не смешались с тиками службы.
4. Вычислите один раз **точный размер в байтах одного тика** в маркере эталонным файлом с той же строкой `clktick` и вставьте числа в блокнот (если закроете консоль — задайте переменные заново по тем же строкам):
   ```powershell
   $mFile = Join-Path (Join-Path $manualRoot 'tmp') 'clock-sched.marker'
   $refFile = Join-Path (Join-Path $manualRoot 'tmp') 'ref-one-tick.txt'
   if (Test-Path -LiteralPath $refFile) { Remove-Item -LiteralPath $refFile -Force }
   Add-Content -LiteralPath $refFile -Value 'clktick'
   $bytesPerTick = [int](Get-Item -LiteralPath $refFile).Length
   'BYTES_PER_TICK=' + [string]$bytesPerTick
   ```
   Записывайте `$bytesPerTick` и число `m0`/`m1`/`m2` сразу в текстовый файл на диске ВМ (например `C:\SD-Artifacts\m08-results.txt`), если боитесь потерять цифры — через `Add-Content -LiteralPath 'C:\SD-Artifacts\m08-results.txt' -Value (...)` (файл `m08-results.txt` лежит вне `$manualRoot`, в отчёт идут только эти числа и строки `STATE=...`).

Как измерять число тиков без погрешности:
- Внутри коротких временных окон после скачка часов (`20` секунд, `150` секунд, `180` секунд) **не вызывайте** команды, спрашивающие пароль через `Read-Host` — время печатания вами пароля исказило бы окно!
- Измеряйте только длину файла-маркера `.Length` — эта операция занимает миллисекунды и не требует пароля (`tick` дописывает одну и ту же строку в первую долю секунды запуска). Разница длин, поделённая на `$bytesPerTick` при нулевом остатке (`% $bytesPerTick -eq 0`), даёт точное число тиков за окно.
- Проверку записи в журнал (`OK_CODE0`, `SRC_SCHED`, `SKIPPED=0`) делайте **после** истечения секундомерного окна через `Invoke-JournalSummarySafe` (из раздела 5.2) с `-ButtonId $btnClock` — вне секундомера время ввода пароля ничего не меняет.

Человек делает — Часть A (скачок часов вперёд на +10 минут):

В повышенной консоли администратора ВМ выполните последовательность **без пауз между шагами для ввода текста** (одной вставкой из трёх команд `m0` → `Set-Date` → `Start-Sleep`):

```powershell
$m0 = 0
if (Test-Path -LiteralPath $mFile) { $m0 = (Get-Item -LiteralPath $mFile).Length }
Set-Date (Get-Date).AddMinutes(10)
Start-Sleep -Seconds 20
$m1 = (Get-Item -LiteralPath $mFile).Length
```

Затем продолжите тем же окном сразу (можно тоже одной вставкой вместе с предыдущим блоком — просто последовательно добавьте строки в одну общую вставку!):

```powershell
Start-Sleep -Seconds 180
$m2 = (Get-Item -LiteralPath $mFile).Length
$bA1 = $m1 - $m0
$bA2 = $m2 - $m1
'BYTES_PER_TICK=' + [string]$bytesPerTick
'A_JUMP20S_BYTES=' + [string]$bA1 + '; MOD=' + [string]($bA1 % $bytesPerTick) + '; TICKS=' + [string][int]($bA1 / $bytesPerTick)
'A_NEXT180S_BYTES=' + [string]$bA2 + '; MOD=' + [string]($bA2 % $bytesPerTick) + '; TICKS=' + [string][int]($bA2 / $bytesPerTick)
& $hv --op query-state
```

Сохраните эти выведенные строки в записи теста (в них только числа и `QUERY_OK`/`STATE`). Вне секундомера снимите журнал через `Invoke-JournalSummarySafe` с `-ButtonId $btnClock`.

Человек делает — Часть B (скачок часов назад на −20 минут):

На текущих часах гостя (они сейчас на +10 минут от исходного мирового времени), без перезапуска службы и с закрытым окном GUI панели выполните одну вставку без пауз ввода:

```powershell
$mb0 = (Get-Item -LiteralPath $mFile).Length
Set-Date (Get-Date).AddMinutes(-20)
Start-Sleep -Seconds 150
$mb1 = (Get-Item -LiteralPath $mFile).Length
$bB = $mb1 - $mb0
'B_BACK150S_BYTES=' + [string]$bB + '; MOD=' + [string]($bB % $bytesPerTick) + '; TICKS=' + [string][int]($bB / $bytesPerTick)
& $hv --op query-state
```

Вне секундомера проверьте журнал через `Invoke-JournalSummarySafe` с `-ButtonId $btnClock`.

Ожидается по частям A и B:
- Часть A (`+10` минут = ровно `600` с, кратно минуте, поэтому секунда внутри минуты `SS` не меняется): старый запланированный слот `occurrence` оказывается позади нового `now` на `540 + SS`…`599` секунд (`SS` ∈ `0..59`), что в разы больше `DISPATCH_GRACE = 15s`. Все 10 пропущенных минутных слотов скачка в момент скачка **не выполняются**.
  - В окне `20` с после прыжка свежий слот `next_after(now)` стоит на `:00` следующей минуты — он случится через `60 − SS` секунд (`1..=60` с) и попадёт в 20-секундное окно только при `SS ∈ 41..=59`: поэтому `TICKS` за 20 с равно **`0` или `1`**, `MOD` = **`0`**.
  - В окне следующих `180` с нового времени минутные слоты идут штатно: `TICKS` за 180 с ∈ **`2..4`** (`2` или `3` в типичном случае, допускаем `4` на край сетки секунд), `MOD` = **`0`**.
  - Служба `STATE=running` (не падает). Журнал читается (`OK=1`, `UNLOCK=1`, `SKIPPED=0`) и содержит записи этих тиков (`OK_CODE0` и `SRC_SCHED` растут — если хотите получить конкретную разницу, снимите `Get-JournalAggCounts`/`Invoke-JournalSummarySafe` до `Set-Date` в той же консоли, но сразу **перед** началом блока, чтобы пауза ввода пароля была ДО замера `m0`!).
- Часть B (`−20` минут):
  - Служба остаётся `STATE=running`, журнал читается (`OK=1`, `UNLOCK=1`, `SKIPPED=0`).
  - Планировщик **не залипает** на старом `occurrence` в далёком будущем: за `150` секунд нового времени выполняются свежие минутные слоты (`* * * * *` на ближайшей следующей `:00` минуте) — `MOD` = **`0`**, `TICKS` ∈ **`2..3`**: первая `:00` наступает через ≤ 60 с, вторая через ≤ 120 с плюс ~1–3 с на выполнение кнопки — обе укладываются в 150 с. Без ветки пересчёта отката назад слот стоял бы в +20 минутах — и `TICKS` был бы **`0`**.

Ожидаемая запись чисел частей A и B теперь абсолютно однозначна:
- Часть A: `A_JUMP20S` `TICKS` ∈ `{0, 1}`, `MOD=0`; `A_NEXT180S` `TICKS` ∈ `{2, 3}` (допустимо также `4` на самой кромке секунды `180` — поэтому для `180` с критерий `TICKS` ∈ `{2, 3, 4}`), `MOD=0`; `STATE=running`; журнал читается (`OK=1, SKIPPED=0`).
- Часть B: `B_BACK150S` `TICKS` ∈ `{2, 3}`, `MOD=0`; `STATE=running`; журнал читается (`OK=1, SKIPPED=0`).

Человек делает — Часть C (сезонный переход DST):

1. В штатных параметрах «Дата и время» Windows на снимке включите «Автоматически переходить на летнее время и обратно» (не правьте реестр вручную).
2. Выберите часовой пояс Windows с сезонным переводом ровно на 1 час (например, `Central European Standard Time` / `W. Europe Standard Time` — конкретное имя пояса возьмите из списка вашей ОС и запишите в отчёт только значение `(Get-TimeZone).Id` и число часов смещения `(Get-TimeZone).BaseUtcOffset.TotalHours`). Посмотрите в календаре Windows по выбранному году даты воскресений весеннего и осеннего перехода и правило точного часа перевода для этого часового пояса (не гадайте «ночью», а проверьте правило конкретного часового пояса). Помните: служба `W32Time` по-прежнему выключена на снимке, синхронизация времени с хостом отключена!
3. Измеряем поведение службы на устойчивом минутном расписании `* * * * *` вокруг самого перехода — по длине файла-маркера `$mFile` (мгновенные замеры без `Read-Host`), опираясь на внешние часы хоста/телефона (там отсчитываются реальные прошедшие минуты хода ВМ!):
   - Чтобы поставить системные часы точно на нужное воскресенье без долгих попыток набирать дату в `Set-Date`, снимите сначала текущее время гостя: `Get-Date`. Посчитайте конкретный момент старта. В PS 5.1 формат строки даты при `Set-Date '...'` зависит от культуры ВМ! Чтобы не зависеть от культуры и формата даты вообще, используйте типизированный объект `DateTime` через `New-Object DateTime(Год, Месяц, День, Час, Минута, Секунда)` — конструктор от чисел работает одинаково при любой культуре Windows:
     ```powershell
     # Пример: поставить ЛОКАЛЬНОЕ время ГОД=2026, МЕСЯЦ=3, ДЕНЬ=29, 02:45:00 (подставьте ГОД/ДЕНЬ своего воскресенья перехода!):
     $dtStart = New-Object DateTime(2026, 3, 29, 2, 45, 0)
     Set-Date -Date $dtStart
     ```
     Сверьтесь с правилом перевода вашего часового пояса (момент перехода в UTC — например, `01:00 UTC` последнего воскресенья марта в большинстве европейских поясов) и выставьте `$dtStart` так, чтобы момент перехода попал в 30-минутное окно наблюдения. Проверьте одной командой после `Set-Date`:
     `$nowUtc = [DateTimeOffset]::UtcNow; 'NOW_UTC=' + $nowUtc.ToString('HH:mm:ss')` — отображаемое время `HH:mm:ss` в UTC должно быть за 8–12 минут до момента сезонного перевода (например, `01:00:00` UTC для европейских правил); если разница иная — поправьте `$dtStart` и повторите `Set-Date`.
   - Сразу в момент, когда осталось ~10 минут до сезонного перехода (это заметит сам Windows при сдвиге часов — вы уже на снимке и `W32Time` выключена, поэтому смена offset часового пояса произойдёт сама внутри системы!), запишите начальный размер маркера `$c0 = (Get-Item -LiteralPath $mFile).Length` и момент по часам телефона/хоста. Без пароля и без пауз!
   - Подождите по внешним часам (часы хоста или телефона) ровно **30 минут реального времени** и сразу, придя к ПК после таймера, введите одну короткую команду без ввода пароля:
     `$c1 = (Get-Item -LiteralPath $mFile).Length`
     (Если сел на клавиатуре не ровно в 30-й минуте, а через 30 минут 15 секунд — тоже нормально! Запишите просто длительность наблюдения по часам телефона округлённо и сохраните `$c1` в переменную — не читайте ничего с ошибками.)
   - Подождите по тем же внешним часам ещё **10 минут реального времени** спокойного времени ПОСЛЕ завершения перехода и снимите `$c2 = (Get-Item -LiteralPath $mFile).Length`. Теперь можно неспешно (вне временных окон маркера, после их закрытия) проверить `& $hv --op query-state` и `Invoke-JournalSummarySafe` с `-ButtonId $btnClock` (`OK=1`, `UNLOCK=1`, `SKIPPED=0`).
   - Вычислите число тиков в двух окнах и выведите:
     ```powershell
     $bC1 = $c1 - $c0
     $bC2 = $c2 - $c1
     'DST_AROUND_BYTES=' + [string]$bC1 + '; TICKS_AROUND=' + [string][int]($bC1 / $bytesPerTick) + '; MOD=' + [string]($bC1 % $bytesPerTick)
     'DST_AFTER10M_BYTES=' + [string]$bC2 + '; TICKS_AFTER10M=' + [string][int]($bC2 / $bytesPerTick) + '; MOD=' + [string]($bC2 % $bytesPerTick)
     ```
   - Повторите ту же процедуру для осеннего перехода назад (час повторяется дважды) на другом снимке (или откатив снимок к точке до части C и выбрав тот же часовой пояс, но осеннюю дату воскресенья перехода — для перехода назад момент сдвига в UTC у европейских поясов тоже обычно `01:00` UTC, поставьте `$dtStart` через `New-Object DateTime(...)` за ~10 минут до этого момента в UTC и проверьте глазами `NOW_UTC` как выше!). Запишите `TICKS_AROUND` и `TICKS_AFTER10M` для осеннего перехода отдельно от весеннего.

Ожидается по части C и как оформить вердикт:
- Внутри самого сезонного перехода заранее «гарантированного» норматива по числу тиков в повторном или пропущенном локальном часе мы **не заявляем** — это честное «есть код, не проверено» до вашего замера. Вы записываете реально измеренные числа `TICKS_AROUND` (`TICKS_AROUND` и `MOD` исходя из факта).
- Что обязано быть верно для отметки здоровья службы:
  - Служба не упала при переключении часового пояса/DST: `query-state` → `STATE=running`.
  - Журнал целостен и читается вашим паролем: `OK=1`, `UNLOCK=1`, `SKIPPED=0`.
  - Планировщик не завис и не перепутал будущие слоты навсегда: за **10 физических минут после завершения перехода** в обычном режиме минутного cron `* * * * *` число новых тиков (`TICKS_AFTER10M`) составляет от **8 до 11** (`MOD` = 0).
Как ставить вердикт по части C — **одна строка `M-08`** в сводной таблице (других идентификаторов у блока нет); в «наблюдение» внесите и критерий здоровья, и измеренные числа:
  - В «ожидалось»: `служба переживает DST (STATE=running), журнал читается (OK=1, SKIPPED=0), после перехода минутное расписание идёт в обычном темпе (TICKS_AFTER10M 8..11 за 10 минут); число тиков внутри самого DST-часа заранее не нормируется («есть код, не проверено») — фиксируется измеренное число`.
  - В «наблюдение»: измеренные `TICKS_AROUND`, `TICKS_AFTER10M`, `MOD`, длительность физического окна в минутах, `(Get-TimeZone).Id`.
  - `PASS` — если условия чистого отсчёта выполнены (синхронизация хоста и `W32Time` отключены) и критерии здоровья выполнены (`STATE=running`, `OK=1`, `SKIPPED=0`, `TICKS_AFTER10M` ∈ `8..11`, `MOD=0`); число тиков вокруг перехода фиксируется измеренным фактом, а не нормативом.
  - `FAIL` — если служба упала, журнал не читается или минутные тики после перехода не идут.
  - `BLOCKED` — с причиной и способом завершения, если чистый отсчёт обеспечить не удалось (например, хост вернул время: `W32Time`/синхронизация гипервизора не отключены).

Завершение `M-08` — обязательно вернуть ВМ к исходному снимку («Восстановить снимок» в гипервизоре): так на тестовой ВМ одновременно вернутся правильное время, часовой пояс и работа службы `W32Time`.

---

### M-09 · Перенос папки `root` на той же ВМ: `root.txt`, привязка службы, перепривязка и сохранность журнала

Факты из исходников (на них опираются ожидания, а не на интуицию):
- `service_ops::install` при установке берёт `plain_path(canonicalize(root))`, записывает эту строку в `%ProgramFiles%\ScriptDeck\root.txt` и регистрирует службу в SCM с аргументами `--service --root "<этот путь>"` в строке запуска (`binPath`/`PathName`).
- Если служба уже существует в SCM, повторный `install` **отклоняется**: при совпадении пути с `root.txt` пишет об ошибке «уже установлена», при указании другого пути — что служба привязана к другому каталогу (`src-tauri/src/service_ops.rs`), ничего не переустанавливая. Гейт проверки `query_state` в `install` стоит **до** проверки наличия `journal.secret` в новом каталоге — поэтому для проверки отказа чужой пустой папке даже не нужно задавать ей свой пароль.
- При старте службы `prepare_root()` (`src-tauri/src/windows_service.rs`) берёт путь из `--root` и выполняет `canonicalize()`. Он **не** создаёт отсутствующую папку (`create_dir_all` не вызывается): если старый каталог после переноса не существует, открытие каталога не удаётся, служба пишет ошибку в журнал службы, выставляет в SCM состояние `Stopped` (`ServiceSpecific(1)`) и завершается ещё до открытия журнала (`open_journal` не вызывается).
- `uninstall` вычисляет путь для снятия прав `acl_root` так: сначала пытается сделать `canonicalize` пути из `root.txt` (`read_marker`); если это не удалось (например, старая папка после `Move-Item` уже не существует по старому адресу), берёт путь, переданный в `uninstall --root ...`. Затем штатно останавливает (если не `Stopped`), удаляет регистрацию из SCM, снимает права сервиса через `revoke_service_acl` с `acl_root` и удаляет файлы службы (`ScriptDeckService.exe`, `root.txt`, `version.txt`), сохраняя `config\deck.json`, `deck.json.bak` и базу `data\history\history.db`.
- При штатном перемещении папки `Move-Item` **в пределах одного тома NTFS** это переименование каталога на файловой системе: существующие записи доступа NTFS (ACL) остаются на перемещённой папке и её содержимом и переезжают вместе с ней. Так как ранее права сервиса были выданы на старый путь `$oldRoot`, после `Move-Item` они физически лежат на новом пути `$newRoot` — и именно `$newRoot` передаётся в `uninstall --root $newRoot` (потому что старый путь из `root.txt` на диске уже не существует и `canonicalize` его не вернёт).
- В окне панели `service_ops::note_other_root` сравнивает корень текущего окна с путём из `root.txt` (через `same_path`); если служба привязана к другой папке, статус панели получает приписку `Служба обслуживает другую папку: <путь>` (в коде указаны тесты `service_bound_to_an_old_folder_is_reported_even_while_running` и др. в `service_ops.rs`).
- Машинная привязка ключа службы: `data\service\journal.secret` запечатан DPAPI с флагом `CRYPTPROTECT_LOCAL_MACHINE` — ключ привязан к **данной машине (этой ВМ)**. Перенос папки в новое место **на той же самой ВМ** позволяет службе продолжать читать `journal.secret`, а ваш пароль разблокирует `history.key` как и раньше. Перенос папки на другую ВМ/другой ПК не сделает старый `journal.secret` расшифровываемым на новом железе — не путайте эти случаи.

Общие пути этого ручного блока (специально не Program Files, не Windows, не ProgramData; все три на одном томе `C:`, поэтому `Move-Item` — мгновенное переименование без пересоздания ACL вручную):
- Корень А (старый путь): `C:\Users\Public\SD-VM\Старая папка панели`
- Корень Б (новый путь после переноса): `C:\Users\Public\SD-VM\Новая папка панели`
- Папка чужого root для проверки отказа и UI-метки: `C:\Users\Public\SD-VM\Чужая папка панели`
- Папка инструментов снаружи тестовых корней: `C:\Users\Public\SD-VM\tools` (лежат `vm_harness.exe` и `ScriptDeck.exe` — служба ставится из них в `%ProgramFiles%\ScriptDeck`, `tools` службой не используется как корень).

Никаких junction-ссылок в этом блоке не создаём (все пути обычные реальные папки — это также нужно, чтобы штатный `revoke_service_acl` прошёл без отказа `ensure_no_reparse_in_tree`).

Человек делает:

Шаг 1 — обычный пользователь ВМ создаёт папки и кладёт файлы (обычное владение при создании папки Windows даёт самому создателю — никакого ручного редактирования ACL):
1. Войдите в ВМ под обычным пользователем ВМ, откройте PowerShell (не от администратора) и выполните:
   ```powershell
   $base = 'C:\Users\Public\SD-VM'
   $oldRoot = Join-Path $base 'Старая папка панели'
   $otherRoot = Join-Path $base 'Чужая папка панели'
   $toolsDir = Join-Path $base 'tools'
   foreach ($d in @($base, $oldRoot, $otherRoot, $toolsDir)) {
       New-Item -ItemType Directory -Path $d -Force | Out-Null
   }
   ```
2. Положите в `$toolsDir` файлы `vm_harness.exe` и `ScriptDeck.exe` (настоящий собранный `ScriptDeck.exe` с поддержкой `--service`, например результат `npm run tauri:build` или сборка `ScriptDeck.exe` из пакета CI, чей `SHA256` сверен по `SHA256SUMS.txt`). Сделайте копирование самим обычным пользователем через проводник (перетаскиванием из съёмного носителя ВМ/общей папки гипервизора или `Copy-Item`, если источник обычным пользователем читается). Проверьте в PowerShell обычного пользователя:
   ```powershell
   $toolsDir = 'C:\Users\Public\SD-VM\tools'
   $hv = Join-Path $toolsDir 'vm_harness.exe'
   $srcExe = Join-Path $toolsDir 'ScriptDeck.exe'
   'TOOLS_READY=' + [string]((Test-Path -LiteralPath $hv) -and (Test-Path -LiteralPath $srcExe))
   & $hv --op self-check
   ```
   Ожидается `TOOLS_READY=True` и `SELF_CHECK=1`. Окно панели `ScriptDeck.exe` на этом шаге пока **не** запускайте (`--service` — это флаг процесса службы, обычный `ScriptDeck.exe` без аргументов из папки GUI откроет окно с корнем данных равным папке этого EXE — сейчас он нужен нам как источник для установки службы через `install`!).

Шаг 2 — подготовка пароля журнала, панели с cron-кнопкой и установка службы на старый путь `$oldRoot` (повышенная консоль администратора ВМ):
1. Вставьте в повышенную консоль PowerShell функцию `Invoke-InitJournalSafe` из раздела 5.2 (ввод пароля скрытный, передача в `stdin`, на выходе только строки `KEY=VALUE` и `INIT_EXIT`).

2. Задайте пути в этой админ-консоли и задайте пароль журнала на старый root (пароль запомните для проверки журнала в конце блока — в заметки его не вписывайте):
   ```powershell
   $hv = 'C:\Users\Public\SD-VM\tools\vm_harness.exe'
   $srcExe = 'C:\Users\Public\SD-VM\tools\ScriptDeck.exe'
   $oldRoot = 'C:\Users\Public\SD-VM\Старая папка панели'
   $newRoot = 'C:\Users\Public\SD-VM\Новая папка панели'
   $otherRoot = 'C:\Users\Public\SD-VM\Чужая папка панели'
   Invoke-InitJournalSafe -HarnessPath $hv -RootPath $oldRoot
   ```
   Проверьте в выводе `OK=1`, `PASSWORD_SET=1` и `INIT_EXIT=0`.
3. Сохраните одну кнопку `tick` по расписанию `* * * * *` (`enabled=true`, `elevated=false`, маркер `relocated.marker`, тег `m09tick`):
   ```powershell
   $btnM09 = [Guid]::NewGuid().ToString()
   & $hv --op save-deck --root $oldRoot --button-id $btnM09 --mode tick --tag m09tick --marker relocated.marker --cron '* * * * *' --enabled 0
   Start-Sleep -Seconds 2
   & $hv --op save-deck --root $oldRoot --button-id $btnM09 --mode tick --tag m09tick --marker relocated.marker --cron '* * * * *' --enabled 1
   & $hv --op read-deck --root $oldRoot
   ```
   Сохраните строку `$btnM09` в блокнот теста или файл вне тестовых папок (например `Set-Content -LiteralPath 'C:\Users\Public\SD-VM\tools\m09-btn-id.txt' -Value $btnM09 -Encoding ascii` — GUID не секрет, записывайте в отчёт только счётчики по нему, а сам GUID можно приложить — тестовый случайный UUID идентификатор кнопки, не персональные данные).
4. Установите службу на `$oldRoot` через хелпер и подождите ~65 секунд, чтобы служба успела сделать хотя бы один тик до переноса (и записать запись в журнал):
   ```powershell
   & $hv --op install --root $oldRoot --source-exe $srcExe
   'INSTALL_EXIT=' + [string]$LASTEXITCODE
   & $hv --op query-state
   Start-Sleep -Seconds 65
   $mFileOld = Join-Path (Join-Path $oldRoot 'tmp') 'relocated.marker'
   $lenBeforeMove = 0
   if (Test-Path -LiteralPath $mFileOld) { $lenBeforeMove = (Get-Item -LiteralPath $mFileOld).Length }
   $pfDir = Join-Path ([Environment]::GetEnvironmentVariable('ProgramFiles')) 'ScriptDeck'
   $markerPath = Join-Path $pfDir 'root.txt'
   $markerIsOld = $false
   if (Test-Path -LiteralPath $markerPath) {
       $mt = [System.IO.File]::ReadAllText($markerPath).Trim()
       $expectedOld = ([System.IO.Path]::GetFullPath($oldRoot)).TrimEnd('\')
       $markerIsOld = ($mt.TrimEnd('\') -ieq $expectedOld)
       $mt = ''
   }
   $pnHasOld = $false
   $svcWmi = Get-CimInstance Win32_Service -Filter "Name='ScriptDeck'"
   if ($null -ne $svcWmi -and $null -ne $svcWmi.PathName) {
       $pnHasOld = ($svcWmi.PathName.IndexOf($oldRoot, [StringComparison]::OrdinalIgnoreCase) -ge 0)
   }
   'LEN_BEFORE_MOVE=' + [string]$lenBeforeMove + '; MARKER_IS_OLD=' + [string]$markerIsOld + '; BINPATH_HAS_OLD=' + [string]$pnHasOld
   ```
   Запишите числа `LEN_BEFORE_MOVE`, `MARKER_IS_OLD=True` и `BINPATH_HAS_OLD=True` (сам путь в отчёт записывайте как `old` — он общий тестовый путь `C:\Users\Public\SD-VM\...`, не личный, но проще и аккуратнее писать `old`/`new`).
   Дополнительно снимите начальный агрегат записей журнала кнопки `btnM09` через `Invoke-JournalSummarySafe -HarnessPath $hv -TestRoot $oldRoot -ButtonId $btnM09` (из раздела 5.2 — вставьте функцию в эту же админ-консоль) — запишите числа `MATCH` (`M_before`) и `OK_CODE0` (`OK0_before`). Ожидается `MATCH >= 1`, `OK_CODE0 >= 1`, `SRC_SCHED >= 1` (один или несколько тиков до переноса уже в базе).

Шаг 3 — попытка `install` на другой путь при уже существующей службе (отказ привязки):
1. В той же админ-консоли вызовите `install` с `--root $otherRoot` (папка пустая — `journal.secret` в ней нет специально, и она не понадобится, потому что проверка уже стоящей службы выполняется в `install` раньше проверки пароля журнала):
   ```powershell
   & $hv --op install --root $otherRoot --source-exe $srcExe
   'INSTALL_OTHER_EXIT=' + [string]$LASTEXITCODE
   & $hv --op query-state
   ```
   И сразу проверьте, что привязка не изменилась (`MARKER_STILL_OLD=True` по сравнению с `$oldRoot` — вычисляем через `$mt` как выше и сразу обнуляем `$mt`, на экран выводим только `True/False`).
2. Проверка надписи в окне GUI при запуске окна из другой папки (`note_other_root`) — выполняется под обычным пользователем ВМ:
   - В окне проводника под обычным пользователем ВМ скопируйте файл `ScriptDeck.exe` из папки `tools` в папку `$otherRoot` (`C:\Users\Public\SD-VM\Чужая папка панели`) — чтобы получился файл `C:\Users\Public\SD-VM\Чужая папка панели\ScriptDeck.exe` (обычный пользователь владеет этой папкой `$otherRoot`, которую сам создал в шаге 1!). Помните: права службе `RX` на корень были выданы на `$oldRoot`, а `$otherRoot` — отдельная папка этого же пользователя, у пользователя полный доступ к ней!
   - Запустите `ScriptDeck.exe` внутри `$otherRoot` двойным кликом (без прав администратора и без UAC).
   - Откройте в окне панели вкладку «Настройки» → блок «Служба планировщика». Проверьте статус службы: панель из `$otherRoot` обнаруживает установленную службу и добавляет в текст статуса фразу `Служба обслуживает другую папку:` (с последующим путём `$oldRoot`). Проверьте это **глазами** и запишите в «получено» только булевы `uiOtherFolderPhraseSeen=True` и `uiServiceStillShownRunning=True` — саму строку пути со скриншота в evidence можно и приложить (путь тестовый нейтральный `C:\Users\Public\SD-VM\...` без имён пользователей), а можно ограничиться только булевым флагом!
   - Закройте это окно штатно крестиком (не ставьте службу заново через эту чужую панель и не нажимайте «Удалить службу» в ней — работа с удалением службы идёт ниже через хелпер). После закрытия убедитесь, что `config\deck.json` чужой папки не мешает нашему `$oldRoot` (они разные корни — панель из `$otherRoot` работала только в своей папке `$otherRoot`).

Шаг 4 — простой перенос (`Move-Item`) папки при установленной службе без переустановки: привязка остаётся старой:
1. В повышенной консоли администратора ВМ остановите службу штатно через SCM, чтобы база SQLite корректно закрыла файлы перед `Move-Item`:
   ```powershell
   Stop-Service -Name 'ScriptDeck' -Force
   & $hv --op query-state
   ```
   Должно быть `STATE=stopped` (остановка службы занимает несколько секунд — если хелпер ещё показывает переходное состояние, подождите до 15 с опросом `query-state` до `STATE=stopped`).
2. Перенесите (`Move-Item`, не копию!) папку `$oldRoot` на новое имя `$newRoot` внутри одного тома NTFS (`C:`):
   `Move-Item -LiteralPath $oldRoot -Destination $newRoot`
   Проверьте только булевы:
   - в новом месте лежат панель и база: `Test-Path (Join-Path $newRoot 'config\deck.json')` и `Test-Path (Join-Path $newRoot 'data\history\history.db')` → ожидаются оба `True`;
   - по старому адресу `$oldRoot` теперь нет папки: `Test-Path -LiteralPath $oldRoot` → `False`.
3. Проверьте, что `root.txt` и строка запуска в SCM (`Win32_Service.PathName`) остались на старый путь (сравнение в памяти, в консоль только булевы):
   - прочитайте `root.txt` из `Program Files` и сравните с `$oldRoot` → `RootTxtStillOld=True`;
   - проверьте, что `PathName` содержит `$oldRoot` (`IndexOf` в памяти) → `BinPathStillOld=True`, и что `PathName` не содержит `$newRoot` → `BinPathHasNew=False`.
4. Попробуйте запустить службу при «отвязанной» реальной папке — штатным `Start-Service -Name 'ScriptDeck'` (служба попытается стартовать с `--root` = старый несуществующий путь!):
   ```powershell
   Start-Service -Name 'ScriptDeck'
   Start-Sleep -Seconds 20
   & $hv --op query-state
   ```
   Помним из `service_ops::install`: `install` настраивает политику сбоев `sc failure` (`restart/60000` — две перезагрузки через 60 с). Поэтому за первые 20 секунд служба уходит в `Stopped` (ошибка `canonicalize` в `prepare_root` не создаёт папку!) и может вернуться в попытку рестарта позже на 60-й секунде. Чтобы не держать автоперезапуск, через те же ~20 секунд сразу остановите её обратно:
   `Stop-Service -Name 'ScriptDeck' -Force`
   Проверьте факты:
   - `query-state` сразу после 20 с вывел `STATE=stopped` (а не нормальную работу по новому корню — если на пару секунд мелькнул переход, `poll` успевает поймать `stopped`; если хелпер попал в мгновенный рестарт от `sc failure`, проверка маркера в новом корне всё равно остаётся строгой!).
   - За эти 20 секунд в перенесённой новой папке `$newRoot` **ни один тик не выполнился**: сравните длину маркера `tmp\relocated.marker` внутри `$newRoot` с `$lenBeforeMove` — он не вырос (равен прежнему размеру; служба не открыла этот корень, потому что её `--root` остался старым и несуществующим!).
   - Проверьте, что `Move-Item` не позволил службе пересоздать пустой старый каталог по старому пути: `Test-Path -LiteralPath $oldRoot` по-прежнему `False`.

Шаг 5 — штатная перепривязка: `uninstall` → `install` на новый путь `$newRoot` (повышенная консоль администратора ВМ):
1. Вызовите удаление службы хелпером с передачей фактического перенесённого корня `--root $newRoot`:
   ```powershell
   & $hv --op uninstall --root $newRoot
   'UNINSTALL_EXIT=' + [string]$LASTEXITCODE
   & $hv --op query-state
   ```
   Внимание на логику: `uninstall` возьмёт `acl_root` из `root.txt` (старый путь), но так как старый путь на диске уже не существует, `canonicalize` не сработает, и `acl_root` станет переданным `$newRoot` — где и лежат физически перенесённые папки с правами службы! Права сервиса снимутся с перенесённого дерева.
   Ожидается:
   - `UNINSTALL_EXIT=0` и `OK=1`;
   - `query-state` выводит `QUERY_OK=1` и `STATE=missing`;
   - файлы `ScriptDeckService.exe`, `root.txt` и `version.txt` в `%ProgramFiles%\ScriptDeck` отсутствуют (`Test-Path` = `False` для каждого);
   - число ACE под SID виртуального аккаунта службы на перенесённых папках `$newRoot` равно `0` — вызовите `Get-ServiceSidAceLeft -RootPath $newRoot` (раздел 5.2; выводит только `SERVICE_SID_ACE_LEFT=0`, ни строк ACL, ни содержимого `icacls`)
   - Данные панели в новом перенесённом корне сохранились после удаления службы:
     `Test-Path (Join-Path $newRoot 'config\deck.json')` = `True`, `Test-Path (Join-Path $newRoot 'data\history\history.db')` = `True`! (`finally` теста `Run` здесь НЕ вызывается — это ручной блок, наша папка `$newRoot` остаётся на месте.)
2. Повторно установите службу хелпером уже на новый корень `$newRoot` (пароль журнала в `data\service\journal.secret` уже перенесён вместе с папкой — перед этим проверьте `Test-Path (Join-Path $newRoot 'data\service\journal.secret')` = `True`!):
   ```powershell
   $secretPath = Join-Path $newRoot 'data\service\journal.secret'
   'JOURNAL_SECRET_MOVED_EXISTS=' + [string](Test-Path -LiteralPath $secretPath)
   & $hv --op install --root $newRoot --source-exe $srcExe
   'INSTALL_NEW_EXIT=' + [string]$LASTEXITCODE
   ```
   Запомните: хелпер `install` при успехе сам выводит строки `OK=1`, `SERVICE_EXE=1`, `VERSION_MATCH=1` и `ROOT_MARKER_MATCH=1` (последнее означает, что `root.txt` равен новому каноническому пути `$newRoot` — проверка в коде хелпера!).
3. Проверьте новое состояние службы, привязку, панель и отсутствие записи в старый путь:
   - `& $hv --op read-deck --root $newRoot` → `OK=1`, `RECOVERED=0`, `BUTTONS=1`, `ENABLED_CRON=1`, `ELEVATED_CRON=0` (кнопка с её настройками на месте, панель не обнулилась!).
   - `& $hv --op query-state` → `QUERY_OK=1`, `STATE=running`.
   - Проверка `binPath` в памяти: `Win32_Service.PathName` содержит `$newRoot` и `--service` (булево `BinPathHasNew=True`), и уже не содержит старый `$oldRoot` (булево `BinPathHasOld=False`).
   - Подождите ~65 секунд с закрытым окном GUI и проверьте маркер в новом корне: длина `tmp\relocated.marker` внутри `$newRoot` выросла по сравнению с длиной в только что перенесённом файле (запомните/посчитайте длину перед этим `Start-Sleep -Seconds 65` командой `Length`!). Старый каталог `$oldRoot` по-прежнему не существует на диске (`Test-Path -LiteralPath $oldRoot` = `False`) — служба работает исключительно в новом перепривязанном корне!
4. Проверка того, что перенесённый журнал открывается прежним паролем на той же ВМ (службный DPAPI-ключ прочитан машиной, а `history.key` открыт вашим паролем — и тот и другой путь!):
   - Проверка службой через её собственные новые записи: вызов `Invoke-JournalSummarySafe -HarnessPath $hv -TestRoot $newRoot -ButtonId $btnM09` с **вашим прежним паролем** (тем, который задавали в шаге 2 до переноса!) выводит `HARNESS_EXIT=0`, `OK=1`, `UNLOCK=1`, `SKIPPED=0`, при этом число `MATCH` по этой кнопке **не меньше** записанного ранее `M_before` и выросло после перезапуска службы на новом корне (`MATCH > M_before` — старые перенесённые записи на месте, а новые записи службы после переноса дописались в ту же базу!).
   - Это доказывает и прежние записи (`history.db` открыта тем же ключом `history.key` паролем), и работу службы (`SKIPPED=0` — все строки в базе расшифрованы, включая записи после переноса, которые служба написала новым перечитанным ключом из перенесённого `journal.secret`, открытого DPAPI машины!).

Что записать (PASS/FAIL/BLOCKED):
- В «ожидалось» укажите:
  1) `install` на чужой путь при установленной службе → код 3 (`OK=0`), `root.txt` и `binPath` остаются на старом; в окне UI из другой папки видно приписку «Служба обслуживает другую папку: …».
  2) Простой `Move-Item` папки не меняет `root.txt` и `binPath`; запуск службы с исчезнувшим старым `--root` не обслуживает новый корень и не пересоздаёт старый каталог (маркер в новой папке за 20 с не растёт, состояние `Stopped` на момент проверки/после `Stop-Service`).
  3) `uninstall` удаляет из SCM (`missing`), файлы и права сервиса (`ACE left = 0`), но сохраняет панель, `history.db` и `journal.secret`; повторный `install` на новый путь ставит службу `Running`, переписывает `root.txt` и `binPath` на новый (`ROOT_MARKER_MATCH=1`), служба снова выполняет тики в новый `tmp` и пишет журнал.
  4) Журнал открывается тем же паролем на той же ВМ (`UNLOCK=1`, `SKIPPED=0`, старые записи на месте и новые дописываются); старый путь не пересоздаётся.
- В «получено» — только числа, булевы и `STATE` (`foreignInstallExit=3`, `binPath`/`rootTxt` булевы флаги, `uiOtherFolderPhraseSeen=true`, `markerDeltaIn20s=0`, `stateStopped=true`, `afterUninstall state=missing, filesGone=true, aceLeft=0, dataKept=true`, `afterReinstall ROOT_MARKER_MATCH=1, state=running, markerGrewNew=true, oldRootAbsent=true, UNLOCK=1, SKIPPED=0, MATCH before/after=<n1>/<n2>`). Никаких выводов `sc`/`icacls` целиком и никаких паролей!
- `PASS` — только при выполнении всех четырёх пунктов; `FAIL` — при любом расхождении (например, `uninstall` вернул ошибку и оставил `ACE` > 0, или панель/записи потеряны, или простой перенос папки без переустановки привёл к работе службы по новому пути); `BLOCKED` — с причиной и способом завершения. В конце блока на снимке ВМ — вернуть снимок в гипервизоре.

---

### M-10 · Официальный release ZIP: `SHA256SUMS` офлайн на чистой ВМ без Evergreen, Fixed `runtime/WebView2` (навык P)

Этот блок — процедура **навыка P** (`.agents/skills/scriptdeck-portable-check/SKILL.md`). Главное правило навыка P:
«Принимать только проверенный ZIP, не сборку с тем же номером версии. Если есть только staging или EXE, сообщить BLOCKED: это не дистрибутив.»

Почему `M-10` сегодня в документации и в скрипте стоит `BLOCKED` — факты по репозиторию и текущему моменту:
- В `.github/workflows/ci.yml` (джоба `checks`, `windows-2025`) приложение собирается командой `npm exec --prefix frontend -- tauri build --no-bundle` (корневой скрипт `npm run tauri:build` делает то же самое). Полученный `ScriptDeck.exe` кладётся в `staging/ScriptDeck/` вместе с `README.md`, `LICENSE`, `THIRD-PARTY-NOTICES.md` и файлом `SHA256SUMS.txt` (строки формата `"<sha256>  <имя>"`). `actions/upload-artifact` выгружает содержимое `staging/ScriptDeck/*` как zip-обёртку артефакта Actions `ScriptDeck-win-x64-${{ github.sha }}`.
- Это staging (`--no-bundle`) без папки Fixed Runtime `runtime/WebView2/msedgewebview2.exe` и без одного цельного релизного файла `ScriptDeck-win-x64.zip`, на который владелец выдаёт отдельный доверенный хеш. Наличие установленного системного Evergreen WebView2 на `windows-2025` и сети на GitHub-раннере вдобавок не позволяет проверить «офлайн без Evergreen» в CI.
- В каталогах `scripts/` и `.github/workflows/` нет уже автоматизированного шага упаковки официального релизного `ScriptDeck-win-x64.zip` с Fixed Runtime `runtime/WebView2` и `tauri-driver` E2E (упоминания `ScriptDeck-win-x64.zip` и `tauri-driver` находятся в целевом плане `plan/rust/public/ScriptDeck-plan.md` и навыке P, но не в настроенном релизном конвейере — сравните с разделом «Не считать доказанным» в `harness/observations.md`).
- Поэтому честный статус:
  - Сейчас (локально и в текущем репозитории, до выдачи владельцем релизного ZIP): `M-10` / `P` = **BLOCKED**. В `scripts/vm-acceptance.ps1` в выводе `Plan` (и массиве `ManualPlan` в `run-report.json` при `Run`) шаг `M-10` уже идёт с полем статуса, означающим блокировку ввода (`BLOCKED` — смотрите точное имя свойства `Status` в сгенерированном JSON от `Plan` вашей сборки).
  - С выдачей человеку просто staging EXE или пакета CI `ScriptDeck-win-x64-${{ github.sha }}` (без `runtime/WebView2`) — тоже `BLOCKED` (не запускать и не выдавать прогон staging за `P`).
  - Для реального прогона блока человеком нужны три входа от владельца: (1) точный кандидат на публикацию — один файл `ScriptDeck-win-x64.zip` с Fixed Runtime внутри, (2) его доверенный SHA-256 (из официального сообщения/страницы владельца отдельно от файла ZIP), (3) утверждённый список состава архива и заявленная версия Fixed Runtime x64. Плюс для шага E2E — заранее подготовленные на офлайн-снимке (не скачиваемые из сети!) совместимые `tauri-driver` и `msedgedriver` той же линейки версии, что и Fixed WebView2, и набор тестов для них.

Подготовка изолированной среды `P` (человек делает заранее):
1. Отдельная чистая ВМ на ОС из списка поддерживаемых в плане (например, Windows 10 или Windows 11 — точные поддерживаемые версии ОС в прогоне `P` по шагу п.5 навыка P должны покрыть **все** заявленные в плане поддерживаемые версии, включая **Windows 10**; на сегодняшний непрогнанный прогон это часть ожидаемого входа!). В этой ВМ **не должно быть установлено Evergreen WebView2 Runtime** (никаких ручных установок Edge/WebView2 Runtime перед тестом!).
   - Проверьте отсутствие Evergreen безопасным выводом только булева (команда смотрит «Установка и удаление программ» и наличие системных файлов Evergreen, на экран выводится одно `True`/`False`, имена чужих программ не печатаются):
     ```powershell
     $uninstPaths = @(
         'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*',
         'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*',
         'HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*'
     )
     $wvReg = @(Get-ItemProperty -Path $uninstPaths -ErrorAction SilentlyContinue | Where-Object { $null -ne $_.PSObject.Properties['DisplayName'] -and [string]$_.DisplayName -like '*WebView2*' })
     $evDir1 = Join-Path ([Environment]::GetEnvironmentVariable('ProgramFiles(x86)')) 'Microsoft\EdgeWebView'
     $evDir2 = Join-Path ([Environment]::GetEnvironmentVariable('ProgramFiles')) 'Microsoft\EdgeWebView'
     $evergreenPresent = ($wvReg.Count -gt 0) -or (Test-Path -LiteralPath $evDir1) -or (Test-Path -LiteralPath $evDir2)
     'EVERGREEN_INSTALLED=' + [string]$evergreenPresent
     ```
     Ожидается `EVERGREEN_INSTALLED=False` (`True` означает, что ВМ не подходит для проверки «чистая без Evergreen» — возьмите чистый снимок до установки Evergreen!).
2. Сделайте снимок этой чистой ВМ в состоянии «без Evergreen, без службы `ScriptDeck`» и подключите к ВМ заранее требуемый офлайн-инструментарий, если он у вас есть (заранее подготовленные дистрибутивы/бинари `tauri-driver.exe` и `msedgedriver.exe` совместимой версии — до отключения сети, после чего они будут уже локально на снимке!).
3. Положите на ВМ проверяемый файл `ScriptDeck-win-x64.zip` (например, через USB-образ/ISO хоста или до окончательного отключения сети — после копирования отключите сеть полностью!). Файл ZIP положите в отдельную папку входных файлов (не внутрь будущей папки распаковки!), например `C:\VM-Offline-Input\ScriptDeck-win-x64.zip` (обычный тестовый пользователь ВМ должен иметь право чтения этого файла ZIP — подготовьте этот вход в папке `C:\Users\Public\SD-P` создав её самим обычным пользователем, как мы делали в `M-09`: тогда права владельца штатные и не требуют `icacls`!).
4. Отключите ВМ от сети в настройках гипервизора до старта проверки (снять галочку «Connected/Подключен» с сетевого адаптера ВМ и сохранить настройки ВМ так, чтобы при перезагрузке ВМ сеть не включилась сама!). Войдите в ВМ под **обычным пользователем** (не администратором) и проверьте в его консоли PowerShell только число активных сетевых адаптеров (кроме loopback):
   ```powershell
   $upNet = @(Get-NetAdapter -ErrorAction SilentlyContinue | Where-Object { $_.Status -eq 'Up' -and $_.InterfaceDescription -notlike '*Loopback*' })
   'UP_NON_LOOPBACK_ADAPTERS=' + [string]$upNet.Count
   ```
   Ожидается `UP_NON_LOOPBACK_ADAPTERS=0`. При повторении `M-10` на разных версиях Windows фиксируйте каждую версию Windows отдельной строкой таблицы приёмки!

Формат записи строк приёмки `M-10` (важен порядок и колонки):
- Общая таблица репозитория (`harness/README.md`) использует 7 колонок:
  `SHA + diff | ОС и версии | команда/сценарий | ожидалось | получено | PASS/FAIL/BLOCKED | ссылка на evidence`
- Навык `P` (`.agents/skills/scriptdeck-portable-check/SKILL.md`) требует строку ровно из 8 полей (порядок не менять): `SHA | SHA256 ZIP | Windows build | runtime и профиль | сценарий | ожидание | факт | PASS/FAIL/BLOCKED`. Чтобы удовлетворить оба формата, добавьте после общей таблицы приёмки отдельный блок таблицы `P` в этом формате (см. раздел 7.3), а в общей таблице `README.md` укажите в `M-10` вердикт `BLOCKED` (на текущем этапе) либо ссылку на подробную таблицу `P`. По этому же навыку раздельно укажите smoke, ручное взаимодействие и E2E; для `FAIL` — минимальные шаги повторения; для `BLOCKED` — недостающий вход; локальные профили и пользовательские пути не прикладывать.
- В колонку `SHA256 ZIP` вносится хеш самого проверяемого ZIP-архива (вычисленный до распаковки `(Get-FileHash -LiteralPath ... -Algorithm SHA256).Hash` — публичный хеш файла дистрибутива, это разрешено и обязательно по навыку P!). Если ZIP перепакован — это новый объект с новым хешем: хеш пересчитывается, приёмка начинается сначала (навык P, шаг п.5).

Человек делает (только при наличии всех трёх входов от владельца — иначе остановиться и записать `BLOCKED` по правилам ниже):

Шаг 1 навыка P — хеш ZIP целиком до распаковки, состав архива, распаковка в новый путь с пробелами и кириллицей, проверка манифеста `SHA256SUMS` / `SHA256SUMS.txt`:
1. Посчитайте SHA-256 самого файла ZIP в консоли PowerShell обычного пользователя (сеть отключена, ВМ без Evergreen):
   ```powershell
   # Пусть папка входа создана обычным пользователем в C:\Users\Public\SD-P:
   $zipPath = 'C:\Users\Public\SD-P\ScriptDeck-win-x64.zip'
   $zipHash = (Get-FileHash -LiteralPath $zipPath -Algorithm SHA256).Hash.ToLowerInvariant()
   'ZIP_SHA256=' + $zipHash
   ```
   Сравните `$zipHash` с **доверенным хешем, который дал владелец** (введённым человеком в отдельную переменную `$trustedZipSha256` из сообщения владельца — не скриптом из интернета на ВМ, сеть отключена!):
   `$zipHashMatchesTrusted = ($zipHash -eq $trustedZipSha256.ToLowerInvariant())` → вывести `'ZIP_HASH_MATCHES_TRUSTED=' + [string]$zipHashMatchesTrusted`.
   - Если `ZIP_HASH_MATCHES_TRUSTED=False` — **немедленно стоп и записать `FAIL`** (шаг п.1 навыка P: «При несовпадении остановиться и вернуть FAIL»)! Архив не распаковывать для приёмки, не подменять хеш владельца своим пересчитанным!
2. Если хеш совпал (`True`), посмотрите перечень имён внутри архива **до** распаковки (проверка наличия `ScriptDeck.exe`, манифеста хешей, Fixed runtime и отсутствия чужих пользовательских данных):
   ```powershell
   Add-Type -AssemblyName System.IO.Compression.FileSystem
   $zip = [System.IO.Compression.ZipFile]::OpenRead($zipPath)
   try {
       $names = @($zip.Entries | ForEach-Object { $_.FullName.Replace('\', '/') })
       $hasExe = @($names | Where-Object { $_ -eq 'ScriptDeck.exe' -or $_.EndsWith('/ScriptDeck.exe') }).Count -gt 0
       $hasFixedRt = @($names | Where-Object { $_ -like 'runtime/WebView2/msedgewebview2.exe' -or $_ -like '*/runtime/WebView2/msedgewebview2.exe' }).Count -gt 0
       $hasSumsTxt = @($names | Where-Object { $_ -eq 'SHA256SUMS.txt' -or $_ -eq 'SHA256SUMS' -or $_ -like '*/SHA256SUMS.txt' -or $_ -like '*/SHA256SUMS' }).Count -gt 0
       $badEntries = @($names | Where-Object {
           $_ -like '*config/deck.json*' -or $_ -like '*data/history/*' -or $_ -like '*data/webview/*' -or $_ -like '*log/*' -or $_ -like '*tmp/*' -or $_.Contains('..')
       })
       $hasForeignData = ($badEntries.Count -gt 0)
       'ZIP_HAS_SCRIPTDECK_EXE=' + [string]$hasExe + '; ZIP_HAS_FIXED_RT=' + [string]$hasFixedRt + '; ZIP_HAS_SHA256SUMS=' + [string]$hasSumsTxt + '; ZIP_HAS_USER_DATA_OR_DOTDOT=' + [string]$hasForeignData
   } finally {
       $zip.Dispose()
   }
   ```
   Запишите эти 4 булева и сравните список имён с **утверждённым списком состава от владельца** (навык P: «включая лицензии и Fixed Runtime x64» — проверьте наличие `README.md`, `LICENSE`, `THIRD-PARTY-NOTICES.md` и неизвестных лишних бинарников: если есть `LICENSE`/`THIRD-PARTY-NOTICES.md` — флаг `zipLicensesPresent=True`, если манифест владельца перечисляет точный состав — сравните `names` с ним в памяти и запишите булево `manifestListExactMatch=True`!).
   Ожидаемые флаги на шаге состава: `ZIP_HAS_SCRIPTDECK_EXE=True`, `ZIP_HAS_FIXED_RT=True`, `ZIP_HAS_SHA256SUMS=True`, `ZIP_HAS_USER_DATA_OR_DOTDOT=False` (и `zipLicensesPresent=True` по утверждённому составу). Если чего-то из этого нет (`HAS_FIXED_RT=False` или лишние пользовательские файлы) — это расхождение состава: записать `FAIL` на шаге «состав» и остановиться (не продолжать запускать битый/неполный архив!). Это ровно случай, когда на входе неофициальный ZIP `FAIL` (при реальном запуске проверки состава), а на входе заведомого staging-пакета `BLOCKED` (проверку даже не начинаем).
3. Распаковка в новый путь с пробелами и кириллицей внутри папки, владельцем которой является обычный пользователь ВМ (весь блок делается из его консоли, без UAC!):
   ```powershell
   $unpackBase = 'C:\Users\Public\SD-P\Распаковка ZIP тест'
   New-Item -ItemType Directory -Path $unpackBase -Force | Out-Null
   Expand-Archive -LiteralPath $zipPath -DestinationPath $unpackBase -Force
   ```
   Определите `$appDir` — **точную папку, внутри которой лежит `ScriptDeck.exe` и подпапка `runtime\WebView2`** (приложение в `main.rs` берёт корень данных `paths.root` = папка EXE и ищет Fixed runtime по пути `paths.root.join("runtime").join("WebView2")` — поэтому папка `runtime\WebView2` обязана быть соседней с запускаемым `ScriptDeck.exe`!). Найдите папку автоматически без вывода списка лишних путей:
   ```powershell
   $exeFiles = @(Get-ChildItem -LiteralPath $unpackBase -Filter 'ScriptDeck.exe' -File -Recurse)
   $appDir = $null
   foreach ($ef in $exeFiles) {
       $candidateRoot = $ef.DirectoryName
       $rtCandidate = Join-Path (Join-Path $candidateRoot 'runtime') 'WebView2\msedgewebview2.exe'
       if (Test-Path -LiteralPath $rtCandidate) { $appDir = $candidateRoot; break }
   }
   'APP_DIR_FOUND_WITH_FIXED_RT=' + [string]($null -ne $appDir)
   ```
   (Сохраните путь `$appDir` в свою рабочую заметку на диске вне `$appDir` или перезадайте в консоли — сами пути `C:\Users\Public\SD-P\...` публично нейтральны, но в общей таблице достаточно записывать булевы и числа, чтобы не засорять строки.)
4. Проверка файла хешей из распакованного набора против распакованных файлов — аккуратный PS 5.1 скрипт с защитой от `..` и выводом только имени манифеста (`SHA256SUMS.txt` или `SHA256SUMS`) и четырёх чисел (`OK`, `BAD`, `MISSING`, `LINES`), без вывода содержимого ошибок:
   ```powershell
   $manifestName = $null
   foreach ($cand in @('SHA256SUMS.txt', 'SHA256SUMS')) {
       $mp = Join-Path $appDir $cand
       if (Test-Path -LiteralPath $mp -PathType Leaf) { $manifestName = $cand; break }
   }
   $okCount = 0; $badCount = 0; $missCount = 0; $totalLines = 0
   if ($null -ne $manifestName) {
       $lines = [System.IO.File]::ReadAllLines((Join-Path $appDir $manifestName))
       foreach ($line in $lines) {
           $t = $line.Trim()
           if ($t.Length -eq 0) { continue }
           $totalLines = $totalLines + 1
           if ($t -match '^([0-9a-fA-F]{64})\s+\*?(.+)$') {
               $expected = $matches[1].ToLowerInvariant()
               $rel = $matches[2].Trim().Replace('/', '\')
               if ($rel.Contains('..')) {
                   $badCount = $badCount + 1
               } else {
                   $target = Join-Path $appDir $rel
                   if (-not (Test-Path -LiteralPath $target -PathType Leaf)) {
                       $missCount = $missCount + 1
                   } else {
                       $actual = (Get-FileHash -LiteralPath $target -Algorithm SHA256).Hash.ToLowerInvariant()
                       if ($actual -eq $expected) { $okCount = $okCount + 1 } else { $badCount = $badCount + 1 }
                   }
               }
           } else {
               $badCount = $badCount + 1
           }
       }
   }
   $mLabel = 'MISSING_MANIFEST'
   if ($null -ne $manifestName) { $mLabel = $manifestName }
   'MANIFEST_FILE=' + $mLabel + '; LINES=' + [string]$totalLines + '; OK=' + [string]$okCount + '; BAD=' + [string]$badCount + '; MISSING=' + [string]$missCount
   ```
   Ожидается: имя манифеста соответствует тому, что в архиве (в навыке P и плане фигурирует `SHA256SUMS`, в CI staging — `SHA256SUMS.txt` — в отчёте укажите точное реальное имя, которое выдал манифест переменная `MANIFEST_FILE`), `LINES` равно числу файлов дистрибутива из утверждённого списка владельца, `OK` = `LINES`, а `BAD=0` и `MISSING=0`.

Шаг 2 навыка P — офлайн-запуск под обычным пользователем из другого `cwd` на ВМ без Evergreen: без UAC, без сети, WebView2 запущен из Fixed `runtime\WebView2`, профиль пишется в `data/webview` по факту записей:
1. Проверьте перед запуском окна, что вы сейчас под обычным пользователем (не в консоли «Run as Administrator» — проверьте роль `WindowsPrincipal` булевым `IsInRole(Administrators)` — ожидается `IS_ADMIN_TOKEN=False` — например так:
   ```powershell
   $id = [Security.Principal.WindowsIdentity]::GetCurrent()
   $pr = New-Object Security.Principal.WindowsPrincipal($id)
   'CURRENT_PROCESS_IS_ADMIN=' + [string]($pr.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator))
   ```
   Ожидается `False`).
2. Запустите распакованный `$appDir\ScriptDeck.exe` с рабочим каталогом, **отличным от каталога приложения** (например `%TEMP%` пользователя — отлично проверяет, что приложение не зависит от текущей папки вызова, а берёт корень по месту EXE!):
   ```powershell
   $p = Start-Process -FilePath (Join-Path $appDir 'ScriptDeck.exe') -WorkingDirectory $env:TEMP -PassThru
   Start-Sleep -Seconds 15
   $p.Refresh()
   ```
   Наблюдайте человеком экран:
   - Появляется окно приложения, оформленное стилями, реагирующее на переключение вкладок. В течение всего запуска и работы окна **ни разу не появлялся запрос UAC** (никаких всплытий Secure Desktop для `ScriptDeck.exe`!).
   - **Ничего не скачивает из сети** (сеть отключена физически в гипервизоре — если окно всё равно пытается что-то скачать для WebView2 или выдаёт окно ошибки, что WebView2 не найден — это прямой `FAIL` сценария офлайн без Evergreen!).
   - Выполните в консоли того же обычного пользователя подсчёт только чисел (где запущен `msedgewebview2.exe` и пишет ли профиль в `data\webview`):
     ```powershell
     $fixedDirLower = (Join-Path (Join-Path $appDir 'runtime') 'WebView2').ToLowerInvariant() + '\'
     $allWv = @(Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'" -ErrorAction SilentlyContinue)
     $fromFixed = 0
     foreach ($prc in $allWv) {
         if ($null -ne $prc.ExecutablePath -and ([string]$prc.ExecutablePath).ToLowerInvariant().StartsWith($fixedDirLower)) {
             $fromFixed = $fromFixed + 1
         }
     }
     $rtExe = Join-Path (Join-Path $appDir 'runtime') 'WebView2\msedgewebview2.exe'
     $fixedVersion = (Get-Item -LiteralPath $rtExe).VersionInfo.ProductVersion
     $wvDir = Join-Path (Join-Path $appDir 'data') 'webview'
     $wvFilesCount = 0
     if (Test-Path -LiteralPath $wvDir) {
         $wvFilesCount = @(Get-ChildItem -LiteralPath $wvDir -File -Recurse -ErrorAction SilentlyContinue).Count
     }
     $p.Refresh()
     'APP_ALIVE=' + [string](-not $p.HasExited)
     'WEBVIEW_PROCS_TOTAL=' + [string]$allWv.Count + '; WEBVIEW_FROM_FIXED_DIR=' + [string]$fromFixed
     'WV_PROFILE_FILES_IN_DATA_WEBVIEW=' + [string]$wvFilesCount
     ```
     Выведенная публичная строка `$fixedVersion` (`ProductVersion` файла `msedgewebview2.exe` Fixed Runtime) записывается в отчёт в поле версии рантайма (навык P требует «runtime и профиль» — здесь пишете публичную версию рантайма строкой и число файлов профиля!). Проверьте, что эта версия совпадает с утверждённой владельцем версией Fixed Runtime (`fixedVersionMatchesApproved=True`).
   - Ожидается: `APP_ALIVE=True`, `WEBVIEW_PROCS_TOTAL` ≥ 1 и **`WEBVIEW_FROM_FIXED_DIR` равен `WEBVIEW_PROCS_TOTAL`** (`WEBVIEW_FROM_FIXED_DIR >= 1` и равен общему числу `msedgewebview2.exe` на этой чистой ВМ — все процессы WebView2 машины стартовали из Fixed runtime вашего дистрибутива, а не из системного Evergreen, которого на ВМ вообще нет!). И в папке `$appDir\data\webview` появились **реальные файлы профиля**: `WV_PROFILE_FILES_IN_DATA_WEBVIEW > 0` (а не просто пустая созданная папка!). При этом окно открылось под обычным пользователем (`CURRENT_PROCESS_IS_ADMIN=False`), при отключённой сети (`UP_NON_LOOPBACK_ADAPTERS=0`), с другого `cwd` (`$env:TEMP`) и без единого запроса UAC!

Шаг 3 навыка P — ручной цикл кнопки в упакованном приложении и **отдельно** вердикт автоматизации E2E (`tauri-driver`/`msedgedriver`):
1. Ручной сценарий в этом открытом окне Fixed WebView2 (выполняется вручную человеком):
   - Создайте на панели тестовую кнопку с нейтральным именем `ZIP-Test`:
     - команда: `Add-Content -LiteralPath 'tmp\zip-manual.marker' -Value 'm10-run'`;
     - рабочая папка: `.` (корень распакованной папки `$appDir`);
     - «Включено в планировщик»: выключено (`cron` пустой);
     - «Запускать от имени администратора»: выключено;
     - «Подтверждать запуск»: оставьте сначала **выключенным** для проверки прямого запуска, либо включите и проверьте «Нет» (0 запусков) и «Да» (1 запуск) — по шагу п.3 навыка P («создание кнопки до кода выхода и сохранения после перезапуска», в сочетании с пунктом P плана про диалоги — проверяются создание → запуск → код 0 → перезапуск → сохранность).
   - Сохраните кнопку (панель сохранит `config\deck.json` внутри `$appDir\config`!). Выполните её вручную кнопкой на панели и дождитесь завершения (около 3–5 секунд). Проверьте в консоли обычного пользователя безопасные булевы/числа:
     - `Test-Path (Join-Path (Join-Path $appDir 'tmp') 'zip-manual.marker')` → `True` (команда реально выполнилась в `$appDir\tmp`);
     - маркер при одном запуске создан и файл содержит ровно одну запись (проверьте длину файла = `$oneBytes` из `ref` или просто что файл существует и его длина больше 0: `MARKER_NONEMPTY=True`).
     - Проверьте статус/код выхода в карточке результата в окне панели: визуально видно, что запуск успешно завершился (в UI панели отображается результат запуска с кодом выхода `0` или зелёная отметка успеха — запишите `uiExitCodeZeroSeen=True`, сам текст команды из результата **не** скриншотьте!).
   - Проверьте отмену долгой кнопки:
     - Создайте вторую обычную тестовую кнопку `ZIP-Cancel` с командой `Start-Sleep -Seconds 60` (без путей вообще, просто пауза PowerShell на 60 секунд), рабочая папка `.`, без cron и без `elevated`. Сохраните её.
     - Нажмите `ZIP-Cancel` один раз. Через ~3 секунды нажмите кнопку отмены запуска на карточке/панели запусков (в интерфейсе запущенной кнопки видна кнопка остановки текущего выполнения — `cancel_button` → `RunManager::cancel`).
     - Засеките по секундомеру (часам гостя на экране или просто по визуальному изменению статуса кнопки — состояние «выполняется» исчезает за считанные секунды, а **не** через 60 секунд!). Запишите булево `cancelStoppedPromptly=true` (если запуск отменился за ~1–5 секунд вместо оставшихся ~57 секунд — `True`, если не отменился и висел до конца 60 с — `False` → `FAIL`).
   - Проверьте сохранность панели после перезапуска:
     - Закройте окно панели штатно крестиком. Убедитесь в консоли, что процесс `ScriptDeck` завершён: `@(Get-Process -Name 'ScriptDeck' -ErrorAction SilentlyContinue).Count` = `0` (процессы WebView2 этого окна тоже должны завершиться за несколько секунд — проверьте `Get-CimInstance` по вашему fixed-пути — или просто подождите 5 с).
     - Снова запустите `$appDir\ScriptDeck.exe` (из `$env:TEMP` как `WorkingDirectory`, обычным пользователем) и проверьте глазами, что на панели присутствуют обе созданные вами кнопки `ZIP-Test` и `ZIP-Cancel` с теми же именами и настройками (`config\deck.json` загружен из `$appDir\config`). Запишите булево `buttonsPersistedAfterRestart=True`.
2. Автоматический E2E через `tauri-driver` и `msedgedriver` (шаг P п.3):
   - Это запускается **отдельно** и записывается **отдельной строкой**, не смешиваясь с ручным результатом выше («Если драйверы недоступны, указать отдельно результат ручного сценария и BLOCKED автоматизации»).
   - Проверка условий: на офлайн-ВМ заранее подготовлены `tauri-driver.exe` и `msedgedriver.exe` (проверьте пути к ним без копирования содержимого `CommandLine`), версия `msedgedriver.exe` совпадает по мажорной/минорной линейке версии с Fixed WebView2 из `runtime\WebView2` (`ProductVersion` драйвера и `msedgewebview2.exe` имеют одинаковую версию — выводить сравнение булево `driverVersionMatchesFixedRt=True/False` и публичную версию рантайма!).
   - Если у вас есть заранее подготовленный набор тестов `tauri-driver` (внешний, подготовленный владельцем тестовый набор, работающий с распакованным `ScriptDeck.exe` через `tauri-driver` и `msedgedriver` — по плану `plan/rust/public/ScriptDeck-plan.md`: «Запускать распакованный release EXE через tauri-driver и msedgedriver... полный цикл от создания кнопки до кода выхода и сохранения после перезапуска») и совместимые драйверы: человек запускает этот заранее подготовленный набор локально на офлайн-ВМ (сеть отключена, `WebDriver` на `127.0.0.1` через loopback внутри ВМ допустим, если драйвер слушает петлю `127.0.0.1` — проверьте, что сетевая карта ВМ при этом остаётся отключённой!). В evidence записываются только число тестов/статус `passed`/`failed` и лог без команд/путей пользователя, а при выводе самого набора — сохраняете его в файл внутри ВМ, просматриваете перед выкладкой и в `evidence` вкладываете только согласованный безопасный отчёт.
   - На текущем этапе в самом репозитории тестового набора `tauri-driver` и заранее подготовленных совместимых драйверов внутри этого ранбука нет — поэтому автоматический E2E в `M-10` сегодня остаётся `BLOCKED` с явной причиной и способом завершения: «нет заранее подготовленного на офлайн-снимке набора тестов tauri-driver и совместимой с Fixed WebView2 версии пары tauri-driver.exe + msedgedriver.exe (скачивать их внутри офлайн-теста запрещено); для завершения владелец тестовой инфраструктуры должен заранее положить эти бинарники и согласованный E2E-набор в снимок чистой ВМ». А результат ручного прохода из подшага 1 пишите своей строкой с собственным `PASS` или `FAIL`!

Шаг 4 навыка P — перенос каталога без службы и отказ записи без тихого fallback в `TEMP`/`AppData`:
1. На этой офлайн-ВМ служба `ScriptDeck` **не установлена и не должна устанавливаться** (`P` проверяется отдельно от `S`!). Проверьте факт отсутствия службы через хелпер `--op query-state` (`STATE=missing`) или `Get-Service` булево (у хелпера `query-state` выведет `STATE=missing` — он не требует прав администратора!).
2. Перенос (`Move-Item`) распакованного каталога в новое место (без службы):
   - Полностью закройте окно панели штатно (крестиком) и дождитесь в консоли, что процесс окна `ScriptDeck` завершился (`@(Get-Process -Name 'ScriptDeck' -ErrorAction SilentlyContinue).Count` = `0`).
   - Запомните старый путь `$oldAppDir` (значение `$appDir`) и перенесите его `Move-Item` в новый доступный для записи пользователя путь с пробелами и кириллицей внутри той же папки `C:\Users\Public\SD-P` (её владелец — ваш обычный пользователь ВМ!), например:
     `$newParent = 'C:\Users\Public\SD-P\Перенесено Новое Место'` (`New-Item -ItemType Directory -Path $newParent -Force` в консоли пользователя) и `Move-Item -LiteralPath $oldAppDir -Destination $newParent` → после этого `ScriptDeck.exe` лежит по пути `$newAppDir = Join-Path $newParent '...'`? Внимание на поведение `Move-Item` в PowerShell 5.1: если `$newParent` — существующая папка-назначение, то `Move-Item -LiteralPath $oldAppDir -Destination $newParent` перенесёт `$oldAppDir` **внутрь** `$newParent` под своим старым именем! Чтобы получить предсказуемый путь без гаданий, используйте в `Move-Item` путь назначения прямо на будущую папку приложения, **которая ещё не существует**:
     ```powershell
     $parentDir = 'C:\Users\Public\SD-P\Перенесено с пробелами'
     New-Item -ItemType Directory -Path $parentDir -Force | Out-Null
     $destFolder = Join-Path $parentDir 'Новый каталог панели'
     # $oldAppDir — путь старой папки приложения (где лежит ScriptDeck.exe); запишите её явно из вашей переменной $appDir:
     # (если переменная $appDir ещё задана в этой консоли — она уже содержит старый путь)
     $oldAppDir = $appDir
     Move-Item -LiteralPath $oldAppDir -Destination $destFolder
     $newAppDir = $destFolder
     'MOVED_DECK_IN_NEW=' + [string](Test-Path -LiteralPath (Join-Path $newAppDir 'config\deck.json')) + '; MOVED_FIXED_RT_IN_NEW=' + [string](Test-Path -LiteralPath (Join-Path (Join-Path $newAppDir 'runtime') 'WebView2\msedgewebview2.exe')) + '; OLD_APP_DIR_GONE=' + [string](-not (Test-Path -LiteralPath $oldAppDir))
     ```
     Ожидается все три `True` (`MOVED_DECK_IN_NEW=True`, `MOVED_FIXED_RT_IN_NEW=True`, `OLD_APP_DIR_GONE=True` — `Move-Item` переименовал каталог целиком внутри одного тома `C:`).
   - Запустите `$newAppDir\ScriptDeck.exe` снова из **другого** рабочего каталога (`-WorkingDirectory $env:TEMP`) под тем же обычным пользователем (окно без UAC и без сети):
     ```powershell
     $p2 = Start-Process -FilePath (Join-Path $newAppDir 'ScriptDeck.exe') -WorkingDirectory $env:TEMP -PassThru
     Start-Sleep -Seconds 12
     $p2.Refresh()
     ```
     Проверьте:
     - окно открылось и живо (`APP_ALIVE_AFTER_MOVE = -not $p2.HasExited` → `True`), без UAC (`noUacAfterMove=true`);
     - кнопки `ZIP-Test` и `ZIP-Cancel` видны на панели с теми же настройками (данные подхвачены из перенесённого `config\deck.json` — `buttonsKeptAfterMove=true`!);
     - при повторном нажатии `ZIP-Test` метка пишется в **новом** корне (`tmp\zip-manual.marker` в `$newAppDir\tmp` вырос на размер одного тика — длина файла увеличилась!), а старая папка `$oldAppDir` НЕ пересоздалась (`Test-Path -LiteralPath $oldAppDir` остаётся `False`!), и ничего не ушло тихо в `%TEMP%`/`%APPDATA%`.
     Проверьте длину маркера в новом месте:
     ```powershell
     $mNewPath = Join-Path (Join-Path $newAppDir 'tmp') 'zip-manual.marker'
     $lenMNew = 0
     if (Test-Path -LiteralPath $mNewPath) { $lenMNew = (Get-Item -LiteralPath $mNewPath).Length }
     'NEW_MARKER_LEN=' + [string]$lenMNew + '; OLD_ROOT_STILL_ABSENT=' + [string](-not (Test-Path -LiteralPath $oldAppDir))
     ```
     Ожидается `NEW_MARKER_LEN > 0` (и растёт с каждым ручным нажатием `ZIP-Test` на одно выполнение) и `OLD_ROOT_STILL_ABSENT=True` (служба не ставилась, профиль и данные остаются переносимыми вместе с папкой приложения!).
3. Отказ записи на **отдельной тестовой копии** (шаг п.4 навыка P: «понятная ошибка без тихого перехода в TEMP или AppData») — без ручного редактирования ACL, штатным атрибутом «Только чтение» у файла `deck.json` (на откатном снимке ВМ!):
   - Сделайте копию перенесённой папки для отдельного теста (окно основной копии при этом закройте крестиком и убедитесь, что процесс `ScriptDeck` завершён — `Count = 0`):
     - Предварительно убедитесь, что `config\deck.json` существует и валиден в `$newAppDir` (панель сохраняла кнопки в шагах выше → `Test-Path` вернул `True`).
     - Скопируйте `$newAppDir` в отдельный каталог `$roTestDir = Join-Path $parentDir 'Копия Отказ Записи'`:
       `Copy-Item -LiteralPath $newAppDir -Destination $roTestDir -Recurse -Force`
       (Папка `$roTestDir` теперь содержит полную копию `ScriptDeck.exe`, `runtime\WebView2`, `config` и `data` внутри себя.)
     - В отдельной копии файлу `deck.json` в `config` установите стандартный файловый атрибут `ReadOnly` — это обычная галочка «Только чтение» в «Свойствах» файла в проводнике (свойство `.IsReadOnly` файла — атрибут самого файла, не право доступа NTFS `DACL`, поэтому правило «не менять ACL руками» не нарушается!). В PowerShell пользователя (пользователь — владелец своих файлов в `C:\Users\Public\SD-P`, так что свой атрибут `IsReadOnly` на собственных файлах он имеет право менять без изменения ACL!):
       ```powershell
       $roDeck = Join-Path (Join-Path $roTestDir 'config') 'deck.json'
       (Get-Item -LiteralPath $roDeck).IsReadOnly = $true
       $hBefore = (Get-FileHash -LiteralPath $roDeck -Algorithm SHA256).Hash
       ```
   - Запустите `ScriptDeck.exe` из этой отдельной копии (`Join-Path $roTestDir 'ScriptDeck.exe'`) обычным пользователем с `WorkingDirectory` = `$env:TEMP`.
   - В окне этой копии измените что-нибудь безобидное в параметрах кнопки `ZIP-Test` (например, имя кнопки добавьте суффикс в название, не трогая команду!) и нажмите «Сохранить» на панели.
   - Посмотрите глазами на результат в окне:
     - Должна появиться **понятная ошибка сохранения** в интерфейсе панели (`put_deck` возвращает `Err` от `save_deck` в UI, и UI показывает сообщение об ошибке сохранения), а **не** тихое «сохранено»!
     - Закройте окно этой копии крестиком, проверьте хеш файла `deck.json` на диске в этой копии и наличие копий панели вне корня:
       ```powershell
       $hAfter = (Get-FileHash -LiteralPath $roDeck -Algorithm SHA256).Hash
       'RO_DECK_HASH_UNCHANGED=' + [string]($hAfter -eq $hBefore)
       ```
       Ожидается `RO_DECK_HASH_UNCHANGED=True` (запись не затёрла и не частично испортила `deck.json` — благодаря атомарной записи через временный файл в `save_deck`, при ошибке замены старый файл остаётся целым!).
     - Проверьте отсутствие тихого перехода сохранённой панели в `AppData`/`TEMP` (пишем только числа совпадений, без списка путей!): `config\deck.json` не должен был появиться в случайном месте профиля пользователя — проверьте в папке профиля `%APPDATA%` отсутствие каталога данных этой панели: самый надёжный и точный способ без выдумывания имени приложения — убедиться по коду, какой идентификатор `identifier` в `tauri.conf.json` и что `PortablePaths` вообще **не имеет** кода пути в `%APPDATA%` (`paths.root` всегда `parent(current_exe)`!). В ручной проверке мы доказываем это тем, что `deck.json` в старом корне не перезаписался (`HASH_UNCHANGED=True`), запись `config` в новой папке не создалась вне `$roTestDir` (проверяем, что папка `config` приложения остаётся только по путям `$appDir`/`$newAppDir`/`$roTestDir` внутри `C:\Users\Public\SD-P` — ничего не копировалось внешне!).
   - Снимите `IsReadOnly` обратно перед откатом (или просто откатите снимок — откат проще и надёжнее!). Запишите булево `saveErrorShownInUi=True` и `roDeckHashUnchanged=True` в отчёт.
   - Отдельно проверьте стартовый отказ на недоступном для записи корне (ещё одна свежая копия на откатном снимке): замените в копии папку `tmp` одноимённым файлом (атрибут «Только чтение») или запустите копию с носителя «только чтения». Окно не должно открыться: `PortablePaths::beside` не сможет создать `tmp` или записать пробный файл `tmp\.write-test`, и `fatal()` (`src-tauri/src/main.rs`) покажет нативный `MessageBoxW` с заголовком `ScriptDeck` и понятной ошибкой («Не удаётся создать …\tmp: …» либо «Папка приложения должна быть доступна для записи: …» — `crates/deck-core/src/lib.rs`), после чего процесс завершится с кодом `2`. Проверьте только булевы `exitCodeIs2=True` и `noFilesOutsideCopy=True` — никакого тихого перехода в `TEMP`/`AppData` быть не должно.

Шаг 5 навыка P — версии Windows из плана и честный финальный вердикт `P`:
- По навыку P и плану (`plan/rust/public/ScriptDeck-plan.md`, раздел «Приёмка · чистая VM») проверка повторяется на обеих заявленных ОС: **Windows 11 x64 и Windows 10 22H2 x64 с ESU** — это пара ОС шага 5, каждая ОС идёт отдельной строкой таблицы приёмки. Для непрогнанной версии Windows пишите строку `BLOCKED` с причиной «офлайн-прогон на чистой ВМ без Evergreen на этой версии Windows ещё не проводился» и способом завершения «прогнать шаги 1–5 этого блока на снимке чистой ВМ <версия> без Evergreen с точным проверенным официальным ZIP и его SHA-256».
- Никогда не «дорисовывайте» `runtime/WebView2` внутрь ZIP вручную и не пересохраняйте архив заново «чтобы поправить пару байт»: **любая перепаковка меняет объект приёмки** — нужен новый хеш SHA-256 этого нового ZIP и прохождение всей процедуры с шага 1 навыка P с самого начала на новом объекте.
- В отчёте раздельно показывайте три результата: (а) smoke и проверку хешей/состава (`SHA256SUMS` и хеш ZIP); (б) ручной сценарий человека (шаги 2–4 выше: запуск без Evergreen офлайн с Fixed runtime, профиль в `data\webview` по факту записей, кнопки/код выхода/отмена/перезапуск/перенос, отказ записи без fallback); (в) автоматизацию E2E через `tauri-driver`/`msedgedriver`. Итоговый вердикт `P` = `PASS` возможен только при закрытии всех трёх частей на точном официальном ZIP и по всем заявленным версиям ОС плана, а при любом незакрытом `BLOCKED` итоговый статус `P` — `BLOCKED` (и никогда не «условно принято»).

Краткая шпаргалка, что писать в `получено` и где ставить `BLOCKED`:
- Сегодняшняя ситуация (до выдачи владельцем точного релизного ZIP с Fixed Runtime и доверенного хеша к нему) и вход со staging из CI:
  - В колонке «команда/сценарий»: `M-10 / навык P: официальный release ZIP + SHA256 + Fixed WebView2 офлайн на чистой ВМ без Evergreen`.
  - В колонке «ожидалось»: `точный ZIP по доверенному SHA-256; файлы по манифесту SHA256SUMS совпадают; архив содержит Fixed runtime/WebView2 и лицензии; офлайн на ВМ без Evergreen под обычным пользователем из другого cwd окно открывается без UAC, msedgewebview2.exe идёт из runtime/WebView2, профиль пишется в data/webview; перенос без службы сохраняет панель; отказ записи даёт ошибку без fallback в TEMP/AppData; E2E tauri-driver/msedgedriver и версии Windows плана (включая Windows 10) закрыты`.
  - В колонке «получено»: `BLOCKED: вход отсутствует. Доступен только CI staging из tauri build --no-bundle (ScriptDeck.exe + README/LICENSE/THIRD-PARTY-NOTICES/SHA256SUMS.txt внутри артефакта GitHub Actions без папки runtime/WebView2 и без единого релизного файла ScriptDeck-win-x64.zip с доверенным хешем владельца); на GitHub windows-2025 установлен Evergreen и есть сеть; заранее подготовленной на офлайн-снимке связки tauri-driver + msedgedriver и E2E-набора в этом прогоне нет.` (Для конкретного фактического состояния адаптируйте точную формулировку правдиво под то, что у вас реально есть в момент записи отчёта — если прогон делался с официальным ZIP, пишите факты прогона, а не причину из шаблона сегодняшнего дня!)
  - В колонке «PASS/FAIL/BLOCKED»: `BLOCKED` (и способ завершения в «получено» или сразу в сноске под строкой — указать точный перечень того, что должен выдать владелец: точный публикуемый `ScriptDeck-win-x64.zip` с Fixed `runtime/WebView2`, его доверенный SHA-256 из официального источника, утверждённый состав с версией Fixed Runtime x64; плюс для E2E и плана ОС — заранее подготовленный на офлайн-снимке тулинг `tauri-driver`/`msedgedriver` и снимки чистых ВМ на всех заявленных в плане версиях Windows, включая Windows 10).

---

## 7. Сводные таблицы для ручного заполнения в PR (пустые шаблоны)

### 7.1 Общая таблица (7 колонок)

Формат колонок взят из `harness/README.md`. Заменяйте `…` своими фактами; при `BLOCKED` в колонке «получено» или сразу в сноске под таблицей пишите причину и способ завершения.

| SHA + diff | ОС и версии | команда/сценарий | ожидалось | получено | PASS/FAIL/BLOCKED | ссылка на evidence |
|---|---|---|---|---|---|---|
| `…` | … (версия Win, WebView2) | `A-01`…`A-09` — `Mode Run -ConfirmIsolatedVm` на изолированном `-Root` (автофазы `Run` покрывают их сразу одной строкой или девятью строками — при желании распишите каждую из 9 фаз отдельной строкой по `run-report.json`) | Все 9 `PASS`, cleanup true, exit 0 | `Verdict=…`, `RUN_EXIT_CODE=…`, `Cleanup=…` | … | ссылка на `run-report.json` (без секретов — он в формате скрипта их не содержит) |
| `…` | … | `M-01` — UAC Secure Desktop ручной elevated кнопки «Да»/«Нет» | … | … | … | … |
| `…` | … | `M-02` — UAC установки службы из UI до/после пароля, «Нет»/«Да» | … | … | … | … |
| `…` | … | `M-03` — журнал: пароль (>=4, совпадение), lock, неверный/верный пароль, смена, сброс confirm «Отмена» | … | … | … | … |
| `…` | … | `M-04` — WebView2, «Обзор…», «Подтверждать запуск», `data/webview` | … | … | … | … |
| `…` | … | `M-05` — диалог удаления службы (отказ/подтверждение в confirm, «Нет»/«Да» в UAC), панель сохранена | … | … | … | … |
| `…` | … | `M-06` — перезагрузка с закрытым UI, автозапуск, журнал службы по DPAPI | … | … | … | … |
| `…` | … | `M-07` — сон/гибернация, отсутствие массовой догонки, продолжение слотов | … | … | … | … |
| `…` | … | `M-08` — перевод часов ±N и DST (без синхронизации времени на снимке) | … | … | … | … |
| `…` | … | `M-09` — перенос папки, `root.txt`/`binPath`, перепривязка, DPAPI на той же ВМ | … | … | … | … |
| `…` | … | `M-10` — точный релизный ZIP, `SHA256SUMS`, офлайн без Evergreen, Fixed `runtime/WebView2` (при отсутствии официального ZIP — статус `BLOCKED` из-за входа, не из-за прогона) | … | BLOCKED / `…` (причина и что нужно от владельца для завершения) | … | ссылка на evidence / пояснение недостающего входа |

### 7.2 Строка навыка S (6 колонок) — итог по жизненному циклу службы

Когда заполняете итог по навыку S (`.agents/skills/scriptdeck-service-check/SKILL.md`), используйте его строку ровно в этом формате (порядок полей не менять):

`сценарий | SHA/хеш | среда | ожидание | наблюдение | PASS/FAIL/BLOCKED`

Для cron указывать зону, плановый слот и число фактических меток. Для сбоя указывать этап и остаточное состояние. Не публиковать содержимое скриптов и потоков. Не объявлять lifecycle принятым при отсутствии подтверждений.

### 7.3 Строка навыка P (8 колонок) — для `M-10`

Формат строки навыка P (`.agents/skills/scriptdeck-portable-check/SKILL.md`, порядок полей не менять):

`SHA | SHA256 ZIP | Windows build | runtime и профиль | сценарий | ожидание | факт | PASS/FAIL/BLOCKED`

Указать отдельно smoke, ручное взаимодействие и E2E. Для FAIL — минимальные шаги повторения; для BLOCKED — недостающий вход. Не прикладывать локальные профили и пользовательские пути. Принимать только проверенный ZIP, не сборку с тем же номером версии.

Внутри `M-10` держите три результата раздельно (не смешивать в одну ячейку):
1. ручной прогон человеком (шаги 1–4 блока `M-10`) — своей строкой/полем «факт»;
2. автоматизация E2E (`tauri-driver`/`msedgedriver`) — отдельной строкой; пока набор тестов и совместимые драйверы не подготовлены заранее на офлайн-снимке, эта часть имеет собственный `BLOCKED` с причиной и способом завершения, а ручной прогон не блокируется ею;
3. шаг 5 навыка P — **пара ОС отдельными строками**: Windows 11 x64 и Windows 10 22H2 x64 с ESU (`plan/rust/public/ScriptDeck-plan.md`, раздел «Приёмка · чистая VM»); непрогнанная ОС — своя строка `BLOCKED`.

Напоминание финальной честности приёмки:
- Служба не считается принятой по S без полного прохождения навыка S; автоматические результаты `Run` без подтверждений человека на Secure Desktop (`M-01`, `M-02`, `M-05`) не закрывают пункты S про UAC и не позволяют написать «S принят».
- Поставка не считается принятой по P на staging EXE из CI или на любой сборке без точного официального ZIP и без `SHA256SUMS` этого ZIP: до предоставления настоящего релизного ZIP с Fixed `runtime/WebView2` и проверки его человеком офлайн на чистой ВМ без Evergreen сценарий `P` остаётся `BLOCKED`.
- Вернуть снимок ВМ после проведения ручных блоков (даже при всех PASS, а при FAIL/BLOCKED — тем более, как требует навык S п.6). Вердикт по PR записывать только для проверяемого `SHA` (и diff, если патч накладывался поверх) — успех более раннего `SHA` не переносится на новый код.
