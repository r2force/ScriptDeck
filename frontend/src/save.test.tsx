// @vitest-environment jsdom
// Панель сохраняется только тогда, когда клиент присылает ту ревизию, что
// лежит в файле, и не путает её со схемной версией. Тесты гоняют фейковый
// бэкенд с теми же правилами, что `deck_core::save_deck` и `run_button`:
// именно эта граница не была покрыта, из-за чего каждая вторая запись
// отклонялась с «Панель изменена в другом окне», кнопка не попадала на диск,
// а запуск падал с «Кнопка не найдена в сохранённой панели».
import {afterEach,describe,expect,it,vi} from 'vitest'
import '@testing-library/jest-dom/vitest'
import {cleanup,fireEvent,render,screen,waitFor} from '@testing-library/react'
import userEvent from '@testing-library/user-event'

// delay:null — ввод без искусственных пауз: длинные значения в нескольких
// полях иначе не успевают в лимит теста на медленном Windows-раннере.
const ui=userEvent.setup({delay:null})

const invokeMock=vi.fn()
vi.mock('@tauri-apps/api/core',()=>({invoke:(...args:unknown[])=>invokeMock(...args)}))
vi.mock('@tauri-apps/plugin-dialog',()=>({open:vi.fn()}))

type WireButton=Record<string,unknown> & {id:string;name:string}
type WireDeck={version:number;revision:number;columns:number;rows:number;buttonSize:number;buttons:WireButton[]}

const runOutputFixture={
  runId:'33333333-3333-3333-3333-333333333333',
  buttonId:'',
  startedAt:'2026-05-17T21:24:00.000Z',
  durationMs:2000,
  exitCode:0,
  cancelled:false,
  timedOut:false,
  stdout:'готово',
  stderr:'',
  executedCommand:'powershell -File x.ps1',
  outputTruncated:false,
  error:null,
}

// Фейковый бэкенд: сверяет ревизию и версию как deck-core, ищет кнопку для
// запуска по id как run_button. Возвращает сохранённую панель для проверок.
function backend(initial:Partial<WireDeck>={}){
  let stored:WireDeck={
    version:1,revision:7,columns:4,rows:2,buttonSize:100,buttons:[],
    ...JSON.parse(JSON.stringify(initial)),
  }
  const clone=(value:unknown)=>JSON.parse(JSON.stringify(value))
  const invoke=(cmd:string,args?:{deck?:WireDeck;buttonId?:string})=>{
    switch(cmd){
      case 'get_deck':
        return Promise.resolve({deck:clone(stored),recovered:false})
      case 'get_runs':
        return Promise.resolve({rows:[],skipped:0})
      case 'service_status':
        return Promise.resolve({state:'stopped',installed:true,running:false})
      case 'preview_cron':
        return Promise.resolve(['2026-05-18T20:00:00+03:00'])
      case 'put_deck':{
        const deck=args?.deck as WireDeck
        if(deck.version!==1)return Promise.reject(`Неподдерживаемая версия панели: ${deck.version}`)
        if(deck.revision!==stored.revision)return Promise.reject('Панель изменена в другом окне; обновите её перед сохранением')
        stored={...clone(deck),revision:stored.revision+1}
        return Promise.resolve(stored.revision)
      }
      case 'run_button':{
        const found=stored.buttons.find(button=>button.id===args?.buttonId)
        if(!found)return Promise.reject('Кнопка не найдена в сохранённой панели')
        return Promise.resolve({...runOutputFixture,buttonId:found.id})
      }
      default:
        return Promise.resolve(1)
    }
  }
  return {invoke,get:()=>stored,put:()=>clone(stored),set:(next:WireDeck)=>{stored=next}}
}

async function mountNative(){
  vi.resetModules()
  Object.defineProperty(window,'__TAURI_INTERNALS__',{value:{},configurable:true})
  const {default:Deck}=await import('./Deck')
  return render(<Deck/>)
}

async function createButton(name:string,command:string){
  await ui.click(screen.getByRole('button',{name:/Новая кнопка/}))
  await ui.type(screen.getByLabelText('Название'),name)
  await ui.type(screen.getByLabelText('Команда'),command)
  await ui.click(screen.getByRole('button',{name:'Сохранить'}))
}

const putDecks=()=>invokeMock.mock.calls.filter(call=>call[0]==='put_deck').map(call=>(call[1] as {deck:WireDeck}).deck)

afterEach(()=>{
  cleanup()
  localStorage.clear()
  invokeMock.mockReset()
  delete (window as Window & {__TAURI_INTERNALS__?:unknown}).__TAURI_INTERNALS__
})

describe('сохранение панели по ревизии',()=>{
  it('записывает новую кнопку и она остаётся после перезапуска',async()=>{
    const fake=backend()
    invokeMock.mockImplementation(fake.invoke)
    await mountNative()
    await waitFor(()=>expect(invokeMock).toHaveBeenCalledWith('get_deck'))

    await createButton('Ночная копия','Write-Output night')
    await waitFor(()=>expect(fake.get().buttons).toHaveLength(1))
    expect(fake.get().revision).toBe(8)
    expect(screen.queryByText(/Не удалось сохранить панель/)).not.toBeInTheDocument()

    const savedId=fake.get().buttons[0].id
    cleanup()
    invokeMock.mockReset()
    invokeMock.mockImplementation(fake.invoke)
    await mountNative()
    expect(await screen.findByText('Ночная копия')).toBeInTheDocument()
    expect(fake.get().buttons[0].id).toBe(savedId)
  })

  it('шлёт ревизию из файла, а схемную версию не подменяет ревизией',async()=>{
    const fake=backend({revision:7})
    invokeMock.mockImplementation(fake.invoke)
    await mountNative()
    await waitFor(()=>expect(invokeMock).toHaveBeenCalledWith('get_deck'))

    await createButton('Первая','Get-Date')
    await waitFor(()=>expect(fake.get().buttons).toHaveLength(1))
    expect(putDecks()[0]).toMatchObject({version:1,revision:7})

    await ui.click(screen.getByRole('button',{name:'Настроить'}))
    fireEvent.change(screen.getByLabelText('Столбцов'),{target:{value:'5'}})
    await waitFor(()=>expect(fake.get().columns).toBe(5))
    const second=putDecks().at(-1)!
    expect(second).toMatchObject({version:1,revision:8})
    expect(screen.queryByText(/Неподдерживаемая версия/)).not.toBeInTheDocument()
  })

  it('не переписывает панель сразу после загрузки',async()=>{
    const fake=backend()
    invokeMock.mockImplementation(fake.invoke)
    await mountNative()
    await waitFor(()=>expect(invokeMock).toHaveBeenCalledWith('get_deck'))
    await new Promise(resolve=>setTimeout(resolve,500))
    expect(putDecks()).toHaveLength(0)
    expect(fake.get().revision).toBe(7)
  })

  it('держит один и тот же id кнопки между сохранениями',async()=>{
    const fake=backend()
    invokeMock.mockImplementation(fake.invoke)
    await mountNative()
    await waitFor(()=>expect(invokeMock).toHaveBeenCalledWith('get_deck'))
    await createButton('Стабильная','Get-Date')
    await waitFor(()=>expect(fake.get().buttons).toHaveLength(1))
    const firstId=fake.get().buttons[0].id

    await ui.click(screen.getByRole('button',{name:'Настроить'}))
    fireEvent.change(screen.getByLabelText('Столбцов'),{target:{value:'3'}})
    await waitFor(()=>expect(fake.get().columns).toBe(3))
    expect(fake.get().buttons[0].id).toBe(firstId)
  })

  it('запускает именно сохранённую кнопку',async()=>{
    const fake=backend()
    invokeMock.mockImplementation(fake.invoke)
    await mountNative()
    await waitFor(()=>expect(invokeMock).toHaveBeenCalledWith('get_deck'))
    await createButton('Ручная кнопка','Write-Output hi')
    await waitFor(()=>expect(fake.get().buttons).toHaveLength(1))

    const pad=(await screen.findAllByText('Ручная кнопка'))[0].closest('button') as HTMLElement
    await ui.click(pad)
    await waitFor(()=>expect(invokeMock.mock.calls.some(call=>call[0]==='run_button')).toBe(true))
    const runCall=invokeMock.mock.calls.find(call=>call[0]==='run_button')!
    expect((runCall[1] as {buttonId:string}).buttonId).toBe(fake.get().buttons[0].id)
    expect(await screen.findByText(/STDOUT/)).toBeInTheDocument()
    expect(screen.queryByText(/Кнопка не найдена/)).not.toBeInTheDocument()
  })

  it('запускает кнопку только после подтверждения записи',async()=>{
    const fake=backend()
    invokeMock.mockImplementation(fake.invoke)
    await mountNative()
    await waitFor(()=>expect(invokeMock).toHaveBeenCalledWith('get_deck'))
    await createButton('Медленная запись','Write-Output slow')
    await waitFor(()=>expect(fake.get().buttons).toHaveLength(1))
    // Правка, запись которой задерживается: запуск не должен опередить её.
    invokeMock.mockClear()
    const realPut=fake.invoke
    let release:(value:unknown)=>void=()=>{}
    invokeMock.mockImplementation((cmd:string,args?:{deck?:WireDeck;buttonId?:string})=>{
      if(cmd==='put_deck')return new Promise(resolve=>{release=()=>resolve(realPut(cmd,args))})
      return realPut(cmd,args)
    })
    await ui.click(screen.getByRole('button',{name:'Настроить'}))
    fireEvent.change(screen.getByLabelText('Столбцов'),{target:{value:'5'}})
    await waitFor(()=>expect(invokeMock.mock.calls.some(call=>call[0]==='put_deck')).toBe(true))
    // Выходим из режима правки: в нём клик по кнопке открывает диалог.
    await ui.click(screen.getByRole('button',{name:'Готово'}))
    const pad=(await screen.findAllByText('Медленная запись'))[0].closest('button') as HTMLElement
    await ui.click(pad)
    await new Promise(resolve=>setTimeout(resolve,150))
    expect(invokeMock.mock.calls.some(call=>call[0]==='run_button')).toBe(false)
    release(undefined)
    await waitFor(()=>expect(invokeMock.mock.calls.some(call=>call[0]==='run_button')).toBe(true))
    const runCall=invokeMock.mock.calls.find(call=>call[0]==='run_button')!
    expect((runCall[1] as {expectedRevision:number}).expectedRevision).toBe(fake.get().revision)
  })

  it('не запускает кнопку, если запись отклонена, и разрешает после «Повторить»',async()=>{
    const fake=backend()
    invokeMock.mockImplementation(fake.invoke)
    await mountNative()
    await waitFor(()=>expect(invokeMock).toHaveBeenCalledWith('get_deck'))
    await createButton('Отказ записи','Write-Output nope')
    await waitFor(()=>expect(fake.get().buttons).toHaveLength(1))
    // Диск недоступен: следующая запись падает.
    let fail=true
    invokeMock.mockImplementation((cmd:string,args?:{deck?:WireDeck;buttonId?:string})=>{
      if(cmd==='put_deck'&&fail)return Promise.reject('Не удалось записать временный файл: занято')
      return fake.invoke(cmd,args)
    })
    await ui.click(screen.getByRole('button',{name:'Настроить'}))
    fireEvent.change(screen.getByLabelText('Столбцов'),{target:{value:'3'}})
    await waitFor(()=>expect(screen.getByText(/Не удалось сохранить панель/)).toBeInTheDocument())
    await ui.click(screen.getByRole('button',{name:'Готово'}))
    const pad=(await screen.findAllByText('Отказ записи'))[0].closest('button') as HTMLElement
    await ui.click(pad)
    expect(await screen.findByText(/запуск отменён/)).toBeInTheDocument()
    expect(invokeMock.mock.calls.some(call=>call[0]==='run_button')).toBe(false)
    // «Повторить» и повторный запуск проходят.
    fail=false
    await ui.click(screen.getByRole('button',{name:'Повторить'}))
    await waitFor(()=>expect(fake.get().columns).toBe(3))
    await ui.click(pad)
    await waitFor(()=>expect(invokeMock.mock.calls.some(call=>call[0]==='run_button')).toBe(true))
  })

  it('после конфликта предлагает перезагрузить панель вместо перезаписи',async()=>{
    const fake=backend({buttons:[{id:'11111111-1111-1111-1111-111111111111',name:'Бэкап',icon:0,color:0,shell:'powershell',command:'Write-Output hi',workingDir:'.',timeoutSeconds:300,confirm:false,cron:null,enabled:true}]})
    invokeMock.mockImplementation(fake.invoke)
    await mountNative()
    expect(await screen.findByText('Бэкап')).toBeInTheDocument()

    // Другое окно записало панель: файл ушёл вперёд по ревизии.
    fake.set({...fake.put(),revision:9,buttons:[...fake.get().buttons,{id:'44444444-4444-4444-4444-444444444444',name:'Из другого окна',icon:1,color:1,shell:'cmd',command:'echo hi',workingDir:'.',timeoutSeconds:60,confirm:false,cron:null,enabled:true}]})

    await createButton('Моя кнопка','Get-Date')
    expect(await screen.findByText(/Панель изменена в другом окне/)).toBeInTheDocument()
    expect(fake.get().buttons.some(button=>button.name==='Моя кнопка')).toBe(false)

    await ui.click(screen.getByRole('button',{name:'Обновить панель'}))
    expect(await screen.findByText('Из другого окна')).toBeInTheDocument()
    expect(screen.queryByText(/Панель изменена в другом окне/)).not.toBeInTheDocument()
  })
})
