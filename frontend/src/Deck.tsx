import { Fragment, useEffect, useRef, useState, type CSSProperties, type FormEvent } from 'react'
import {
  Play, Plus, ArrowRight, Check, X, Hand, CalendarClock, ChevronRight, SlidersHorizontal,
  Trash2, Pause, Menu, Monitor, RotateCcw, TriangleAlert, Terminal, Server, Lock, LockOpen,
} from 'lucide-react'
import './deck.css'
import { open, confirm as nativeConfirm } from '@tauri-apps/plugin-dialog'
import CronField, { CRON_TEMPLATE } from './CronField'
import Help from './Help'
import {
  getRuns, getRunDetails, runButton, cancelButton, previewCron, serviceStatus,
  installService, uninstallService, mergeByKey,
  journalStatus, journalUnlock, journalLock, journalSetPassword, journalChangePassword,
  journalReset,
  type JournalStatus, type RunDetails as RunDetailsWire,
  type ServiceStatus, type Shell,
} from './ipc'
import {
  pages, symbols, icons, colors, initial, demoJournal, cronSummary, Pad, RunDetails,
  logFromSummary, serviceLabels,
  type Item, type Log,
} from './panel'
import { demoMode, nativeApp } from './runtime'
import { useDeckSync } from './useDeckSync'

export default function Deck() {
  const [page, go] = useState(0)
  const [menu, toggle] = useState(false)
  const [edit, setEdit] = useState(false)
  const [journal, setJournal] = useState<Log[]>(demoMode ? demoJournal : [])
  // Сколько записей журнала не удалось расшифровать (потерян ключ, порча).
  const [skippedRuns, setSkippedRuns] = useState(0)
  // Запуски этой сессии по кнопке (ключ — nativeId кнопки в native-режиме):
  // одновременно выполняются разные кнопки, и у каждой свой результат и «Остановить».
  const [runs, setRuns] = useState<Record<string, Log>>({})
  const activeRunKeys = useRef<Set<string>>(new Set())
  const [openEntry, setOpenEntry] = useState<string | null>(null)
  const [draft, setDraft] = useState<Item | null>(null)
  const [filter, filterBy] = useState('Все')
  const [notice, setNotice] = useState('')
  const {
    items, setItems, itemsRef,
    grid: { cols, rows, buttonSize },
    setCols: columns, setRows, setButtonSize,
    loaded, recovered, saveError, conflict,
    flush, reload: reloadPanel, retry: retrySave,
    discardChanges, moveItem,
  } = useDeckSync(setNotice)
  // Валидность черновика расписания сообщает CronField: проверяет её Rust
  // через preview_cron, поэтому второго валидатора в UI нет.
  const [cronOk, setCronOk] = useState(true)
  const [previews, setPreviews] = useState<Record<number, string[]>>({})
  const [service, setService] = useState<ServiceStatus>({ installed: false, running: false })
  // Журнал зашифрован паролем: пока ключа нет, список записей пуст, а
  // подробности расшифровать нельзя.
  const emptyJournalStatus: JournalStatus = {
    password: false, legacy: false, unlocked: false, pending: 0, error: null,
  }
  const [journalState, setJournalState] = useState<JournalStatus>(emptyJournalStatus)
  const [unlockPassword, setUnlockPassword] = useState('')
  const [unlockError, setUnlockError] = useState('')
  // Расшифрованные подробности по ключу записи: undefined — ещё не читали,
  // null — у записи их нет.
  const [journalDetails, setJournalDetails] = useState<Record<string, RunDetailsWire | null>>({})
  const [currentPassword, setCurrentPassword] = useState('')
  const [newPassword, setNewPassword] = useState('')
  const [repeatPassword, setRepeatPassword] = useState('')
  // Сброс по ссылке «Забыли пароль?» хранит свои поля отдельно от формы смены:
  // иначе ввод пароля в одну форму незримо заполнял поля в другой.
  const [resetPassword, setResetPassword] = useState('')
  const [resetRepeat, setResetRepeat] = useState('')
  const [passwordNotice, setPasswordNotice] = useState('')

  const drag = useRef(-1)
  const asking = useRef(false)
  const demoTimers = useRef<Record<string, number>>({})
  useEffect(() => () => {
    Object.values(demoTimers.current).forEach(timer => window.clearTimeout(timer))
  }, [])

  // Состояние журнала: заперт ли он, сколько запусков ждут пароля. Пароль
  // в памяти процесса, поэтому опрос дешёвый и без расшифровки.
  useEffect(() => {
    if (!nativeApp || !loaded) return
    let live = true
    const refresh = () => {
      journalStatus()
        .then(status => { if (live) setJournalState(status) })
        .catch(() => {})
    }
    refresh()
    const timer = window.setInterval(refresh, 2000)
    return () => { live = false; window.clearInterval(timer) }
  }, [loaded])

  // Список журнала читается только при открытом журнале: без ключа бэкенд
  // возвращает пустую страницу с locked: true.
  useEffect(() => {
    if (!nativeApp || !loaded || !journalState.unlocked) return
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
  }, [loaded, journalState.unlocked])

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

  // --- Журнал: пароль и расшифровка -------------------------------------

  function unlockJournal(event: FormEvent) {
    event.preventDefault()
    // Пустой пароль допустим только для журнала, который ещё не защищён
    // паролем (старый ключевой файл): иначе кнопка заблокирована.
    setUnlockError('')
    journalUnlock(unlockPassword)
      .then(status => {
        setJournalState(status)
        setUnlockPassword('')
        setDetails({})
      })
      .catch(error => setUnlockError(String(error)))
  }

  function lockJournal() {
    journalLock()
      .then(status => { setJournalState(status); setJournal([]); setDetails({}) })
      .catch(error => setNotice(String(error)))
  }

  function setDetails(map: Record<string, RunDetailsWire | null>) {
    setJournalDetails(() => map)
  }

  // Подробности читаются по одному разу на запись: они расшифровываются на
  // бэкенде, показываются по требованию и остаются в памяти окна.
  function toggleEntry(log: Log) {
    if (openEntry === log.key) {
      setOpenEntry(null)
      return
    }
    setOpenEntry(log.key)
    if (journalDetails[log.key] !== undefined) return
    getRunDetails(log.key)
      .then(details => setJournalDetails(current => ({ ...current, [log.key]: details })))
      .catch(() => setJournalDetails(current => ({ ...current, [log.key]: null })))
  }

  function applyJournalStatus(status: JournalStatus) {
    setJournalState(status)
    if (status.unlocked) {
      // После разблокировки ждавшие запуски уже записаны бэкендом.
      setNotice('')
    }
  }

  function saveJournalPassword(event: FormEvent) {
    event.preventDefault()
    setPasswordNotice('')
    journalSetPassword(newPassword)
      .then(status => {
        applyJournalStatus(status)
        setNewPassword('')
        setRepeatPassword('')
        setPasswordNotice('Пароль журнала задан. Команды и вывод запусков теперь шифруются им.')
      })
      .catch(error => setPasswordNotice(String(error)))
  }

  function changeJournalPassword(event: FormEvent) {
    event.preventDefault()
    setPasswordNotice('')
    journalChangePassword(currentPassword, newPassword)
      .then(status => {
        applyJournalStatus(status)
        setCurrentPassword('')
        setNewPassword('')
        setRepeatPassword('')
        setPasswordNotice('Пароль журнала изменён. Старые записи остались читаемыми.')
      })
      .catch(error => setPasswordNotice(String(error)))
  }

  async function forgetJournalPassword(event: FormEvent) {
    event.preventDefault()
    if (!(await ask('Сбросить пароль журнала? Все записи журнала будут удалены: старый ключ восстановить нельзя.'))) {
      return
    }
    setPasswordNotice('')
    journalReset(resetPassword)
      .then(status => {
        applyJournalStatus(status)
        setJournal([])
        setDetails({})
        setResetPassword('')
        setResetRepeat('')
        setPasswordNotice('Журнал сброшен: записи удалены, задан новый пароль.')
      })
      .catch(error => setPasswordNotice(String(error)))
  }

  useEffect(() => {
    const esc = (e: KeyboardEvent) => { if (e.key === 'Escape') close() }
    window.addEventListener('keydown', esc)
    return () => window.removeEventListener('keydown', esc)
  }, [])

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
      elevated: false,
    })
  }

  // tauri-plugin-dialog подменяет window.confirm асинхронной функцией: `!confirm()`
  // всегда false, и действие выполнялось без ответа пользователя.
  async function ask(message: string): Promise<boolean> {
    if (asking.current) return false
    asking.current = true
    try {
      return nativeApp
        ? await nativeConfirm(message, { title: 'ScriptDeck', kind: 'warning' })
        : window.confirm(message)
    } catch (error) {
      setNotice('Не удалось показать подтверждение: ' + String(error))
      return false
    } finally {
      asking.current = false
    }
  }

  function runSlotKey(item: Item) {
    return item.nativeId ?? `item-${item.id}`
  }

  function putRun(slot: string, log: Log) {
    setRuns(current => ({ ...current, [slot]: log }))
  }

  // Runs never open a dialog: the result appears inline in the panel
  // (user complaint 3), the journal keeps the encrypted summary.
  async function start(item: Item) {
    const slot = runSlotKey(item)
    // N-08: нажатие на выполняющуюся кнопку не молчит: сообщаем пользователю,
    // что запуск уже идёт, и не отправляем повторный run_button.
    // Проверка по ref срабатывает и на два быстрых клика подряд до перерисовки.
    if (activeRunKeys.current.has(slot)) {
      setNotice(`Кнопка «${item.name}» уже выполняется. Результат появится ниже, остановить её можно кнопкой «Остановить».`)
      return
    }
    if (!nativeApp) {
      activeRunKeys.current.add(slot)
      if (item.ask && !(await ask(`Запустить «${item.name}»?`))) {
        activeRunKeys.current.delete(slot)
        return
      }
      const stamp = `${Date.now()}-${Math.random().toString(36).slice(2)}`
      const activity: Log = {
        key: `demo-run-${stamp}`,
        nativeId: item.nativeId,
        name: item.name,
        icon: item.icon,
        time: new Date().toLocaleString('ru-RU'),
        auto: false,
        result: 'Выполняется',
        duration: '—',
        shellName: item.shell,
        source: 'Вручную',
        command: item.command,
        running: true,
      }
      putRun(slot, activity)
      if (demoTimers.current[slot]) window.clearTimeout(demoTimers.current[slot])
      demoTimers.current[slot] = window.setTimeout(() => {
        setRuns(current =>
          current[slot]?.key === activity.key
            ? { ...current, [slot]: { ...activity, running: false, result: 'Успешно', duration: '2,0', exitCode: 0, stdout: 'Демонстрационный запуск', stderr: '' } }
            : current)
        activeRunKeys.current.delete(slot)
      }, 2000)
      return
    }
    if (!item.nativeId) {
      setNotice('Сначала сохраните кнопку.')
      return
    }
    activeRunKeys.current.add(slot)
    if (item.ask && !(await ask(`Запустить «${item.name}»?`))) {
      activeRunKeys.current.delete(slot)
      return
    }
    const stamp = `${Date.now()}-${Math.random().toString(36).slice(2)}`
    // Запускается только подтверждённая версия: пока запись в пути, ждём её,
    // а после отказа запуск отменяется, чтобы не исполнить прежнюю команду.
    let confirmedRevision: number
    try {
      confirmedRevision = await flush()
    } catch {
      /* текст ошибки уже показан баннером */
      activeRunKeys.current.delete(slot)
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
      command: item.command,
      running: true,
    }
    putRun(slot, activity)
    runButton(item.nativeId, confirmedRevision)
      .then(result => {
        const status = result.cancelled
          ? 'Отменено'
          : result.timedOut || result.error || result.exitCode !== 0
            ? 'Ошибка'
            : 'Успешно'
        // Обновляем только слот ЭТОЙ кнопки и только наш запуск в нём: параллельный
        // запуск другой кнопки хранится в своём слоте и не затирается.
        setRuns(current =>
          current[slot]?.key === activity.key
            ? {
                ...current,
                [slot]: {
                  ...activity,
                  running: false,
                  result: status,
                  duration: (result.durationMs / 1000).toFixed(1),
                  command: result.executedCommand,
                  stdout: result.stdout,
                  stderr: result.stderr,
                  outputTruncated: result.outputTruncated,
                  exitCode: result.exitCode,
                  error: result.error,
                  timedOut: result.timedOut,
                },
              }
            : current)
      })
      .catch(e => {
        setRuns(current =>
          current[slot]?.key === activity.key
            ? { ...current, [slot]: { ...activity, running: false, result: 'Ошибка', error: String(e) } }
            : current)
      })
      .finally(() => {
        activeRunKeys.current.delete(slot)
      })
  }

  function stop(log: Log | null | undefined) {
    if (!log) return
    if (!log.nativeId) {
      // Demo run: cancel only the run the button belongs to.
      setRuns(current => {
        const entry = Object.entries(current).find(([, value]) => value.key === log.key)
        if (!entry) return current
        const [slot, currentLog] = entry
        if (demoTimers.current[slot]) {
          window.clearTimeout(demoTimers.current[slot])
          delete demoTimers.current[slot]
        }
        activeRunKeys.current.delete(slot)
        return { ...current, [slot]: { ...currentLog, running: false, result: 'Отменено', duration: '—' } }
      })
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

  function update(draftItem: Item) {
    const item = { ...draftItem, cron: draftItem.cron.trim() }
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
  // Пароль журнала повторён верно и не пуст — иначе кнопки задания пароля
  // не активны.
  const passwordReady = newPassword.length >= 4 && newPassword === repeatPassword
  const resetReady = resetPassword.length >= 4 && resetPassword === resetRepeat
  const newItem = !items.some(i => i.id === draft?.id)
  const ready = !nativeApp || loaded
  // Пустое поле — «без расписания»; непустое проверяет preview_cron.
  const cronReady = !draft || !draft.cron.trim() || cronOk
  // Служба не может показать запрос UAC, поэтому кнопка «от администратора»
  // не может стоять в расписании — сохранение блокируется здесь, а Rust
  // отвергает такую панель ещё раз при записи.
  const elevatedSchedule = Boolean(draft?.elevated && draft.active && draft.cron.trim())
  const canSave = cronReady && !elevatedSchedule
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
              <button className="control gold" onClick={add} disabled={!ready || items.length >= 64}><Plus />Новая кнопка</button>
            </>
          )}
          {page === 2 && (
            <select aria-label="Статус" value={filter} onChange={e => filterBy(e.target.value)}>
              {['Все', 'Успешно', 'Ошибка', 'Отменено'].map(x => <option key={x}>{x}</option>)}
            </select>
          )}
        </div>

        {recovered && (
          <p role="alert">
            Панель восстановлена из резервной копии: основной файл панели повреждён.
            Расписания службы не выполняются, пока вы не сохраните панель.
          </p>
        )}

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
              {items.map((item, i) => (
                <Pad
                  key={item.id}
                  item={item}
                  index={i}
                  count={items.length}
                  edit={edit}
                  dragging={drag}
                  onStart={start}
                  onEdit={setDraft}
                  onMove={moveItem}
                />
              ))}
              {ready && items.length < 64 && <button className="emptyPad" onClick={add}><Plus size={26} />Добавить кнопку</button>}
            </div>

            <div className="logTitle">
              <h2>{Object.keys(runs).length > 1 ? 'Запуски' : 'Последний запуск'}</h2>
              <button onClick={() => navigate(2)}>Открыть журнал <ArrowRight size={16} /></button>
            </div>
            {Object.keys(runs).length > 0 ? (
              Object.entries(runs).map(([slot, log]) => (
                <div className="logBox" key={log.key} style={{ marginBottom: 12 }} data-run-slot={slot}>
                  <RunDetails
                    log={log}
                    running={!!log.running}
                    onCancel={() => stop(log)}
                  />
                </div>
              ))
            ) : journal[0] ? (
              <div className="logBox">
                <RunDetails log={journal[0]} running={false} />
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
            {service.message && <p role="status">{service.message}</p>}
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
            <div className="logTitle">
              <h2>Журнал запусков</h2>
              {nativeApp && journalState.unlocked && (
                <button className="control" onClick={lockJournal}><Lock />Заблокировать</button>
              )}
            </div>
            {nativeApp && !journalState.unlocked ? (
              <form className="journalGate" onSubmit={unlockJournal}>
                <Lock size={28} />
                <h3>Журнал зашифрован</h3>
                {journalState.password ? (
                  <p>
                    Команда, рабочая папка и вывод каждого запуска хранятся только в
                    зашифрованном виде. Введите пароль журнала, чтобы прочитать записи.
                  </p>
                ) : journalState.legacy ? (
                  <p>
                    Журнал зашифрован ключом из файла и пока открывается без пароля.
                    Откройте его и задайте пароль в «Настройках» — старые записи останутся.
                  </p>
                ) : (
                  <p>
                    Пароль журнала не задан, поэтому журнал не ведётся. Задайте пароль
                    в «Настройках»: им шифруются команды и вывод запусков.
                  </p>
                )}
                <label>Пароль журнала
                  <input
                    type="password"
                    autoComplete="current-password"
                    value={unlockPassword}
                    onChange={e => setUnlockPassword(e.target.value)}
                  />
                </label>
                <button
                  className="control gold"
                  type="submit"
                  disabled={journalState.password && !unlockPassword}
                >
                  <LockOpen />Открыть журнал
                </button>
                {journalState.pending > 0 && (
                  <p role="status">
                    {journalState.pending} запусков готовы, но ждут пароля: они запишутся в
                    журнал сразу после разблокировки.
                  </p>
                )}
                {unlockError && <p role="alert">{unlockError}</p>}
              </form>
            ) : (
              <>
                {skippedRuns > 0 && (
                  <p role="status">
                    {skippedRuns} записей не удалось прочитать: возможно, журнал сбросили
                    и записи остались от старого ключа. Остальные записи показаны ниже.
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
                        <button className="entry" onClick={() => toggleEntry(l)}>
                          <span><Icon size={19} color={colors[l.icon]} />{l.name}</span>
                          <span>{l.auto ? <CalendarClock size={16} /> : <Hand size={16} />}{l.auto ? 'Расписание' : 'Вручную'}</span>
                          <span>{l.time}</span>
                          <span>{l.duration === '—' ? '—' : l.duration + ' с'}</span>
                          <span className={'result ' + (l.result === 'Успешно' ? 'ok' : l.result === 'Ошибка' ? 'err' : '')}><i />{l.result}</span>
                          <ChevronRight size={16} className={opened ? 'turned' : ''} />
                        </button>
                        {opened && (
                          <div className="entryDetails">
                            {l.nativeId ? (
                              <RunDetails
                                log={l}
                                details={journalDetails[l.key]}
                                pending={journalDetails[l.key] === undefined}
                              />
                            ) : (
                              <RunDetails log={l} />
                            )}
                          </div>
                        )}
                      </Fragment>
                    )
                  })}
                  {!matches.length && <p>Нет запусков с этим статусом.</p>}
                </div>
              </>
            )}
          </>
        )}

        {page === 4 && <Help />}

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
                <section className="journalCard" aria-labelledby="journalEncryptionTitle">
                  <div className="journalCardHead">
                    <span className="journalCardIcon" aria-hidden="true"><Lock size={20} /></span>
                    <div className="journalCardIntro">
                      <h3 className="journalCardTitle" id="journalEncryptionTitle">Шифрование журнала</h3>
                      <p className="journalCardText">
                        {journalState.password
                          ? 'Журнал защищён паролем: команда, рабочая папка и вывод каждого запуска хранятся зашифрованными.'
                          : journalState.legacy
                            ? 'Журнал пока зашифрован ключом из файла. Задайте пароль — старые записи останутся читаемыми.'
                            : 'Пароль не задан, журнал не ведётся. Пароль нужен и службе: без него она не устанавливается.'}
                      </p>
                    </div>
                    <span className={'journalStatePill' + (journalState.password ? ' ok' : '')}>
                      {journalState.password ? 'Пароль задан' : 'Пароль не задан'}
                    </span>
                  </div>

                  <div className="journalCardBody">
                    {!journalState.password ? (
                      <form className="journalForm" onSubmit={saveJournalPassword}>
                        <div className="passwordPair">
                          <label>Новый пароль
                            <input
                              type="password"
                              autoComplete="new-password"
                              value={newPassword}
                              onChange={e => setNewPassword(e.target.value)}
                            />
                          </label>
                          <label>Повтор пароля
                            <input
                              type="password"
                              autoComplete="new-password"
                              value={repeatPassword}
                              onChange={e => setRepeatPassword(e.target.value)}
                            />
                          </label>
                        </div>
                        <div className="passwordActions">
                          <button className="control gold" type="submit" disabled={!passwordReady}>
                            <Lock />Задать пароль
                          </button>
                        </div>
                        <p className="passwordHint">
                          Пароль не хранится на диске: им выводится ключ журнала. Забытый пароль
                          восстановить нельзя — останется только сбросить журнал.
                        </p>
                      </form>
                    ) : (
                      <>
                        <form className="journalForm" onSubmit={changeJournalPassword}>
                          <label className="currentPasswordField">Текущий пароль
                            <input
                              type="password"
                              autoComplete="current-password"
                              value={currentPassword}
                              onChange={e => setCurrentPassword(e.target.value)}
                            />
                          </label>
                          <div className="passwordPair">
                            <label>Новый пароль
                              <input
                                type="password"
                                autoComplete="new-password"
                                value={newPassword}
                                onChange={e => setNewPassword(e.target.value)}
                              />
                            </label>
                            <label>Повтор нового пароля
                              <input
                                type="password"
                                autoComplete="new-password"
                                value={repeatPassword}
                                onChange={e => setRepeatPassword(e.target.value)}
                              />
                            </label>
                          </div>
                          <div className="passwordActions">
                            <button
                              className="control"
                              type="submit"
                              disabled={!currentPassword || !passwordReady}
                            >
                              <Lock />Сменить пароль
                            </button>
                          </div>
                          <p className="passwordHint">
                            Не меньше 4 символов; новый пароль и его повтор должны совпадать.
                            Старые записи останутся читаемыми.
                          </p>
                        </form>
                        <details className="passwordReset">
                          <summary>Забыли пароль?</summary>
                          <form className="journalForm resetPasswordForm" onSubmit={forgetJournalPassword}>
                            <p className="passwordResetText">
                              Сброс создаёт новый ключ, поэтому старые записи журнала удаляются
                              безвозвратно. Служба продолжит писать журнал: ключ для неё
                              запечатывается заново.
                            </p>
                            <div className="passwordPair">
                              <label>Новый пароль
                                <input
                                  type="password"
                                  autoComplete="new-password"
                                  value={resetPassword}
                                  onChange={e => setResetPassword(e.target.value)}
                                />
                              </label>
                              <label>Повтор
                                <input
                                  type="password"
                                  autoComplete="new-password"
                                  value={resetRepeat}
                                  onChange={e => setResetRepeat(e.target.value)}
                                />
                              </label>
                            </div>
                            <div className="passwordActions">
                              <button className="control" type="submit" disabled={!resetReady}>
                                Сбросить журнал и задать пароль
                              </button>
                            </div>
                          </form>
                        </details>
                      </>
                    )}
                    {passwordNotice && <p className="journalPasswordNotice" role="status">{passwordNotice}</p>}
                  </div>
                </section>
                <div className="pref">
                  <Server />
                  Служба планировщика
                  <span>
                    Служба: <code>{service.name || 'ScriptDeck'}</code> — {serviceLabel}
                    {service.message ? ` — ${service.message}` : ''}
                  </span>
                  {!service.installed ? (
                    <>
                      <button
                        className="control gold"
                        disabled={!journalState.password}
                        title={journalState.password
                          ? ''
                          : 'Сначала задайте пароль журнала: служба пишет журнал и должна уметь его читать'}
                        onClick={() => installService()
                          .then(() => setNotice('Открыт запрос прав администратора. Подтвердите его, чтобы установить службу.'))
                          .catch(e => setNotice(String(e)))}
                      >
                        Установить службу
                      </button>
                      {!journalState.password && (
                        <small role="note">
                          Установка недоступна, пока не задан пароль журнала: служба пишет
                          журнал запусков и получает тот же ключ, запечатанный для этой машины.
                        </small>
                      )}
                    </>
                  ) : (
                    <button
                      className="control"
                      onClick={async () => {
                        if (!(await ask('Остановить и удалить фоновую службу? Панель и scripts останутся на месте.'))) return
                        uninstallService()
                          .then(() => setNotice('Открыт запрос прав администратора для удаления службы.'))
                          .catch(e => setNotice(String(e)))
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
                <details>
                  <summary>Управление службой из PowerShell или cmd</summary>
                  <ul className="serviceCommands">
                    <li><code>sc queryex {service.name || 'ScriptDeck'}</code> — состояние, PID и флаги</li>
                    <li><code>sc stop {service.name || 'ScriptDeck'}</code> — остановить</li>
                    <li><code>sc delete {service.name || 'ScriptDeck'}</code> — удалить (только остановленную)</li>
                    <li><code>taskkill /PID &lt;PID&gt; /F</code> — снять зависший процесс службы</li>
                  </ul>
                  <p className="cronHelp">
                    Полные инструкции, включая порядок действий при зависшей службе, — в разделе «Справка».
                  </p>
                </details>
              </>
            )}
            <div className="pref">
              <TriangleAlert />
              {nativeApp
                ? 'Без запущенной службы cron-расписания не выполняются. Ручной запуск — от текущего пользователя.'
                : 'Демо-режим: команды не исполняются, настройки хранятся в браузере.'}
            </div>
            <button className="control" onClick={restoreExamples} disabled={!ready}>
              <RotateCcw />Добавить примеры
            </button>
          </>
        )}
      </div>

      {notice && (
        <div className="notice" role="status">
          <span>{notice}</span>
          {saveError && <button className="control" onClick={retrySave}>Повторить</button>}
          {saveError && !conflict && <button className="control" onClick={discardChanges}>Отменить изменения</button>}
          {conflict && <button className="control" onClick={reloadPanel}>Обновить панель</button>}
          <button aria-label="Закрыть уведомление" onClick={() => setNotice('')}>
            <X size={15} />
          </button>
        </div>
      )}

      {draft && (
        <div className="overlay" onMouseDown={e => { if (e.target === e.currentTarget) close() }}>
          <div className="dialog buttonDialog" role="dialog" aria-modal="true">
            <div className="dialogHeader">
              <h2>{newItem ? 'Новая кнопка' : 'Настройка кнопки'}</h2>
              <button type="button" className="close" aria-label="Закрыть" onClick={close}><X size={20} /></button>
            </div>
            <form className="buttonForm" onSubmit={e => { e.preventDefault(); if (draft.name.trim() && draft.command.trim()) update(draft) }}>
              <div className="scriptPane">
                <label className="commandField">
                  Команда
                  <textarea
                    className="commandEditor"
                    required
                    rows={12}
                    spellCheck={false}
                    autoComplete="off"
                    value={draft.command}
                    onChange={e => setDraft({ ...draft, command: e.target.value })}
                  />
                </label>
                <div className="scriptMeta">
                  <span>{draft.shell}</span>
                  <span>{draft.command ? draft.command.split('\n').length : 0} стр.</span>
                </div>
              </div>
              <div className="buttonSettings">
                <label>
                  Название
                  <input autoFocus required maxLength={42} value={draft.name} onChange={e => setDraft({ ...draft, name: e.target.value })} />
                </label>
                <div className="paletteBlock">
                  <div className="paletteCaption">Значок</div>
                  <div className="palette">
                    {icons.map((Icon, i) => (
                      <button
                        key={i}
                        type="button"
                        aria-label={'Значок ' + (i + 1)}
                        style={{ color: colors[draft.color] ?? colors[0], borderColor: draft.icon === i ? (colors[draft.color] ?? colors[0]) : undefined }}
                        onClick={() => setDraft({ ...draft, icon: i })}
                      >
                        <Icon size={20} />
                      </button>
                    ))}
                  </div>
                </div>
                <div className="paletteBlock">
                  <div className="paletteCaption">Цвет</div>
                  <div className="palette colorPalette" aria-label="Цвет кнопки">
                    {colors.map((c, i) => (
                      <button
                        key={i}
                        type="button"
                        aria-label={'Цвет кнопки ' + (i + 1)}
                        style={{ backgroundColor: c, borderColor: draft.color === i ? '#ffffff' : undefined }}
                        onClick={() => setDraft({ ...draft, color: i })}
                      />
                    ))}
                  </div>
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
                    <input type="number" min={1} max={86400} required value={draft.timeout || ''} onChange={e => setDraft({ ...draft, timeout: +e.target.value })} />
                  </label>
                </div>
                <div className="fieldWithButton">
                  <label>
                    Рабочая папка
                    <input value={draft.dir} onChange={e => setDraft({ ...draft, dir: e.target.value })} />
                  </label>
                  {nativeApp && <button type="button" className="control" onClick={browseDir}>Обзор…</button>}
                </div>
              </div>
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
              <div className="dialogFlags">
                <label className="ask">
                  <input type="checkbox" checked={draft.ask} onChange={e => setDraft({ ...draft, ask: e.target.checked })} />
                  Подтверждать запуск
                </label>
                <label className="ask">
                  <input
                    type="checkbox"
                    checked={draft.elevated}
                    onChange={e => setDraft({ ...draft, elevated: e.target.checked })}
                  />
                  Запускать от имени администратора
                </label>
              </div>
              {(draft.elevated || elevatedSchedule) && (
                <div className="dialogNotes">
                  {draft.elevated && (
                    <p className="cronHelp" role="note">
                      Windows покажет запрос прав (UAC) при каждом запуске; если вы не администратор,
                      потребуется ввести пароль администратора. Вывод команды собирается из временных
                      файлов, поэтому кнопку с правами нельзя запускать по расписанию службы и её
                      дочерние процессы не снимаются вместе с ней.
                    </p>
                  )}
                  {elevatedSchedule && (
                    <p className="cronHelp" role="alert">
                      Кнопку «от администратора» нельзя включить в расписание службы: служба не может
                      показать запрос UAC. Снимите галочку «Включено в планировщик» или отключите запуск
                      от администратора.
                    </p>
                  )}
                </div>
              )}
              <div className="actions">
                {!newItem && (
                  <button
                    type="button"
                    aria-label="Удалить"
                    className="delete"
                    onClick={async () => {
                      const id = draft.id
                      if (!(await ask('Удалить кнопку?'))) return
                      setItems(current => current.filter(i => i.id !== id))
                      close()
                    }}
                  >
                    <Trash2 size={19} />
                  </button>
                )}
                <button type="button" className="control" onClick={close}>Отмена</button>
                <button className="control gold" type="submit" disabled={!canSave}>Сохранить</button>
              </div>
            </form>
          </div>
        </div>
      )}
    </div>
  )
}

