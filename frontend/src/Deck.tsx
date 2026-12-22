import { useEffect, useRef, useState, type CSSProperties, type FormEvent } from 'react'
import { Plus, ArrowRight, Check, X, SlidersHorizontal, Menu, Terminal } from 'lucide-react'
import './deck.css'
import { open } from '@tauri-apps/plugin-dialog'
import Help from './Help'
import {
  getRuns, getRunDetails, previewCron, serviceStatus,
  mergeByKey,
  journalStatus, journalUnlock, journalLock, journalSetPassword, journalChangePassword,
  journalReset,
  type JournalStatus, type RunDetails as RunDetailsWire,
  type ServiceStatus,
} from './ipc'
import {
  pages, symbols, initial, demoJournal, Pad, RunDetails,
  logFromSummary,
  type Item, type Log,
} from './panel'
import { demoMode, nativeApp } from './runtime'
import { useDeckSync } from './useDeckSync'
import { useRuns } from './useRuns'
import SchedulePage from './pages/SchedulePage'
import JournalPage from './pages/JournalPage'
import SettingsPage from './pages/SettingsPage'
import ButtonDialog from './pages/ButtonDialog'

export default function Deck() {
  const [page, go] = useState(0)
  const [menu, toggle] = useState(false)
  const [edit, setEdit] = useState(false)
  const [journal, setJournal] = useState<Log[]>(demoMode ? demoJournal : [])
  // Сколько записей журнала не удалось расшифровать (потерян ключ, порча).
  const [skippedRuns, setSkippedRuns] = useState(0)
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

  const { runs, start, stop, ask } = useRuns({ flush, onNotice: setNotice })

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
  const newItem = !items.some(i => i.id === draft?.id)
  const ready = !nativeApp || loaded
  // Пустое поле — «без расписания»; непустое проверяет preview_cron.
  const cronReady = !draft || !draft.cron.trim() || cronOk
  // Служба не может показать запрос UAC, поэтому кнопка «от администратора»
  // не может стоять в расписании — сохранение блокируется здесь, а Rust
  // отвергает такую панель ещё раз при записи.
  const elevatedSchedule = Boolean(draft?.elevated && draft.active && draft.cron.trim())
  const canSave = cronReady && !elevatedSchedule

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
          <SchedulePage
            service={service}
            items={items}
            previews={previews}
            setDraft={setDraft}
            update={update}
          />
        )}

        {page === 2 && (
          <JournalPage
            journalState={journalState}
            matches={matches}
            skippedRuns={skippedRuns}
            openEntry={openEntry}
            journalDetails={journalDetails}
            toggleEntry={toggleEntry}
            lockJournal={lockJournal}
            unlockJournal={unlockJournal}
            unlockPassword={unlockPassword}
            setUnlockPassword={setUnlockPassword}
            unlockError={unlockError}
          />
        )}

        {page === 4 && <Help />}

        {page === 3 && (
          <SettingsPage
            cols={cols}
            columns={columns}
            rows={rows}
            setRows={setRows}
            buttonSize={buttonSize}
            setButtonSize={setButtonSize}
            journalState={journalState}
            currentPassword={currentPassword}
            setCurrentPassword={setCurrentPassword}
            newPassword={newPassword}
            setNewPassword={setNewPassword}
            repeatPassword={repeatPassword}
            setRepeatPassword={setRepeatPassword}
            resetPassword={resetPassword}
            setResetPassword={setResetPassword}
            resetRepeat={resetRepeat}
            setResetRepeat={setResetRepeat}
            passwordNotice={passwordNotice}
            saveJournalPassword={saveJournalPassword}
            changeJournalPassword={changeJournalPassword}
            forgetJournalPassword={forgetJournalPassword}
            service={service}
            setNotice={setNotice}
            ask={ask}
            restoreExamples={restoreExamples}
            ready={ready}
          />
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
        <ButtonDialog
          draft={draft}
          newItem={newItem}
          canSave={canSave}
          elevatedSchedule={elevatedSchedule}
          setDraft={setDraft}
          setItems={setItems}
          setCronOk={setCronOk}
          update={update}
          close={close}
          browseDir={browseDir}
          ask={ask}
        />
      )}
    </div>
  )
}

