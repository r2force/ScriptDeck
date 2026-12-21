import {useEffect,useState} from 'react'
import {CRON_TEMPLATE,checkCron} from './cron'

export type CronFieldProps = {
  initial: string
  enabled: boolean
  onChange: (value: string) => void
  onToggle: (enabled: boolean) => void
}

// Поле расписания держит собственный текст, чтобы ввод пробелов не зависел от
// перерисовок диалога: значение приходит снаружи только при открытии кнопки.
export default function CronField({initial,enabled,onChange,onToggle}:CronFieldProps){
  const initialText=initial.trim()?initial:CRON_TEMPLATE
  const [text,setText]=useState(initialText)
  const check=checkCron(text)
  useEffect(()=>{if(!initial.trim())onChange(CRON_TEMPLATE)},[])
  function change(next:string){setText(next);onChange(next)}
  return <div className="cronField">
    <label>Расписание (cron)
      <input
        className={'cronInput '+(check.ok?'valid':'invalid')}
        aria-invalid={!check.ok}
        aria-describedby="cronStatus"
        spellCheck={false}
        autoComplete="off"
        placeholder={CRON_TEMPLATE}
        value={text}
        onChange={event=>change(event.target.value)}
        onBlur={()=>change(text.trim())}
      />
    </label>
    <p id="cronStatus" role="status" className={'cronState '+(check.ok?'valid':'invalid')}>
      {check.ok?'✓ Выражение корректно':'✕ '+check.message}
    </p>
    <label className="ask"><input type="checkbox" checked={enabled} onChange={event=>onToggle(event.target.checked)}/>Включено в планировщик</label>
    <small className="cronHelp">{enabled?'Служба будет запускать кнопку по этому расписанию.':'Выключено: выражение сохраняется, но служба кнопку не запускает.'} Пять полей: минута, час, день месяца, месяц, день недели. Например <code>{CRON_TEMPLATE}</code> — ежедневно в 20:00.</small>
  </div>
}
