import {useEffect,useRef,useState,type CSSProperties} from 'react'
import {LayoutGrid,CalendarDays,History,Settings2,Terminal,DatabaseBackup,BrushCleaning,Globe,FolderSync,Server,HardDrive,CodeXml,Play,Plus,Ellipsis,ArrowRight,Check,X,Clock3,Hand,CalendarClock,Download,BookOpen,ChevronRight,SlidersHorizontal,Trash2,GripVertical,Pause,Square,Menu,Monitor,RotateCcw,TriangleAlert} from 'lucide-react'
import './deck.css'
const pages=['Панель','Расписание','Журнал','Настройки']
const symbols=[LayoutGrid,CalendarDays,History,Settings2]
const icons=[DatabaseBackup,BrushCleaning,Globe,FolderSync,Server,HardDrive,CodeXml,Terminal]
const colors=['#a98aff','#52dbbc','#63b7ff','#ffac61','#ff818a','#59d3f1','#ee90de','#ffcf54']
const names=['Резервная копия','Очистка Temp','Проверка сети','Синхронизация','Перезапуск сервера','Место на диске','Сборка проекта']
const initial=names.map((name,id)=>({name,id,icon:id,shell:[2,6].includes(id)?'cmd':'PowerShell',command:['.\\scripts\\backup.ps1','.\\scripts\\clean.ps1','ipconfig','.\\scripts\\sync.ps1','.\\scripts\\restart.ps1','Get-PSDrive','npm run build'][id],cron:['0 20 * * *','0 9 * * 1','','*/30 * * *','','',''][id],active:true,timeout:300,dir:'.',ask:id===4}))
type Item=typeof initial[number]
const history=[0,2,3,1,5,6].map((n,i)=>({item:initial[n],time:['14:32:08','14:25:41','14:00:00','13:56:20','12:11:02','11:45:09'][i],auto:i===2,result:i===2?'Ошибка':'Успешно',duration:['12,4','0,8','3,2','1,6','0,4','5,9'][i]}))
type Log=typeof history[number]
function Waves({n}:{n:number}){return <svg className="waves" viewBox="0 0 220 110" preserveAspectRatio="none" aria-hidden="true">{Array.from({length:17},(_,i)=><path key={i} d={`M0 ${78+i*2} C 76 ${112-i*3} 110 ${-43+n%3*16+i*5} 159 ${23+n%3*7+i*2} S 213 ${37+i*4} 245 ${-24+i*4}`} fill="none" stroke="currentColor" strokeWidth=".85"/>)}</svg>}
function saveHtml(){const root=document.documentElement.cloneNode(true) as HTMLElement;root.querySelector('#root')!.innerHTML='';const link=document.createElement('a');link.href=URL.createObjectURL(new Blob(['<!doctype html>'+root.outerHTML],{type:'text/html;charset=utf-8'}));link.download='ScriptDeck-UI.html';link.click();setTimeout(()=>URL.revokeObjectURL(link.href),2000)}
export default function Deck(){
 const [page,go]=useState(0),[menu,toggle]=useState(false),[edit,setEdit]=useState(false),[items,setItems]=useState<Item[]>(()=>JSON.parse(localStorage.getItem('demo-items')||'null')??initial),[logs,setLogs]=useState(history),[draft,setDraft]=useState<Item|null>(null),[record,show]=useState<Log|null>(null),[running,run]=useState<Item|null>(null),[filter,filterBy]=useState('Все'),[cols,columns]=useState(Number(localStorage.getItem('demo-cols'))||4)
 const drag=useRef(-1)
 useEffect(()=>{localStorage.setItem('demo-items',JSON.stringify(items));localStorage.setItem('demo-cols',String(cols))},[items,cols])
 function close(){show(null);setDraft(null);toggle(false)}
 useEffect(()=>{const esc=(e:KeyboardEvent)=>{if(e.key==='Escape')close()};window.addEventListener('keydown',esc);return()=>window.removeEventListener('keydown',esc)},[])
 function finish(item:Item,cancel=false){const log={item,time:new Date().toLocaleTimeString('ru-RU'),auto:false,result:cancel?'Отменено':'Успешно',duration:cancel?'—':'2,0'};setLogs(l=>[log,...l]);show(log);run(null)}
 useEffect(()=>{if(!running)return;const timer=setTimeout(()=>finish(running),2000);return()=>clearTimeout(timer)},[running])
 function add(){setDraft({...initial[0],id:Date.now(),icon:7,command:'',name:'',cron:''})}
 function start(item:Item){if(running||item.ask&&!confirm(`Запустить «${item.name}» в деморежиме?`))return;run(item)}
 function update(item:Item){setItems(items.some(i=>i.id===item.id)?items.map(i=>i.id===item.id?item:i):[...items,item]);close()}
 function navigate(i:number){go(i);toggle(false);setEdit(false);window.scrollTo(0,0)}
 const matches=logs.filter(l=>filter==='Все'||filter===l.result)
 const newItem=!items.some(i=>i.id===draft?.id)
 return <div className={'deck '+(menu?'menu-on':'')}>
 {menu&&<button className="veil" aria-label="Закрыть меню" onClick={close}/>}
 <div className="rail"><button className="wordmark" onClick={()=>navigate(0)}><span><Terminal size={24} strokeWidth={2.7}/></span>ScriptDeck</button>
 {pages.map((name,i)=>{const Icon=symbols[i];return <button className={'railLink '+(page===i?'chosen':'')} key={name} onClick={()=>navigate(i)}><Icon size={20}/>{name}</button>})}
 <div className="railEnd"><a className="railLink" href="#plan"><BookOpen size={18}/>План разработки</a><button className="railLink" onClick={saveHtml}><Download size={18}/>Скачать макет</button><div className="demo"><i/>Демо-режим<span>v1.0</span></div></div></div>
 <div className="surface"><div className="topline"><button className="hamb" onClick={()=>toggle(true)}><Menu/></button><h1>{page?pages[page]:'Панель скриптов'}</h1>
 {page===0&&<><button className="control" onClick={()=>setEdit(!edit)}>{edit?<Check/>:<SlidersHorizontal/>}{edit?'Готово':'Настроить'}</button><button className="control gold" onClick={add} disabled={items.length>=64}><Plus/>Новая кнопка</button></>}
 {page===2&&<select aria-label="Статус" value={filter} onChange={e=>filterBy(e.target.value)}>{['Все','Успешно','Ошибка','Отменено'].map(x=><option key={x}>{x}</option>)}</select>}</div>
 {page===0&&<>{edit&&<div className="editing">Перетащите кнопку или нажмите на неё для редактирования. <label>Столбцов <select value={cols} onChange={e=>columns(+e.target.value)}>{[1,2,3,4,5,6,7,8].map(x=><option key={x}>{x}</option>)}</select></label></div>}
 <div className="pads" style={{'--cols':cols} as CSSProperties}>{items.map((item,i)=>{const Icon=icons[item.icon];return <div key={item.id} className={'pad '+(edit?'moving':'')} style={{'--c':colors[item.icon]} as CSSProperties} draggable={edit} onDragStart={()=>drag.current=i} onDragOver={e=>e.preventDefault()} onDrop={()=>{if(edit&&drag.current>=0){const a=[...items];a.splice(i,0,...a.splice(drag.current,1));setItems(a);drag.current=-1}}}>
 <Waves n={item.icon}/><button className="padFace" onClick={()=>edit?setDraft(item):start(item)}><Icon className="glyph" size={35} strokeWidth={1.8}/><strong>{item.name}</strong><span>{item.shell}{item.cron&&item.active&&<Clock3 size={14}/>}</span><i>{edit?<GripVertical size={18}/>:<Play size={15} fill="currentColor"/>}</i></button>
 <button className="dots" aria-label={'Изменить: '+item.name} onClick={()=>setDraft(item)}><Ellipsis size={21}/></button></div>})}
 {items.length<64&&<button className="emptyPad" onClick={add}><Plus size={26}/>Добавить кнопку</button>}</div></>}
 {(page===0||page===2)&&<><div className="logTitle"><h2>{page?'Сегодня':'Последние запуски'}</h2>{!page&&<button onClick={()=>navigate(2)}>Весь журнал <ArrowRight size={16}/></button>}</div>
 <div className="logBox"><div className="entry headings"><span>Скрипт</span><span>Источник</span><span>Время</span><span>Длительность</span><span>Статус</span><span/></div>
 {(page?matches:logs.slice(0,4)).map((l,i)=>{const Icon=icons[l.item.icon];return <button className="entry" key={i} onClick={()=>show(l)}><span><Icon size={19} color={colors[l.item.icon]}/>{l.item.name}</span><span>{l.auto?<CalendarClock size={16}/>:<Hand size={16}/>}{l.auto?'Расписание':'Вручную'}</span><span>{l.time}</span><span>{l.duration==='—'?'—':l.duration+' с'}</span><span className={'result '+(l.result==='Успешно'?'ok':l.result==='Ошибка'?'err':'')}><i/>{l.result}</span><ChevronRight size={16}/></button>})}{page===2&&!matches.length&&<p>Нет запусков с этим статусом.</p>}</div></>}
 {page===1&&<><p>Расписания в формате cron. В макете фоновые запуски не выполняются.</p>{items.map(item=><div className="pref" key={item.id}><button onClick={()=>setDraft(item)}>{item.name}<span>{item.cron||'Задать расписание'}</span></button>{item.cron&&<button className="control" onClick={()=>update({...item,active:!item.active})}>{item.active?<Pause/>:<Play/>}{item.active?'Приостановить':'Включить'}</button>}</div>)}</>}
 {page===3&&<><div className="pref"><Monitor/>Столбцов на панели<select value={cols} onChange={e=>columns(+e.target.value)}>{[1,2,3,4,5,6,7,8].map(n=><option key={n}>{n}</option>)}</select></div><div className="pref"><TriangleAlert/>Демонстрационный режим. Команды не исполняются. Кнопки сохраняются в этом браузере.</div><button className="control" onClick={()=>{if(confirm('Восстановить примеры и удалить изменения?')){setItems(initial);setLogs(history);columns(4)}}}><RotateCcw/>Восстановить примеры</button></>}
 </div>
 {(draft||record||running)&&<div className="overlay" onMouseDown={e=>{if(e.target===e.currentTarget&&!running)close()}}><div className="dialog" role="dialog" aria-modal="true">{!running&&<button className="close" aria-label="Закрыть" onClick={close}><X size={20}/></button>}
 {draft?<form onSubmit={e=>{e.preventDefault();if(draft.name.trim()&&draft.command.trim())update(draft)}}><h2>{newItem?'Новая кнопка':'Настройка кнопки'}</h2>
 <label>Название<input autoFocus required maxLength={42} value={draft.name} onChange={e=>setDraft({...draft,name:e.target.value})}/></label>
 <div className="palette">{icons.map((Icon,i)=><button key={i} type="button" aria-label={'Значок '+(i+1)} style={{color:colors[i],borderColor:draft.icon===i?colors[i]:undefined}} onClick={()=>setDraft({...draft,icon:i})}><Icon size={20}/></button>)}</div>
 <div className="pair"><label>Интерпретатор<select value={draft.shell} onChange={e=>setDraft({...draft,shell:e.target.value})}><option>PowerShell</option><option>cmd</option></select></label><label>Тайм-аут, с<input type="number" min={1} required value={draft.timeout||''} onChange={e=>setDraft({...draft,timeout:+e.target.value})}/></label></div>
 <label>Команда<textarea required rows={3} value={draft.command} onChange={e=>setDraft({...draft,command:e.target.value})}/></label>
 <div className="pair"><label>Рабочая папка<input value={draft.dir} onChange={e=>setDraft({...draft,dir:e.target.value})}/></label><label>Расписание (cron)<input placeholder="Не задано" pattern="\S+(\s+\S+){4}" value={draft.cron} onChange={e=>setDraft({...draft,cron:e.target.value,active:true})}/></label></div>
 <label className="ask"><input type="checkbox" checked={draft.ask} onChange={e=>setDraft({...draft,ask:e.target.checked})}/>Подтверждать запуск</label><div className="actions">{!newItem&&<button type="button" aria-label="Удалить" className="delete" onClick={()=>{if(confirm('Удалить кнопку?')){setItems(items.filter(i=>i.id!==draft.id));close()}}}><Trash2 size={19}/></button>}<button type="button" className="control" onClick={close}>Отмена</button><button className="control gold" disabled={!draft.name.trim()||!draft.command.trim()}>Сохранить</button></div></form>:<><h2>{(running||record?.item)?.name}</h2><p>Демонстрация · {running?'Выполняется…':record?.result}</p><div className="console">{running?'› Имитация запуска…':`${record?.time} · ${record?.item.shell} · ${record?.auto?'Расписание':'Вручную'}\nДлительность: ${record?.duration} с\n${record?.result==='Отменено'?'Остановлено пользователем':'Код выхода: '+(record?.result==='Ошибка'?1:0)}`}</div>{running?<button className="control" onClick={()=>finish(running,true)}><Square/>Остановить</button>:<button className="control gold" onClick={close}>Закрыть</button>}</>}
 </div></div>}
 </div>
}
