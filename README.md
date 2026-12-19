# ScriptDeck

Тёмная панель горячих клавиш для Windows: запускайте скрипты одной кнопкой,
с задержкой, по cron-расписанию, при входе в систему или при загрузке Windows —
от имени локального пользователя вручную или из изолированной службы.

> План проекта: [`plan/PLAN.md`](plan/PLAN.md) · Веб-макет интерфейса: [`plan/`](plan/)

## Возможности

- **Панель 1×1 … 8×8** — свои подписи, иконки Lucide, цвета, картинки (PNG/JPEG до 2 МБ),
  перетаскивание кнопок, режим «Настроить».
- **Редактор кнопки** — интерпретатор PowerShell 5.1 или `cmd`, каталог работы,
  тайм-аут (по умолчанию 5 минут), подтверждение запуска, встроенный cron-редактор
  с живым описанием и ближайшими запусками.
- **Запуск вручную** — реальный прогон скрипта с живым выводом, кнопкой отмены,
  перехватом дерева процессов через Job Object и защитой от параллельного повтора.
- **Журнал** — только метаданные (время, источник, длительность, код выхода),
  хранение 30 дней, отдельный раздел фоновых запусков службы.
- **Расписание** — cron (5 полей), запуск при входе и при загрузке Windows,
  явная «Синхронизация» опубликованных заданий в службу.
- **Служба** — работа в сессии 0 от виртуальной учётной записи `NT SERVICE\ScriptDeck`,
  без ввода пароля и веб-интерфейсов; панель и служба общаются по именованному каналу
  с проверкой SID.
- **Публикация** — определения попадают в `ProgramData\ScriptDeck` только через
  отдельный Elevated-инструмент `ScriptDeck.Admin.exe` с согласием администратора.

## Системные требования

- Windows 10 (1809+) или Windows 11, x64.
- Для служебной части: права администратора при установке/публикации.
- .NET 10 SDK — только для сборки из исходников; готовый артефайл самодостаточен.

## Готовый артефайл (рекомендуется)

Сборка выполняется в GitHub Actions (`.github/workflows/ci.yml`, `windows-2025`):

1. Откройте вкладку **Actions → CI** выбранного коммита.
2. Скачайте артефакт `ScriptDeck-win-x64-<короткий sha>` (ZIP, self-contained, win-x64).
3. Распакуйте в любую папку и запустите `ScriptDeck.exe`.
   Рядом лежат `ScriptDeck.Service.exe`, `ScriptDeck.Admin.exe` и `SHA256SUMS.txt`
   (проверка целостности: `Get-FileHash -Algorithm SHA256`).

Панель работает всегда. Служба — опционано: в разделе «Служба» нажмите
«Установить» (UAC) и затем «Синхронизируйте» расписание в разделе «Расписание».

## Сборка из исходников

```powershell
git clone https://github.com/r2force/ScriptDeck.git
cd ScriptDeck
dotnet build ScriptDeck.sln -c Release
dotnet test tests/Unit/Unit.csproj -c Release
dotnet test tests/WindowsIntegration/WindowsIntegration.csproj -c Release
```

Самодостаточный релиз:

```powershell
dotnet publish src/Desktop/Desktop.csproj  -c Release -r win-x64 --self-contained true -o staging/ScriptDeck
dotnet publish src/Service/Service.csproj  -c Release -r win-x64 --self-contained true -o staging/ScriptDeck
dotnet publish src/Admin/Admin.csproj      -c Release -r win-x64 --self-contained true -o staging/ScriptDeck
```

Тег `v*` запускает workflow `release.yml` и прикрепляет `ScriptDeck-win-x64.zip`
к GitHub Release (environment `release` требует подтверждения).

## Структура репозитория

| Путь | Назначение |
| --- | --- |
| `src/Core` | Модель, хранилище JSON, cron, валидация, протокол именованного канала |
| `src/Runner` | Запуск скриптов: Job Object, таймауты, захват вывода, классификация |
| `src/Service` | Windows-служба: Cronos-планировщик, SQLite, named pipe |
| `src/Admin` | Elevated-утилита: установка/обновление/публикация (UAC) |
| `src/Desktop` | WPF-панель (тёмная тема, русский интерфейс) |
| `tests/Unit` | Юнит-тесты (xUnit) |
| `tests/WindowsIntegration` | Реальные прогоны скриптов на Windows (xUnit) |
| `plan/` | План проекта и веб-макет интерфейса (эталон вёрстки) |
| `harness/` | Заметки, рецепты и наблюдения для агентов, продолжающих работу |

## Данные

| Расположение | Содержимое |
| --- | --- |
| `%LOCALAPPDATA%\ScriptDeck\` | `deck.json` (панель пользователя), `images\`, `history.db` (30 дней), `crash.log` |
| `%PROGRAMDATA%\ScriptDeck\` | Опубликованные определения, состояние службы, маркер загрузки |
| `C:\Program Files\ScriptDeck\` | `ScriptDeck.Service.exe`, `ScriptDeck.Admin.exe` |

Хранилище панели пишется атомарно (временный файл + `File.Replace`) с резервной
копией; повреждённый файл сохраняется как `deck.json.corrupt-<время>` и панель
поднимается на примере, не затирая данные молча.

## Лицензия

GPL-3.0, см. [`LICENSE`](LICENSE). Использованные сторонние компоненты и их
лицензии: [`THIRD-PARTY-NOTICES.md`](THIRD-PARTY-NOTICES.md).
Отчёты о проблемах безопасности: [`SECURITY.md`](SECURITY.md).
