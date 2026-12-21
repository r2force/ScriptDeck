import {useEffect,useRef,useState,type CSSProperties} from 'react'
import {LayoutGrid,CalendarDays,History,Settings2,Terminal,DatabaseBackup,BrushCleaning,Globe,FolderSync,Server,HardDrive,CodeXml,Play,Plus,Ellipsis,ArrowRight,Check,X,Clock3,Hand,CalendarClock,ChevronRight,SlidersHorizontal,Trash2,GripVertical,Pause,Square,Menu,Monitor,RotateCcw,TriangleAlert} from 'lucide-react'
import './deck.css'
import { invoke } from '@tauri-apps/api/core'
import exampleButtons from './button-examples.json'
import { open } from '@tauri-apps/plugin-dialog'
import CronField from './CronField'
import { CRON_TEMPLATE, checkCron } from './cron'
const nativeApp = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window
const pages=['Панель','Расписание','Журнал','Настройки']
const symbols=[LayoutGrid,CalendarDays,History,Settings2]
const icons=[DatabaseBackup,BrushCleaning,Globe,FolderSync,Server,HardDrive,CodeXml,Terminal]
const colors=['#a98aff','#52dbbc','#63b7ff','#ffac61','#ff818a','#59d3f1','#ee90de','#ffcf54']
const initial=exampleButtons.map((button,id)=>({...button,id}))
type Item=typeof initial[number] & {nativeId?:string}
const history=[0,2,3,1,5,6].map((n,i)=>({item:initial[n],time:['14:32:08','14:25:41','14:00:00','13:56:20','12:11:02','11:45:09'][i],auto:i===2,result:i===2?'Ошибка':'Успешно',duration:['12,4','0,8','3,2','1,6','0,4','5,9'][i]}))
type Log=typeof history[number] & {command?:string;shellName?:string;source?:string;stdout?:string;stderr?:string;exitCode?:number|null;startedAt?:string;error?:string|null}
type DeckButtonDto={id:string;name:string;icon:number;color:number;shell:string;command:string;workingDir:string;timeoutSeconds:number;confirm:boolean;cron:string|null;enabled:boolean}
type DeckDto={version:number;columns:number;rows:number;buttonSize:number;buttons:DeckButtonDto[]}
type DeckStateDto={revision:string;deck:DeckDto}
type ServiceStateDto={installed:boolean;running:boolean;state?:string}
type Snapshot={cols:number;rows:number;buttonSize:number;items:Item[]}
const serviceText:Record<string,string>={notInstalled:'Не установлена',stopped:'Установлена, но остановлена',startPending:'Запускается…',stopPending:'Останавливается…',running:'Работает в фоне',paused:'Приостановлена',unknown:'Состояние неизвестно'}
function serviceLabel(service:ServiceStateDto){const key=service.state??(service.running?'running':service.installed?'stopped':'notInstalled');return serviceText[key]||serviceText.unknown}
function serviceBusy(service:ServiceStateDto){return service.state==='startPending'||service.state==='stopPending'}
function errorText(error:unknown){return error instanceof Error?error.message:String(error)}
function newId(){try{return crypto.randomUUID()}catch{return 'xxxxxxxx-xxxx-4xxx-yxxx-xxxxxxxxxxxx'.replace(/[xy]/g,char=>{const value=Math.floor(Math.random()*16);return (char==='x'?value:(value&0x3)|0x8).toString(16)})}}
function toDeck(items:Item[],cols:number,rows:number,buttonSize:number):DeckDto{return {version:1,columns:cols,rows,buttonSize,buttons:items.map(item=>({id:item.nativeId||newId(),name:item.name,icon:item.icon,color:item.color,shell:item.shell==='cmd'?'cmd':'powershell',command:item.command,workingDir:item.dir,timeoutSeconds:item.timeout,confirm:item.ask,cron:(item.cron||'').trim()||null,enabled:item.active}))}}
function Waves({n}:{n:number}){return <svg className="waves" viewBox="0 0 220 110" preserveAspectRatio="none" aria-hidden="true">{Array.from({length:17},(_,i)=><path key={i} d={`M0 ${78+i*2} C 76 ${112-i*3} 110 ${-43+n%3*16+i*5} 159 ${23+n%3*7+i*2} S 213 ${37+i*4} 245 ${-24+i*4}`} fill="none" stroke="currentColor" strokeWidth=".85"/>)}</svg>}
function RunDetails({log,running=false}:{log:Log|null;running?:boolean}){if(!log)return <div className="console">{running?'Подготовка запуска…':'Нет подробностей запуска.'}</div>;return <section className="runDetails"><dl><dt>Команда</dt><dd><code>{log.command||log.item.command}</code></dd><dt>Интерпретатор</dt><dd>{log.shellName||log.item.shell}</dd><dt>Источник</dt><dd>{log.source||(log.auto?'Планировщик':'Вручную')}</dd><dt>Запуск</dt><dd>{log.time}</dd><dt>Код выхода</dt><dd>{running?'Выполняется…':log.exitCode??(log.result==='Успешно'?0:'—')}</dd><dt>Длительность</dt><dd>{running?'Выполняется…':log.duration==='—'?'—':`${log.duration} с`}</dd></dl><h3>Вывод команды</h3><pre>{[log.stdout&&`STDOUT:\n${log.stdout}`,log.stderr&&`STDERR:\n${log.stderr}`,log.error&&`Ошибка: ${log.error}`].filter(Boolean).join('\n\n')|| (running?'Ожидание вывода…':'Вывод отсутствует.')}</pre></section>}
export default function Deck(){
 const [page,go]=useState(0),[menu,toggle]=useState(false),[edit,setEdit]=useState(false),[items,setItems]=useState<Item[]>(()=>nativeApp?[]:(JSON.parse(localStorage.getItem('demo-items')||'null')??initial)),[logs,setLogs]=useState<Log[]>(nativeApp?[]:history),[draft,setDraft]=useState<Item|null>(null),[record,show]=useState<Log|null>(null),[running,run]=useState<Item|null>(null),[filter,filterBy]=useState('Все'),[cols,columns]=useState(nativeApp?4:(Number(localStorage.getItem('demo-cols'))||4)),[rows,setRows]=useState(Number(localStorage.getItem('demo-rows'))||2),[buttonSize,setButtonSize]=useState(Number(localStorage.getItem('demo-size'))||100),[loaded,setLoaded]=useState(!nativeApp),[notice,setNotice]=useState(''),[previews,setPreviews]=useState<Record<number,string[]>>({}),[service,setService]=useState<ServiceStateDto>({installed:false,running:false}),[saving,setSaving]=useState(false),[saveError,setSaveError]=useState(''),[serviceAction,setServiceAction]=useState('')
 const drag=useRef(-1)
 const revision=useRef<string|null>(null)
 const lastSaved=useRef('')
 const queue=useRef<Promise<void>>(Promise.resolve())
 const pending=useRef<{serialized:string;task:Promise<void>}|null>(null)
 const hydrated=useRef(false)
 function persist(snapshot:Snapshot):Promise<void>{
   if(!nativeApp)return Promise.resolve()
   const deck=toDeck(snapshot.items,snapshot.cols,snapshot.rows,snapshot.buttonSize)
   const serialized=JSON.stringify(deck)
   if(serialized===lastSaved.current)return Promise.resolve()
   if(pending.current&&pending.current.serialized===serialized)return pending.current.task
   const task=queue.current.then(async()=>{
     try{
       revision.current=await invoke<string>('put_deck',{deck,expectedRevision:revision.current})
     }catch(error){
       const message=String(error)
       if(!message.includes('conflict'))throw new Error(message)
       const fresh=await invoke<DeckStateDto>('get_deck')
       revision.current=fresh.revision
       revision.current=await invoke<string>('put_deck',{deck,expectedRevision:revision.current})
       setNotice('Панель была изменена в другом окне — сохранена версия из этого окна.')
     }
     lastSaved.current=serialized
   })
   pending.current={serialized,task}
   queue.current=task.catch(()=>{})
   task.then(()=>{if(pending.current&&pending.current.task===task)pending.current=null},()=>{if(pending.current&&pending.current.task===task)pending.current=null})
   return task
 }
 function saveNow(snapshot:Snapshot,after:()=>void){
   setSaving(true);setSaveError('')
   persist(snapshot).then(()=>{setSaving(false);after()}).catch(error=>{setSaving(false);setSaveError('Не удалось сохранить панель: '+errorText(error))})
 }
 useEffect(()=>{if(!nativeApp)return;let live=true;invoke<DeckStateDto>('get_deck').then(({deck,revision:currentRevision})=>{if(!live)return;revision.current=currentRevision;columns(deck.columns);setRows(deck.rows||2);setButtonSize(deck.buttonSize||100);setItems(deck.buttons.map((b,index)=>({id:index+1,nativeId:b.id,name:b.name,icon:b.icon,color:b.color,shell:b.shell==='cmd'?'cmd':'PowerShell',command:b.command,cron:b.cron||'',active:b.enabled,timeout:b.timeoutSeconds,dir:b.workingDir,ask:b.confirm})));invoke<Array<{buttonId:string;buttonName:string;shell:string;command:string;source:string;stdout:string;stderr:string;startedAt:string;durationMs:number;exitCode:number|null;cancelled:boolean;error:string|null}>>('get_runs').then(rows=>{if(!live)return;setLogs(rows.map(row=>{const item=deck.buttons.find(b=>b.id===row.buttonId);const fallback={...initial[0],id:Date.now(),nativeId:row.buttonId,name:row.buttonName};return {item:item?{...fallback,nativeId:item.id,name:item.name,icon:item.icon,color:item.color,shell:item.shell==='cmd'?'cmd':'PowerShell',command:item.command,cron:item.cron||'',active:item.enabled,timeout:item.timeoutSeconds,dir:item.workingDir,ask:item.confirm}:fallback,time:new Date(row.startedAt).toLocaleString('ru-RU'),auto:row.source==='Расписание',result:row.cancelled?'Отменено':row.exitCode===0?'Успешно':'Ошибка',duration:(row.durationMs/1000).toFixed(1),command:row.command,shellName:row.shell,source:row.source,stdout:row.stdout,stderr:row.stderr,exitCode:row.exitCode,startedAt:row.startedAt,error:row.error} as Log}))}).catch(()=>{});setLoaded(true)}).catch(e=>setNotice('Не удалось загрузить панель: '+String(e)));return()=>{live=false}},[])
 useEffect(()=>{if(!loaded)return;if(nativeApp){if(!hydrated.current){hydrated.current=true;return}persist({cols,rows,buttonSize,items}).catch(e=>setNotice('Не удалось сохранить панель: '+errorText(e)));return}localStorage.setItem('demo-items',JSON.stringify(items));localStorage.setItem('demo-cols',String(cols));localStorage.setItem('demo-rows',String(rows));localStorage.setItem('demo-size',String(buttonSize))},[items,cols,rows,buttonSize,loaded])
 useEffect(()=>{if(!nativeApp)return;let live=true;const refresh=()=>invoke<ServiceStateDto>('service_status').then(s=>{if(live)setService(s)}).catch(()=>{});refresh();const timer=setInterval(refresh,2000);return()=>{live=false;clearInterval(timer)}},[])
 useEffect(()=>{if(!serviceAction)return;const timer=setTimeout(()=>setServiceAction(''),120000);return()=>clearTimeout(timer)},[serviceAction])
 useEffect(()=>{if(serviceAction==='install'&&service.running)setServiceAction('');if(serviceAction==='uninstall'&&!service.installed)setServiceAction('')},[service,serviceAction])
 useEffect(()=>{if(page!==1||!nativeApp)return;let alive=true;Promise.all(items.filter(i=>i.cron&&i.active).map(async item=>{try{return [item.id,await invoke<string[]>('preview_cron',{expression:item.cron,count:5})] as const}catch{return [item.id,[]] as const}})).then(rows=>{if(alive)setPreviews(Object.fromEntries(rows))});return()=>{alive=false}},[page,items])
 function close(){setSaving(false);setSaveError('');show(null);setDraft(null);toggle(false)}
 useEffect(()=>{const esc=(e:KeyboardEvent)=>{if(e.key==='Escape')close()};window.addEventListener('keydown',esc);return()=>window.removeEventListener('keydown',esc)},[])
 function finish(item:Item,cancel=false){const log={item,time:new Date().toLocaleString('ru-RU'),auto:false,result:cancel?'Отменено':'Успешно',duration:cancel?'—':'2,0',command:item.command,shellName:item.shell,source:'Вручную',stdout:cancel?'Остановлено пользователем':'Демонстрационный запуск',stderr:'',exitCode:cancel?null:0} as Log;setLogs(l=>[log,...l]);show(log);run(null)}
 useEffect(()=>{if(!running||nativeApp)return;const timer=setTimeout(()=>finish(running),2000);return()=>clearTimeout(timer)},[running])
 function add(){setSaveError('');setDraft({...initial[0],id:Date.now(),nativeId:nativeApp?newId():undefined,icon:7,command:'',name:'',cron:CRON_TEMPLATE,active:false})}
 function start(item:Item){if(running||item.ask&&!confirm(`Запустить «${item.name}»?`))return;if(!nativeApp){run(item);return}if(!item.nativeId){setNotice('Сначала сохраните кнопку.');return}run(item);invoke<{exitCode:number|null;cancelled:boolean;timedOut:boolean;stdout:string;stderr:string;durationMs:number;executedCommand:string}>('run_button',{buttonId:item.nativeId}).then(result=>{const status=result.cancelled?'Отменено':result.timedOut?'Ошибка':result.exitCode===0?'Успешно':'Ошибка';const log={item,time:new Date().toLocaleString('ru-RU'),auto:false,result:status,duration:(result.durationMs/1000).toFixed(1),command:result.executedCommand,shellName:item.shell,source:'Вручную',stdout:result.stdout,stderr:result.stderr,exitCode:result.exitCode} as Log;setLogs(list=>[log,...list]);show(log);setNotice([result.stdout,result.stderr].filter(Boolean).join('\\n')||status);run(null)}).catch(e=>{setNotice('Ошибка запуска: '+String(e));run(null)})}
 function update(item:Item){const next=items.some(i=>i.id===item.id)?items.map(i=>i.id===item.id?item:i):[...items,item];setItems(next);if(!nativeApp){close();return}saveNow({cols,rows,buttonSize,items:next},close)}
 function remove(item:Item){const next=items.filter(i=>i.id!==item.id);setItems(next);if(!nativeApp){close();return}saveNow({cols,rows,buttonSize,items:next},close)}
 async function browseDir(){if(!nativeApp)return;const selected=await open({directory:true,multiple:false,title:'Выберите рабочую папку'});if(typeof selected==='string'&&draft)setDraft({...draft,dir:selected})}
 function navigate(i:number){go(i);toggle(false);setEdit(false);window.scrollTo(0,0)}
 const matches=logs.filter(l=>filter==='Все'||filter===l.result)
 const newItem=!items.some(i=>i.id===draft?.id)
 const cronCheck=draft?checkCron(draft.cron):null
 const cronReady=!((draft?.cron||'').trim())||!!cronCheck?.ok
 const canSave=!!draft&&!!draft.name.trim()&&!!draft.command.trim()&&draft.timeout>0&&cronReady
 return <div className={'deck '+(menu?'menu-on':'')}>
 {menu&&<button className="veil" aria-label="Закрыть меню" onClick={close}/>}
 <div className="rail"><button className="wordmark" onClick={()=>navigate(0)}><span><Terminal size={24} strokeWidth={2.7}/></span>ScriptDeck</button>
 {pages.map((name,i)=>{const Icon=symbols[i];return <button className={'railLink '+(page===i?'chosen':'')} key={name} onClick={()=>navigate(i)}><Icon size={20}/>{name}</button>})}
 <div className="railEnd"><div className="demo"><i className={nativeApp?(service.running?'service-running':'service-stopped'):''}/>{nativeApp?'Локальный режим':'Демо-режим'}<span>v1.0</span></div></div></div>
 <div className="surface"><div className="topline"><button className="hamb" onClick={()=>toggle(true)}><Menu/></button><h1>{page?pages[page]:'Панель скриптов'}</h1>
 {page===0&&<><button className="control" onClick={()=>setEdit(!edit)}>{edit?<Check/>:<SlidersHorizontal/>}{edit?'Готово':'Настроить'}</button><button className="control gold" onClick={add} disabled={items.length>=64}><Plus/>Новая кнопка</button></>}
 {page===2&&<select aria-label="Статус" value={filter} onChange={e=>filterBy(e.target.value)}>{['Все','Успешно','Ошибка','Отменено'].map(x=><option key={x}>{x}</option>)}</select>}</div>
 {page===0&&<>{edit&&<div className="editing">Перетащите кнопку или нажмите на неё для редактирования. <label>Столбцов <select value={cols} onChange={e=>columns(+e.target.value)}>{[1,2,3,4,5,6,7,8].map(x=><option key={x}>{x}</option>)}</select></label></div>}
 <div className="pads" style={{'--cols':cols,'--rows':rows,'--button-scale':buttonSize/100} as CSSProperties}>{items.map((item,i)=>{const Icon=icons[item.icon];return <div key={item.id} className={'pad '+(edit?'moving':'')} style={{'--c':colors[item.icon]} as CSSProperties} draggable={edit} onDragStart={()=>drag.current=i} onDragOver={e=>e.preventDefault()} onDrop={()=>{if(edit&&drag.current>=0){const a=[...items];a.splice(i,0,...a.splice(drag.current,1));setItems(a);drag.current=-1}}}>
 <Waves n={item.icon}/><button className="padFace" onClick={()=>edit?setDraft(item):start(item)}><Icon className="glyph" size={35} strokeWidth={1.8}/><strong>{item.name}</strong><span>{item.shell}{item.cron&&item.active&&<Clock3 size={14}/>}</span><i>{edit?<GripVertical size={18}/>:<Play size={15} fill="currentColor"/>}</i></button>
 <button className="dots" aria-label={'Изменить: '+item.name} onClick={()=>setDraft(item)}><Ellipsis size={21}/></button></div>})}
 {items.length<64&&<button className="emptyPad" onClick={add}><Plus size={26}/>Добавить кнопку</button>}</div></>}
 {page===0&&<><div className="logTitle"><h2>Последний запуск</h2><button onClick={()=>navigate(2)}>Открыть журнал <ArrowRight size={16}/></button></div>{logs[0]?<RunDetails log={logs[0]}/>:<div className="logBox runDetails">Запусков пока нет. Запустите кнопку, чтобы увидеть команду и результат.</div>}</>}
 {page===2&&<><div className="logTitle"><h2>Журнал запусков</h2></div><div className="logBox"><div className="entry headings"><span>Скрипт</span><span>Источник</span><span>Время</span><span>Длительность</span><span>Статус</span><span/></div>
 {matches.map((l,i)=>{const Icon=icons[l.item.icon];return <button className="entry" key={i} onClick={()=>show(l)}><span><Icon size={19} color={colors[l.item.icon]}/>{l.item.name}</span><span>{l.auto?<CalendarClock size={16}/>:<Hand size={16}/>}{l.auto?'Расписание':'Вручную'}</span><span>{l.time}</span><span>{l.duration==='—'?'—':l.duration+' с'}</span><span className={'result '+(l.result==='Успешно'?'ok':l.result==='Ошибка'?'err':'')}><i/>{l.result}</span><ChevronRight size={16}/></button>})}{page===2&&!matches.length&&<p>Нет запусков с этим статусом.</p>}</div></>}
 {page===1&&<><p>{nativeApp?(service.running?'Cron-запуски выполняет служба Windows; приложение можно закрыть.':'Расписания сохраняются, но не выполняются, пока служба Windows не установлена и не запущена.'):'Расписания в демонстрационном режиме.'}</p>{items.map(item=>{const itemCheck=item.cron?checkCron(item.cron):null;const summary=!item.cron?'Без расписания':itemCheck&&!itemCheck.ok?'Ошибка в выражении':item.active?'Включено в планировщик':'Выключено';return <div className="pref" key={item.id}><button onClick={()=>setDraft(item)}>{item.name}<span>{item.cron||'Задать расписание'} · {summary}</span>{item.active&&(previews[item.id]||[]).map(date=><small key={date}>{new Date(date).toLocaleString('ru-RU')}</small>)}</button>{item.cron&&<button className="control" onClick={()=>update({...item,active:!item.active})}>{item.active?<Pause/>:<Play/>}{item.active?'Приостановить':'Включить'}</button>}</div>})}</>}
 {page===3&&<><div className="pref gridSettings"><Monitor/><label>Столбцов<select value={cols} onChange={e=>columns(+e.target.value)}>{[1,2,3,4,5,6,7,8].map(n=><option key={n}>{n}</option>)}</select></label><label>Строк<select value={rows} onChange={e=>setRows(+e.target.value)}>{[1,2,3,4,5,6,7,8].map(n=><option key={n}>{n}</option>)}</select></label><label>Размер кнопок: {buttonSize}%<input type="range" min="70" max="150" step="10" value={buttonSize} onChange={e=>setButtonSize(+e.target.value)}/></label></div>{nativeApp&&<><div className="pref"><Server/>Служба планировщика<span>{serviceAction?serviceAction==='install'?'Ожидание подтверждения установки…':'Ожидание подтверждения удаления…':serviceLabel(service)}</span>{!service.installed?<button className="control gold" disabled={serviceBusy(service)||!!serviceAction} onClick={()=>{setServiceAction('install');invoke('install_service').then(()=>setNotice('Открыт запрос прав администратора. Подтвердите его, чтобы установить службу; статус обновится автоматически.')).catch(e=>{setServiceAction('');setNotice(String(e))})}}>Установить службу</button>:<button className="control" disabled={serviceBusy(service)||!!serviceAction} onClick={()=>{if(confirm('Остановить и удалить фоновую службу? Панель и scripts останутся на месте.')){setServiceAction('uninstall');invoke('uninstall_service').then(()=>setNotice('Открыт запрос прав администратора для удаления службы. Статус обновится автоматически.')).catch(e=>{setServiceAction('');setNotice(String(e))})}}}>Удалить службу</button>}</div><p>Служба запускает cron-задания, даже когда окно ScriptDeck закрыто. Для установки Windows запросит права администратора. Задания выполняются от низкопривилегированной учётной записи службы. Пока состояние «Запускается…» или «Останавливается…», повторная операция недоступна: дождитесь окончания перехода.</p></>}<div className="pref"><TriangleAlert/>{nativeApp?'Без запущенной службы cron-расписания не выполняются. Ручной запуск — от текущего пользователя.':'Демо-режим: команды не исполняются, настройки хранятся в браузере.'}</div><button className="control" onClick={()=>{if(confirm('Восстановить примеры и удалить изменения? Примеры добавляются с выключенным расписанием.')){setItems(initial.map(item=>({...item,nativeId:newId(),active:false})));setLogs(history);columns(4);setRows(2);setButtonSize(100)}}}><RotateCcw/>Восстановить примеры</button></>}
 </div>
 {notice&&<button className="notice" onClick={()=>setNotice('')}>{notice}</button>}
 {(draft||record||running)&&<div className="overlay" onMouseDown={e=>{if(e.target===e.currentTarget&&!running)close()}}><div className="dialog" role="dialog" aria-modal="true">{!running&&<button className="close" aria-label="Закрыть" onClick={close}><X size={20}/></button>}
 {draft?<form onSubmit={e=>{e.preventDefault();if(canSave&&!saving)update(draft)}}><h2>{newItem?'Новая кнопка':'Настройка кнопки'}</h2>
 <label>Название<input autoFocus required maxLength={42} value={draft.name} onChange={e=>setDraft({...draft,name:e.target.value})}/></label>
 <div className="palette">{icons.map((Icon,i)=><button key={i} type="button" aria-label={'Значок '+(i+1)} style={{color:colors[i],borderColor:draft.icon===i?colors[i]:undefined}} onClick={()=>setDraft({...draft,icon:i})}><Icon size={20}/></button>)}</div>
 <div className="pair"><label>Интерпретатор<select value={draft.shell} onChange={e=>setDraft({...draft,shell:e.target.value})}><option>PowerShell</option><option>cmd</option></select></label><label>Тайм-аут, с<input type="number" min={1} required value={draft.timeout||''} onChange={e=>setDraft({...draft,timeout:+e.target.value})}/></label></div>
 <label>Команда<textarea required rows={3} value={draft.command} onChange={e=>setDraft({...draft,command:e.target.value})}/></label>
 <div className="pair"><label>Рабочая папка<input value={draft.dir} onChange={e=>setDraft({...draft,dir:e.target.value})}/>{nativeApp&&<button type="button" className="control" onClick={browseDir}>Обзор…</button>}</label><CronField key={draft.id} initial={draft.cron} enabled={draft.active} onChange={value=>setDraft(current=>current?{...current,cron:value}:current)} onToggle={enabled=>setDraft(current=>current?{...current,active:enabled}:current)}/></div>
 <label className="ask"><input type="checkbox" checked={draft.ask} onChange={e=>setDraft({...draft,ask:e.target.checked})}/>Подтверждать запуск</label>{saveError&&<p className="formError" role="alert">{saveError}</p>}<div className="actions">{!newItem&&<button type="button" aria-label="Удалить" className="delete" disabled={saving} onClick={()=>{if(confirm('Удалить кнопку?'))remove(draft)}}><Trash2 size={19}/></button>}<button type="button" className="control" onClick={close} disabled={saving}>Отмена</button><button className="control gold" type="submit" disabled={!canSave||saving}>{saving?'Сохранение…':'Сохранить'}</button></div></form>:<><h2>{(running||record?.item)?.name}</h2><p>Демонстрация · {running?'Выполняется…':record?.result}</p><RunDetails log={record} running={!!running}/> {running?<button className="control" onClick={()=>{if(nativeApp&&running.nativeId)invoke<boolean>('cancel_button',{buttonId:running.nativeId});else finish(running,true)}}><Square/>Остановить</button>:<button className="control gold" onClick={close}>Закрыть</button>}</>}
 </div></div>}
 </div>
}
