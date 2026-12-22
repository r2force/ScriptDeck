---
name: scriptdeck-rust-windows
description: Правила для Rust-кода процессов и Windows API в ScriptDeck. Использовать при правке crates/runner, src-tauri/src/windows_service.rs, service_ops.rs, блокировок, временных файлов и unsafe.
---

# Процессы и Windows API

- Платформенный код под `cfg(windows)`; чистую логику выносить из-под `cfg`, чтобы она тестировалась везде. Для неиспользуемого вне Windows — `cfg_attr(not(windows), allow(dead_code))`.
- Каждый `unsafe`: проверить возвращаемое значение, закрыть handle на всех путях (лучше тип с `Drop`), коротко записать инвариант.
- Учёт «занято/активно» снимать через `Drop`, а не строкой после вызова.
- Elevated-процесс не пишет и не удаляет в каталогах, доступных пользователю на запись.
- Ошибка запроса ≠ «объекта нет». Ошибки не кэшировать.
- Дочерний процесс: suspended → Job Object → resume. Не менять порядок.
- Сценарий cmd — CRLF; PowerShell — UTF-8 с BOM. Текст команды и вывод не писать в логи и историю.
- Проверка: тесты crate + Windows-target clippy (`harness/recipes.md`). Служба — skill `scriptdeck-service-check`.
