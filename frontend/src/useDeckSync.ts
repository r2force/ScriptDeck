import { useCallback, useEffect, useRef, useState, type Dispatch, type SetStateAction } from 'react'
import {
  getDeck, putDeck, shellFromBackend, shellToBackend,
  type Deck as DeckWire,
} from './ipc'
import {
  initial, colors, icons, panelSignature,
  type Item,
} from './panel'
import { demoMode, nativeApp } from './runtime'

export type PanelGrid = { cols: number; rows: number; buttonSize: number }

// Синхронизация панели с диском: загрузка и гидратация, сетка (колонки, строки,
// масштаб), сериализованная очередь записи с ревизией файла, ожидание записи
// перед запуском (`flush`), перечитывание диска, повтор и локальный откат.
export function useDeckSync(onNotice: (message: string) => void) {
  // В native до успешной загрузки панель пуста: кнопки-примеры на месте
  // нечитаемой панели выглядят как настоящие, а правки в них не сохраняются.
  const [items, setItems] = useState<Item[]>(() =>
    demoMode
      ? (JSON.parse(localStorage.getItem('demo-items') || 'null') ?? initial)
      : nativeApp ? [] : initial)
  const [cols, setCols] = useState(demoMode ? Number(localStorage.getItem('demo-cols')) || 4 : 4)
  const [rows, setRows] = useState(demoMode ? Number(localStorage.getItem('demo-rows')) || 2 : 2)
  const [buttonSize, setButtonSize] = useState(demoMode ? Number(localStorage.getItem('demo-size')) || 100 : 100)
  const [loaded, setLoaded] = useState(demoMode)
  // Панель прочитана из `.bak` после повреждения `deck.json` (N-07).
  const [recovered, setRecovered] = useState(false)
  // Текст последней ошибки записи: пока он есть, запуск кнопки запрещён, а
  // баннер предлагает «Повторить» или «Отменить изменения».
  const [saveError, setSaveError] = useState<string | null>(null)
  const [retryToken, setRetryToken] = useState(0)
  const [conflict, setConflict] = useState(false)

  // Схемная версия (неизменна) и ревизия данных (растёт при каждой записи) —
  // это разные величины, раньше ревизия попадала в слот версии.
  const versionRef = useRef(1)
  const revisionRef = useRef(0)
  const lastSavedRef = useRef('')
  // Последний сохранённый снимок кнопок/сетки для «Отменить изменения».
  const lastSavedView = useRef<{ cols: number; rows: number; buttonSize: number; items: Item[] } | null>(null)
  // Последний снимок, поставленный в очередь записи. Сравнивать надо с ним, а
  // не с подтверждённым: иначе откат значения во время записи теряется.
  const lastQueuedRef = useRef('')
  // Немедленно отправляет отложенную (debounce) запись.
  const flushSaveRef = useRef<() => void>(() => {})
  // Записи панели сериализуются: вторая не может уйти с ревизией, которую
  // первая ещё не подтвердила. pendingSave — последняя запись, которую видит
  // пользователь; saveTail — цепочка, которая не рвётся из-за одной ошибки.
  const pendingSave = useRef<Promise<unknown>>(Promise.resolve())
  const saveTail = useRef<Promise<unknown>>(Promise.resolve())
  const saveErrorRef = useRef<string | null>(null)
  const itemsRef = useRef(items)
  const noticeRef = useRef(onNotice)
  noticeRef.current = onNotice

  useEffect(() => { itemsRef.current = items }, [items])

  // Apply a panel that came from the backend (initial load or an explicit
  // reload after a conflict). Everything that must survive a save lives here:
  // the schema version, the data revision and one stable id per button.
  const applyDeck = useCallback((deck: DeckWire) => {
    versionRef.current = deck.version
    revisionRef.current = deck.revision ?? 0
    setCols(deck.columns)
    setRows(deck.rows || 2)
    setButtonSize(deck.buttonSize || 100)
    const mapped: Item[] = deck.buttons.map((b, index) => ({
      id: index + 1,
      nativeId: b.id,
      name: b.name,
      // deck.json не проверяет диапазон значка: чужое число не должно ронять UI.
      icon: b.icon < icons.length && b.icon >= 0 ? b.icon : icons.length - 1,
      color: b.color >= 0 && b.color < colors.length ? b.color : 0,
      shell: shellFromBackend(b.shell),
      command: b.command,
      cron: b.cron || '',
      active: b.enabled,
      timeout: b.timeoutSeconds,
      dir: b.workingDir,
      ask: b.confirm,
      elevated: b.elevated ?? false,
    }))
    setItems(mapped)
    lastSavedRef.current = panelSignature(deck.columns, deck.rows || 2, deck.buttonSize || 100, mapped)
    lastQueuedRef.current = lastSavedRef.current
    lastSavedView.current = {
      cols: deck.columns,
      rows: deck.rows || 2,
      buttonSize: deck.buttonSize || 100,
      items: mapped.map(i => ({ ...i })),
    }
    setConflict(false)
  }, [])

  // Load the panel once; the revision is kept so later saves are accepted (R1).
  useEffect(() => {
    if (!nativeApp) return
    let live = true
    getDeck()
      .then(loadedPanel => {
        if (!live) return
        applyDeck(loadedPanel.deck)
        setRecovered(loadedPanel.recovered)
        setLoaded(true)
      })
      .catch(e => noticeRef.current('Не удалось загрузить панель: ' + String(e)))
    return () => { live = false }
  }, [applyDeck])

  // Every button needs one backend id for its whole life: a fresh uuid per
  // save made `run_button` miss the stored button ("Кнопка не найдена") and
  // broke the journal link.
  useEffect(() => {
    if (!nativeApp || !loaded) return
    if (items.some(i => !i.nativeId)) {
      setItems(current => current.map(i => (i.nativeId ? i : { ...i, nativeId: crypto.randomUUID() })))
    }
  }, [items, loaded])

  // Debounced save: one write per pause in typing, never a write per
  // keystroke, and no write at all when the panel did not change (R1).
  useEffect(() => {
    if (!loaded) return
    if (demoMode) {
      localStorage.setItem('demo-items', JSON.stringify(items))
      localStorage.setItem('demo-cols', String(cols))
      localStorage.setItem('demo-rows', String(rows))
      localStorage.setItem('demo-size', String(buttonSize))
      return
    }
    const signature = panelSignature(cols, rows, buttonSize, items)
    if (signature === lastQueuedRef.current) {
      // Пользователь вернулся к сохранённому состоянию после отказа записи.
      if (signature === lastSavedRef.current && saveErrorRef.current) {
        saveErrorRef.current = null
        setSaveError(null)
      }
      return
    }
    let started = false
    const write = () => {
      if (started) return
      started = true
      window.clearTimeout(timer)
      lastQueuedRef.current = signature
      const panel = {
        columns: cols,
        rows,
        buttonSize,
        buttons: items.map(i => ({
          id: i.nativeId ?? crypto.randomUUID(),
          name: i.name,
          icon: i.icon,
          color: i.color,
          shell: shellToBackend(i.shell),
          command: i.command,
          workingDir: i.dir,
          timeoutSeconds: i.timeout,
          confirm: i.ask,
          cron: i.cron || null,
          enabled: i.active,
          elevated: i.elevated,
        })),
      }
      const job = saveTail.current
        .then(() => {
          // Ревизия читается в момент записи, а не в момент правки: она
          // принадлежит последнему подтверждённому снимку.
          const deck = { version: versionRef.current, revision: revisionRef.current, ...panel }
          return putDeck(deck)
        })
        .then(revision => {
          revisionRef.current = revision
          lastSavedRef.current = signature
          lastSavedView.current = { cols, rows, buttonSize, items: items.map(i => ({ ...i })) }
          saveErrorRef.current = null
          setSaveError(null)
          setConflict(false)
          // После успешной записи исправный `deck.json` снова на месте.
          setRecovered(false)
        }, (error: unknown) => {
          if (lastQueuedRef.current === signature) lastQueuedRef.current = lastSavedRef.current
          const message = String(error)
          saveErrorRef.current = message
          setSaveError(message)
          if (message.includes('другом окне')) setConflict(true)
          noticeRef.current('Не удалось сохранить панель: ' + message)
          throw error
        })
      saveTail.current = job.catch(() => undefined)
      pendingSave.current = job
    }
    const timer = window.setTimeout(write, 250)
    flushSaveRef.current = write
    return () => {
      window.clearTimeout(timer)
      flushSaveRef.current = () => {}
    }
  }, [items, cols, rows, buttonSize, loaded, retryToken])

  // Немедленно сбрасывает отложенную запись и ждёт подтверждения очереди:
  // возвращает ревизию сохранённой панели или отклоняется, если запись не прошла.
  const flush = useCallback((): Promise<number> => {
    flushSaveRef.current()
    return pendingSave.current.then(
      () => {
        if (saveErrorRef.current) return Promise.reject(new Error(saveErrorRef.current))
        return revisionRef.current
      },
      (error: unknown) => Promise.reject(error),
    )
  }, [])

  // Explicit recovery after "панель изменена в другом окне": pull the stored
  // panel instead of overwriting the other window's changes.
  const reload = useCallback(() => {
    getDeck()
      .then(loadedPanel => {
        applyDeck(loadedPanel.deck)
        setRecovered(loadedPanel.recovered)
        noticeRef.current('')
        saveErrorRef.current = null
        setSaveError(null)
      })
      .catch(e => noticeRef.current('Не удалось загрузить панель: ' + String(e)))
  }, [applyDeck])

  // «Отменить изменения» (при обычной ошибке сохранения, без чужого окна):
  // возвращает последний сохранённый в этом окне снимок БЕЗ чтения диска и без
  // новой записи (`lastQueuedRef` уже равен сигнатуре возвращённого снимка).
  // Это не то же самое, что `reload` («Обновить панель» при конфликте), которая
  // забирает актуальные правки другого окна и его ревизию с диска.
  const discardChanges = useCallback(() => {
    const saved = lastSavedView.current
    if (saved) {
      setCols(saved.cols)
      setRows(saved.rows)
      setButtonSize(saved.buttonSize)
      lastQueuedRef.current = panelSignature(saved.cols, saved.rows, saved.buttonSize, saved.items)
      setItems(saved.items.map(i => ({ ...i })))
    }
    saveErrorRef.current = null
    setSaveError(null)
    setConflict(false)
    noticeRef.current('')
  }, [])

  // Повторная запись того же снимка: сигнатура не совпадает с сохранённой,
  // поэтому эффект записи сработает снова.
  const retry = useCallback(() => {
    saveErrorRef.current = null
    setSaveError(null)
    noticeRef.current('')
    setRetryToken(attempt => attempt + 1)
  }, [])

  // Единая точка перестановки: и drag-and-drop, и кнопки для клавиатуры.
  const moveItem = useCallback((from: number, to: number) => {
    setItems(current => {
      if (from === to || from < 0 || to < 0 || from >= current.length || to >= current.length) {
        return current
      }
      const next = [...current]
      next.splice(to, 0, ...next.splice(from, 1))
      return next
    })
  }, [])

  return {
    items,
    setItems: setItems as Dispatch<SetStateAction<Item[]>>,
    itemsRef,
    grid: { cols, rows, buttonSize } as PanelGrid,
    setCols,
    setRows,
    setButtonSize,
    loaded,
    recovered,
    saveError,
    conflict,
    applyDeck,
    moveItem,
    flush,
    reload,
    retry,
    discardChanges,
  }
}
