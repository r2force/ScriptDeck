// Presentational parts of the panel: shared types, the button grid helpers and
// the run details block. They are independent of the IPC layer, so Deck.tsx
// keeps only state and wiring (plan/rust/REVIEW.md, F-16).
import type { MutableRefObject } from 'react'
import {
  LayoutGrid, CalendarDays, History, Settings2, BookOpen, Terminal, DatabaseBackup,
  BrushCleaning, Globe, FolderSync, Server, HardDrive, CodeXml, Square, Play, Ellipsis,
  GripVertical, ChevronLeft, ChevronRight, Clock3, ShieldCheck,
} from 'lucide-react'
import exampleButtons from './button-examples.json'
import type { RunDetails as RunDetailsWire, RunSummary, Shell } from './ipc'

export const pages = ['Панель', 'Расписание', 'Журнал', 'Настройки', 'Справка']
export const symbols = [LayoutGrid, CalendarDays, History, Settings2, BookOpen]
export const icons = [DatabaseBackup, BrushCleaning, Globe, FolderSync, Server, HardDrive, CodeXml, Terminal]
export const colors = ['#a98aff', '#52dbbc', '#63b7ff', '#ffac61', '#ff818a', '#59d3f1', '#ee90de', '#ffcf54']

export type Item = {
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
  /// Запуск от имени администратора: Windows спросит подтверждение (UAC).
  elevated: boolean
}

export const initial: Item[] = exampleButtons.map((button, id) => ({
  ...button,
  id,
  shell: button.shell as Shell,
  elevated: false,
}))

export function cronSummary(item: Item) {
  if (!item.cron) return 'без расписания'
  return item.active ? 'включено в планировщик' : 'выключено'
}

// Journal row as the UI shows it. The command and the output of a stored
// row do not arrive with the row: they are decrypted on demand, so `Log`
// carries them only for the run that is on screen right now.
export type Log = {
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
  outputTruncated?: boolean
}

const demoTimes = ['14:32:08', '14:25:41', '14:00:00', '13:56:20', '12:11:02', '11:45:09']
const demoDurations = ['12,4', '0,8', '3,2', '1,6', '0,4', '5,9']
export const demoJournal: Log[] = [0, 2, 3, 1, 5, 6].map((n, i) => ({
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

export function Waves({ n }: { n: number }) {
  return (
    <svg className="waves" viewBox="0 0 220 110" preserveAspectRatio="none" aria-hidden="true">
      {Array.from({ length: 17 }, (_, i) => (
        <path key={i} d={`M0 ${78 + i * 2} C 76 ${112 - i * 3} 110 ${-43 + (n % 3) * 16 + i * 5} 159 ${23 + (n % 3) * 7 + i * 2} S 213 ${37 + i * 4} 245 ${-24 + i * 4}`} fill="none" stroke="currentColor" strokeWidth=".85" />
      ))}
    </svg>
  )
}

// Details shown for the run that just finished (`log.stdout`) and for a
// journal row that arrived from `get_run_details`. `details === undefined`
// means "not fetched yet" for a stored row; `null` means the record exists
// but carries no details.
export function RunDetails({ log, details, pending = false, running = false, onCancel }: {
  log: Log | null
  details?: RunDetailsWire | null
  pending?: boolean
  running?: boolean
  onCancel?: () => void
}) {
  if (!log) {
    return <div className="console">{running ? 'Подготовка запуска…' : 'Нет подробностей запуска.'}</div>
  }
  const inline = log.command || log.stdout || log.stderr
    ? {
        command: log.command || '',
        executedCommand: '',
        workingDir: '',
        stdout: log.stdout || '',
        stderr: log.stderr || '',
        outputTruncated: !!log.outputTruncated,
      }
    : null
  const shown = details === undefined ? inline : details
  const output = shown
    ? [
        shown.stdout && `STDOUT:\n${shown.stdout}${shown.outputTruncated ? '\n… вывод сокращён' : ''}`,
        shown.stderr && `STDERR:\n${shown.stderr}`,
        log.error && `Ошибка: ${log.error}`,
      ].filter(Boolean).join('\n\n')
    : ''
  return (
    <section className="runDetails">
      <dl>
        <dt>Кнопка</dt><dd>{log.name}</dd>
        {shown?.command && (<><dt>Команда</dt><dd><code>{shown.command}</code></dd></>)}
        {shown?.executedCommand && shown.executedCommand !== shown.command && (
          <><dt>Выполнено</dt><dd><code>{shown.executedCommand}</code></dd></>
        )}
        {shown?.workingDir && (<><dt>Рабочая папка</dt><dd><code>{shown.workingDir}</code></dd></>)}
        <dt>Интерпретатор</dt><dd>{log.shellName || '—'}</dd>
        <dt>Источник</dt><dd>{log.source || (log.auto ? 'Расписание' : 'Вручную')}</dd>
        <dt>Запуск</dt><dd>{log.time}</dd>
        <dt>Код выхода</dt><dd>{running ? 'Выполняется…' : log.exitCode ?? '—'}</dd>
        <dt>Длительность</dt><dd>{running ? 'Выполняется…' : log.duration === '—' ? '—' : `${log.duration} с`}</dd>
      </dl>
      <h3>Вывод команды</h3>
      <pre>
        {running
          ? 'Ожидание вывода…'
          : output ||
            (pending
              ? 'Расшифровываем запись…'
              : 'У этой записи нет сохранённых подробностей: она создана до того, как журнал начал хранить команду и вывод.')}
      </pre>
      {running && onCancel && (
        <button className="control" onClick={onCancel}><Square />Остановить</button>
      )}
    </section>
  )
}

export function logFromSummary(row: RunSummary, items: Item[]): Log {
  const item = items.find(candidate => candidate.nativeId === row.buttonId)
  const result = row.cancelled
    ? 'Отменено'
    : row.timedOut || row.error || row.exitCode !== 0
      ? 'Ошибка'
      : 'Успешно'
  return {
    key: row.id || `${row.buttonId}-${row.startedAt}`,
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
  }
}

// Канонический отпечаток панели: по нему решается, нужна ли запись вообще.
// Благодаря ему загрузка панели не пишет файл, а ревизия не растёт на старте.
export function panelSignature(columns: number, rows: number, size: number, items: Item[]) {
  return JSON.stringify([
    columns, rows, size,
    items.map(i => [i.nativeId ?? '', i.name, i.icon, i.color, i.shell, i.command,
      i.dir, i.timeout, i.ask, i.cron, i.active, i.elevated]),
  ])
}

export const serviceLabels: Record<string, string> = {
  missing: 'не установлена',
  stopped: 'остановлена',
  startPending: 'запускается',
  stopPending: 'останавливается',
  running: 'работает',
  paused: 'на паузе',
  error: 'неизвестное состояние',
}

/// One button of the panel. Drag-and-drop is mouse-only, so the same order
/// can be changed from the keyboard in edit mode (F-16).
export function Pad({
  item,
  index,
  count,
  edit,
  dragging,
  onStart,
  onEdit,
  onMove,
}: {
  item: Item
  index: number
  count: number
  edit: boolean
  dragging: MutableRefObject<number>
  onStart: (item: Item) => void
  onEdit: (item: Item) => void
  onMove: (from: number, to: number) => void
}) {
  const Icon = icons[item.icon] ?? icons[icons.length - 1]
  // Цвет карточки — из поля `color` (оно сохраняется в deck.json), а не из номера значка.
  const cardColor = (item.color >= 0 && item.color < colors.length) ? colors[item.color] : colors[0]
  return (
    <div
      className={'pad ' + (edit ? 'moving' : '')}
      style={{ '--c': cardColor } as React.CSSProperties}
      draggable={edit}
      onDragStart={() => { dragging.current = index }}
      onDragOver={event => event.preventDefault()}
      onDrop={() => {
        if (edit && dragging.current >= 0) {
          onMove(dragging.current, index)
          dragging.current = -1
        }
      }}
    >
      <Waves n={item.icon} />
      <button className="padFace" onClick={() => (edit ? onEdit(item) : onStart(item))}>
        <Icon className="glyph" size={35} strokeWidth={1.8} />
        <strong>{item.name}</strong>
        <span>
          {item.shell}
          {item.elevated && (
            <span className="adminBadge" title="Запуск от имени администратора">
              <ShieldCheck size={14} />
              админ
            </span>
          )}
          {item.cron && item.active && <Clock3 size={14} />}
        </span>
        <i>{edit ? <GripVertical size={18} /> : <Play size={15} fill="currentColor" />}</i>
      </button>
      {edit && (
        <span className="moveArrows">
          <button
            aria-label={'Переместить левее: ' + item.name}
            disabled={index === 0}
            onClick={() => onMove(index, index - 1)}
          >
            <ChevronLeft size={16} />
          </button>
          <button
            aria-label={'Переместить правее: ' + item.name}
            disabled={index === count - 1}
            onClick={() => onMove(index, index + 1)}
          >
            <ChevronRight size={16} />
          </button>
        </span>
      )}
      <button className="dots" aria-label={'Изменить: ' + item.name} onClick={() => onEdit(item)}>
        <Ellipsis size={21} />
      </button>
    </div>
  )
}
