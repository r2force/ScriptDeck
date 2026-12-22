import { Pause, Play } from 'lucide-react'
import { cronSummary, type Item } from '../panel'
import type { ServiceStatus } from '../ipc'
import { nativeApp } from '../runtime'

interface SchedulePageProps {
  service: ServiceStatus
  items: Item[]
  previews: Record<number, string[]>
  setDraft: (item: Item) => void
  update: (item: Item) => void
}

export default function SchedulePage({ service, items, previews, setDraft, update }: SchedulePageProps) {
  return (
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
  )
}
