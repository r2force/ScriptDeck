# Исправления по `plan/rust/REVIEW.md`

Ветка `arena/5f174dd7-scriptdeck`, база `main` @ `2552861`. Каждая находка
закрыта отдельным коммитом; в колонке «тест» — то, что падает без изменения.
Строка без теста не считается выполненной (правило 5 в `AGENTS.md`).

| № | Что сделано | Коммит | Тест |
|---|---|---|---|
| F-01 | `revision` в типе `Deck`, `revisionRef`, запись только при изменении панели (`panelSignature`) | `4447247` (вместе с F-02) | `save.test.tsx` — stateful-бэкенд с правилами `save_deck`; `Deck.test.tsx` — гидратация не пишет |
| F-02 | запуск только подтверждённой ревизии, баннер с «Повторить»/«Отменить», кнопка заблокирована при ошибке записи | `4447247` | `save.test.tsx` — A→B с отказом не запускается |
| F-03 | `.bak` только из валидного файла, `fsync`, `File::try_lock`, `.corrupt` | `d633d58` | `deck-core`: `backup_is_used_when_the_panel_is_corrupted`, `a_second_writer_reports_busy_instead_of_waiting_forever`, `saving_over_a_corrupt_file_keeps_the_good_backup` |
| F-04 | helper отклоняет `--root` вне папки приложения, токен службы урезан до `SeChangeNotifyPrivilege`/`SeCreateGlobalPrivilege` | `571c113` | `service_ops`: `an_elevated_root_outside_the_application_folder_is_refused`, `install_restricts_the_service_token_privileges` |
| F-05 | рабочая папка без `\\?\` (в т.ч. `UNC`), `plain_path`/`strip_verbatim` | `16abd46` | `windows_runner`: `cmd_runs_in_the_configured_working_directory`, `powershell_sees_a_plain_working_directory`; `deck-core`: `verbatim_paths_are_converted_back_to_plain_ones` |
| F-06 | все IPC-команды `#[tauri::command(async)]` | `7018cf8` | `scriptdeck`: `every_command_runs_off_the_main_thread` (сканер исходника) |
| F-07 | cron по правилам Vixie: диапазоны до 7, ИЛИ для дня месяца/недели, `NeverFires`, чистые ошибки; UI на `preview_cron` | `c9a7e8b`, `aa46cb9` | `scheduler` табличные тесты; `Deck.test.tsx` — подсветка и блокировка сохранения |
| F-08 | `CREATE_SUSPENDED` + Job Object + `NtResumeProcess`, без лишнего `taskkill` | `112b649` | `windows_runner`: `a_descendant_started_at_launch_is_still_killed_by_the_timeout`, `descendant_holding_the_pipe_cannot_outlive_the_run` |
| F-09 | неудачные и пропущенные запуски попадают в журнал (окно и служба) | `2729db5` | `scriptdeck`: `a_failed_run_gets_a_journal_row_without_the_command` |
| F-10 | лимит вывода хранит голову и хвост, флаг `output_truncated`, код выхода PowerShell | `79815f2` | `runner`: `capture_keeps_the_head_and_the_tail_of_long_output`; `windows_runner`: `long_output_keeps_the_last_lines`, `a_failing_native_command_makes_the_run_fail` |
| F-11 | расписание не назначается само, одно поле — один валидатор, галочка «Включено» | `aa46cb9` | `Deck.test.tsx` (6 тестов cron-поля) |
| F-12 | «Восстановить примеры» дополняет панель, а не стирает кнопки | `05df19c` | `Deck.test.tsx`: `adds the missing examples without touching the user buttons` |
| F-13 | кэш панели по `mtime`+`len`, единый флаг отмены (`run_with_cancel`), `sc failure`, ранний `StartPending`/`Stopped` в SCM | `54f9a06` | `scriptdeck`: ранний отказ и диспетчер; `runner`: `cancellation_is_observed_and_duplicate_run_is_rejected` |
| F-14 | честная шапка модуля истории, атомарная публикация ключа (`hard_link`), `HistoryPage.skipped` вместо тихого пустого журнала | `957c99a` | `history`: `key_creation_leaves_no_temporary_file`, `concurrent_key_creation_shares_one_key`, подсчёт нечитаемых строк; `Deck.test.tsx` — сообщение о N записях |
| F-15 | одно окно на сессию (именованный мьютекс + фокус существующего окна) | `7980808` | `scriptdeck`: `a_second_instance_is_refused` |
| F-16 | демо-режим только в dev, клавиатурная перестановка кнопок, удалены неиспользуемые зависимости, `title`, `vite-env.d.ts`, общие части в `panel.tsx`, контрактный тест IPC | `5806d53`, `83d57f4`, `73fa5d7` | `Deck.test.tsx`: `reorders buttons from the keyboard in edit mode`; `ipc.contract.test.ts` — команды и поля против Rust |
| F-17 | один формат-джоб (`cargo fmt --all -- --check`), actions по SHA, MSRV/`engines` в одном месте, Dependabot, `npm audit` | `28d1004` | сам чек в CI; `dead_code` вне Windows прикрыт `cfg_attr` |
| F-18 | `SECURITY.md` (модель угроз), `observations.md`/`recipes.md` без веток и FMTPATCH, `THIRD-PARTY-NOTICES.md` с процедурой, README, правило 5 в `AGENTS.md` | `9982f47` | — (документы; правило закреплено в `AGENTS.md`) |
| F-19 | ротация логов 2 МиБ, уборка lock-файлов старше недели, `MessageBoxW` при отказе старта, `spawn_blocking` для чтения панели, убраны `images/`/`scripts/` и feature `tray-icon` | `07ac190`, `fbd19cb` | `scriptdeck`: `a_full_log_is_rotated_and_only_one_old_copy_is_kept`; `deck-core`: `a_stale_button_lock_is_removed_and_a_fresh_one_is_kept` |

## Добавлено после первого PR (запрос пользователя)

| Что | Коммит | Тест |
|---|---|---|
| Имя службы в статусе, логах и окне результата; подсказка команд `sc` в настройках | см. `feat(service): имя службы…` | `service_ops::the_reported_status_names_the_windows_service`, контрактный тест IPC (`ServiceStatus`) |
| Кнопка «Запускать от имени администратора» (UAC), отказ службы от такого расписания | см. `feat(runner,ui): запуск от имени администратора` | `deck-core::an_elevated_button_cannot_be_scheduled`, `runner::elevated_parameters_wrap_the_command_with_redirection`, `Deck.test.tsx` (галочка сохраняется, расписание блокируется); ручная проверка — `windows_runner::an_elevated_button_shows_the_uac_prompt_and_captures_output` (`--ignored`) |
| Раздел «Справка» с README из сборки | см. `feat(ui): раздел «Справка»…` | `help.test.tsx` (разбор markdown, экранирование HTML, команды службы в README) |
| README: ручное управление службой (`sc queryex/stop/delete`, `taskkill`) и раздел про администратора | см. `docs(readme): …` | — (документ) |
| Журнал хранит полные данные запуска (команда, рабочая папка, stdout/stderr) в зашифрованном виде; ключ выводится из пароля пользователя (PBKDF2-HMAC-SHA256), служба получает тот же ключ через DPAPI, установка службы без пароля запрещена | см. `feat(journal): …` | `deck-history`: `details_round_trip_and_are_reachable_by_id`, `command_and_output_are_not_stored_in_plaintext`, `setting_a_password_keeps_the_records_of_a_legacy_journal`, `the_keyring_file_does_not_contain_the_data_key`, `a_reset_key_cannot_read_old_rows_and_clear_removes_them`; `journal::*` (запертый журнал копит запуски, неверный пароль); `journal_secret` (запечатанный ключ); `service_ops::install_refuses_without_a_journal_password`; `Deck.test.tsx` (пароль журнала, расшифровка записи, блокировка установки) |

## Что сознательно не сделано

- **`ts-rs`/`tauri-specta` (F-16).** Генерация типов требует запуска `cargo` в
  CI с записью файлов и проверкой `git diff`. Вместо неё добавлен
  `frontend/src/ipc.contract.test.ts`: он читает исходники Rust и сравнивает
  список команд и наборы полей (`Deck`, `ScriptButton`, `RunSummary`,
  `HistoryPage`, `RunOutput`) с `ipc.ts`, то есть ловит то же расхождение
  (`runId` против `id`) без новой зависимости. Переход на `ts-rs` остаётся
  отдельной задачей.
- **Полное разделение `Deck.tsx` на `useDeckSync`/`JournalPage`/`SchedulePage`/**
  **`SettingsPage` (F-16).** Вынесены независимые от IPC части (`panel.tsx`:
  типы, `Pad`, `RunDetails`, подписи). Разделение страниц требует протащить
  десятки пропсов через границу — это отдельный рефакторинг с ревью.
- **Поток чтения вывода при исчерпании `PIPE_GRACE` (F-19).** Закрытие канала
  через `CancelIoEx`/`PeekNamedPipe` меняет цикл чтения; риск для стабильности
  запусков выше выигрыша, пока служба перезапускается по `sc failure`.
- **`cargo audit`/`cargo deny`, CodeQL, релизный workflow (F-17).** Dependabot и
  `npm audit` подключены; для Rust-аудита нужен ещё один инструмент в CI.
- **`cargo about` для Rust-лицензий (F-18).** Процедура описана в
  `THIRD-PARTY-NOTICES.md`; сам файл не сгенерирован, релиз запрещён до этого.
- **Вариант A раскладки службы (`%ProgramData`, F-04).** Зафиксирован в
  `plan/rust/SERVICE-SECURITY.md` как будущая задача; принятая модель —
  служба читает панель пользователя.
