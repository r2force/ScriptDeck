// @vitest-environment jsdom
// Раздел «Мелочи»: «Отменить изменения» и «Обновить панель» делают разное.
import {afterEach,describe,expect,it,vi} from 'vitest'
import '@testing-library/jest-dom/vitest'
import {cleanup,fireEvent,render,screen,waitFor} from '@testing-library/react'
import userEvent from '@testing-library/user-event'

const invokeMock=vi.fn()
vi.mock('@tauri-apps/api/core',()=>({invoke:(...args:unknown[])=>invokeMock(...args)}))
vi.mock('@tauri-apps/plugin-dialog',()=>({open:vi.fn(),confirm:vi.fn().mockResolvedValue(true)}))

const initialButton={id:'11111111-1111-1111-1111-111111111111',name:'Бэкап',icon:0,color:0,shell:'powershell',command:'Write-Output hi',workingDir:'.',timeoutSeconds:300,confirm:false,cron:null,enabled:true,elevated:false}
const calls=(name:string)=>invokeMock.mock.calls.filter(c=>c[0]===name)
const sleep=(ms:number)=>new Promise(r=>setTimeout(r,ms))

function fakeBackend(){
  let stored={version:1,revision:7,columns:4,rows:2,buttonSize:100,buttons:[{...initialButton}]}
  let failWith:string|null='Ошибка записи файла панели'
  const invoke=(cmd:string,args?:{deck?:typeof stored}):Promise<unknown>=>{
    if(cmd==='get_deck')return Promise.resolve({deck:structuredClone(stored),recovered:false})
    if(cmd==='get_runs')return Promise.resolve({rows:[],skipped:0,locked:false})
    if(cmd==='journal_status')return Promise.resolve({password:false,legacy:false,unlocked:false,pending:0,error:null})
    if(cmd==='service_status')return Promise.resolve({installed:true,running:true,state:'running',name:'ScriptDeck'})
    if(cmd==='put_deck'){
      const deck=args!.deck!
      if(deck.revision!==stored.revision)return Promise.reject('Панель изменена в другом окне; обновите её перед сохранением')
      if(failWith)return Promise.reject(failWith)
      stored={...structuredClone(deck),revision:stored.revision+1}
      return Promise.resolve(stored.revision)
    }
    return Promise.resolve(null)
  }
  return {
    invoke,
    get:()=>structuredClone(stored),
    fail:(message:string|null)=>{failWith=message},
    externalWrite:()=>{stored={...structuredClone(stored),revision:stored.revision+5,buttons:[...stored.buttons,{...initialButton,id:'22222222-2222-2222-2222-222222222222',name:'Из другого окна',shell:'cmd'}]}},
  }
}

async function mount(){
  vi.resetModules()
  Object.defineProperty(window,'__TAURI_INTERNALS__',{value:{},configurable:true})
  const {default:Deck}=await import('./Deck')
  return render(<Deck/>)
}

afterEach(()=>{
  cleanup()
  localStorage.clear()
  invokeMock.mockReset()
  delete (window as Window & {__TAURI_INTERNALS__?:unknown}).__TAURI_INTERNALS__
})

describe('кнопки баннера ошибок сохранения и конфликта',()=>{
  it('«Отменить изменения» откатывает правки к последнему сохранённому снимку без чтения диска и без повторной записи',async()=>{
    const ui=userEvent.setup({delay:null})
    const fake=fakeBackend()
    invokeMock.mockImplementation(fake.invoke)
    await mount()
    expect(await screen.findByText('Бэкап')).toBeInTheDocument()
    expect(calls('get_deck')).toHaveLength(1)

    await ui.click(screen.getByRole('button',{name:'Изменить: Бэкап'}))
    fireEvent.change(screen.getByLabelText('Название'),{target:{value:'Временное имя'}})
    await ui.click(screen.getByRole('button',{name:'Сохранить'}))

    expect(await screen.findByRole('button',{name:'Отменить изменения'})).toBeInTheDocument()
    expect(screen.queryByRole('button',{name:'Обновить панель'})).toBeNull()
    await ui.click(screen.getByRole('button',{name:'Отменить изменения'}))

    expect(screen.queryByText('Временное имя')).toBeNull()
    expect(screen.getByText('Бэкап')).toBeInTheDocument()
    expect(screen.queryByRole('button',{name:'Отменить изменения'})).toBeNull()
    // Ни нового чтения с диска, ни отложенной записи возвращённых кнопок.
    expect(calls('get_deck')).toHaveLength(1)
    const putsAfterDiscard=calls('put_deck').length
    await sleep(400)
    expect(calls('put_deck')).toHaveLength(putsAfterDiscard)
  })

  it('при конфликте показывается «Обновить панель», которая забирает ревизию и кнопки с диска',async()=>{
    const ui=userEvent.setup({delay:null})
    const fake=fakeBackend()
    invokeMock.mockImplementation(fake.invoke)
    await mount()
    expect(await screen.findByText('Бэкап')).toBeInTheDocument()

    fake.fail(null)
    fake.externalWrite() // ревизия на диске выросла, появилась чужая кнопка

    await ui.click(screen.getByRole('button',{name:'Изменить: Бэкап'}))
    fireEvent.change(screen.getByLabelText('Название'),{target:{value:'Локальная правка'}})
    await ui.click(screen.getByRole('button',{name:'Сохранить'}))

    await waitFor(()=>expect(screen.getByRole('button',{name:'Обновить панель'})).toBeInTheDocument())
    expect(screen.queryByRole('button',{name:'Отменить изменения'})).toBeNull()

    await ui.click(screen.getByRole('button',{name:'Обновить панель'}))
    expect(await screen.findByText('Из другого окна')).toBeInTheDocument()
    expect(screen.getByText('Бэкап')).toBeInTheDocument()
    expect(screen.queryByRole('button',{name:'Обновить панель'})).toBeNull()

    // Ревизия обновлена: следующая правка сохраняется без нового конфликта.
    await ui.click(screen.getByRole('button',{name:'Изменить: Бэкап'}))
    fireEvent.change(screen.getByLabelText('Название'),{target:{value:'После обновления'}})
    await ui.click(screen.getByRole('button',{name:'Сохранить'}))
    await waitFor(()=>expect(fake.get().buttons.some(b=>b.name==='После обновления')).toBe(true))
    expect(screen.queryByText(/другом окне/)).toBeNull()
  })
})
