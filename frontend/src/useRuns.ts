import { useEffect, useRef, useState } from 'react'
import { confirm as nativeConfirm } from '@tauri-apps/plugin-dialog'
import { runButton, cancelButton } from './ipc'
import { nativeApp } from './runtime'
import type { Item, Log } from './panel'

interface UseRunsOptions {
  flush: () => Promise<number>
  onNotice: (message: string) => void
}

export function useRuns({ flush, onNotice }: UseRunsOptions) {
  // Запуски этой сессии по кнопке (ключ — nativeId кнопки в native-режиме):
  // одновременно выполняются разные кнопки, и у каждой свой результат и «Остановить».
  const [runs, setRuns] = useState<Record<string, Log>>({})
  const activeRunKeys = useRef<Set<string>>(new Set())
  const asking = useRef(false)
  const demoTimers = useRef<Record<string, number>>({})
  useEffect(() => () => {
    Object.values(demoTimers.current).forEach(timer => window.clearTimeout(timer))
  }, [])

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
      onNotice('Не удалось показать подтверждение: ' + String(error))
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
      onNotice(`Кнопка «${item.name}» уже выполняется. Результат появится ниже, остановить её можно кнопкой «Остановить».`)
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
      onNotice('Сначала сохраните кнопку.')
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
      onNotice('Изменения не сохранены — запуск отменён. Повторите сохранение.')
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


  return { runs, start, stop, ask }
}
