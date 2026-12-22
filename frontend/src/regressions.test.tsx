// @vitest-environment jsdom
// Регрессии ревью 2026-12-22. Каждый тест падает на 12abc32.
import {afterEach,describe,expect,it,vi} from 'vitest'
import '@testing-library/jest-dom/vitest'
import {cleanup,fireEvent,render,screen,waitFor,within} from '@testing-library/react'
import userEvent from '@testing-library/user-event'

const ui=userEvent.setup({delay:null})
const invokeMock=vi.fn()
const confirmMock=vi.fn()
vi.mock('@tauri-apps/api/core',()=>({invoke:(...a:unknown[])=>invokeMock(...a)}))
vi.mock('@tauri-apps/plugin-dialog',()=>({open:vi.fn(),confirm:(...a:unknown[])=>confirmMock(...a)}))

const button={id:'11111111-1111-1111-1111-111111111111',name:'Бэкап',icon:0,color:0,shell:'powershell',
  command:'Write-Output hi',workingDir:'.',timeoutSeconds:300,confirm:false,cron:null,enabled:true,elevated:false}
const lockedJournal={password:true,legacy:false,unlocked:false,pending:0,error:null}
type Wire={version:number;revision:number;columns:number;rows:number;buttonSize:number;buttons:(typeof button)[]}

function backend(patch:Partial<typeof button>={},opts:{recovered?:boolean}={}){
  let stored:Wire={version:1,revision:1,columns:4,rows:2,buttonSize:100,buttons:[{...button,...patch}]}
  let recovered=opts.recovered??false
  const invoke=(cmd:string,args?:{deck?:Wire}):Promise<unknown>=>{
    if(cmd==='get_deck')return Promise.resolve({deck:structuredClone(stored),recovered})
    if(cmd==='get_runs')return Promise.resolve({rows:[],skipped:0,locked:true})
    if(cmd==='journal_status')return Promise.resolve({...lockedJournal})
    if(cmd==='journal_reset')return Promise.resolve({...lockedJournal})
    if(cmd==='service_status')return Promise.resolve({installed:false,running:false})
    if(cmd==='preview_cron')return new Promise(()=>{})
    if(cmd==='put_deck'){stored={...structuredClone(args!.deck!),revision:stored.revision+1};recovered=false;return Promise.resolve(stored.revision)}
    if(cmd==='run_button')return new Promise(()=>{})
    return Promise.resolve(null)
  }
  return {invoke,get:()=>stored}
}

async function mount(){
  vi.resetModules()
  Object.defineProperty(window,'__TAURI_INTERNALS__',{value:{},configurable:true})
  const {default:Deck}=await import('./Deck')
  return render(<Deck/>)
}
const calls=(name:string)=>invokeMock.mock.calls.filter(c=>c[0]===name)
const pad=async()=>(await screen.findByText('Бэкап')).closest('button') as HTMLElement
const sleep=(ms:number)=>new Promise(r=>setTimeout(r,ms))
// Так ведёт себя WebView с tauri-plugin-dialog: window.confirm возвращает Promise.
const tauriConfirm=(answer:boolean)=>{
  window.confirm=(()=>Promise.resolve(answer)) as unknown as typeof window.confirm
  confirmMock.mockResolvedValue(answer)
}

afterEach(()=>{cleanup();localStorage.clear();invokeMock.mockReset();confirmMock.mockReset()
  delete (window as Window & {__TAURI_INTERNALS__?:unknown}).__TAURI_INTERNALS__})

describe('подтверждения в native',()=>{
  it('отказ от подтверждения не запускает команду',async()=>{
    const fake=backend({confirm:true});invokeMock.mockImplementation(fake.invoke);tauriConfirm(false)
    await mount();await ui.click(await pad());await sleep(50)
    expect(calls('run_button')).toHaveLength(0)
  })
  it('отказ от подтверждения не удаляет кнопку',async()=>{
    const fake=backend();invokeMock.mockImplementation(fake.invoke);tauriConfirm(false)
    await mount();await ui.click(await screen.findByRole('button',{name:'Изменить: Бэкап'}))
    await ui.click(screen.getByRole('button',{name:'Удалить'}));await sleep(400)
    expect(fake.get().buttons).toHaveLength(1)
  })
  it('отказ от подтверждения не сбрасывает журнал и пароль',async()=>{
    const fake=backend();invokeMock.mockImplementation(fake.invoke);tauriConfirm(false)
    await mount();await pad()
    await ui.click(screen.getByRole('button',{name:'Настройки'}))
    const summary=await screen.findByText('Забыли пароль?')
    await ui.click(summary)
    const box=summary.closest('details') as HTMLElement
    const pw=within(box).getByLabelText('Новый пароль')
    fireEvent.change(pw,{target:{value:'abcd1234'}})
    fireEvent.change(within(box).getByLabelText('Повтор'),{target:{value:'abcd1234'}})
    const submit=within(box).getByRole('button',{name:'Сбросить журнал и задать пароль'})
    await waitFor(()=>expect(submit).toBeEnabled())
    fireEvent.submit(submit.closest('form')!)
    await sleep(50)
    expect(calls('journal_reset')).toHaveLength(0)
    confirmMock.mockResolvedValueOnce(true)
    fireEvent.submit(submit.closest('form')!)
    await waitFor(()=>expect(calls('journal_reset')).toHaveLength(1))
  })
})

describe('гонки сохранения',()=>{
  it('возврат значения во время записи доходит до диска',async()=>{
    const fake=backend();let release:()=>void=()=>{};let held=false
    invokeMock.mockImplementation((cmd:string,args?:{deck?:Wire})=>{
      if(cmd==='put_deck'&&!held){held=true;return new Promise(res=>{release=()=>res(fake.invoke(cmd,args))})}
      return fake.invoke(cmd,args)
    })
    await mount();await pad()
    await ui.click(screen.getByRole('button',{name:'Настроить'}))
    fireEvent.change(screen.getByLabelText('Столбцов'),{target:{value:'5'}})
    await waitFor(()=>expect(calls('put_deck')).toHaveLength(1))
    fireEvent.change(screen.getByLabelText('Столбцов'),{target:{value:'4'}})
    await sleep(400);release();await sleep(400)
    expect(fake.get().columns).toBe(4)
  })
  it('запуск сразу после правки исполняет новую команду',async()=>{
    const fake=backend();invokeMock.mockImplementation(fake.invoke)
    await mount();await pad()
    await ui.click(screen.getByRole('button',{name:'Изменить: Бэкап'}))
    fireEvent.change(screen.getByLabelText('Команда'),{target:{value:'Write-Output new'}})
    fireEvent.click(screen.getByRole('button',{name:'Сохранить'}))
    fireEvent.click(await pad())
    await waitFor(()=>expect(calls('run_button')).toHaveLength(1))
    expect(fake.get().buttons[0].command).toBe('Write-Output new')
    expect((calls('run_button')[0][1] as {expectedRevision:number}).expectedRevision).toBe(2)
  })
})

describe('отказы и проверка ввода',()=>{
  it('при ошибке загрузки не показывает кнопки-примеры',async()=>{
    invokeMock.mockImplementation((cmd:string)=>cmd==='get_deck'?Promise.reject('Файл панели повреждён')
      :Promise.resolve({installed:false,running:false}))
    await mount();await screen.findByText(/Не удалось загрузить панель/)
    expect(screen.queryByText('Очистка Temp')).not.toBeInTheDocument()
    expect(screen.getByRole('button',{name:/Новая кнопка/})).toBeDisabled()
  })
  it('пока Rust не проверил cron, сохранить нельзя',async()=>{
    const fake=backend();invokeMock.mockImplementation(fake.invoke)
    await mount();await ui.click(await screen.findByRole('button',{name:'Изменить: Бэкап'}))
    fireEvent.change(screen.getByLabelText(/Расписание \(cron\)/),{target:{value:'0 99 * * *'}})
    expect(screen.getByRole('button',{name:'Сохранить'})).toBeDisabled()
  })
  it('неизвестный номер значка не роняет панель',async()=>{
    const fake=backend({icon:200});invokeMock.mockImplementation(fake.invoke)
    await mount()
    expect(await screen.findByText('Бэкап')).toBeInTheDocument()
  })
  it('страница расписаний показывает предупреждение о службе из другой папки',async()=>{
    const fake=backend()
    invokeMock.mockImplementation((cmd:string,args?:{deck?:Wire})=>cmd==='service_status'
      ? Promise.resolve({state:'running',installed:true,running:true,name:'ScriptDeck',message:'Служба обслуживает другую папку: C:\\OldSD'})
      : fake.invoke(cmd,args))
    await mount()
    await ui.click(screen.getByRole('button',{name:'Расписание'}))
    expect(await screen.findByText('Служба обслуживает другую папку: C:\\OldSD')).toBeInTheDocument()
  })
  it('панель из резервной копии показывает баннер до явного сохранения',async()=>{
    const fake=backend({}, {recovered:true});invokeMock.mockImplementation(fake.invoke)
    await mount()
    expect(await screen.findByText(/Панель восстановлена из резервной копии/)).toBeInTheDocument()
    expect(calls('put_deck')).toHaveLength(0)
    await ui.click(screen.getByRole('button',{name:'Настроить'}))
    fireEvent.change(screen.getByLabelText('Столбцов'),{target:{value:'5'}})
    await waitFor(()=>expect(calls('put_deck').length).toBeGreaterThanOrEqual(1))
    await waitFor(()=>expect(screen.queryByText(/Панель восстановлена из резервной копии/)).not.toBeInTheDocument())
  })
})
