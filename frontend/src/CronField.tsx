import {useEffect,useState} from 'react'
import {previewCron} from './ipc'

// Шаблон — подсказка в placeholder, а не значение: открытие диалога не должно
// назначать кнопке расписание, которого пользователь не выбирал.
export const CRON_TEMPLATE='0 20 * * *'

const nativeApp=typeof window!=='undefined' && '__TAURI_INTERNALS__' in window

export type CronFieldProps = {
  initial: string
  enabled: boolean
  onChange: (value: string) => void
  onToggle: (enabled: boolean) => void
  /** Сообщает диалогу, можно ли сохранять: истина о выражении — в Rust. */
  onValidity?: (ok: boolean) => void
}

type Check={ok:boolean;message:string}

// Поле расписания держит собственный текст, чтобы ввод пробелов не зависел от
// перерисовок диалога: значение приходит снаружи только при открытии кнопки.
// Проверка выражения не дублирует Rust: локально считается только число полей,
// окончательный ответ даёт команда preview_cron (тот же разбор, что и в службе).
export default function CronField({initial,enabled,onChange,onToggle,onValidity}:CronFieldProps){
  const [text,setText]=useState(initial)
  const [check,setCheck]=useState<Check>({ok:true,message:'Без расписания — кнопка запускается только вручную.'})

  useEffect(()=>{
    let live=true
    let timer:number|undefined
    const trimmed=text.trim()
    const fields=trimmed?trimmed.split(/\s+/).filter(Boolean):[]
    const report=(next:Check)=>{
      if(!live)return
      setCheck(next)
      onValidity?.(next.ok)
    }
    if(!fields.length){
      report({ok:true,message:'Без расписания — кнопка запускается только вручную.'})
    } else if(fields.length!==5){
      report({ok:false,message:`Нужно ровно 5 полей, сейчас ${fields.length}. Формат: минута час день месяца месяц день недели.`})
    } else if(!nativeApp){
      report({ok:true,message:'Пять полей. Полная проверка и ближайший запуск — в приложении.'})
    } else {
      // Пока Rust не ответил, выражение не подтверждено: сохранять нельзя.
      onValidity?.(false)
      timer=window.setTimeout(()=>{
        previewCron(trimmed,1).then(
          dates=>{
            const next=dates[0]
            report({ok:true,message:next?`Ближайший запуск: ${new Date(next).toLocaleString('ru-RU')}`:'Выражение корректно'})
          },
          error=>report({ok:false,message:String(error)}),
        )
      },200)
    }
    return ()=>{ live=false; if(timer)window.clearTimeout(timer) }
  },[text])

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
      {check.ok?'✓ '+check.message:'✕ '+check.message}
    </p>
    <label className="ask"><input type="checkbox" checked={enabled} disabled={!text.trim()} onChange={event=>onToggle(event.target.checked)}/>Включено в планировщик</label>
    <small className="cronHelp">{enabled?'Служба будет запускать кнопку по этому расписанию.':'Выключено: выражение сохраняется, но служба кнопку не запускает.'} Пять полей: минута, час, день месяца, месяц, день недели. Например <code>{CRON_TEMPLATE}</code> — ежедневно в 20:00.</small>
  </div>
}
