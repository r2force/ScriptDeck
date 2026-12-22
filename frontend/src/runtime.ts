// Режим исполнения окна. Вычисляется на загрузке модуля (тесты ставят или
// удаляют `window.__TAURI_INTERNALS__` и делают `vi.resetModules()`).
export const nativeApp = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window

// Демо-режим (localStorage, выдуманный журнал) — только для разработки:
// в production-сборке `import.meta.env.DEV` равно false, и весь демо-путь
// вырезается сборщиком.
export const demoMode = !nativeApp && import.meta.env.DEV
