import { Fragment, useEffect, useRef, useState, type CSSProperties } from 'react'
import {
  LayoutGrid, CalendarDays, History, Settings2, Terminal, DatabaseBackup, BrushCleaning,
  Globe, FolderSync, Server, HardDrive, CodeXml, Play, Plus, Ellipsis, ArrowRight, Check, X,
  Clock3, Hand, CalendarClock, ChevronLeft, ChevronRight, SlidersHorizontal, Trash2, GripVertical, Pause,
  Square, Menu, Monitor, RotateCcw, TriangleAlert,
} from 'lucide-react'
import './deck.css'
import { open } from '@tauri-apps/plugin-dialog'
import exampleButtons from './button-examples.json'
import CronField, { CRON_TEMPLATE } from './CronField'
import {
  getDeck, putDeck, getRuns, runButton, cancelButton, previewCron, serviceStatus,
  installService, uninstallService, mergeByKey, shellFromBackend, shellToBackend,
  type Deck as DeckWire, type RunSummary, type ServiceStatus, type Shell,
} from './ipc'

const nativeApp = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window

// Демо-режим (localStorage, выдуманный журнал) — только для разработки:
// в production-сборке `import.meta.env.DEV` равно false, и весь демо-путь
// вырезается сборщиком.
const demoMode = !nativeApp && import.meta.env.DEV
const pages = ['Панель', 'Расписание', 'Журнал', 'Настройки']
const symbols = [LayoutGrid, CalendarDays, History, Settings2]
const icons = [DatabaseBackup, BrushCleaning, Globe, FolderSync, Server, HardDrive, CodeXml, Terminal]
const colors = ['#a98aff', '#52dbbc', '#63b7ff', '#ffac61', '#ff818a', '#59d3f1', '#ee90de', '#ffcf54']

type Item = {
  id: number
  nativeId?: string
  name: string
  icon: number
  color: number
  shell: Shell
  command: string
  cron: string
  active: boolean
  timeout: number
  dir: string
  ask: boolean
}

const initial: Item[] = exampleButtons.map((button, id) => ({ ...button, id, shell: button.shell as Shell }))

function cronSummary(item: Item) {
  if (!item.cron) return 'без расписания'
  return item.active ? 'включено в планировщик' : 'выключено'
}

// Journal row as the UI shows it; `summaryOnly` marks rows that come
// from the encrypted store (no command text, no output by design).
type Log = {
  key: string
  nativeId?: string
  name: string
  icon: number
  time: string
  auto: boolean
  result: string
  duration: string
  command?: string
  shellName?: string
  source?: string
  stdout?: string
  stderr?: string
  exitCode?: number | null
  error?: string | null
  timedOut?: boolean
  running?: boolean
  summaryOnly?: boolean
}

const demoTimes = ['14:32:08', '14:25:41', '14:00:00', '13:56:20', '12:11:02', '11:45:09']
const demoDurations = ['12,4', '0,8', '3,2', '1,6', '0,4', '5,9']
const demoJournal: Log[] = [0, 2, 3, 1, 5, 6].map((n, i) => ({
  key: `demo-${i}`,
  name: initial[n].name,
  icon: initial[n].icon,
  time: demoTimes[i],
  auto: i === 2,
  result: i === 2 ? 'Ошибка' : 'Успешно',
  duration: demoDurations[i],
  shellName: initial[n].shell,
  source: i === 2 ? 'Расписание' : 'Вручную',
  exitCode: i === 2 ? 1 : 0,
}))

function Waves({ n }: { n: number }) {
  return (
    <svg className="waves" viewBox="0 0 220 110" preserveAspectRatio="none" aria-hidden="true">
      {Array.from({ length: 17 }, (_, i) => (
        <path key={i} d={`M0 ${78 + i * 2} C 76 ${112 - i * 3} 110 ${-43 + (n % 3) * 16 + i * 5} 159 ${23 + (n % 3) * 7 + i * 2} S 213 ${37 + i * 4} 245 ${-24 + i * 4}`} fill="none" stroke="currentColor" strokeWidth=".85" />
      ))}
    </svg>
  )
}

function RunDetails({ log, running = false, onCancel }: { log: Log | null; running?: boolean; onCancel?: () => void }) {
  if (!log) {
    return <div className="console">{running ? 'Подготовка запуска…' : 'Нет подробностей запуска.'}</div>
  }
  const output = [
    log.stdout && `STDOUT:\n${log.stdout}`,
    log.stderr && `STDERR:\n${log.stderr}`,
    log.error && `Ошибка: ${log.error}`,
  ].filter(Boolean).join('\n\n')
  return (
    <section className="runDetails">
      <dl>
        {log.command && (<><dt>Команда</dt><dd><code>{log.command}</code></dd></>)}
        <dt>Интерпретатор</dt><dd>{log.shellName || '—'}</dd>
        <dt>Источник</dt><dd>{log.source || (log.auto ? 'Расписание' : 'Вручную')}</dd>
        <dt>Запуск</dt><dd>{log.time}</dd>
        <dt>Код выхода</dt><dd>{running ? 'Выполняется…' : log.exitCode ?? '—'}</dd>
        <dt>Длительность</dt><dd>{running ? 'Выполняется…' : log.duration === '—' ? '—' : `${log.duration} с`}</dd>
      </dl>
      <h3>Вывод команды</h3>
      <pre>
        {output ||
          (running
            ? 'Ожидание вывода…'
            : log.summaryOnly
              ? 'Журнал хранит зашифрованную сводку: без текста команд и вывода.'
              : 'Вывод отсутствует.')}
      </pre>
      {running && onCancel && (
        <button className="control" onClick={onCancel}><Square />Остановить</button>
      )}
    </section>
  )
}

function logFromSummary(row: RunSummary, items: Item[]): Log {
  const item = items.find(candidate => candidate.nativeId === row.buttonId)
  const result = row.cancelled
    ? 'Отменено'
    : row.timedOut || row.error || row.exitCode !== 0
      ? 'Ошибка'
      : 'Успешно'
  return {
    key: row.runId || `${row.buttonId}-${row.startedAt}`,
    nativeId: row.buttonId,
    name: row.buttonName,
    icon: item?.icon ?? 0,
    time: new Date(row.startedAt).toLocaleString('ru-RU'),
    auto: row.source === 'Расписание',
    result,
    duration: (row.durationMs / 1000).toFixed(1),
    shellName: row.shell,
    source: row.source,
    exitCode: row.exitCode,
    error: row.error,
    timedOut: row.timedOut,
    summaryOnly: true,
  }
}

// Канонический отпечаток панели: по нему решается, нужна ли запись вообще.
// Благодаря ему загрузка панели не пишет файл, а ревизия не растёт на старте.
function panelSignature(columns: number, rows: number, size: number, items: Item[]) {
  return JSON.stringify([
    columns, rows, size,
    items.map(i => [i.nativeId ?? '', i.name, i.icon, i.color, i.shell, i.command,
      i.dir, i.timeout, i.ask, i.cron, i.active]),
  ])
}

const serviceLabels: Record<string, string> = {
  missing: 'не установлена',
  stopped: 'остановлена',
  startPending: 'запускается',
  stopPending: 'останавливается',
  running: 'работает',
  paused: 'на паузе',
  error: 'неизвестное состояние',
}

export default function Deck() {
  const [page, go] = useState(0)
  const [menu, toggle] = useState(false)
  const [edit, setEdit] = useState(false)
  const [items, setItems] = useState<Item[]>(() =>
    demoMode ? (JSON.parse(localStorage.getItem('demo-items') || 'null') ?? initial) : initial)
  const [journal, setJournal] = useState<Log[]>(demoMode ? demoJournal : [])
  // Сколько записей журнала не удалось расшифровать (потерян ключ, порча).
  const [skippedRuns, setSkippedRuns] = useState(0)
  const [lastRun, setLastRun] = useState<Log | null>(null)
  const [runningIds, setRunningIds] = useState<Record<number, boolean>>({})
  const [openEntry, setOpenEntry] = useState<string | null>(null)
  const [draft, setDraft] = useState<Item | null>(null)
  const [filter, filterBy] = useState('Все')
  const [cols, columns] = useState(demoMode ? Number(localStorage.getItem('demo-cols')) || 4 : 4)
  const [rows, setRows] = useState(demoMode ? Number(localStorage.getItem('demo-rows')) || 2 : 2)
  const [buttonSize, setButtonSize] = useState(demoMode ? Number(localStorage.getItem('demo-size')) || 100 : 100)
  const [loaded, setLoaded] = useState(demoMode)
  const [notice, setNotice] = useState('')
  // Валидность черновика расписания сообщает CronField: проверяет её Rust
  // через preview_cron, поэтому второго валидатора в UI нет.
  const [cronOk, setCronOk] = useState(true)
  // Текст последней ошибки записи: пока он есть, запуск кнопки запрещён, а
  // баннер предлагает «Повторить» или «Отменить изменения».
  const [saveError, setSaveError] = useState<string | null>(null)
  const [retryToken, retry] = useState(0)
  const [conflict, setConflict] = useState(false)
  const [previews, setPreviews] = useState<Record<number, string[]>>({})
  const [service, setService] = useState<ServiceStatus>({ installed: false, running: false })

  const drag = useRef(-1)
  // Схемная версия (неизменна) и ревизия данных (растёт при каждой записи) —
  // это разные величины, раньше ревизия попадала в слот версии.
  const versionRef = useRef(1)
  const revisionRef = useRef(0)
  const lastSavedRef = useRef('')
  // Записи панели сериализуются: вторая не может уйти с ревизией, которую
  // первая ещё не подтвердила. pendingSave — последняя запись, которую видит
  // пользователь; saveTail — цепочка, которая не рвётся из-за одной ошибки.
  const pendingSave = useRef<Promise<unknown>>(Promise.resolve())
  const saveTail = useRef<Promise<unknown>>(Promise.resolve())
  const saveErrorRef = useRef<string | null>(null)
  const itemsRef = useRef(items)
  const demoTimer = useRef<number | null>(null)
  useEffect(() => { itemsRef.current = items }, [items])
  useEffect(() => () => {
    if (demoTimer.current) window.clearTimeout(demoTimer.current)
  }, [])

  // Apply a panel that came from the backend (initial load or an explicit
  // reload after a conflict). Everything that must survive a save lives here:
  // the schema version, the data revision and one stable id per button.
  function applyDeck(deck: DeckWire) {
    versionRef.current = deck.version
    revisionRef.current = deck.revision ?? 0
    columns(deck.columns)
    setRows(deck.rows || 2)
    setButtonSize(deck.buttonSize || 100)
    const mapped: Item[] = deck.buttons.map((b, index) => ({
      id: index + 1,
      nativeId: b.id,
      name: b.name,
      icon: b.icon,
      color: b.color,
      shell: shellFromBackend(b.shell),
      command: b.command,
      cron: b.cron || '',
      active: b.enabled,
      timeout: b.timeoutSeconds,
      dir: b.workingDir,
      ask: b.confirm,
    }))
    setItems(mapped)
    lastSavedRef.current = panelSignature(deck.columns, deck.rows || 2, deck.buttonSize || 100, mapped)
    setConflict(false)
  }

  // Load the panel once; the revision is kept so later saves are accepted (R1).
  useEffect(() => {
    if (!nativeApp) return
    let live = true
    getDeck()
      .then(deck => {
        if (!live) return
        applyDeck(deck)
        setLoaded(true)
      })
      .catch(e => setNotice('Не удалось загрузить панель: ' + String(e)))
    return () => { live = false }
  }, [])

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
    if (signature === lastSavedRef.current) return
    const timer = window.setTimeout(() => {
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
          saveErrorRef.current = null
          setSaveError(null)
          setConflict(false)
        }, (error: unknown) => {
          const message = String(error)
          saveErrorRef.current = message
          setSaveError(message)
          if (message.includes('другом окне')) setConflict(true)
          setNotice('Не удалось сохранить панель: ' + message)
          throw error
        })
      saveTail.current = job.catch(() => undefined)
      pendingSave.current = job
    }, 250)
    return () => window.clearTimeout(timer)
  }, [items, cols, rows, buttonSize, loaded, retryToken])

  // Journal + service status refresh while the window is open.
  useEffect(() => {
    if (!nativeApp || !loaded) return
    let live = true
    const tick = () => {
      getRuns()
        .then(page => {
          if (!live || !page || !Array.isArray(page.rows)) return
          setJournal(prev =>
            mergeByKey(prev, page.rows.map(row => logFromSummary(row, itemsRef.current))))
          // Нечитаемые записи не исчезают молча: пользователь видит их число.
          setSkippedRuns(page.skipped || 0)
        })
        .catch(() => { /* encrypted store unavailable: keep the last journal */ })
    }
    tick()
    const timer = window.setInterval(tick, 5000)
    return () => { live = false; window.clearInterval(timer) }
  }, [loaded])

  // The settings page polls cron previews for the current window.
  useEffect(() => {
    if (!nativeApp) return
    let live = true
    const refresh = () => {
      serviceStatus()
        .then(status => { if (live) setService(status) })
        .catch(() => {})
    }
    refresh()
    const timer = window.setInterval(refresh, 2000)
    return () => { live = false; window.clearInterval(timer) }
  }, [])

  useEffect(() => {
    if (page !== 1 || !nativeApp) return
    let alive = true
    Promise.all(items.filter(i => i.cron && i.active).map(async item => {
      try {
        return [item.id, await previewCron(item.cron, 5)] as const
      } catch {
        return [item.id, []] as const
      }
    })).then(rows => { if (alive) setPreviews(Object.fromEntries(rows)) })
    return () => { alive = false }
  }, [page, items])

  function close() {
    setDraft(null)
    toggle(false)
  }

  // Explicit recovery after "панель изменена в другом окне": pull the stored
  // panel instead of overwriting the other window's changes.
  function reloadPanel() {
    getDeck()
      .then(deck => { applyDeck(deck); setNotice(''); saveErrorRef.current = null; setSaveError(null) })
      .catch(e => setNotice('Не удалось загрузить панель: ' + String(e)))
  }

  // Повторная запись того же снимка: сигнатура не совпадает с сохранённой,
  // поэтому эффект записи сработает снова.
  function retrySave() {
    saveErrorRef.current = null
    setSaveError(null)
    setNotice('')
    retry(attempt => attempt + 1)
  }

  useEffect(() => {
    const esc = (e: KeyboardEvent) => { if (e.key === 'Escape') close() }
    window.addEventListener('keydown', esc)
    return () => window.removeEventListener('keydown', esc)
  }, [])

  // Единая точка перестановки: и drag-and-drop, и кнопки для клавиатуры.
  const moveItem = (from: number, to: number) => {
    setItems(current => {
      if (from === to || from < 0 || to < 0 || from >= current.length || to >= current.length) {
        return current
      }
      const next = [...current]
      next.splice(to, 0, ...next.splice(from, 1))
      return next
    })
  }

  function add() {
    setDraft({
      ...initial[0],
      id: Date.now(),
      nativeId: nativeApp ? crypto.randomUUID() : undefined,
      icon: 7,
      command: '',
      name: '',
      cron: '',
      active: false,
    })
  }

  // Runs never open a dialog: the result appears inline in the panel
  // (user complaint 3), the journal keeps the encrypted summary.
  async function start(item: Item) {
    if (runningIds[item.id]) return
    if (item.ask && !confirm(`Запустить «${item.name}»?`)) return
    const stamp = `${Date.now()}-${Math.random().toString(36).slice(2)}`
    if (!nativeApp) {
      const activity: Log = {
        key: `demo-run-${stamp}`,
        nativeId: undefined,
        name: item.name,
        icon: item.icon,
        time: new Date().toLocaleString('ru-RU'),
        auto: false,
        result: 'Выполняется',
        duration: '—',
        shellName: item.shell,
        source: 'Вручную',
        running: true,
      }
      setLastRun(activity)
      if (demoTimer.current) window.clearTimeout(demoTimer.current)
      demoTimer.current = window.setTimeout(() => {
        setLastRun(current =>
          current && current.key === activity.key
            ? { ...activity, running: false, result: 'Успешно', duration: '2,0', exitCode: 0, stdout: 'Демонстрационный запуск', stderr: '' }
            : current)
      }, 2000)
      return
    }
    if (!item.nativeId) {
      setNotice('Сначала сохраните кнопку.')
      return
    }
    // Запускается только подтверждённая версия: пока запись в пути, ждём её,
    // а после отказа запуск отменяется, чтобы не исполнить прежнюю команду.
    try {
      await pendingSave.current
    } catch {
      /* текст ошибки уже показан баннером */
    }
    if (saveErrorRef.current) {
      setNotice('Изменения не сохранены — запуск отменён. Повторите сохранение.')
      return
    }
    const activity: Log = {
      key: `run-${stamp}`,
      nativeId: item.nativeId,
      name: item.name,
      icon: item.icon,
      time: new Date().toLocaleString('ru-RU'),
      auto: false,
      result: 'Выполняется',
      duration: '—',
      shellName: item.shell,
      source: 'Вручную',
      running: true,
    }
    setLastRun(activity)
    setRunningIds(state => ({ ...state, [item.id]: true }))
    runButton(item.nativeId, revisionRef.current)
      .then(result => {
        const status = result.cancelled
          ? 'Отменено'
          : result.timedOut || result.error || result.exitCode !== 0
            ? 'Ошибка'
            : 'Успешно'
        setLastRun(current =>
          current && current.key === activity.key
            ? {
                ...activity,
                running: false,
                result: status,
                duration: (result.durationMs / 1000).toFixed(1),
                command: result.executedCommand,
                stdout: result.stdout,
                stderr: result.stderr,
                exitCode: result.exitCode,
                error: result.error,
                timedOut: result.timedOut,
              }
            : current)
      })
      .catch(e => {
        setLastRun(current =>
          current && current.key === activity.key
            ? { ...activity, running: false, result: 'Ошибка', error: String(e) }
            : current)
      })
      .finally(() => {
        setRunningIds(state => {
          const next = { ...state }
          delete next[item.id]
          return next
        })
      })
  }

  function stop(log: Log | null | undefined) {
    if (!log?.nativeId) {
      // Demo run: mark it cancelled locally.
      if (demoTimer.current) window.clearTimeout(demoTimer.current)
      setLastRun(current => (current ? { ...current, running: false, result: 'Отменено', duration: '—' } : current))
      return
    }
    cancelButton(log.nativeId).catch(() => { /* the run reports its own final state */ })
  }

  // «Примеры» дополняют панель, а не заменяют её: раньше одно нажатие
  // стирало все кнопки пользователя и раскладку.
  function restoreExamples() {
    const have = new Set(items.map(item => item.name))
    const missing = initial
      .filter(example => !have.has(example.name))
      .map((example, index) => ({
        ...example,
        id: Date.now() + index,
        nativeId: nativeApp ? crypto.randomUUID() : undefined,
        active: false,
      }))
    if (!missing.length) {
      setNotice('Все примеры уже на панели.')
      return
    }
    const next = [...items, ...missing].slice(0, 64)
    setItems(next)
    setNotice(`Добавлено примеров: ${next.length - items.length}. Существующие кнопки не изменились.`)
  }

  function update(item: Item) {
    setItems(items.some(i => i.id === item.id) ? items.map(i => (i.id === item.id ? item : i)) : [...items, item])
    close()
  }

  async function browseDir() {
    if (!nativeApp) return
    const selected = await open({ directory: true, multiple: false, title: 'Выберите рабочую папку' })
    if (typeof selected === 'string' && draft) setDraft({ ...draft, dir: selected })
  }

  function navigate(i: number) {
    go(i)
    toggle(false)
    setEdit(false)
    window.scrollTo(0, 0)
  }

  const matches = journal.filter(l => filter === 'Все' || filter === l.result)
  const newItem = !items.some(i => i.id === draft?.id)
  // Пустое поле — «без расписания»; непустое проверяет preview_cron.
  const cronReady = !draft || !draft.cron.trim() || cronOk
  const serviceLabel = service.state
    ? serviceLabels[service.state] ?? service.state
    : service.running ? 'работает' : service.installed ? 'остановлена' : 'не установлена'

  return (
    <div className={'deck ' + (menu ? 'menu-on' : '')}>
      {menu && <button className="veil" aria-label="Закрыть меню" onClick={close} />}
      <div className="rail">
        <button className="wordmark" onClick={() => navigate(0)}><span><Terminal size={24} strokeWidth={2.7} /></span>ScriptDeck</button>
        {pages.map((name, i) => {
          const Icon = symbols[i]
          return <button className={'railLink ' + (page === i ? 'chosen' : '')} key={name} onClick={() => navigate(i)}><Icon size={20} />{name}</button>
        })}
        <div className="railEnd">
          <div className="demo">
            <i className={nativeApp ? (service.running ? 'service-running' : 'service-stopped') : ''} />
            {nativeApp ? 'Локальный режим' : 'Демо-режим'}
            <span>v1.0</span>
          </div>
        </div>
      </div>

      <div className="surface">
        <div className="topline">
          <button className="hamb" onClick={() => toggle(true)}><Menu /></button>
          <h1>{page ? pages[page] : 'Панель скриптов'}</h1>
          {page === 0 && (
            <>
              <button className="control" onClick={() => setEdit(!edit)}>{edit ? <Check /> : <SlidersHorizontal />}{edit ? 'Готово' : 'Настроить'}</button>
              <button className="control gold" onClick={add} disabled={items.length >= 64}><Plus />Новая кнопка</button>
            </>
          )}
          {page === 2 && (
            <select aria-label="Статус" value={filter} onChange={e => filterBy(e.target.value)}>
              {['Все', 'Успешно', 'Ошибка', 'Отменено'].map(x => <option key={x}>{x}</option>)}
            </select>
          )}
        </div>

        {page === 0 && (
          <>
            {edit && (
              <div className="editing">
                Перетащите кнопку или нажмите на неё для редактирования.{' '}
                <label>Столбцов
                  <select value={cols} onChange={e => columns(+e.target.value)}>
                    {[1, 2, 3, 4, 5, 6, 7, 8].map(x => <option key={x}>{x}</option>)}
                  </select>
                </label>
              </div>
            )}
            <div className="pads" style={{ '--cols': cols, '--rows': rows, '--button-scale': buttonSize / 100 } as CSSProperties}>
              {items.map((item, i) => {
                const Icon = icons[item.icon]
                return (
                  <div
                    key={item.id}
                    className={'pad ' + (edit ? 'moving' : '')}
                    style={{ '--c': colors[item.icon] } as CSSProperties}
                    draggable={edit}
                    onDragStart={() => { drag.current = i }}
                    onDragOver={e => e.preventDefault()}
                    onDrop={() => {
                      if (edit && drag.current >= 0) {
                        moveItem(drag.current, i)
                        drag.current = -1
                      }
                    }}
                  >
                    <Waves n={item.icon} />
                    <button className="padFace" onClick={() => (edit ? setDraft(item) : start(item))}>
                      <Icon className="glyph" size={35} strokeWidth={1.8} />
                      <strong>{item.name}</strong>
                      <span>
                        {item.shell}
                        {item.cron && item.active && <Clock3 size={14} />}
                      </span>
                      <i>{edit ? <GripVertical size={18} /> : <Play size={15} fill="currentColor" />}</i>
                    </button>
                    {edit && (
                      // Перетаскивание недоступно с клавиатуры, поэтому в
                      // режиме правки рядом есть кнопки перемещения.
                      <span className="moveArrows">
                        <button
                          aria-label={'Переместить левее: ' + item.name}
                          disabled={i === 0}
                          onClick={() => moveItem(i, i - 1)}
                        >
                          <ChevronLeft size={16} />
                        </button>
                        <button
                          aria-label={'Переместить правее: ' + item.name}
                          disabled={i === items.length - 1}
                          onClick={() => moveItem(i, i + 1)}
                        >
                          <ChevronRight size={16} />
                        </button>
                      </span>
                    )}
                    <button className="dots" aria-label={'Изменить: ' + item.name} onClick={() => setDraft(item)}>
                      <Ellipsis size={21} />
                    </button>
                  </div>
                )
              })}
              {items.length < 64 && <button className="emptyPad" onClick={add}><Plus size={26} />Добавить кнопку</button>}
            </div>

            <div className="logTitle">
              <h2>Последний запуск</h2>
              <button onClick={() => navigate(2)}>Открыть журнал <ArrowRight size={16} /></button>
            </div>
            {lastRun || journal[0] ? (
              <div className="logBox">
                <RunDetails
                  log={(lastRun || journal[0]) as Log}
                  running={!!(lastRun || journal[0])?.running}
                  onCancel={() => stop(lastRun || journal[0])}
                />
              </div>
            ) : (
              <div className="logBox runDetails">Запусков пока нет. Запустите кнопку, чтобы увидеть команду и результат.</div>
            )}
          </>
        )}

        {page === 1 && (
          <>
            <p>
              {nativeApp
                ? service.running
                  ? 'Cron-запуски выполняет служба Windows; приложение можно закрыть.'
                  : 'Расписания сохраняются, но не выполняются, пока служба Windows не установлена и не запущена.'
                : 'Расписания в демонстрационном режиме.'}
            </p>
            {items.map(item => (
              <div className="pref" key={item.id}>
                <button onClick={() => setDraft(item)}>
                  {item.name}
                  <span>{item.cron ? `${item.cron} · ${cronSummary(item)}` : 'Задать расписание'}</span>
                  {item.active && (previews[item.id] || []).map(date => <small key={date}>{new Date(date).toLocaleString('ru-RU')}</small>)}
                </button>
                {item.cron && (
                  <button className="control" onClick={() => update({ ...item, active: !item.active })}>
                    {item.active ? <Pause /> : <Play />}
                    {item.active ? 'Приостановить' : 'Включить'}
                  </button>
                )}
              </div>
            ))}
          </>
        )}

        {page === 2 && (
          <>
            <div className="logTitle"><h2>Журнал запусков</h2></div>
            {skippedRuns > 0 && (
              <p role="status">
                {skippedRuns} записей не удалось прочитать: возможно, потерян ключ истории.
                Остальные записи показаны ниже.
              </p>
            )}
            <div className="logBox">
              <div className="entry headings">
                <span>Скрипт</span><span>Источник</span><span>Время</span><span>Длительность</span><span>Статус</span><span />
              </div>
              {matches.map(l => {
                const Icon = icons[l.icon]
                const opened = openEntry === l.key
                return (
                  <Fragment key={l.key}>
                    <button className="entry" onClick={() => setOpenEntry(opened ? null : l.key)}>
                      <span><Icon size={19} color={colors[l.icon]} />{l.name}</span>
                      <span>{l.auto ? <CalendarClock size={16} /> : <Hand size={16} />}{l.auto ? 'Расписание' : 'Вручную'}</span>
                      <span>{l.time}</span>
                      <span>{l.duration === '—' ? '—' : l.duration + ' с'}</span>
                      <span className={'result ' + (l.result === 'Успешно' ? 'ok' : l.result === 'Ошибка' ? 'err' : '')}><i />{l.result}</span>
                      <ChevronRight size={16} className={opened ? 'turned' : ''} />
                    </button>
                    {opened && (
                      <div className="entryDetails">
                        <RunDetails log={l} />
                      </div>
                    )}
                  </Fragment>
                )
              })}
              {!matches.length && <p>Нет запусков с этим статусом.</p>}
            </div>
          </>
        )}

        {page === 3 && (
          <>
            <div className="pref gridSettings">
              <Monitor />
              <label>Столбцов
                <select value={cols} onChange={e => columns(+e.target.value)}>
                  {[1, 2, 3, 4, 5, 6, 7, 8].map(n => <option key={n}>{n}</option>)}
                </select>
              </label>
              <label>Строк
                <select value={rows} onChange={e => setRows(+e.target.value)}>
                  {[1, 2, 3, 4, 5, 6, 7, 8].map(n => <option key={n}>{n}</option>)}
                </select>
              </label>
              <label>Размер кнопок: {buttonSize}%
                <input type="range" min="70" max="150" step="10" value={buttonSize} onChange={e => setButtonSize(+e.target.value)} />
              </label>
            </div>
            {nativeApp && (
              <>
                <div className="pref">
                  <Server />
                  Служба планировщика
                  <span>
                    Служба: {serviceLabel}
                    {service.message ? ` — ${service.message}` : ''}
                  </span>
                  {!service.installed ? (
                    <button
                      className="control gold"
                      onClick={() => installService()
                        .then(() => setNotice('Открыт запрос прав администратора. Подтвердите его, чтобы установить службу.'))
                        .catch(e => setNotice(String(e)))}
                    >
                      Установить службу
                    </button>
                  ) : (
                    <button
                      className="control"
                      onClick={() => {
                        if (confirm('Остановить и удалить фоновую службу? Панель и scripts останутся на месте.')) {
                          uninstallService()
                            .then(() => setNotice('Открыт запрос прав администратора для удаления службы.'))
                            .catch(e => setNotice(String(e)))
                        }
                      }}
                    >
                      Удалить службу
                    </button>
                  )}
                </div>
                <p>
                  Служба запускает cron-задания, даже когда окно ScriptDeck закрыто. Для установки
                  Windows запросит права администратора. Задания выполняются от низкопривилегированной
                  учётной записи службы.
                </p>
              </>
            )}
            <div className="pref">
              <TriangleAlert />
              {nativeApp
                ? 'Без запущенной службы cron-расписания не выполняются. Ручной запуск — от текущего пользователя.'
                : 'Демо-режим: команды не исполняются, настройки хранятся в браузере.'}
            </div>
            <button className="control" onClick={restoreExamples}>
              <RotateCcw />Добавить примеры
            </button>
          </>
        )}
      </div>

      {notice && (
        <div className="notice" role="status">
          <span>{notice}</span>
          {saveError && <button className="control" onClick={retrySave}>Повторить</button>}
          {saveError && <button className="control" onClick={reloadPanel}>Отменить изменения</button>}
          {conflict && <button className="control" onClick={reloadPanel}>Обновить панель</button>}
          <button aria-label="Закрыть уведомление" onClick={() => setNotice('')}>
            <X size={15} />
          </button>
        </div>
      )}

      {draft && (
        <div className="overlay" onMouseDown={e => { if (e.target === e.currentTarget) close() }}>
          <div className="dialog" role="dialog" aria-modal="true">
            <button className="close" aria-label="Закрыть" onClick={close}><X size={20} /></button>
            <form onSubmit={e => { e.preventDefault(); if (draft.name.trim() && draft.command.trim()) update(draft) }}>
              <h2>{newItem ? 'Новая кнопка' : 'Настройка кнопки'}</h2>
              <label>
                Название
                <input autoFocus required maxLength={42} value={draft.name} onChange={e => setDraft({ ...draft, name: e.target.value })} />
              </label>
              <div className="palette">
                {icons.map((Icon, i) => (
                  <button
                    key={i}
                    type="button"
                    aria-label={'Значок ' + (i + 1)}
                    style={{ color: colors[i], borderColor: draft.icon === i ? colors[i] : undefined }}
                    onClick={() => setDraft({ ...draft, icon: i })}
                  >
                    <Icon size={20} />
                  </button>
                ))}
              </div>
              <div className="pair">
                <label>
                  Интерпретатор
                  <select value={draft.shell} onChange={e => setDraft({ ...draft, shell: e.target.value as Shell })}>
                    <option>PowerShell</option>
                    <option>cmd</option>
                  </select>
                </label>
                <label>
                  Тайм-аут, с
                  <input type="number" min={1} required value={draft.timeout || ''} onChange={e => setDraft({ ...draft, timeout: +e.target.value })} />
                </label>
              </div>
              <label>
                Команда
                <textarea required rows={3} value={draft.command} onChange={e => setDraft({ ...draft, command: e.target.value })} />
              </label>
              <label>
                Рабочая папка
                <input value={draft.dir} onChange={e => setDraft({ ...draft, dir: e.target.value })} />
                {nativeApp && <button type="button" className="control" onClick={browseDir}>Обзор…</button>}
              </label>
              <CronField
                key={draft.id}
                initial={draft.cron}
                enabled={draft.active}
                onValidity={setCronOk}
                onChange={value => setDraft(current => (current ? { ...current, cron: value } : current))}
                onToggle={enabled => setDraft(current => (current ? {
                  ...current,
                  // Шаблон подставляется только по явному действию пользователя.
                  cron: enabled && !current.cron.trim() ? CRON_TEMPLATE : current.cron,
                  active: enabled,
                } : current))}
              />
              <label className="ask">
                <input type="checkbox" checked={draft.ask} onChange={e => setDraft({ ...draft, ask: e.target.checked })} />
                Подтверждать запуск
              </label>
              <div className="actions">
                {!newItem && (
                  <button
                    type="button"
                    aria-label="Удалить"
                    className="delete"
                    onClick={() => {
                      if (confirm('Удалить кнопку?')) {
                        setItems(items.filter(i => i.id !== draft.id))
                        close()
                      }
                    }}
                  >
                    <Trash2 size={19} />
                  </button>
                )}
                <button type="button" className="control" onClick={close}>Отмена</button>
                <button className="control gold" type="submit" disabled={!cronReady}>Сохранить</button>
              </div>
            </form>
          </div>
        </div>
      )}
    </div>
  )
}
