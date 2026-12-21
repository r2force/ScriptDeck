# ScriptDeck — ревью репозитория и анализ git-истории

| | |
|---|---|
| Репозиторий | https://github.com/r2force/ScriptDeck |
| Ревизия | `main` @ `03c3e78` («Поле cron: шаблон, валидатор с подсветкой и галочка планировщика (#8)») |
| История | 133 коммита, 2026-12-19 → 2026-12-21 (≈ 2 суток), 7 merge-коммитов |
| Стек | Rust workspace (4 крейта + `src-tauri`), Tauri 2, React 19 / TypeScript / Vite 7, SQLite (rusqlite), Windows Service |
| Объём | ≈ 5,5 тыс. строк (Rust ≈ 4,1 тыс., TS/TSX ≈ 1,4 тыс.), 74 отслеживаемых файла |

---

## 0. Как читать этот документ

**Метки достоверности** у каждой находки:

| Метка | Значение |
|---|---|
| **[В]** | Воспроизведено мной запуском кода (пробные Rust-тесты/скрипты на Linux; код приведён в Приложении A) |
| **[К]** | Установлено чтением кода на указанных строках, без запуска |
| **[Д]** | Подтверждено внешней документацией/публичными источниками (ссылки в Приложении C) |
| **[?]** | Требует проверки на Windows. Я её не выполнял |

**Приоритеты:** 🔴 P0 — ломает основной сценарий или границу безопасности, исправлять до любого использования. 🟠 P1 — серьёзный дефект, исправлять в ближайших PR. 🟡 P2 — качество/надёжность. 🔵 P3 — гигиена.

**Что я запускал**

- `cargo test` для `deck-core` (10 тестов), `deck-scheduler` (10), `deck-history` (9), `deck-runner` (3; Windows-only тесты на Linux не выполняются) на Linux (Rust 1.100.1 из `rust-toolchain.toml`). Все существующие тесты зелёные.
- `cargo fmt --all -- --check` — чисто.
- `npm ci && npm run build && npm audit --omit=dev` — сборка успешна, уязвимостей 0.
- `npm test` под **Node 22** — 23/23 зелёных (4 файла). Под Node 20 воркер Vitest не стартует для `Deck.test.tsx` и `App.test.tsx` («Failed to start forks worker»), при этом `npm test` печатает «8 passed». Версия Node закреплена только в CI, в `package.json` нет `engines` (F-17). Важный вывод: **23 зелёных теста при сломанном сохранении** (F-01) — тесты проверяют моки, а не контракт.
- Пробные тесты (Приложение A) для: цикла «сохранение из UI → повторное сохранение», перезаписи `.bak`, разбора cron, расхождения TS/Rust-валидаторов.

**Чего я не делал:** не запускал Windows-код (Job Object, SCM, UAC, `cmd.exe`, WebView2), `cargo clippy --workspace` (Tauri на Linux не собирается без GTK) и `cargo audit`. Всё, что завязано на Windows, помечено [К]/[Д]/[?], а не [В].

---

## 1. Резюме

**Архитектурное направление хорошее.** Модель, запуск, расписание и история разнесены по крейтам. Запуск идёт по UUID сохранённой кнопки, а не по тексту из WebView. Есть Job Object, `LockFileEx` для запуска, типизированный адаптер SCM с fake-тестами, диспетчер без блокировки опроса, чтение конфигурации без побочных эффектов. Документы честно предупреждают, что проект экспериментальный. Переписывать ничего не нужно.

**Но «зелёный CI» и документы создают завышенное впечатление готовности.** Главные проблемы лежат на стыках слоёв, а юнит-тесты внутри слоёв их не видят:

1. 🔴 **UI не отправляет `revision` и записывает ревизию в поле `version`.** Любая запись, кроме самой первой, отклоняется бэкендом (F-01) [В]. Тесты этого не ловят: IPC в них замокан без семантики ревизий, и один тест даже закрепляет запись при загрузке.
2. 🔴 **Исправление R1 из прошлого ревью не сделано в UI, хотя `harness/observations.md` пишет «R1 реализован»** (F-02). Гидратация по-прежнему пишет, сохранение — fire-and-forget, запуск не ждёт сохранения.
3. 🔴 **Сохранение поверх повреждённого файла затирает последнюю хорошую `.bak`-копию** (F-03) [В].
4. 🔴 **Граница безопасности службы потеряна при миграции C# → Rust.** Служба исполняет команды из `config/deck.json` в пользовательском каталоге, а сам каталог получает права для виртуальной учётной записи. В C#-версии определения публиковались только через elevated-инструмент в `ProgramData` (F-04).
5. 🟠 Другие проблемы: verbatim-путь `\\?\` как cwd для `cmd.exe` (F-05), синхронные Tauri-команды на главном потоке (F-06), реальные баги cron (`5-7`, семантика «день месяца ИЛИ день недели», расхождение TS/Rust-валидаторов — F-07) [В], гонка при назначении Job Object (F-08), неудачные запуски не попадают в журнал (F-09).

**История git** (раздел 2) показывает процессную причину. ~35 % коммитов — это возня с CI и документами, 16 коммитов только про `rustfmt`/`clippy`. Агент не имел локальных инструментов и использовал CI как удалённую консоль (base64-патчи через аннотации). Инструкции и «наблюдения» в `harness/` отстают от кода и местами ему противоречат.

### Сводная таблица находок

| ID | Приор. | Область | Суть | Проверка |
|---|---|---|---|---|
| F-01 | 🔴 P0 | UI ↔ IPC ↔ deck-core | `revision` не передаётся, `version` путают с ревизией → 2-е и все следующие сохранения падают | [В] |
| F-02 | 🔴 P0 | UI | Запись при загрузке, fire-and-forget сохранение, запуск не ждёт сохранения; документация противоречит коду | [К][В] |
| F-03 | 🔴 P0 | deck-core | Битый файл копируется поверх хорошей `.bak`; нет `fsync`; самодельная lock-схема с гонкой | [В][К] |
| F-04 | 🔴 P0 | Служба / безопасность | Конфиг из пользовательского каталога исполняется службой; helper доверяет `--root`; токен службы не урезан | [К][Д] |
| F-05 | 🟠 P1 | runner | cwd = `\\?\C:\…` ломает `cmd.exe` («UNC paths are not supported») | [К][Д][?] |
| F-06 | 🟠 P1 | src-tauri | Синхронные `#[tauri::command]` выполняются на главном потоке (блокировка до 4 с на lock панели, SCM, SQLite) | [К][Д] |
| F-07 | 🟠 P1 | scheduler + UI | `5-7`/`6-7` отклоняются; AND вместо OR для day-of-month/day-of-week; невыполнимые выражения «корректны»; утечка внутреннего формата в ошибке; TS-валидатор расходится с Rust | [В] |
| F-08 | 🟠 P1 | runner | Процесс попадает в Job Object *после* старта; лишний `taskkill`; `OpenProcess` по PID | [К] |
| F-09 | 🟠 P1 | UI/служба/история | Неудачные запуски (занято, нет cwd, ошибка spawn) нигде не видны, кроме текстового лога | [К] |
| F-10 | 🟡 P2 | runner | Лимит вывода хранит *начало*, теряя хвост; код выхода PowerShell `-File` | [К][?] |
| F-11 | 🟡 P2 | UI | `CronField` при открытии редактора молча назначает расписание и может включить его | [К] |
| F-12 | 🟡 P2 | UI | «Восстановить примеры» *заменяет* все кнопки пользователя | [К] |
| F-13 | 🟡 P2 | Служба | Перечитывание панели раз в секунду, cancel-флаг диспетчера не подключён, нет failure actions, ранний сбой не отражается в SCM, grace = 2 с | [К] |
| F-14 | 🟡 P2 | history | «Шифрование» с ключом рядом с БД; тихий пропуск нечитаемых записей; гонка создания ключа | [К] |
| F-15 | 🟡 P2 | src-tauri | Нет single-instance — можно открыть два окна над одной панелью | [К] |
| F-16 | 🔵 P3 | frontend | Монолит `Deck.tsx` (795 строк), демо-код в production, неиспользуемые зависимости, мёртвые поля | [К] |
| F-17 | 🔵 P3 | CI/toolchain | 200 строк обвязки для аннотаций, actions не закреплены по SHA, расхождение `stable`/pin/MSRV, нет `engines` | [К] |
| F-18 | 🔵 P3 | Документы | `SECURITY.md`, `observations.md`, `THIRD-PARTY-NOTICES.md` расходятся с кодом | [К] |
| F-19 | 🔵 P3 | Мелочи | Рост логов, утечка lock-файлов, неиспользуемые каталоги, `tray-icon` без трея | [К] |

---

## 2. Анализ истории git

### 2.1. Хронология

| Фаза | Когда | Что произошло |
|---|---|---|
| **1. C#/WPF-прототип** | 12-19 вечер | 5 крупных `feat`-коммитов (solution, core/runner, service/admin, WPF-панель, тесты). Затем **18 коммитов за 1,5 часа** (`fix: CS0214`, `CS0622`, `CS8361`, `MSB4024`…). Компилятор запускался только в CI, ошибки чинились по одной |
| **2. Ревью C#-версии** | 12-20 утро | PR #1 → человеческое ревью («результаты ревью») → **≈ 25 коммитов за 11 минут** (08:12–08:23): Admin ACL, подписанные каталоги, lock-файлы NuGet. Столь плотная нарезка — это артефакт нарезки готового патча на коммиты, а не реальная итеративная работа |
| **3. Пересадка на Rust/Tauri** | 12-20 день | `bedd9f3` (план + макет) → `62317e8` «Begin Rust and Tauri migration scaffold»: **−12 953 строки C#, 146 файлов** → `1087f40` «Apply Rust migration»: **+16 658 строк**. C#-код (в нём была модель «публикации» в `ProgramData`) удалён без тега/ветки-архива |
| **4. Рабочий Rust** | 12-20 день–вечер | `c54f86e` runner+cron, `480c64a` служба, `ab2220f` «cron только в службе», PR #5/#6 |
| **5. Ревью GPT и «R-очередь»** | 12-20 21:44 | `4e6375e` «ревью от GPT Astra 6.3» → `plan/rust/REVIEW.md` с пунктами R1–R9 + `AGENTS.md`, `harness/`, `.agents/skills` |
| **6. Выполнение R1–R9** | 12-20 вечер | `249b762` (R2–R6 в ядре) и `70c2da1` (UI). Дальше **≈ 25 коммитов подряд про CI, rustfmt, clippy, `cmd /c`** (`8ebdf95` … `e8045a0`) |
| **7. Доработки** | 12-21 | `3aeca4c` (6 несвязанных изменений в одном коммите), `008a9d5`, `f1558fb`, `018693c`, HEAD `03c3e78` (#8, поле cron) |

### 2.2. Метрики

| Показатель | Значение |
|---|---|
| Коммитов всего | 133 (127 — `r2force` с `Co-authored-by: arena-ai-coding-agent[bot]`, 5 — `ZinatullinRA`, 1 — `ScriptDeck Agent`) |
| Коммитов после начала Rust-миграции | 71 |
| Коммитов, изменявших `.github/workflows/ci.yml` | **35 (26 %)**; всего 46 изменений в файле — самый часто меняемый файл репозитория |
| Коммитов, затрагивающих *только* CI / `harness` / доки / lock / `.gitignore` | **35 (26 %)** |
| Коммитов про `rustfmt`/`clippy`/`fmt` в сообщении | 16 (из 71 после миграции) |
| `harness/observations.md` | 19 правок (второй по частоте файл) |
| Самые большие коммиты | `1087f40` (16,7 тыс. строк), `62317e8` (13,8 тыс.), `e0a0b81` (4,7 тыс., это `Cargo.lock`) |
| Тегов | 0. Веток `arena/*` на origin: 2 (устаревшие) |
| Секреты в истории | Поиск по `ghp_`, `github_pat`, `api_key`, `password=`, `PRIVATE KEY` по всем коммитам — **ничего не найдено** |

### 2.3. Наблюдения по процессу

**G-1. CI использовался как удалённый терминал.**
Коммиты вида `ci: чанки по 4000 символов (лимит аннотации 4096)`, `fmt-шаг публикует точный rustfmt-патч аннотациями`, `format job эмитит чанки в two steps (лимит 10/шаг)` показывают следующую картину. Агент не мог запустить `cargo fmt`/`cargo clippy` локально, поэтому передавал результат форматирования обратно base64-строками внутри аннотаций GitHub Actions. Это объясняет серию «r2: rustfmt — перенос…» и «clippy в тестах…» (12-20 18:00–21:00). Побочный эффект: 200 строк YAML-обвязки (F-17), которую можно заменить одной строкой `cargo fmt --all -- --check`.

*Что делать:* локальный pre-commit/`just check` (раздел 6), чтобы форматирование и clippy не попадали в историю как отдельные коммиты. Закрепить правило «Не смешивать массовое форматирование и поведение» (оно уже есть в `AGENTS.md`) проверкой в PR-шаблоне.

**G-2. Двойная миграция без «страховочной сетки».**
Проект переписан с C# на Rust за один день, а старая реализация удалена одним коммитом без тега. В C#-версии были решения, которых нет в Rust-версии. Например, `Core/Publishing/*`, `PackageValidator`, `ImageValidator`, публикация определений в `ProgramData` только через `ScriptDeck.Admin.exe`, проверка SID клиента именованного канала. Часть из них — осознанный отказ от scope, но граница безопасности (F-04) потеряна без явного решения.

*Что делать:*
```bash
# d59b589 — «Merge pull request #4»: последняя рабочая C#-версия до начала миграции
# (дальше до 62317e8 идут только коммиты с планом и макетом)
git tag -a csharp-final d59b589 -m "Last C#/WPF implementation before Rust migration"
git push origin csharp-final
```
и добавить в `plan/` раздел «Что сознательно не перенесено и почему».

**G-3. «Документация-как-отчёт» расходится с кодом.**
`harness/observations.md` в коммите `e8045a0` объявляет: *«R1: гидратация не пишет; сохранение только явное, по ожидаемой ревизии…; черновик переживает отказ; тесты в `Deck.test.tsx` (11)»*. Фактический `frontend/src/Deck.tsx` на HEAD:

- гидратация **пишет** (эффект на `[items, …, loaded]`, F-02);
- сохранение **не явное**, а debounce-эффект;
- ревизия **не отправляется** (F-01);
- черновик при отказе **не** переживает (форма закрывается до ответа IPC);
- тестов в `Deck.test.tsx` 13 (а не 11), и один из них — `'The first write follows the initial load.'` — закрепляет поведение, которое R1 требовал убрать.

`AGENTS.md` (раздел «Инварианты» п. 4) прямо запрещает «объявлять целевое требование выполненным» без подтверждения. Нарушен собственный инвариант.

*Что делать:* `observations.md` оставлять только как таблицу «что доказано на каком SHA тестом X». Каждую строку с «реализовано» привязывать к имени теста, который падает без этой правки (раздел 6).

**G-4. Несмешанные изменения нарушены.**
`3aeca4c` в одном коммите: wire-значения shell, возврат Tailwind-пресета, DWM-подсветка заголовка, SCM API вместо `sc.exe`, `app.log`, копируемое уведомление (9 файлов, +215/−18). Это шесть независимых изменений; откатить любое из них по отдельности нельзя. Тот же `AGENTS.md` требует «один PR — один контракт».

*Что делать:* `git commit -p`/`git rebase -i` перед пушем; для агента — правило «коммит = одна причина», проверяется по `git show --stat` (не больше одной области).

**G-5. Стиль сообщений неоднороден.**
Английские Conventional Commits (`fix(core): …`), английские «Imperative» без префикса (`Add native script runner…`), русские с префиксом `r2:` (непонятным вне контекста), русские без префикса. В истории нет ссылок `Refs #n`/`Fixes #n` (кроме merge PR).

*Что делать:* один язык и одна схема, например `type(scope): тема`, где `type ∈ {feat, fix, test, ci, docs, refactor, chore}`, `scope ∈ {core, runner, scheduler, history, tauri, ui, ci}`. Проверять `commitlint` или `git log --format=%s` в CI.

**G-6. Мусор в истории.**
Локальные CI-инструменты (`.local-collect-ann.py`, `fmt.patch`) были закоммичены и убраны в `018693c` — остаются в истории (секретов нет). В репозитории лежит целиком отдельный npm-проект `plan/rust/` (макет, `package-lock.json`, ≈ 1,2 МБ) и `plan/src/utils/cn.ts` без назначения.

*Что делать:* макет перенести в ветку `design` или в Releases/Wiki; из `main` убрать `plan/src/` и `plan/rust/package-lock.json`.

**G-7. Нет защиты ветки и релизных артефактов.**
Нет тегов; `release.yml` удалён в `62317e8` и не заменён. В Actions есть `staging`-артефакт, но `README` честно пишет, что ZIP-релиза нет. Обязательность проверок в настройках репозитория из файлов не видна.

*Что делать:* branch protection на `main` (обязательные `format` и `checks`, запрет force-push), `CODEOWNERS`, шаблон PR с чек-листом из раздела 6.

---

## 3. Подробные находки и исправления

> Во всех примерах пути — относительно корня репозитория, номера строк — для `03c3e78`.

---

### F-01 · 🔴 P0 · Сохранение панели из UI не работает дальше первой записи [В]

**Где:** `frontend/src/ipc.ts:21–27`, `frontend/src/Deck.tsx:187, 203, 239–259`, `crates/deck-core/src/lib.rs:268–290`.

**Что происходит.**

1. Rust-модель `Deck` содержит два разных числа: `version` — версия *схемы* (`SCHEMA_VERSION = 1`, любое другое значение отклоняется `validate()`), `revision` — версия *данных* (инкрементируется при каждом сохранении, используется для обнаружения конфликта).
2. TypeScript-тип `Deck` в `ipc.ts` **не содержит `revision`**. При сохранении UI собирает объект без этого поля, а Rust подставляет `#[serde(default)] revision = 0`.
3. После успешного `put_deck` UI кладёт *возвращённую ревизию* в `versionRef`, то есть в поле **`version`** (`Deck.tsx:258–259`):

```ts
// Deck.tsx:187, 203, 239–259 (сокращено)
const versionRef = useRef(1)
...
versionRef.current = deck.version              // при загрузке — схема
...
const deck = { version: versionRef.current, columns: cols, rows, buttonSize, buttons: [...] }
putDeck(deck).then(version => { versionRef.current = version })   // ← сюда пишется РЕВИЗИЯ
```

**Последствия** (сценарий проверен симуляцией: JSON ровно в том виде, как его строит UI, передан в `save_deck`):

| Шаг | Что шлёт UI | Результат бэкенда |
|---|---|---|
| 1. Запись после загрузки (файла нет) | `version=1`, `revision` отсутствует → 0 | `Ok(1)` (проверки ревизии нет — файла ещё нет) |
| 2. Первая правка пользователя | `version=1` (случайно совпало с 1), `revision` → 0 | **`Err("Панель изменена в другом окне; обновите её перед сохранением")`** (на диске ревизия 1) |
| 3. Если бы шаг 2 прошёл (вернул 2) | `version=2` | **`Err("Неподдерживаемая версия панели: 2")`** |

То есть на «чистой» установке первый же `Новая кнопка → Сохранить` показывает ошибку сохранения, а **при каждом следующем запуске приложения** ошибка появляется сразу после загрузки (запись при загрузке тоже уходит с `revision=0` при файле с ревизией ≥ 1). Тесты фронтенда это не видят: фикстура `deckFixture` без `revision`, а мок `invoke` на любую неизвестную команду отвечает `Promise.resolve(1)`.

**Как исправить.**

*Шаг 1 — контракт.* Сделать ревизию частью типа и убрать неоднозначность:

```ts
// ipc.ts
export type Deck = {
  /** Версия СХЕМЫ файла. UI её не меняет, только возвращает как получил. */
  version: number
  /** Ревизия ДАННЫХ. Бэкенд увеличивает её при каждом успешном сохранении. */
  revision: number
  columns: number
  rows: number
  buttonSize: number
  buttons: BackendButton[]
}
```

*Шаг 2 — бэкенд не должен молча подставлять 0.* Пусть ожидаемая ревизия передаётся отдельным обязательным параметром, и забыть её на клиенте будет невозможно:

```rust
// src-tauri/src/main.rs
#[tauri::command(async)]
fn put_deck(
    state: tauri::State<'_, AppState>,
    mut deck: Deck,
    expected_revision: u64,          // обязательный параметр, serde-default здесь не работает
) -> Result<u64, String> {
    deck.revision = expected_revision;
    match save_deck(&state.paths.deck_file(), &deck) { /* как сейчас */ }
}
```

```ts
// ipc.ts
export const putDeck = (deck: Omit<Deck, 'revision'>, expectedRevision: number) =>
  invoke<number>('put_deck', { deck, expectedRevision })
```

*Шаг 3 — клиент хранит последний подтверждённый снимок целиком* (схема + ревизия), а не одно число; см. хук в F-02.

*Шаг 4 — регрессионные тесты* (оба должны падать на текущем коде).

Rust (`crates/deck-core`):

```rust
#[test]
fn consecutive_saves_succeed_when_client_echoes_the_returned_revision() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("deck.json");
    let mut deck = Deck::default();
    for expected in 1..=3u64 {
        let rev = save_deck(&path, &deck).unwrap();
        assert_eq!(rev, expected);
        deck.revision = rev;                 // так обязан вести себя любой клиент
    }
    assert_eq!(load_deck(&path).unwrap().revision, 3);
}
```

Frontend — **stateful** fake-бэкенд вместо `Promise.resolve(1)`, чтобы моки отражали настоящий контракт:

```ts
// frontend/src/test/fakeBackend.ts
export function fakeBackend(initial: Deck) {
  let stored: Deck = structuredClone(initial)
  const puts: Deck[] = []
  const invoke = (cmd: string, args?: any) => {
    switch (cmd) {
      case 'get_deck':
        return Promise.resolve(structuredClone(stored))
      case 'put_deck': {
        const d = args.deck as Deck
        if (d.version !== 1) return Promise.reject(`Неподдерживаемая версия панели: ${d.version}`)
        if (args.expectedRevision !== stored.revision)
          return Promise.reject('Панель изменена в другом окне; обновите её перед сохранением')
        stored = { ...d, revision: stored.revision + 1 }
        puts.push(stored)
        return Promise.resolve(stored.revision)
      }
      case 'get_runs': return Promise.resolve([])
      case 'service_status': return Promise.resolve({ state: 'stopped', installed: true, running: false })
      default: return Promise.reject(`unexpected command ${cmd}`)   // а не resolve(1)
    }
  }
  return { invoke, puts, get stored() { return stored } }
}
```

```ts
it('persists three consecutive edits without conflicts', async () => {
  const backend = fakeBackend({ ...deckFixture, revision: 5 })
  invokeMock.mockImplementation(backend.invoke)
  await mount(true)
  // 1) загрузка не пишет
  await new Promise(r => setTimeout(r, 400))
  expect(backend.puts).toHaveLength(0)
  // 2) три правки подряд
  for (const cols of ['3', '5', '6']) {
    await userEvent.click(screen.getByRole('button', { name: 'Настроить' }))
    fireEvent.change(screen.getByLabelText('Столбцов'), { target: { value: cols } })
    await waitFor(() => expect(backend.stored.columns).toBe(Number(cols)))
  }
  expect(backend.stored.revision).toBe(8)
  expect(screen.queryByText(/Не удалось сохранить/)).not.toBeInTheDocument()
})
```

**Приёмка:** новая установка → создать кнопку → закрыть → открыть → изменить → `deck.json.revision` растёт на 1 при каждом сохранении, уведомлений об ошибке нет.

---

### F-02 · 🔴 P0 · Запись при загрузке, fire-and-forget сохранение, запуск не ждёт сохранения [К][В]

**Где:** `frontend/src/Deck.tsx:222–262` (эффект сохранения), `:335–383` (`start`), `:429–432` (`update`), `Deck.test.tsx:159–176` («The first write follows the initial load»).

Это пункт R1 прошлого ревью (`plan/rust/REVIEW.md`), и он **не выполнен**:

```ts
// Deck.tsx: гидратация и любая правка попадают в один и тот же эффект
useEffect(() => {
  if (!loaded) return                    // после setLoaded(true) эффект срабатывает и ПИШЕТ
  ...
  const timer = window.setTimeout(() => {
    putDeck(deck)
      .then(version => { versionRef.current = version })
      .catch(e => setNotice('Не удалось сохранить панель: ' + String(e)))
  }, 250)
  return () => window.clearTimeout(timer)
}, [items, cols, rows, buttonSize, loaded])
```

Проблемы:

1. **Запись при загрузке.** Каждое открытие приложения перезаписывает `deck.json` и ротирует `.bak`. Вместе с F-01 это даёт ошибку при каждом старте.
2. **Нет понятия «неподтверждённая правка».** Диалог закрывается (`update` → `close()`) до ответа IPC; при отказе UI показывает *новую* команду, а на диске лежит старая.
3. **Запуск читает файл, а не экран.** `run_button` загружает кнопку с диска по UUID. Если нажать «запустить» в течение 250 мс после правки или при ошибке сохранения (F-01), запустится *прежняя* версия команды, тогда как UI показывает новую. Для приложения, которое исполняет команды, это серьёзно.
4. **Нет сериализации записей.** Два быстрых изменения могут уйти двумя параллельными `put_deck` с одной и той же базовой ревизией — второй получит конфликт.

**Как исправить.**

*Явная модель «подтверждённый снимок + очередь записи».* Эскиз хука:

```ts
// frontend/src/useDeckSync.ts
import { useCallback, useRef, useState } from 'react'
import { getDeck, putDeck, type Deck } from './ipc'

export type SaveState =
  | { status: 'idle' }
  | { status: 'saving' }
  | { status: 'error'; message: string }

export function useDeckSync() {
  const confirmed = useRef<Deck | null>(null)        // последнее, что ПОДТВЕРДИЛ бэкенд
  const tail = useRef<Promise<unknown>>(Promise.resolve())
  const [state, setState] = useState<SaveState>({ status: 'idle' })

  const load = useCallback(async () => {
    const deck = await getDeck()
    confirmed.current = deck                           // загрузка НИЧЕГО не пишет
    return deck
  }, [])

  /** next — полный снимок панели без служебных полей. */
  const save = useCallback((next: Omit<Deck, 'version' | 'revision'>) => {
    setState({ status: 'saving' })
    const job = tail.current.then(async () => {
      const base = confirmed.current
      if (!base) throw new Error('Панель ещё не загружена')
      const payload = { ...next, version: base.version }
      const revision = await putDeck(payload, base.revision)   // ревизия берётся в момент старта
      confirmed.current = { ...payload, revision }
    })
    tail.current = job.catch(() => undefined)            // цепочка не ломается из-за одной ошибки
    return job.then(
      () => setState({ status: 'idle' }),
      e => { setState({ status: 'error', message: String(e) }); throw e },
    )
  }, [])

  return { load, save, state, confirmed }
}
```

В `Deck.tsx` — явный `commit` вместо эффекта:

```ts
const sync = useDeckSync()
const pendingSave = useRef<Promise<void>>(Promise.resolve())

// загрузка: setItems(...) и setLoaded(true), но НЕ save
useEffect(() => { sync.load().then(applyDeckToState).then(() => setLoaded(true)) }, [])

function commit(next: PanelState) {
  setPanel(next)                                        // оптимистично
  pendingSave.current = sync.save(toDeck(next))
  pendingSave.current.catch(() => {})                   // ошибку покажет баннер state.status === 'error'
}

async function start(item: Item) {
  try { await pendingSave.current }                     // не запускаем неподтверждённую версию
  catch { setNotice('Изменения не сохранены — запуск отменён. Повторите сохранение.'); return }
  ...
  runButton(item.nativeId!, sync.confirmed.current!.revision)
}
```

Баннер ошибки с кнопками **«Повторить»** (вызывает `commit(panel)` ещё раз) и **«Отменить»** (возвращает `confirmed`):

```tsx
{sync.state.status === 'error' && (
  <div className="notice" role="alert">
    Не удалось сохранить: {sync.state.message}
    <button onClick={() => commit(panel)}>Повторить</button>
    <button onClick={() => applyDeckToState(sync.confirmed.current!)}>Отменить изменения</button>
  </div>
)}
```

*Страховка на стороне Rust:* запуск сверяет ревизию, на которую смотрит пользователь.

```rust
// src-tauri/src/main.rs
#[tauri::command]
async fn run_button(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    button_id: Uuid,
    expected_revision: u64,
) -> Result<RunOutput, String> {
    let deck = load_deck(&state.paths.deck_file())?;
    if deck.revision != expected_revision {
        return Err("Панель изменилась после последнего сохранения; повторите запуск".into());
    }
    ...
}
```

**Тесты (должны падать сейчас):**

- загрузка панели → ровно **0** вызовов `put_deck`;
- отложенный/отклонённый `put_deck` для A→B → `run_button` не вызывается; после «Повторить» → один успешный `put_deck` → разрешён запуск;
- «Отменить изменения» возвращает значения A;
- замените тест `'The first write follows the initial load'` на обратный.

**Документы:** до исправления вернуть в `harness/observations.md` строку R1 в статус «не реализовано».

---

### F-03 · 🔴 P0 · Резервная копия, fsync и самодельная блокировка в `deck-core` [В][К]

**Где:** `crates/deck-core/src/lib.rs:246–345`.

**(a) Битый файл затирает хорошую `.bak`** [В]. Сценарий:

1. Файл `deck.json` повреждён, `deck.json.bak` — хорошая копия (ревизия N).
2. `load_deck` корректно читает панель из `.bak` (без записи на диск).
3. Пользователь что-то правит → `save_deck`: `read_valid(path)` даёт `None`, проверка ревизии пропускается, дальше:

```rust
if path.exists() {                      // файл существует, но он БИТЫЙ
    fs::copy(path, &backup)?;           // ← битое содержимое становится «резервной копией»
}
replace_file(&tmp, path)
```

Результат пробного теста: `bak valid before corruption: true` → `save over corrupt -> Ok(2)` → **`bak valid after save over corrupt: false`**. Единственная хорошая копия потеряна; следующее повреждение необратимо.

**(b) Нет `fsync`** [К]. `fs::write(&tmp, …)` → `replace_file` (`MoveFileExW`) не гарантирует, что данные попали на диск: при потере питания возможна пустая/усечённая `deck.json` (а `.bak` к этому моменту уже перезаписана).

**(c) Самодельная блокировка с гонкой и неверным комментарием** [К]. `with_panel_lock` создаёт `deck.json.lock` через `create_new` и «крадёт» его после `LOCK_STALE = 5 с`:

- Комментарий *«The lock is released when the process dies»* неверен: после падения процесса файл остаётся, его просто крадут через 5 с; а `LOCK_WAIT = 4 с` меньше `LOCK_STALE`, поэтому первая попытка после падения всегда завершается ошибкой «сохраняется другим окном».
- Медленная запись (антивирус, сетевой диск) дольше 5 с → блокировку крадёт второй процесс, и оба пишут одновременно.
- Гонка кражи: два ожидающих одновременно видят «устарело»; первый удаляет и создаёт свою блокировку, второй (`stole` у него ещё `false`) удаляет **свежую** чужую блокировку.

Тот же крейт-сосед (`runner`) уже использует правильный примитив — `LockFileEx`. Начиная с Rust 1.89 он есть в стандартной библиотеке (`File::try_lock`), а toolchain проекта — 1.100.1.

**Как исправить** (проверено на копии репозитория: все тесты `deck-core` проходят, кроме одной строки в тесте, см. ниже):

```rust
use std::fs::TryLockError;

pub fn save_deck(path: &Path, deck: &Deck) -> Result<u64, String> {
    deck.validate()?;
    with_panel_lock(path, || {
        let current = read_valid(path);
        if let Some(current) = &current {
            if current.revision != deck.revision {
                return Err("Панель изменена в другом окне; обновите её перед сохранением".into());
            }
        }
        let mut saved = deck.clone();
        saved.revision = deck.revision + 1;
        let bytes = serde_json::to_vec_pretty(&saved).map_err(|e| e.to_string())?;
        let parent = path.parent().ok_or("Путь к панели не может быть пустым")?;
        fs::create_dir_all(parent).map_err(|e| format!("Не удалось создать папку панели: {e}"))?;

        let tmp = path.with_extension("json.tmp");
        let backup = path.with_extension("json.bak");
        {
            let mut f = fs::File::create(&tmp).map_err(|e| format!("Не удалось записать временный файл: {e}"))?;
            io::Write::write_all(&mut f, &bytes).map_err(|e| format!("Не удалось записать временный файл: {e}"))?;
            f.sync_all().map_err(|e| format!("Не удалось сбросить данные на диск: {e}"))?;   // (b)
        }
        if current.is_some() {
            // Резервной копией может стать только файл, прошедший validate().
            fs::copy(path, &backup).map_err(|e| format!("Не удалось создать резервную копию: {e}"))?;
        } else if path.exists() {
            // Битый файл сохраняем для диагностики, но НЕ поверх хорошей .bak.  (a)
            let _ = fs::rename(path, path.with_extension("json.corrupt"));
        }
        replace_file(&tmp, path).map_err(|e| format!("Не удалось атомарно сохранить панель: {e}"))?;
        Ok(saved.revision)
    })
}

/// Блокировка уровня ОС (LockFileEx на Windows): снимается ядром при смерти процесса,
/// эвристики «устаревшей блокировки» и кражи не нужны. Сам lock-файл не удаляется.   (c)
fn with_panel_lock<T>(target: &Path, f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    let lock_path = target.with_extension("json.lock");
    let file = fs::OpenOptions::new()
        .create(true).read(true).write(true).truncate(false)
        .open(&lock_path)
        .map_err(|e| format!("Не удалось открыть блокировку панели: {e}"))?;
    let started = Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => break,
            Err(TryLockError::WouldBlock) => {
                if started.elapsed() >= LOCK_WAIT {
                    return Err("Панель сохраняется другим окном; повторите позже".into());
                }
                thread::sleep(LOCK_POLL);
            }
            Err(TryLockError::Error(e)) => return Err(format!("Не удалось заблокировать панель: {e}")),
        }
    }
    f()      // блокировка снимается при drop(file)
}
```

Удалить константу `LOCK_STALE`. Для Windows дополнительно можно заменить `MOVEFILE_REPLACE_EXISTING` на `MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH`.

Существующий тест `round_trip_persists_and_creates_backup` содержит `assert!(!dir.path().join("deck.json.lock").exists())` — после смены схемы lock-файл остаётся (так и задумано), эту строку нужно убрать.

Новые тесты:

```rust
#[test]
fn saving_over_a_corrupt_file_keeps_the_good_backup() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("d.json");
    save_deck(&p, &Deck::default()).unwrap();
    save_deck(&p, &Deck { revision: 1, ..Deck::default() }).unwrap();
    fs::write(&p, b"{ broken").unwrap();
    let loaded = load_deck(&p).unwrap();                 // из .bak
    save_deck(&p, &loaded).unwrap();
    assert!(read_valid(&p.with_extension("json.bak")).is_some());
    assert!(p.with_extension("json.corrupt").exists());
}

#[test]
fn second_writer_gets_busy_while_the_first_holds_the_lock() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("d.json");
    let held = fs::OpenOptions::new().create(true).read(true).write(true).truncate(false)
        .open(p.with_extension("json.lock")).unwrap();
    held.lock().unwrap();
    // LOCK_WAIT в тестах лучше сделать параметром, чтобы тест не ждал 4 секунды
    assert!(save_deck(&p, &Deck::default()).is_err());
}
```

---

### F-04 · 🔴 P0 · Служба исполняет конфигурацию из пользовательского каталога [К][Д]

**Где:** `src-tauri/src/service_ops.rs:290–315` (ACL), `:332–430` (`install`), `src-tauri/src/windows_service.rs:197–260` (цикл службы), `src-tauri/src/main.rs:210–232` (`--install-service --root`).

**История.** В C#-версии (коммиты `ed14b56`, `2cbc3f0`, `e257c18`, `2ddf8f1`) определения кнопок *публиковались* в `ProgramData\ScriptDeck` только через elevated `ScriptDeck.Admin.exe`, а служба читала только их; были подписанные каталоги и закреплённый издатель. При миграции на Rust (`62317e8`/`1087f40`, затем `ab2220f` «Run cron exclusively in Windows service») эта модель заменена на «служба читает `<root>\config\deck.json` из портативного каталога». Решение об отказе от границы публикации нигде не зафиксировано, а `AGENTS.md` называет её «опциональной».

**Почему это важно.**

1. **Кто может менять расписание.** `config/deck.json` лежит там, где его может писать *любой процесс пользователя*. Служба запускает `command` из этого файла **под другой учётной записью** (`NT SERVICE\ScriptDeck`). Это «confused deputy»: пользовательский процесс (скрипт, расширение браузера, вредоносный документ), который умеет писать в папку рядом с `ScriptDeck.exe`, получает исполнение кода в контексте службы без UAC и без подтверждения.
2. **Токен службы.** Процессы, запущенные SCM, по умолчанию получают `SeImpersonatePrivilege` (даже под виртуальной учётной записью, см. HITB 2021 «The Rise of Potatoes» в Приложении C). Это классический путь повышения до `SYSTEM`. Дочерние процессы (`powershell.exe`) наследуют токен. Итог цепочки: «любой процесс пользователя с записью в папку приложения → SYSTEM».
3. **TOCTOU на скрипте.** Служба записывает `tmp\scriptdeck-<run>-<id>.ps1` в каталог, на который пользователь тоже имеет права, и затем запускает его. Между записью и запуском пользовательский процесс может подменить файл.
4. **Elevated-helper доверяет аргументу.** `--install-service --root <path>` берёт каталог из командной строки (`main.rs:210–232`) и выдаёт ему ACL через `icacls <root> /grant "NT SERVICE\ScriptDeck:(OI)(CI)RX" /T` и `…:M` на `data`/`tmp`/`log`. Нет проверки, что `root` — это каталог текущего исполняемого файла или вообще каталог ScriptDeck. Запуск `ScriptDeck.exe --install-service --root C:\Some\Dir` из любого процесса показывает UAC-диалог от «ScriptDeck», а после согласия выдаёт права на произвольный каталог (и `/T` проходит по всему дереву).
5. В Program Files копируется `source_exe` из пользовательского каталога без проверки подписи/хэша (`install`: `fs::copy(source_exe, layout.service_exe())`).

**Как исправить** (в порядке убывания эффективности):

**Вариант A (рекомендуется): вернуть модель «публикации».** Служба не читает ничего из пользовательского каталога, кроме явно опубликованного снимка расписаний:

```text
%ProgramData%\ScriptDeck\
    schedule.json     ← права: SYSTEM, Administrators — Full;  NT SERVICE\ScriptDeck — Read;  Users — нет записи
    run\              ← временные скрипты запусков; права: SYSTEM, Administrators — Full;  NT SERVICE\ScriptDeck — Modify;  Users — нет доступа
    log\ , history.db ← NT SERVICE\ScriptDeck — Modify; Users — Read
```

```rust
// service_ops.rs — настройка прав при install (выполняется elevated)
fn lock_down(tool: &impl Tool, dir: &Path) -> Result<(), String> {
    let d = dir.to_string_lossy().into_owned();
    let service = format!("{VIRTUAL_ACCOUNT}:(OI)(CI)RX");   // для run\ и log\ — M вместо RX
    run_tool(tool, "icacls.exe", &[
        d.as_str(), "/inheritance:r",
        "/grant:r", "SYSTEM:(OI)(CI)F",
        "/grant:r", "BUILTIN\\Administrators:(OI)(CI)F",
        "/grant:r", service.as_str(),
    ])
}
```

Публикация — явная операция UI («Опубликовать расписание в службу», UAC). В диалоге показать, *что именно* станет исполняться от имени службы (имя, интерпретатор, команда, cron):

```text
ScriptDeck.exe --publish-schedule --from "<root>\config\deck.json"     (elevated)
  1. прочитать и validate() файл;
  2. записать schedule.json атомарно в ProgramData (владелец — Administrators);
  3. служба замечает изменение mtime и перечитывает.
```

Службе тогда не нужен `icacls /T` по пользовательскому каталогу вообще — исчезает целый класс проблем (рекурсивные права на `data/webview`, откаты, переезд каталога).

**Вариант B (минимум, если модель менять не готовы):**

1. *Не доверять `--root`:* helper выводит корень из собственного пути и сверяет аргумент.

```rust
// windows_service.rs::elevated_action
pub fn elevated_action(should_install: bool, root_arg: &Path) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let expected = dunce::canonicalize(exe.parent().ok_or("нет родительского каталога")?)
        .map_err(|e| e.to_string())?;
    if !service_ops::same_path(&expected, root_arg) {
        return Err(format!(
            "Каталог данных {} не совпадает с каталогом приложения {}; операция отклонена",
            root_arg.display(), expected.display()
        ));
    }
    ...
}
```
   (сделать `same_path` публичным в `service_ops`).

2. *Убрать лишние привилегии из токена службы* и включить авто-перезапуск (после `sc create`):

```rust
run_tool(tool, "sc.exe", &["privs", SERVICE_NAME, "SeChangeNotifyPrivilege/SeCreateGlobalPrivilege"])?;
run_tool(tool, "sc.exe", &["failure", SERVICE_NAME, "reset=", "86400",
                           "actions=", "restart/60000/restart/60000/none/0"])?;
```
   Проверить на VM: `whoami /priv` внутри тестового задания должен показать только эти привилегии. Это эшелонированная защита, а не замена варианту A: она не помогает, если у пользователя есть запись в `deck.json`, но ограничивает последствия.

3. *Скрипты запусков службы* писать в каталог, недоступный пользователю на запись (`%ProgramData%\ScriptDeck\run`), а не в `<root>\tmp`.

4. *Права на `config\deck.json`* для `NT SERVICE\ScriptDeck` — только чтение; `tmp` пользователя службе не выдавать.

5. Копию исполняемого файла в Program Files проверять по SHA-256 (хэш лежит в `SHA256SUMS.txt` из CI-артефакта) либо требовать подписанный бинарник.

**Что решить владельцу и записать в `plan/`:** допустимо ли, что пользователь без прав администратора может менять то, что исполняется службой. Если да (однопользовательская рабочая станция), то это нужно прямо написать в `README` и `SECURITY.md`, а не оставлять в «Задания выполняются от низкопривилегированной учётной записи службы» (`Deck.tsx`, настройки).

**Приёмка (только на изолированной VM):** обычный пользователь без UAC не может изменить набор команд, исполняемых службой; `whoami /priv` в задании службы не содержит `SeImpersonatePrivilege`; `ScriptDeck.exe --install-service --root C:\Windows` отклоняется до выдачи ACL.

---

### F-05 · 🟠 P1 · Рабочая папка в формате `\\?\` ломает `cmd.exe` [К][Д][?]

**Где:** `crates/runner/src/lib.rs:160–163` (`root.canonicalize()`), `:314` (`resolved.canonicalize()` в `resolve_workdir`), `:236` (`.current_dir(&workdir)`), `src-tauri/src/windows_service.rs:210–212`, `service_ops.rs::install` (`root.canonicalize()`).

В Windows `Path::canonicalize()` возвращает **verbatim-путь** `\\?\C:\…`. Историю этой проблемы проект уже наступил один раз: коммиты `6be5e22` и `2010415` («cmd.exe не принимает `\\?\`-пути») исправили только аргумент с путём к скрипту. Но тот же verbatim-путь передаётся как **текущий каталог процесса** (`current_dir(&workdir)`). Для `cmd.exe` это даёт «CMD.EXE was started with the above path as the current directory. UNC paths are not supported. Defaulting to Windows directory» (подтверждено публичными баг-репортами, Приложение C): скрипт кнопки с `Shell::Cmd` выполняется в `C:\Windows`, а не в заданной папке. Для PowerShell `Get-Location` покажет `Microsoft.PowerShell.Core\FileSystem::\\?\C:\…`, что ломает относительные пути в некоторых утилитах. Существующие тесты проходят, потому что `echo spaced-ok` от cwd не зависит.

**Как исправить:**

```toml
# crates/runner/Cargo.toml и src-tauri/Cargo.toml
dunce = "1"
```

```rust
// runner/src/lib.rs
let root = dunce::canonicalize(root)
    .map_err(|e| RunError::Prepare(format!("Не удалось разрешить папку приложения: {e}")))?;
...
let resolved = dunce::canonicalize(&resolved).map_err(|e| { ... })?;
```

`dunce::canonicalize` возвращает обычный путь, если он безопасен (диск + путь короче `MAX_PATH` и без зарезервированных имён), иначе оставляет verbatim. Это же позволяет удалить ручное «срезание» префикса `script_arg` (`lib.rs:173–182`).

```rust
// service_ops.rs и windows_service.rs
let root = dunce::canonicalize(root).map_err(...)?;          // в binPath и в root.txt попадёт обычный путь
```

Тест (Windows, `crates/runner/tests/windows_runner.rs`):

```rust
#[test]
fn cmd_runs_in_the_configured_working_directory() {
    let (root, mut button) = fixture("echo CWD=%CD%", 10);
    button.shell = Shell::Cmd;
    let expected = dunce::canonicalize(root.path()).unwrap();
    let result = RunManager::default().run(root.path(), &button).unwrap();
    assert_eq!(result.exit_code, Some(0));
    assert!(!result.stdout.contains("UNC"), "stdout: {}", result.stdout);
    assert!(
        result.stdout.to_lowercase().contains(&format!("cwd={}", expected.display()).to_lowercase()),
        "stdout: {}", result.stdout
    );
}
```

---

### F-06 · 🟠 P1 · Синхронные Tauri-команды работают на главном потоке [К][Д]

**Где:** `src-tauri/src/main.rs:17–59, 127–162` — `get_deck`, `put_deck`, `get_runs`, `preview_cron`, `cancel_button`, `service_status`, `install_service`, `uninstall_service` объявлены как обычные `fn`.

В Tauri 2 команда без `async` выполняется **на главном потоке** (потоке, который рисует окно и обрабатывает ввод), если не указать `#[tauri::command(async)]` (см. Приложение C). Последствия:

- `put_deck` держит блокировку панели и может ждать другой процесс до `LOCK_WAIT = 4 с` (`thread::sleep` в цикле) — окно *не отвечает* всё это время;
- `get_runs` открывает SQLite (WAL, `busy_timeout = 5000`), читает и расшифровывает до 200 записей раз в 5 с;
- `service_status` каждые 2 с дёргает SCM (`OpenSCManagerW`, `QueryServiceStatus`) — при тормозящем SCM UI подвисает;
- `install_service`/`uninstall_service` вызывают `ShellExecuteW` с «runas».

**Как исправить:** пометить блокирующие команды `async`-режимом пула потоков (тело и сигнатуры не меняются):

```rust
#[tauri::command(async)]
fn get_deck(state: tauri::State<'_, AppState>) -> Result<Deck, String> { /* как было */ }

#[tauri::command(async)]
fn put_deck(...) -> Result<u64, String> { /* как было */ }

#[tauri::command(async)]
fn get_runs(...) { ... }

#[tauri::command(async)]
fn service_status() -> windows_service::Status { windows_service::status() }
```

Охранный тест, чтобы новая синхронная команда не вернулась на главный поток (идея из публичных PR, см. Приложение C):

```rust
// src-tauri/tests/no_main_thread_commands.rs
#[test]
fn every_command_is_async_or_explicitly_async_mode() {
    let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/main.rs")).unwrap();
    for (i, line) in src.lines().enumerate() {
        if line.trim() == "#[tauri::command]" {
            let next = src.lines().nth(i + 1).unwrap_or("");
            assert!(next.trim_start().starts_with("async fn"),
                "строка {}: команда без async исполняется на главном потоке: {next}", i + 2);
        }
    }
}
```

---

### F-07 · 🟠 P1 · Баги и расхождения в cron [В]

**Где:** `crates/scheduler/src/lib.rs:24–85` (`CronExpression`, `normalize_weekdays`), `frontend/src/cron.ts` (дублирующий валидатор).

Проверено запуском через `CronExpression::parse` и дифференциальным сравнением с `checkCron` из `cron.ts` (Приложение A).

**(a) Диапазоны дней недели, заканчивающиеся на 7, отклоняются.** Классический cron допускает `7` как воскресенье. Нормализация мапит `7 → 1` и получает перевёрнутый диапазон:

| Выражение | UI (`cron.ts`) | Rust | Что произошло |
|---|---|---|---|
| `0 0 * * 5-7` (пт–вс) | ✓ «корректно» | ✗ `Invalid range for Days of Week: 6-1` | Диалог даёт «Сохранить», `put_deck` отклоняет с невнятной ошибкой |
| `0 0 * * 6-7` | ✓ | ✗ `7-1` | то же |

**(b) Семантика «день месяца» и «день недели».** В Vixie cron, если *оба* поля ограничены, задание срабатывает при совпадении **любого** из них (ИЛИ). Крейт `cron` применяет И. `0 0 13 * 5` в пользовательском ожидании — «13-го числа и по пятницам», фактически — только «пятница 13-е» (проверено: 13.02, 13.03, 13.11…).

**(c) Невыполнимые выражения считаются корректными.** `0 0 30 2 *` и `0 0 31 2 *` разбираются без ошибки, `upcoming()` возвращает пустой список. UI показывает «✓ Выражение корректно», а кнопка никогда не сработает.

**(d) Внутренний формат утекает пользователю.** Сообщение ошибки содержит *расширенную* строку и преобразованные числа:
`Недопустимое выражение cron: 0 0 0 * * 7-1 *` + строка с `^` — пользователь вводил `0 0 * * 6-7`.

**(e) Два валидатора расходятся в обе стороны.**

| Выражение | TS | Rust |
|---|---|---|
| `0 0 * * mon-fri`, `0 0 1 jan-mar *`, `0 0 ? * *` | ✗ | ✓ |
| `-1 * * * *` | ✗ | ✓ (крейт принимает, срабатывает каждую минуту) |
| `0 0 * * 5-7`, `6-7` | ✓ | ✗ |

README обещает «имена месяцев/дней», но UI имена в диапазонах отвергает.

**(f) Прочее:** `Scheduler::poll` на каждом тике (раз в секунду) заново парсит все выражения (`CronExpression::parse` в цикле); допуск `<= 2` секунды — константа без имени.

**Как исправить.** Вся логика (разбор, нормализация, ИЛИ-семантика) — в одном месте, в Rust. Проверено на копии репозитория: существующие 10 тестов `deck-scheduler` проходят.

```rust
// crates/scheduler/src/lib.rs
/// Five-field user cron (Vixie semantics). Seconds are pinned to zero.
#[derive(Clone, Debug)]
pub struct CronExpression {
    source: String,
    /// Одно расписание, либо два, если ограничены И день месяца, И день недели:
    /// классический cron срабатывает при совпадении ЛЮБОГО из них.
    schedules: Vec<Schedule>,
}

fn is_wild(field: &str) -> bool { field == "*" || field == "?" }

impl CronExpression {
    pub fn parse(source: &str) -> Result<Self, CronError> {
        let fields: Vec<&str> = source.split_whitespace().collect();
        if fields.len() != 5 { return Err(CronError::FieldCount); }
        let dow = normalize_weekdays(fields[4])?;
        let build = |dom: &str, dow: &str| -> Result<Schedule, CronError> {
            let expanded = format!("0 {} {} {} {} {} *", fields[0], fields[1], dom, fields[3], dow);
            Schedule::from_str(&expanded).map_err(|e| CronError::Invalid(e.to_string()))
        };
        let schedules = if !is_wild(fields[2]) && !is_wild(fields[4]) {
            vec![build(fields[2], "*")?, build("*", &dow)?]
        } else {
            vec![build(fields[2], &dow)?]
        };
        let expr = Self { source: source.to_owned(), schedules };
        // (c) невыполнимое выражение — ошибка, а не «корректно»
        if expr.next_after(Local::now()).is_none() { return Err(CronError::NeverFires); }
        Ok(expr)
    }

    pub fn next_after(&self, after: DateTime<Local>) -> Option<DateTime<Local>> {
        self.schedules.iter().filter_map(|s| s.after(&after).next()).min()
    }

    pub fn upcoming(&self, after: DateTime<Local>, count: usize) -> Vec<DateTime<Local>> {
        let mut all: Vec<_> = self.schedules.iter()
            .flat_map(|s| s.after(&after).take(count).collect::<Vec<_>>())
            .collect();
        all.sort();
        all.dedup();
        all.truncate(count);
        all
    }
}

const DAY_NAMES: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];

fn weekday_value(token: &str) -> Result<u32, CronError> {
    if let Ok(n) = token.parse::<u32>() {
        return if n <= 7 { Ok(n) } else { Err(CronError::Invalid(format!("день недели {n} вне диапазона 0-7"))) };
    }
    DAY_NAMES.iter().position(|d| d.eq_ignore_ascii_case(token)).map(|p| p as u32)
        .ok_or_else(|| CronError::Invalid(format!("неизвестный день недели «{token}»")))
}

/// Unix-дни (вс = 0 или 7, сб = 6) → нумерация крейта `cron` (вс = 1 … сб = 7).
/// Каждый элемент разворачивается в явные дни, поэтому диапазоны `5-7`, `6-7`,
/// имена `mon-fri` и шаги `1-5/2` сохраняют смысл.
fn normalize_weekdays(field: &str) -> Result<String, CronError> {
    if is_wild(field) { return Ok("*".into()); }
    let mut days = std::collections::BTreeSet::new();
    for item in field.split(',') {
        let (base, step) = match item.split_once('/') {
            Some((b, s)) => (b, s.parse::<usize>()
                .map_err(|_| CronError::Invalid(format!("шаг «{s}»")))?),
            None => (item, 1),
        };
        if step == 0 { return Err(CronError::Invalid("шаг не может быть нулевым".into())); }
        let (lo, hi) = if is_wild(base) {
            (0, 6)
        } else if let Some((a, b)) = base.split_once('-') {
            (weekday_value(a)?, weekday_value(b)?)
        } else {
            let v = weekday_value(base)?;
            (v, if item.contains('/') { 6 } else { v })
        };
        if lo > hi { return Err(CronError::Invalid(format!("начало диапазона больше конца: «{base}»"))); }
        for d in (lo..=hi).step_by(step) { days.insert(d % 7 + 1); }
    }
    Ok(days.into_iter().map(|d| d.to_string()).collect::<Vec<_>>().join(","))
}
```

(`CronError::NeverFires` добавить в enum.) Результаты прогона на копии: `5-7` → пт, сб, вс; `6-7` → сб, вс; `mon-fri` → пн–пт; `0 0 13 * 5` → «13-е ИЛИ любая пятница».

*Ошибки без утечки внутреннего формата:* в `CronError::Invalid` не включайте текст из `cron::error`, содержащий расширенную строку; либо разбирайте каждое поле отдельно (подставляя `*` в остальные) и называйте поле в сообщении («минута: …», «день недели: …»).

*Один валидатор вместо двух.* В UI уже есть команда `preview_cron`. Пусть `CronField` валидирует через неё (с debounce) и показывает ближайший запуск — это и проверка, и полезная обратная связь:

```tsx
// CronField.tsx
const [check, setCheck] = useState<CronCheck>({ ok: true, message: '' })
useEffect(() => {
  let live = true
  const t = window.setTimeout(() => {
    previewCron(text, 1).then(
      ([next]) => live && setCheck({ ok: true, message: `Ближайший запуск: ${new Date(next).toLocaleString('ru-RU')}` }),
      e => live && setCheck({ ok: false, message: String(e) }),
    )
  }, 200)
  return () => { live = false; window.clearTimeout(t) }
}, [text])
```

Файл `cron.ts` и `cron.test.ts` удалить (в demo-режиме можно оставить простую проверку «5 полей»). Если локальная проверка нужна, пусть она будет **необязательным ускорителем** (число полей), а не вторым источником истины.

*Контрактный тест в Rust* (табличный, закрепляет поведение для любого клиента):

```rust
#[test]
fn contract_table() {
    for (expr, ok) in [
        ("0 20 * * *", true), ("0 0 * * 5-7", true), ("0 0 * * 6-7", true),
        ("0 0 * * mon-fri", true), ("0 0 1 jan-mar *", true),
        ("0 0 30 2 *", false), ("0 0 * * 8", false), ("0 0 * * 5-1", false),
        ("-1 * * * *", false), ("@daily", false),
    ] {
        assert_eq!(CronExpression::parse(expr).is_ok(), ok, "{expr}");
    }
}

#[test]
fn dom_and_dow_use_or_semantics() {
    let c = CronExpression::parse("0 0 13 * 5").unwrap();
    let start = Local.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap();
    let days: Vec<u32> = c.upcoming(start, 6).iter().map(|d| d.day()).collect();
    assert!(days.contains(&13) && days.contains(&2));   // 13 января (вт) и пятницы 2, 9, 16…
}
```

*Допуск срабатывания:* вынести `2` в именованную константу и расширить (например, до 15 с) — дублирование уже защищено `last_dispatched` по слоту, а политика «пропущенное при сне/перезапуске не догоняем» сохраняется (граница — сама константа). Кэшировать разобранные выражения в `Scheduler` по `(id, source)`, а не парсить каждую секунду.

---

### F-08 · 🟠 P1 · Job Object назначается после старта процесса [К]

**Где:** `crates/runner/src/lib.rs:243–252` (`spawn` → `JobObject::assign(pid)`), `:393–430` (`assign` через `OpenProcess`), `:507–530` (`terminate_tree`).

1. **Гонка:** `Command::spawn()` стартует процесс, и только затем `AssignProcessToJobObject`. За это время `powershell.exe` может успеть создать дочерний процесс; он наследует членство в задании только если родитель уже в нём. Окно короткое, но оно есть, и именно из таких «редких» дочерних процессов состоят проблемы вида «осталась зависшая утилита после тайм-аута».
2. **PID-доступ:** `OpenProcess(pid, …)` вместо уже имеющегося дескриптора `Child` (риск повторного использования PID и лишний этап, который может отказать).
3. **`terminate_tree` всегда запускает `taskkill.exe`**, даже когда задание уже завершило дерево: лишний процесс на каждый тайм-аут/отмену, плюс синхронное `status()` внутри цикла опроса (до отмены ждём завершения `taskkill`).

**Как исправить:** запускать приостановленным, назначать в задание по дескриптору, возобновлять; `taskkill` оставить только как запасной путь, когда задания нет.

```rust
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;

const CREATE_SUSPENDED: u32 = 0x0000_0004;

command.creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED);
let mut child = command.spawn().map_err(|e| RunError::Spawn(e.to_string()))?;
let job = JobObject::assign_handle(child.as_raw_handle() as _);   // процесс ещё не выполнил ни одной инструкции
resume_process(child.as_raw_handle() as _);                       // обязательно, даже если job == None
```

```rust
#[link(name = "ntdll")]
extern "system" {
    fn NtResumeProcess(process: windows_sys::Win32::Foundation::HANDLE) -> i32;
}
fn resume_process(handle: windows_sys::Win32::Foundation::HANDLE) {
    unsafe { NtResumeProcess(handle); }
}
```

```rust
impl JobObject {
    fn assign_handle(process: HANDLE) -> Option<JobObject> {
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() { return None; }
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            if SetInformationJobObject(job, JobObjectExtendedLimitInformation,
                &info as *const _ as *const _, size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32) == 0
                || AssignProcessToJobObject(job, process) == 0 {
                CloseHandle(job);
                return None;
            }
            Some(JobObject(job))
        }
    }
}

fn terminate_tree(child: &mut Child, pid: u32, job: &Option<JobObject>) {
    match job {
        Some(job) => job.terminate(),                 // дерево целиком; taskkill не нужен
        None => { /* прежний запасной путь: taskkill /T /F, затем child.kill() */ }
    }
}
```

(Альтернатива без `unsafe` на стороне проекта — крейт `process-wrap` с обёрткой `JobObject`, делающий то же самое. Подключайте после проверки версии API.)

Тест: «внук запускается мгновенно» — PowerShell-команда `Start-Process cmd -ArgumentList '/c ping -n 8 127.0.0.1 >nul & echo leaked > leaked.txt'` с `timeout = 1` и последующей проверкой, что `leaked.txt` не появился и процессов `ping.exe` не осталось.

**Побочный вывод (поведение, а не баг):** `drop(job)` в конце `run_windows` завершает **всех** потомков и после *нормального* выхода родителя. Это закреплено тестом `descendant_holding_the_pipe_cannot_outlive_the_run`, но скрипт, намеренно запускающий долгоживущий фоновый процесс (`Start-Process …`), будет убит. Это нужно описать в README: «Скрипт и все его потомки завершаются вместе с запуском».

---

### F-09 · 🟠 P1 · Неудачные запуски не попадают в журнал [К]

**Где:** `src-tauri/src/main.rs:82–103` (`run_button`: ветка `Err` только пишет в `app.log` и возвращает ошибку), `src-tauri/src/windows_service.rs:289–300` (`Err(error) => write_service_log(...)`).

В `history` пишется только `Ok(result)`. Если запуск не состоялся (кнопка занята другим процессом, рабочая папка исчезла, не удалось создать скрипт, ошибка `spawn`), то:

- из UI — пользователь видит ошибку в «Последнем запуске», но **в Журнале записи нет**;
- из службы — запись есть только в `log/service.log` (который в UI не отображается). Запланированная задача, которая *каждую ночь* не стартует из-за неверной папки, не оставляет никакого следа в Журнале.

**Как исправить:** единая функция «итог запуска → `RunSummary`» для успешных и неуспешных исходов.

```rust
// src-tauri/src/lib.rs
pub fn failed_summary(
    button: &deck_core::ScriptButton,
    source: &str,
    started_at: chrono::DateTime<chrono::Utc>,
    error: &deck_runner::RunError,
) -> deck_history::RunSummary {
    deck_history::RunSummary {
        id: uuid::Uuid::new_v4(),
        button_id: button.id,
        button_name: button.name.clone(),
        shell: shell_label(button.shell).into(),
        source: source.into(),
        started_at,
        duration_ms: 0,
        exit_code: None,
        cancelled: false,
        timed_out: false,
        error: Some(error.to_string()),     // без текста команды и вывода
    }
}
```

```rust
// main.rs::run_button — вместо раннего return
Ok(Err(error)) => {
    log_app(&state.paths, &format!("run failed: {}: {error}", button_meta.name));
    if let Ok(h) = &state.history {
        let _ = h.record(&failed_summary(&button_meta, "Вручную", chrono::Utc::now(), &error_value));
    }
    return Err(error.to_string());
}
```
(для этого `manager.run(...)` должен возвращать `RunError` до `to_string()`.) То же — в `windows_service.rs` для источника `"Расписание"`. Для `AlreadyRunning` у службы уместен отдельный статус «Пропущено: кнопка занята», чтобы пропуски были видны.

Тест: сфабриковать кнопку с несуществующей `working_dir`, запустить, проверить, что `history.list()` содержит запись с `error`.

---

### F-10 · 🟡 P2 · Лимит вывода хранит начало и теряет хвост; код выхода PowerShell [К][?]

**Где:** `crates/runner/src/lib.rs:565–585` (`Reader`), `:340–360` (`write_script`).

1. **Теряется конец вывода.** Буфер заполняется первыми 120 КиБ, остальное читается и выбрасывается. Для диагностики важнее *последние* строки (итог, ошибка), а не начало: ошибка в конце длинной сборки (`npm run build`, `robocopy`) будет отрезана, хотя UI покажет «вывод усечён».
2. **Код выхода PowerShell `-File`.** Скрипт обёрнут в `$ErrorActionPreference = 'Stop'` и запускается через `-File`. По документации Windows PowerShell, при нормальном завершении скрипта без `exit` код процесса — 0, даже если последней была нативная команда с ненулевым кодом (`cmd /c exit 3`, `robocopy`, `git push`). Результат — «Успешно» при фактической ошибке. Это нужно проверить на Windows ([?]): добавьте тест `cmd /c exit 3` и посмотрите `exit_code`.

**Как исправить:**

```rust
/// Хранит начало и конец вывода; середина отбрасывается с пометкой.
struct Capture { head: Vec<u8>, tail: std::collections::VecDeque<u8>, skipped: u64 }

impl Capture {
    const HEAD: usize = 16 * 1024;
    const TAIL: usize = 104 * 1024;      // вместе ≈ прежние 120 КиБ

    fn push(&mut self, chunk: &[u8]) {
        let mut rest = chunk;
        if self.head.len() < Self::HEAD {
            let n = (Self::HEAD - self.head.len()).min(rest.len());
            self.head.extend_from_slice(&rest[..n]);
            rest = &rest[n..];
        }
        self.tail.extend(rest);
        while self.tail.len() > Self::TAIL {
            self.tail.pop_front();
            self.skipped += 1;
        }
    }

    fn into_text(self) -> (String, bool) {
        let mut bytes = self.head;
        if self.skipped > 0 {
            bytes.extend_from_slice(format!("\n… пропущено {} байт …\n", self.skipped).as_bytes());
        }
        bytes.extend(self.tail);
        (String::from_utf8_lossy(&bytes).into_owned(), self.skipped > 0)
    }
}
```

Код выхода — сначала тест, потом явное решение. Если ожидание «ненулевой код последней нативной команды = ошибка запуска», добавьте эпилог в генерируемый скрипт:

```rust
Shell::Powershell => {
    file.write_all(&[0xEF, 0xBB, 0xBF])?;
    file.write_all(b"$global:LASTEXITCODE = $null\r\n$ErrorActionPreference = 'Stop'\r\n...")?;
    file.write_all(button.command.as_bytes())?;
    file.write_all(b"\r\nif ($LASTEXITCODE -is [int] -and $LASTEXITCODE -ne 0) { exit $LASTEXITCODE }\r\n")?;
}
```
Компромисс: если пользователь обрабатывает ненулевой код сам, эпилог всё равно вернёт его. Решение — за владельцем, но оно должно быть явным и описанным в README.

Для `cmd` код — код последней команды; `exit /b N` работает.

---

### F-11 · 🟡 P2 · Редактор кнопки меняет данные, которые пользователь не трогал [К]

**Где:** `frontend/src/CronField.tsx:17`, `Deck.tsx::add` (`cron: CRON_TEMPLATE`).

```tsx
useEffect(() => { if (!initial.trim()) onChange(CRON_TEMPLATE) }, [])
```

Для любой существующей кнопки без расписания (`cron: null`) простое открытие диалога подставляет в черновик `0 20 * * *`; если у кнопки было `enabled: true` (значение по умолчанию в старых данных и примерах), то после «Сохранить» она **получает ежедневное расписание на 20:00 и включена**. При установленной службе скрипт, которого пользователь никогда не планировал, начнёт запускаться сам.

**Как исправить:** шаблон — подсказка, а не значение; включение планировщика требует непустого выражения.

```tsx
// CronField.tsx — убрать эффект монтирования и принудительный шаблон
const [text, setText] = useState(initial)
...
<input placeholder={CRON_TEMPLATE} value={text} ... />
<label className="ask">
  <input type="checkbox" checked={enabled} disabled={!text.trim()}
         onChange={e => onToggle(e.target.checked)} />
  Включено в планировщик
</label>
```

```ts
// Deck.tsx
function add() { setDraft({ ...blankItem, cron: '', active: false }) }

onToggle={enabled => setDraft(d => d && ({
  ...d, active: enabled,
  cron: enabled && !d.cron.trim() ? CRON_TEMPLATE : d.cron,     // шаблон ставится только по явному действию
}))}
```

Тест: открыть и закрыть диалог существующей кнопки без расписания → `cron` и `enabled` в `put_deck` не изменились.

Тот же принцип для бэкенда: `Deck::validate` может отклонять `enabled == true && cron.is_none()` либо трактовать такую пару как «не запланирована» (уже так делает диспетчер); в UI подпись `cronSummary` для этого случая должна быть «без расписания».

---

### F-12 · 🟡 P2 · «Восстановить примеры» уничтожает кнопки пользователя [К]

**Где:** `frontend/src/Deck.tsx:685–695`. README говорит «Примеры **добавляются** с выключенным расписанием», а код заменяет весь список:

```ts
if (confirm('Восстановить примеры и удалить изменения?')) {
  setItems(initial.map(item => ({ ...item, nativeId: crypto.randomUUID(), active: false })))
```

Кнопка находится в разделе настроек рядом с безобидными опциями, после неё (с учётом F-01/F-02) старый набор мог бы быть сохранён только единственной `.bak`, которая затем перезаписывается при следующем сохранении.

**Как исправить:** добавлять недостающие примеры, а не заменять набор.

```ts
function restoreExamples() {
  const have = new Set(items.map(i => i.name))
  const missing = initial
    .filter(example => !have.has(example.name))
    .map(example => ({ ...example, id: Date.now() + Math.random(), nativeId: crypto.randomUUID(), active: false }))
  if (!missing.length) { setNotice('Все примеры уже на панели.'); return }
  commit({ ...panel, items: [...items, ...missing].slice(0, 64) })
}
```
Вместо `window.confirm` для разрушительных действий — диалог с описанием последствий (`ask` из `@tauri-apps/plugin-dialog`).

---

### F-13 · 🟡 P2 · Цикл службы [К]

**Где:** `src-tauri/src/windows_service.rs:197–390`.

1. **Перечитывание панели раз в секунду** (`load_deck` + `validate` + разбор всех cron). Нужен кэш по `mtime`/размеру (или ревизии).
2. **Флаг отмены диспетчера не подключён.** `dispatcher.dispatch(&due, |id, _cancel| …)` игнорирует `_cancel`. При STOP вызывается `dispatcher.stop()` (взводит флаги) и отдельно `manager.cancel(id)` для активных. Если STOP придёт в окне между `thread::spawn` и регистрацией запуска в `RunManager::active`, `cancel` вернёт `false`, и запуск продолжится до выхода процесса. Нужен единый флаг.
3. **Нет failure actions** — если служба упадёт, расписание молча остановится до следующей перезагрузки.
4. **Ранний сбой не отражается в SCM.** `service_main` пишет ошибку в лог и выходит, не успев зарегистрировать обработчик/статус; SCM сообщит об «error 1053/1067» без причины. Причина лежит только в `log/service.log`.
5. **`write_service_log`** на каждый вызов заново разбирает `args_os()`.

**Как исправить:**

```rust
// (1) кэш панели
let mut cache: Option<(std::time::SystemTime, u64, Deck)> = None;
...
let meta = fs::metadata(&deck_path).ok();
let stamp = meta.as_ref().and_then(|m| m.modified().ok()).zip(meta.as_ref().map(|m| m.len()));
let reload = match (&cache, stamp) { (Some((t, l, _)), Some((nt, nl))) => *t != nt || *l != nl, _ => true };
if reload { cache = load_deck(&deck_path).ok().map(|d| (stamp.unwrap().0, stamp.unwrap().1, d)); }
```

```rust
// (2) единый флаг отмены: RunManager принимает внешний флаг
impl RunManager {
    pub fn run_with_cancel(&self, root: &Path, button: &ScriptButton, cancel: Arc<AtomicBool>)
        -> Result<RunOutput, RunError> { /* вместо создания собственного AtomicBool */ }
}
...
dispatcher.dispatch(&due, |id, cancel| {
    ...
    thread::spawn(move || { manager.run_with_cancel(&root, button, cancel) ... })
})
```
(и удалить `manager.cancel(id)` из STOP-ветки).

```rust
// (3) service_ops::install, после sc create
run_tool(tool, "sc.exe", &["failure", SERVICE_NAME, "reset=", "86400",
                           "actions=", "restart/60000/restart/60000/none/0"])?;
```

```rust
// (4) сначала регистрируем обработчик, затем сообщаем StartPending, затем грузим конфигурацию
let status_handle = service_control_handler::register(SERVICE_NAME, handler)?;
report(&status_handle, ScmState::StartPending, 1, Duration::from_secs(10), ServiceExitCode::Win32(0));
let root = match prepare() {
    Ok(r) => r,
    Err(e) => {
        write_service_log(&format!("Service startup failed: {e}"));
        report(&status_handle, ScmState::Stopped, 0, Duration::ZERO, ServiceExitCode::ServiceSpecific(1));
        return Err(e);
    }
};
report(&status_handle, ScmState::Running, 0, Duration::ZERO, ServiceExitCode::Win32(0));
```

Плюс допуск срабатывания (см. F-07): именованная константа вместо литерала `2`.

---

### F-14 · 🟡 P2 · История: «шифрование» и устойчивость [К]

**Где:** `crates/history/src/lib.rs:1–15, 119–166, 234–280`.

1. **Ключ рядом с данными.** AES-256-GCM-ключ хранится в `data/history.key` рядом с `history.db`. Всё, кто может прочитать БД, могут прочитать и ключ, так что с точки зрения конфиденциальности шифрование ничего не даёт. Реальная защита — ACL каталога. Заголовок модуля («files never contain command names… in clear text») создаёт у читателя неверное ощущение защиты. Ключ нельзя защитить DPAPI, потому что БД пишут два разных субъекта (пользователь и `NT SERVICE\ScriptDeck`).
2. **Тихий пропуск.** Нечитаемые записи (другой ключ, повреждение) молча пропускаются (`continue`), а `LIMIT ?1` применяется *до* расшифровки — при потере ключа Журнал просто пуст без объяснения.
3. **Гонка создания ключа.** `create_new` + `write_all`: другой процесс, открывший файл между созданием и записью, прочитает 0 байт и вернёт «повреждён: неверная длина» (история отключается на всю сессию).

**Как исправить:**

- Честно сформулировать модель: *«История хранит только метаданные (без команд и вывода). Защита — права на каталог данных»*, и либо убрать слой AES (меньше кода, меньше причин отказа), либо оставить как обфускацию, не называя это защитой.
- Если слой остаётся — создавать ключ атомарно:

```rust
let tmp = path.with_extension("key.tmp");
fs::write(&tmp, key)?;                       // полный файл
match fs::hard_link(&tmp, path) {            // атомарное «создать, если нет»
    Ok(()) => { let _ = fs::remove_file(&tmp); Ok(key) }
    Err(e) if e.kind() == ErrorKind::AlreadyExists => { let _ = fs::remove_file(&tmp); read_existing(path) }
    Err(e) => Err(e.into()),
}
```
- В `list()` возвращать `(Vec<RunSummary>, skipped: usize)` и показывать в UI «N записей не удалось прочитать».
- Для некорректного ключа — предлагать «сбросить историю» вместо отключения на сессию.

---

### F-15 · 🟡 P2 · Нет single-instance [К]

Вся логика ревизий/конфликтов (F-01, F-03) нужна в том числе потому, что можно запустить два окна над одной панелью. Для настольного приложения с единственным `deck.json` разумнее запретить второй экземпляр.

```toml
# src-tauri/Cargo.toml
tauri-plugin-single-instance = "2"
```

```rust
tauri::Builder::default()
    .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
        if let Some(w) = app.get_webview_window("main") {
            let _ = w.unminimize();
            let _ = w.set_focus();
        }
    }))        // регистрировать первым
    ...
```
Служба и UI остаются независимыми процессами, и защита ревизией для них сохраняется.

---

### F-16 · 🔵 P3 · Frontend [К]

- `Deck.tsx` — 795 строк: IPC, demo-режим, форма, polling, журнал, рендер. Разнести: `useDeckSync` (F-02), `useRuns`, `useServiceStatus`, `ButtonDialog`, `Pad`, `JournalPage`, `SchedulePage`, `SettingsPage`; demo-адаптер вынести за интерфейс `Backend`, который в production подменяется на `invoke`-реализацию.
- Демо-режим и `localStorage` попадают в production-сборку (`nativeApp` — проверка во время выполнения). Использовать `import.meta.env.MODE`/отдельную точку входа для демо.
- **Неиспользуемые зависимости:** `react-icons`, `clsx`, `tailwind-merge`, `vite-plugin-singlefile` (поиск по `src/`, `index.html`, `vite.config.ts` — ни одного использования). `npm uninstall react-icons clsx tailwind-merge vite-plugin-singlefile`.
- Поле `color` кнопки не используется: цвет берётся как `colors[item.icon]` (`Deck.tsx:510`, и в журнале), поэтому сохранённый `color` бессмыслен. Либо использовать, либо удалить из модели (потребует миграции схемы).
- `index.html`: `<title>ScriptDeck — Интерактивный макет</title>` — в production-окне заголовок задаёт Rust, но тег остаётся от макета.
- Drag-and-drop без клавиатурной альтернативы (`draggable` на `div`): добавить «Переместить влево/вправо» в меню кнопки.
- Контракт IPC типизируется вручную (`ipc.ts`) и уже разошёлся с Rust (F-01). Генерировать типы из Rust: `ts-rs` или `specta`/`tauri-specta`.

```toml
# crates/deck-core/Cargo.toml
ts-rs = { version = "10", optional = true }
```
```rust
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export, export_to = "../../frontend/src/generated/"))]
pub struct Deck { ... }
```
и CI-шаг «`git diff --exit-code frontend/src/generated`».

---

### F-17 · 🔵 P3 · CI и toolchain [К]

- **Обвязка аннотаций.** Задание `format` (≈ 60 строк PowerShell) нужно заменить на:

```yaml
format:
  runs-on: ubuntu-latest            # rustfmt не требует Windows
  steps:
    - uses: actions/checkout@<полный SHA>   # v4
    - run: rustup show               # подхватывает rust-toolchain.toml (1.100.1)
    - run: cargo fmt --all -- --check
```
  Аналогично упрощаются шаги с «хвостом лога в аннотацию» — GitHub и так показывает логи; для больших логов есть `actions/upload-artifact`.
- **Actions не закреплены по SHA** (`actions/checkout@v4`, `dtolnay/rust-toolchain@stable`, `Swatinem/rust-cache@v2` …). В C#-версии это было сделано («pinned-SHA workflows», коммит `891836c`) — регресс. Использовать `pinact`/Dependabot для обновления SHA.
- **Расхождение версий Rust:** CI ставит `dtolnay/rust-toolchain@stable`, а `rust-toolchain.toml` пинит `1.100.1`, в `Cargo.toml` крейтов `rust-version = "1.80"`. Выберите один источник: `rust-toolchain.toml`; в CI `rustup show`; MSRV вынести в `[workspace.package] rust-version` (и поднять до 1.89, если используется `File::try_lock`).
- **`engines` / `.nvmrc`:** Node 22.22.2 известен только CI. Локально под Node 20 `vitest` выдаёт unhandled errors.

```json
// frontend/package.json
"engines": { "node": ">=22.22.2 <23" }
```
- **Clippy и `dead_code` вне Windows.** `cargo clippy --all-targets -D warnings` на Linux/macOS падает: `resolve_workdir` и `write_script` используются только под `cfg(windows)`. Либо пометить `#[cfg(windows)]`, либо `#[cfg_attr(not(windows), allow(dead_code))]` — разработчики не на Windows смогут проверять свои изменения.
- **Нет** `cargo audit`/`cargo deny`, Dependabot, CodeQL; нет релизного workflow (ZIP с хэшами и лицензиями).

```yaml
# .github/dependabot.yml
version: 2
updates:
  - { package-ecosystem: cargo,          directory: /,         schedule: { interval: weekly } }
  - { package-ecosystem: npm,            directory: /frontend, schedule: { interval: weekly } }
  - { package-ecosystem: github-actions, directory: /,         schedule: { interval: weekly } }
```

---

### F-18 · 🔵 P3 · Документы расходятся с кодом [К]

| Файл | Проблема | Что сделать |
|---|---|---|
| `SECURITY.md` | «Until a native runner is implemented…», «Scripts, when implemented…» — runner давно реализован | Переписать: модель угроз (F-04), что не изолировано, кто какой учётной записью исполняется, контакты |
| `harness/observations.md` | Утверждает «R1 реализован», «ключ в файле прав» (ACL на ключ в коде не выставляется); ссылка на конкретную ветку `arena/4e1c958d-scriptdeck`; «тесты (11)» вместо 13 | Только «утверждение → тест → SHA»; без веток и номеров прогонов |
| `harness/recipes.md` | Описывает FMTPATCH-аннотации как штатный процесс | Заменить на `cargo fmt --all -- --check` после упрощения CI |
| `THIRD-PARTY-NOTICES.md` | Не содержит лицензий Rust-зависимостей (≈ 440 пакетов в `Cargo.lock`), «not yet complete» | Генерировать `cargo about generate` и `license-checker` в CI, коммитить результат |
| `README.md` | Обещает «имена месяцев/дней» в cron (UI их отвергает в диапазонах, F-07), «Примеры добавляются…» (F-12) | Синхронизировать после исправлений |
| `plan/rust/` | Отдельный npm-проект внутри `main` | Вынести (G-6) |

В `AGENTS.md` есть инвариант «Не объявлять целевое требование уже выполненным». Дополните его процедурой: *строка «реализовано» допустима только со ссылкой на тест, который падает без этого изменения*.

---

### F-19 · 🔵 P3 · Мелочи

- `log/app.log` и `log/service.log` растут бесконечно, открываются на каждую запись. Ограничить размер (ротация при 1–5 МБ) либо подключить `tracing` + `tracing-appender`.
- `tmp\.scriptdeck-run-<uuid>.lock` создаётся на каждую кнопку и никогда не удаляется; `prune_stale_scripts` ищет префикс `scriptdeck-` и **не** видит файлы с ведущей точкой. Убирать lock-файлы удалённых кнопок при старте (старше недели и не заблокированные).
- `PortablePaths::beside` создаёт `images/` и `scripts/`, но код их не использует (в README `scripts\backup.ps1` фигурирует как пример).
- У `tauri` включён feature `tray-icon`, но трея в коде нет.
- `PortablePaths::beside` и `main` используют `expect/exit(2)` без показа сообщения в GUI-режиме (`windows_subsystem = "windows"` скрывает `eprintln!`) — при недоступной папке приложение «просто не запускается». Показать `MessageBoxW` (уже используется для результата helper).
- `run_button` (async) вызывает `load_deck` синхронно в рантайме; оберните в `spawn_blocking`.
- Поток чтения вывода (`Reader`) при исчерпании `PIPE_GRACE` остаётся заблокированным на `read` и утекает до выхода процесса — для службы с годами работы стоит закрывать дескриптор канала (`CancelIoEx`) или читать через `PeekNamedPipe`.
- `deck-core` зависит от `deck-scheduler` (ради разбора cron) — слой «модель» зависит от «расписания». Допустимо, но при росте лучше вынести `cron` в отдельный крейт-лист.

---

## 4. Что сделано хорошо (сохранить)

- **Разделение крейтов** и инварианты в `AGENTS.md` (не тащить Tauri в модель, запуск по UUID, один cron-исполнитель — служба).
- **Запуск:** уникальный `run_id` в имени скрипта, `create_new` без перезаписи, `ScriptGuard` на всех путях выхода, `RunLock` на `LockFileEx` (освобождается ядром при падении), ограниченное ожидание чтения каналов, `Job Object` с `KILL_ON_JOB_CLOSE`, тест «потомок держит пайп».
- **Чтение без побочных эффектов** (`load_deck` не создаёт копий) — исправлена проблема R6 прошлого ревью; 100 повреждённых чтений не размножают файлы.
- **`service_ops`:** типизированное состояние, различие «не найдена» и «ошибка запроса», SCM API вместо парсинга локализованного вывода `sc.exe`, ограниченные ожидания, откат с сообщением о неполной очистке, fake-инструмент для тестов.
- **`Dispatcher`:** политика «одна активная копия на кнопку», лимит параллельности, закрытие приёма при STOP, ожидание ограниченное, тесты без реального сна.
- **История** хранит только метаданные (без команд и вывода), с retention и лимитом записей, миграциями (`user_version`).
- **CSP и capabilities** Tauri минимальны (`core:default`, `dialog:allow-open`), IPC ограничен узкими командами.
- **Зависимости фронтенда:** `npm audit --omit=dev` — 0 уязвимостей; `Cargo.lock` и `package-lock.json` закоммичены, везде `--locked`.
- **Честные README/SECURITY**: проект помечен экспериментальным, безопасность скриптов не обещается.

---

## 5. План исправлений (порядок PR)

Один PR — один контракт. Каждый PR начинается с падающего теста.

| № | PR | Закрывает | Критерий приёмки |
|---|---|---|---|
| 1 | **fix(ui,core): контракт сохранения** — `revision` в типе и в `put_deck(expected_revision)`, хук `useDeckSync`, загрузка не пишет, запуск ждёт сохранения, `run_button(expected_revision)` | F-01, F-02 | stateful-тесты (F-01), 0 записей при загрузке, A→B с отказом не запускается |
| 2 | **fix(core): надёжное сохранение** — `.bak` только из валидного файла, `fsync`, `File::try_lock`, `.corrupt` | F-03 | тесты F-03, обновлённый `round_trip…` |
| 3 | **fix(tauri): `#[tauri::command(async)]`** + охранный тест | F-06 | тест-сканер, ручная проверка: окно не подвисает при удерживаемой блокировке |
| 4 | **fix(scheduler): cron** — `5-7`, ИЛИ-семантика, `NeverFires`, чистые ошибки, табличный контракт; UI на `preview_cron`; удалить `cron.ts` | F-07 | табличный тест, диалог показывает ближайший запуск |
| 5 | **fix(runner): cwd и Job Object** — `dunce`, `CREATE_SUSPENDED`, без лишнего `taskkill`, хвост вывода | F-05, F-08, F-10 | Windows-тесты `cmd` cwd, мгновенный внук, `exit 3`, хвост 200 КиБ |
| 6 | **feat(history): журнал неудачных запусков** (UI и служба) | F-09 | запись об ошибке запуска видна в Журнале |
| 7 | **fix(ui): CronField/примеры** — без авто-расписания, примеры добавляются | F-11, F-12 | тест «открыл-закрыл — ничего не изменилось» |
| 8 | **security(service): модель публикации** (решение владельца в `plan/` → PR): ProgramData + ACL, проверка `--root`, `sc privs`/`failure`, скрипты в каталоге службы | F-04, F-13 | VM-приёмка по `$scriptdeck-service-check`: пользователь не может изменить исполняемое службой; `--root` чужого каталога отклоняется |
| 9 | **fix(service): цикл службы** — кэш панели, единый флаг отмены, ранний сбой в SCM, допуск | F-13 | тесты `Dispatcher`/цикла с управляемыми часами |
| 10 | **ci: упрощение и безопасность** — `fmt --check`, SHA-pin, Dependabot, `cargo audit`, `engines`, `dead_code` | F-17 | чистый checkout дважды проходит CI; намеренно неформатированный diff отклоняется |
| 11 | **docs: синхронизация** — `SECURITY.md`, `observations.md` «утверждение → тест», NOTICES; `plan/rust` вынести; тег `csharp-final` | F-18, G-2, G-3, G-6 | нет утверждений без теста |
| 12 | **refactor(ui): разнести `Deck.tsx`, убрать лишние зависимости, ts-rs** | F-16 | `Deck.tsx` < 250 строк, типы IPC генерируются |
| 13 | **feat(tauri): single-instance** | F-15 | второй запуск фокусирует первое окно |

### Локальная проверка до пуша (ответ на G-1)

```bash
# justfile (или package.json scripts / Makefile)
check:
    cargo fmt --all -- --check
    cargo clippy -p deck-core -p deck-scheduler -p deck-history -p deck-runner --all-targets --locked -- -D warnings
    cargo test  -p deck-core -p deck-scheduler -p deck-history -p deck-runner --locked
    npm --prefix frontend test
    npm --prefix frontend run build
```

```bash
# .git/hooks/pre-push
#!/bin/sh
just check
```

---

## Приложение A. Пробные тесты, которыми я воспроизводил находки

Положите во временную копию репозитория, запускайте `cargo test -p <crate> <имя> -- --nocapture`.

**A.1 `crates/deck-core/src/lib.rs` — цикл сохранения из UI и перезапись `.bak` (F-01, F-03)**

```rust
#[cfg(test)]
mod probe_ui {
    use super::*;
    // JSON ровно в том виде, как его строит frontend/src/Deck.tsx (поля `revision` нет).
    fn payload(version: u64) -> String {
        format!(r#"{{"version":{version},"columns":4,"rows":2,"buttonSize":100,"buttons":[{{"id":"11111111-1111-4111-8111-111111111111","name":"A","icon":0,"color":0,"shell":"powershell","command":"echo 1","workingDir":"","timeoutSeconds":30,"confirm":false,"cron":null,"enabled":false}}]}}"#)
    }
    #[test]
    fn ui_second_save_flow() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("deck.json");
        let d1: Deck = serde_json::from_str(&payload(1)).unwrap();
        println!("hydration save  -> {:?}", save_deck(&path, &d1));
        let d2: Deck = serde_json::from_str(&payload(1)).unwrap();      // versionRef = 1 (вернулась ревизия 1)
        println!("user edit save  -> {:?}", save_deck(&path, &d2));
        let d3: Deck = serde_json::from_str(&payload(2)).unwrap();      // если бы вернулась ревизия 2
        println!("version=2 save  -> {:?}", save_deck(&path, &d3));

        let p2 = dir.path().join("d2.json");
        save_deck(&p2, &Deck::default()).unwrap();
        save_deck(&p2, &Deck { revision: 1, ..Deck::default() }).unwrap();
        let bak = p2.with_extension("json.bak");
        println!("bak valid before corruption: {}", read_valid(&bak).is_some());
        fs::write(&p2, b"{ broken").unwrap();
        let loaded = load_deck(&p2).unwrap();                           // из .bak
        println!("save over corrupt -> {:?}", save_deck(&p2, &loaded));
        println!("bak valid after save over corrupt: {}", read_valid(&bak).is_some());
    }
}
```

Фактический вывод:

```text
hydration save  -> Ok(1)
user edit save  -> Err("Панель изменена в другом окне; обновите её перед сохранением")
version=2 save  -> Err("Неподдерживаемая версия панели: 2")
bak valid before corruption: true
save over corrupt -> Ok(2)
bak valid after save over corrupt: false
```

**A.2 `crates/scheduler/src/lib.rs` — разбор cron (F-07)**

```rust
#[cfg(test)]
mod probe {
    use super::*;
    use chrono::{Datelike, Local, TimeZone};
    #[test]
    fn probe_all() {
        for e in ["0 0 * * 5-7", "0 0 * * 6-7", "0 0 * * mon-fri", "0 0 13 * 5",
                  "0 0 30 2 *", "-1 * * * *", "@daily", "0 0 1 jan-mar *"] {
            match CronExpression::parse(e) {
                Ok(c) => {
                    let start = Local.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap();
                    let v: Vec<String> = c.upcoming(start, 6).iter()
                        .map(|d| format!("{} {}", d.format("%m-%d"), d.weekday())).collect();
                    println!("OK  {e:20} {v:?}");
                }
                Err(err) => println!("ERR {e:20} {err}"),
            }
        }
    }
}
```

Ключевые строки вывода: `ERR 0 0 * * 5-7 … 0 0 0 * * 6-1 *`, `ERR 0 0 * * 6-7 … 7-1`, `OK 0 0 13 * 5 → ["02-13 Fri","03-13 Fri","11-13 Fri",…]` (только «пятница 13-е»), `OK 0 0 30 2 * → []`, `OK -1 * * * *` (срабатывает каждую минуту).

**A.3 Дифференциальное сравнение TS ↔ Rust** — тот же список выражений прогнан через `CronExpression::parse` (запись в файл) и `checkCron` из `frontend/src/cron.ts` (сборка `esbuild src/cron.ts --format=esm`). Расхождения: `5-7`, `6-7`, `mon-fri`, `jan-mar`, `?`, `-1`.

**A.4 Проверка исправлений.** Исправленный `scheduler` (код в F-07, без проверки `NeverFires` — её нужно добавить отдельно) прошёл все 10 существующих тестов; пробный вывод: `5-7 → пт, сб, вс`, `6-7 → сб, вс`, `mon-fri → пн–пт`, `0 0 13 * 5 → 02 (пт), 09 (пт), 13 (вт), 16 (пт)…`. Исправленный `deck-core` (код в F-03) прошёл 9 из 10 существующих тестов и новый тест «хорошая `.bak` сохраняется»; не прошла только проверка `!deck.json.lock.exists()` в `round_trip_persists_and_creates_backup`, которую нужно удалить (см. F-03).

## Приложение B. Разбор «R1–R9» прошлого ревью на ревизии `03c3e78`

| Пункт | Статус на HEAD | Комментарий |
|---|---|---|
| R1 Единая версия панели при сохранении и запуске | ❌ **Не закрыт**, в UI сломан (F-01, F-02) | Бэкенд-механизм ревизий есть, UI его не использует; документация утверждает обратное |
| R2 Часы и остановка службы | ✅ в основном (`Dispatcher`) | Остались единый флаг отмены и допуск (F-13) |
| R3 Изоляция запусков между процессами | ✅ `RunLock` + уникальные имена | Lock-файлы не чистятся (F-19) |
| R4 Тайм-аут на весь запуск | ✅ Job Object + grace | Гонка назначения (F-08), хвост вывода (F-10) |
| R5 Управление службой | ✅ типизированный SCM | Модель безопасности (F-04), failure actions (F-13) |
| R6 Чтение без побочных эффектов | ✅ | Запись поверх битого файла затирает `.bak` (F-03) |
| R7 Воспроизводимый CI | 🟡 `Cargo.lock` и `--locked` есть | Избыточная обвязка, SHA не закреплены (F-17) |
| R8 Проверка поставляемого артефакта | 🟡 частично | Fixed Runtime, ZIP, чистая VM — не сделаны (честно указано в README) |
| R9 Расхождение UI/модели/истории | 🟡 Plan убран из entry, история общая | `Deck.tsx` по-прежнему монолит (F-16), неудачные запуски вне журнала (F-09) |

## Приложение C. Источники

1. Tauri 2: команды без `async` выполняются на главном потоке, если не указать `#[tauri::command(async)]` — документация «Calling Rust from the Frontend» (раздел Async Commands) и публичные PR, переводящие такие команды на `command(async)` (например, laadtushar/edytlab #423, AqilbekAbilaev/ozendb #215).
2. `\\?\`-путь как cwd для `cmd.exe` («UNC paths are not supported. Defaulting to Windows directory»): oven-sh/bun #11953; Stack Overflow «How do I remove the `\\?\` prefix from a canonical Windows path?» (рекомендация — крейт `dunce`).
3. Токены служб и `SeImpersonatePrivilege`, смягчение `sc.exe privs` и `sc.exe sidtype`: A. Pierini, A. Cocomazzi, «The Rise of Potatoes: Privilege Escalation in Windows Services» (HITB AMS 2021); J. Forshaw, «A Little More on the Task Scheduler's Service Account Usage» (оговорка: привилегии виртуальной учётной записи можно восстановить через named pipe, поэтому `sc privs` — эшелонированная защита, а не граница).
4. `std::fs::File::try_lock` / `lock` стабилизированы в Rust 1.89 (проверено сборкой на 1.100.1).
5. PowerShell: `$LASTEXITCODE` обновляется только нативными командами; различие `$?` и `$LASTEXITCODE` — документация about_Automatic_Variables; поведение кода выхода `-File` проверить на целевой версии (F-10).

## Приложение D. Ограничения этого ревью

- Windows-поведение (Job Object, SCM, UAC, `cmd.exe`, WebView2, ACL, `NtResumeProcess`) не запускалось; рекомендации по этим областям нужно подтвердить на изолированной VM по `.agents/skills/scriptdeck-service-check` и `scriptdeck-portable-check`. Служба и ACL на рабочей машине не устанавливались.
- Сценарий F-01 воспроизведён на уровне контракта (JSON, который строит UI → `save_deck`); сквозной прогон нативного окна не выполнялся. Код UI, формирующий этот JSON, прочитан и приведён.
- `cargo clippy --workspace` и `cargo audit` не запускались.
- Фрагменты кода в разделе 3 — эскизы: перед применением их нужно скомпилировать и прогнать тесты проекта. Как проверенные помечены только блоки F-03 и F-07 (на копии репозитория).
- Оценка «вероятности использования» уязвимостей (F-04) — модель угроз «локальный непривилегированный процесс на машине с установленной службой», решение о приемлемости остаётся за владельцем проекта.
