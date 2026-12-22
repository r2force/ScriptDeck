// @vitest-environment jsdom
// N-08: параллельные запуски разных кнопок, отмена своего запуска, повторный клик
// по выполняющейся кнопке и признак сокращённого вывода.
import {afterEach,describe,expect,it,vi} from 'vitest'
import '@testing-library/jest-dom/vitest'
import {cleanup,render,screen,waitFor,within} from '@testing-library/react'
import userEvent from '@testing-library/user-event'

const invokeMock=vi.fn()
vi.mock('@tauri-apps/api/core',()=>({invoke:(...a:unknown[])=>invokeMock(...a)}))
vi.mock('@tauri-apps/plugin-dialog',()=>({open:vi.fn(),confirm:vi.fn().mockResolvedValue(true)}))

const A='aaaaaaaa-1111-1111-1111-111111111111'
const B='bbbbbbbb-2222-2222-2222-222222222222'
const btnA={id:A,name:'Первая задача',icon:0,color:0,shell:'powershell',command:'Write-Output A',workingDir:'.',timeoutSeconds:300,confirm:false,cron:null,enabled:true,elevated:false}
const btnB={id:B,name:'Вторая задача',icon:1,color:1,shell:'powershell',command:'Write-Output B',workingDir:'.',timeoutSeconds:300,confirm:false,cron:null,enabled:true,elevated:false}
const unlocked={password:true,legacy:false,unlocked:true,pending:0,error:null}

function deferred<T>(){
  let resolve!:(value:T)=>void
  const promise=new Promise<T>(r=>{resolve=r})
  return {promise,resolve}
}

type Pending={promise:Promise<unknown>;resolve:(value:unknown)=>void}

function fakeBackend(){
  const pending:Record<string,Pending>={}
  const invoke=(cmd:string,args?:{buttonId?:string;deck?:unknown}):Promise<unknown>=>{
    if(cmd==='get_deck')return Promise.resolve({deck:{version:1,revision:1,columns:4,rows:2,buttonSize:100,buttons:[btnA,btnB]},recovered:false})
    if(cmd==='get_runs')return Promise.resolve({rows:[],skipped:0,locked:false})
    if(cmd==='journal_status')return Promise.resolve({...unlocked})
    if(cmd==='service_status')return Promise.resolve({installed:true,running:true,state:'running',name:'ScriptDeck'})
    if(cmd==='put_deck')return Promise.resolve(2)
    if(cmd==='cancel_button')return Promise.resolve(true)
    if(cmd==='run_button'){
      const id=args?.buttonId??''
      const d=deferred<unknown>()
      pending[id]=d
      return d.promise
    }
    return Promise.resolve(null)
  }
  return {invoke,pending}
}

async function mount(){
  vi.resetModules()
  Object.defineProperty(window,'__TAURI_INTERNALS__',{value:{},configurable:true})
  const {default:Deck}=await import('./Deck')
  return render(<Deck/>)
}

const runButtonCalls=()=>invokeMock.mock.calls.filter(c=>c[0]==='run_button')
const cancelCalls=()=>invokeMock.mock.calls.filter(c=>c[0]==='cancel_button')
const pad=(name:string)=>within(document.querySelector('.pads') as HTMLElement).getByText(name).closest('button') as HTMLElement

// Блок одного запуска на панели: карточка `.logBox` с именем кнопки.
function runCard(buttonName:string){
  const dt=screen.getAllByText('Кнопка').map(el=>el.parentElement!).find(dl=>within(dl).queryByText(buttonName))
  expect(dt).toBeTruthy()
  return dt!.closest('.logBox') as HTMLElement
}

afterEach(()=>{
  cleanup()
  localStorage.clear()
  invokeMock.mockReset()
  delete (window as Window & {__TAURI_INTERNALS__?:unknown}).__TAURI_INTERNALS__
})

describe('N-08 параллельные запуски',()=>{
  it('два запуска выполняются параллельно, остановка и результат у каждого свои',async()=>{
    const ui=userEvent.setup({delay:null})
    const fake=fakeBackend()
    invokeMock.mockImplementation(fake.invoke)
    await mount()

    await ui.click(await screen.findByText('Первая задача').then(()=>pad('Первая задача')))
    await ui.click(pad('Вторая задача'))

    await waitFor(()=>expect(runButtonCalls()).toHaveLength(2))
    expect(runButtonCalls().map(c=>(c[1] as {buttonId:string}).buttonId)).toEqual([A,B])

    // У обоих запущенных кнопок есть своя «Остановить».
    await waitFor(()=>expect(within(runCard('Первая задача')).getByRole('button',{name:'Остановить'})).toBeInTheDocument())
    expect(within(runCard('Вторая задача')).getByRole('button',{name:'Остановить'})).toBeInTheDocument()

    // Останавливаем только первую — cancel_button уходит с её buttonId.
    await ui.click(within(runCard('Первая задача')).getByRole('button',{name:'Остановить'}))
    expect(cancelCalls()).toHaveLength(1)
    expect((cancelCalls()[0][1] as {buttonId:string}).buttonId).toBe(A)
    expect(within(runCard('Вторая задача')).getByRole('button',{name:'Остановить'})).toBeInTheDocument()

    // Вторая завершается первой: её результат виден, первая всё ещё выполняется.
    fake.pending[B].resolve({
      runId:'r-b',buttonId:B,startedAt:'2026-12-22T10:00:00Z',durationMs:1000,exitCode:0,
      cancelled:false,timedOut:false,stdout:'РЕЗУЛЬТАТ-Б',stderr:'',executedCommand:'powershell -File b.ps1',outputTruncated:false,error:null,
    })
    expect(await within(runCard('Вторая задача')).findByText(/РЕЗУЛЬТАТ-Б/)).toBeInTheDocument()
    expect(within(runCard('Первая задача')).queryByText(/РЕЗУЛЬТАТ-Б/)).toBeNull()
    expect(within(runCard('Первая задача')).getByRole('button',{name:'Остановить'})).toBeInTheDocument()

    // Первая завершается позже: её результат ТОЖЕ виден (раньше терялся по `current.key`), а результат Б не пропадает.
    fake.pending[A].resolve({
      runId:'r-a',buttonId:A,startedAt:'2026-12-22T10:00:01Z',durationMs:3000,exitCode:0,
      cancelled:false,timedOut:false,stdout:'РЕЗУЛЬТАТ-А',stderr:'',executedCommand:'powershell -File a.ps1',outputTruncated:false,error:null,
    })
    expect(await within(runCard('Первая задача')).findByText(/РЕЗУЛЬТАТ-А/)).toBeInTheDocument()
    expect(within(runCard('Вторая задача')).getByText(/РЕЗУЛЬТАТ-Б/)).toBeInTheDocument()
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
  })

  it('повторный клик по выполняющейся кнопке сообщает об этом и не запускает дубликат',async()=>{
    const ui=userEvent.setup({delay:null})
    const fake=fakeBackend()
    invokeMock.mockImplementation(fake.invoke)
    await mount()

    const button=await screen.findByText('Первая задача')
    await ui.click(button.closest('button') as HTMLElement)
    await waitFor(()=>expect(runButtonCalls()).toHaveLength(1))
    await ui.click(pad('Первая задача'))

    expect(runButtonCalls()).toHaveLength(1)
    expect(screen.getByRole('status')).toHaveTextContent('Кнопка «Первая задача» уже выполняется')
    expect(pad('Первая задача')).toBeInTheDocument()
    expect(runCard('Первая задача')).toBeInTheDocument()
    expect(within(runCard('Первая задача')).getByRole('button',{name:'Остановить'})).toBeInTheDocument()
  })

  it('outputTruncated живого запуска отображается пользователю',async()=>{
    const ui=userEvent.setup({delay:null})
    const fake=fakeBackend()
    invokeMock.mockImplementation(fake.invoke)
    await mount()

    await ui.click(await screen.findByText('Первая задача').then(()=>pad('Первая задача')))
    await waitFor(()=>expect(runButtonCalls()).toHaveLength(1))
    fake.pending[A].resolve({
      runId:'r-a',buttonId:A,startedAt:'2026-12-22T10:00:00Z',durationMs:500,exitCode:0,
      cancelled:false,timedOut:false,stdout:'последние строки вывода',stderr:'',executedCommand:'powershell -File a.ps1',outputTruncated:true,error:null,
    })

    await waitFor(()=>expect(screen.getByText(/… вывод сокращён/)).toBeInTheDocument())
    expect(screen.getByText(/последние строки вывода/)).toBeInTheDocument()
  })
})
