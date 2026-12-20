import {useEffect,useState} from 'react'
import {ArrowUpRight, Boxes, Check, ChevronDown, ChevronRight, ChevronsDownUp, ChevronsUpDown, Download, FlaskConical, Layers3, ListChecks, Moon, PanelLeft, RotateCcw, Search, Sun, Terminal, TriangleAlert, Workflow, Rocket, Monitor, Package, FolderTree, BookOpen} from 'lucide-react'
import {SiReact,SiRust,SiTauri,SiGithub} from 'react-icons/si'
import {stages,sections,links,tree} from './plan'
import Chip from './Chip'
const nav=['План разработки',...sections.map(s=>s[0])]
const icons=[ListChecks,Layers3,FolderTree,FlaskConical,Workflow,TriangleAlert]
const phaseIcons=[Search,Boxes,Package,Terminal,Monitor,FlaskConical,Rocket]
const ids=['plan','architecture','zip','testing','actions','risks']
const getPage=()=>Math.max(0,ids.indexOf(location.hash.slice(1)))
const all=stages.map((_,i)=>i)
const total=stages.reduce((n,s)=>n+s.length-2,0)
function read(){try{return JSON.parse(localStorage.getItem('scriptdeck-new-progress')||'[]') as string[]}catch{return []}}
import Deck from './Deck'
function App(){
 const [hash,setHash]=useState(location.hash)
 useEffect(()=>{const change=()=>{setHash(location.hash);window.scrollTo(0,0)};window.addEventListener('hashchange',change);return()=>window.removeEventListener('hashchange',change)},[])
 return ids.includes(hash.slice(1))?<Plan/>:<Deck/>
}
function Plan(){
 const [page,setPage]=useState(getPage),[checked,setChecked]=useState(read),[open,setOpen]=useState([0]),[dark,setDark]=useState(localStorage.getItem('theme')==='dark'),[mobile,setMobile]=useState(false),[hidden,setHidden]=useState(false)
 useEffect(()=>{const update=()=>{setPage(getPage());setMobile(false);window.scrollTo(0,0)};window.addEventListener('hashchange',update);return()=>window.removeEventListener('hashchange',update)},[])
 useEffect(()=>{localStorage.setItem('scriptdeck-new-progress',JSON.stringify(checked))},[checked])
 useEffect(()=>{localStorage.setItem('theme',dark?'dark':'light')},[dark])
 function download(){const md=['# ScriptDeck — План разработки','Rust + Tauri 2 + React · Windows x64 · Portable ZIP',...stages.map(([title,desc,...tasks],i)=>`## ${i+1}. ${title}\n\n${desc}\n\n`+tasks.map((t,j)=>`- [${checked.includes(`${i}-${j}`)?'x':' '}] ${t}`).join('\n')),...sections.map(([name,desc,...items])=>`## ${name}\n\n${desc}\n\n`+items.map(([t,d])=>`### ${t}\n\n`+(d===tree||d.startsWith('[profile')?'```\n'+d+'\n```':d)).join('\n\n')),'## Источники',...links.map(([n,l])=>`- [${n}](${l})`)].join('\n\n');const a=document.createElement('a');a.href=URL.createObjectURL(new Blob([md],{type:'text/markdown;charset=utf-8'}));a.download='ScriptDeck-plan.md';a.click();setTimeout(()=>URL.revokeObjectURL(a.href),1500)}
 const expanded=open.length===stages.length
 const current=sections[page-1]
 const progress=Math.round(checked.length/total*100)
 return <div className={`layout ${dark?'dark':''} ${hidden?'hiddenSide':''} ${mobile?'mobile':''}`}>
 {mobile&&<button className="shade" aria-label="Закрыть меню" onClick={()=>setMobile(false)}/>}
 <aside><a className="brand" href="#plan" onClick={()=>setMobile(false)}><span><Terminal size={23} strokeWidth={2.7}/></span>ScriptDeck</a>
 <nav><small>Документация</small>{nav.map((name,i)=>{const Icon=icons[i];return <a href={'#'+ids[i]} key={name} className={page===i?'active':''} onClick={()=>{setMobile(false);window.scrollTo(0,0)}}><Icon/>{name}</a>})}
 <div className="resources"><small>Ресурсы</small><a href="#deck"><Monitor/>Макет интерфейса</a>{links.slice(0,2).map(([,url],i)=><a key={url} href={url} target="_blank" rel="noreferrer">{i?<BookOpen/>:<SiGithub/>}{i?'Документация Tauri':'GitHub проекта'}<ArrowUpRight className="external"/></a>)}</div></nav>
 <div className="progress"><div className="flex items-center justify-between"><b>Прогресс разработки</b><strong>{progress}%</strong></div><div className="track"><div style={{width:progress+'%'}}/></div><div className="flex items-center justify-between">{checked.length} из {total} задач выполнено{checked.length>0&&<button title="Сбросить прогресс" onClick={()=>{if(confirm('Сбросить все отметки?'))setChecked([])}}><RotateCcw size={14}/></button>}</div></div></aside>
 <main><header><button className="plain" aria-label="Меню" onClick={()=>window.innerWidth<=850?setMobile(!mobile):setHidden(!hidden)}><PanelLeft size={19}/></button><span className="divider"/><a className="crumb" href="#plan">ScriptDeck</a><ChevronRight className="crumb" size={15}/><b>{nav[page]}</b><span className="grow"/><button className="plain" aria-label="Сменить тему" onClick={()=>setDark(!dark)}>{dark?<Sun size={20}/>:<Moon size={20}/>}</button><button className="download" onClick={download}><Download size={16}/>Скачать план</button></header>
 <article>{page===0?<><div className="hero"><Chip/><div className="heroText"><div className="kicker"><i/>SCRIPTDECK · V1.0</div><h1>План разработки</h1><div className="stack"><SiRust/>Rust <span>+</span> <SiTauri/>Tauri 2 <span>+</span> <SiReact/>React</div></div></div>
 <div className="sectionHead"><h2>Этапы разработки</h2><span className="badge">{stages.length}</span><button onClick={()=>setOpen(expanded?[]:all)}>{expanded?<ChevronsDownUp size={17}/>:<ChevronsUpDown size={17}/>}{expanded?'Свернуть все':'Развернуть все'}</button></div>
 {stages.map(([title,desc,...tasks],i)=>{const isOpen=open.includes(i),Icon=phaseIcons[i],done=tasks.filter((_,j)=>checked.includes(`${i}-${j}`)).length;return <section key={title} className={isOpen?'opened':''}><button aria-expanded={isOpen} className="row" onClick={()=>setOpen(isOpen?open.filter(n=>n!==i):[...open,i])}><span className={'phase p'+i}><Icon size={23}/></span><div><small>Этап 0{i+1}</small><h3>{title}</h3></div><span className={'counter '+(done===tasks.length?'complete':'')}>{done} / {tasks.length}</span><ChevronDown className="chevron" size={19}/></button>
 {isOpen&&<div className="tasks"><p>{desc}</p>{tasks.map((task,j)=>{const id=`${i}-${j}`,selected=checked.includes(id);return <label key={task}><input type="checkbox" checked={selected} onChange={()=>setChecked(selected?checked.filter(x=>x!==id):[...checked,id])}/><span>{selected&&<Check size={13} strokeWidth={3}/>}</span><div>{task}</div></label>})}</div>}</section>})}</>:<><h2 className="title">{nav[page]}</h2><p className="lead">{current[1]}</p>{current.slice(2).map(item=>{const [t,d]=item;return <section className="detail" key={t}><h3>{t}</h3>{d===tree||d.startsWith('[profile')?<pre>{d}</pre>:<p>{d}</p>}</section>})}{page===3&&links.slice(2,5).map(([t,url])=><a className="link" key={url} href={url} target="_blank" rel="noreferrer">{t} ↗</a>)}</>}
 <a className="next" href={'#'+ids[(page+1)%ids.length]}>{nav[(page+1)%ids.length]} <ChevronRight size={17}/></a>
 </article></main></div>
}
export default App
