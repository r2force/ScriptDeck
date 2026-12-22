// @vitest-environment jsdom
import {afterEach,describe,expect,it,vi} from 'vitest'
import '@testing-library/jest-dom/vitest'
import {cleanup,fireEvent,render,screen,waitFor} from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import {mergeByKey} from './ipc'

const invokeMock=vi.fn()
vi.mock('@tauri-apps/api/core',()=>({invoke:(...args:unknown[])=>invokeMock(...args)}))
vi.mock('@tauri-apps/plugin-dialog',()=>({open:vi.fn()}))

const deckFixture={
  version:1,
  revision:7,
  columns:4,
  rows:2,
  buttonSize:100,
  buttons:[{
    id:'11111111-1111-1111-1111-111111111111',
    name:'Бэкап',
    icon:0,
    color:0,
    shell:'Powershell',
    command:'Write-Output hi',
    workingDir:'.',
    timeoutSeconds:300,
    confirm:false,
    cron:null,
    enabled:true,
  }],
}

const summaryFixture={
  id:'22222222-2222-2222-2222-222222222222',
  buttonId:'11111111-1111-1111-1111-111111111111',
  buttonName:'Бэкап-журнал',
  shell:'PowerShell',
  source:'Вручную',
  startedAt:'2026-05-17T21:24:00.000Z',
  durationMs:1200,
  exitCode:0,
  cancelled:false,
  timedOut:false,
  error:null,
}

const unlockedJournal={password:true,legacy:false,unlocked:true,pending:0,error:null}
const lockedJournal={password:true,legacy:false,unlocked:false,pending:0,error:null}

const detailsFixture={
  command:"Write-Output 'бэкап'",
  executedCommand:"powershell -Command Write-Output 'бэкап'",
  workingDir:'C:\\work',
  stdout:'бэкап завершён',
  stderr:'',
  outputTruncated:false,
}

const runOutputFixture={
  runId:'33333333-3333-3333-3333-333333333333',
  buttonId:'11111111-1111-1111-1111-111111111111',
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

async function mount(native=false){
  vi.resetModules()
  if(native) Object.defineProperty(window,'__TAURI_INTERNALS__',{value:{},configurable:true})
  else delete (window as Window & {__TAURI_INTERNALS__?:unknown}).__TAURI_INTERNALS__
  const {default:Deck}=await import('./Deck')
  return render(<Deck/>)
}

afterEach(()=>{cleanup();localStorage.clear();invokeMock.mockReset();delete (window as Window & {__TAURI_INTERNALS__?:unknown}).__TAURI_INTERNALS__})

describe('reported regressions',()=>{
  it('lets a user fill required fields and save a newly created button',async()=>{
    await mount()
    await userEvent.click(screen.getByRole('button',{name:/Новая кнопка/}))
    await userEvent.type(screen.getByLabelText('Название'),'Моя кнопка')
    await userEvent.type(screen.getByLabelText('Команда'),'Write-Output test')
    const save=screen.getByRole('button',{name:'Сохранить'})
    expect(save).toBeEnabled()
    await userEvent.click(save)
    expect(await screen.findByText('Моя кнопка')).toBeInTheDocument()
  })

  it('does not show the removed plan or mockup-download actions in the app rail',async()=>{
    await mount()
    expect(screen.queryByRole('link',{name:/План разработки/})).not.toBeInTheDocument()
    expect(screen.queryByRole('button',{name:/Скачать макет/})).not.toBeInTheDocument()
  })

  it('shows the service indicator green only after native status reports running',async()=>{
    invokeMock.mockImplementation((cmd:string)=>cmd==='service_status'?Promise.resolve({installed:true,running:true}):Promise.resolve({version:1,columns:4,buttons:[]}))
    await mount(true)
    await waitFor(()=>expect(document.querySelector('.demo i')).toHaveClass('service-running'))
    expect(document.querySelector('.demo i')).not.toHaveClass('service-stopped')
  })

  it('keeps the service indicator yellow when the service is stopped',async()=>{
    invokeMock.mockImplementation((cmd:string)=>cmd==='service_status'?Promise.resolve({installed:true,running:false}):Promise.resolve({version:1,columns:4,buttons:[]}))
    await mount(true)
    await waitFor(()=>expect(document.querySelector('.demo i')).toHaveClass('service-stopped'))
    expect(document.querySelector('.demo i')).not.toHaveClass('service-running')
  })

  it('refreshes service status while the dashboard is open',async()=>{
    invokeMock.mockImplementation((cmd:string)=>cmd==='service_status'?Promise.resolve({installed:true,running:true}):Promise.resolve({version:1,columns:4,buttons:[]}))
    await mount(true)
    await waitFor(()=>expect(invokeMock).toHaveBeenCalledWith('service_status'))
    expect(screen.getByRole('heading',{name:'Панель скриптов'})).toBeInTheDocument()
  })
})

describe('journal from the encrypted store',()=>{
  it('renders rows from get_runs and expands the summary inline, not in a dialog',async()=>{
    invokeMock.mockImplementation((cmd:string)=>{
      if(cmd==='get_deck')return Promise.resolve({deck:deckFixture,recovered:false})
      if(cmd==='get_runs')return Promise.resolve({rows:[summaryFixture],skipped:0,locked:false})
      if(cmd==='journal_status')return Promise.resolve(unlockedJournal)
      if(cmd==='get_run_details')return Promise.resolve(detailsFixture)
      if(cmd==='service_status')return Promise.resolve({state:'stopped',installed:true,running:false})
      return Promise.resolve(1)
    })
    await mount(true)
    await userEvent.click(screen.getByRole('button',{name:'Журнал'}))
    expect(await screen.findByText('Бэкап-журнал')).toBeInTheDocument()
    await userEvent.click(screen.getByText('Бэкап-журнал'))
    // The command and the output come from the decrypted record, not from
    // the row: the row itself never carried them.
    expect(await screen.findByText(/^Write-Output 'бэкап'$/)).toBeInTheDocument()
    expect(await screen.findByText(/бэкап завершён/)).toBeInTheDocument()
    expect(invokeMock).toHaveBeenCalledWith('get_run_details',{runId:summaryFixture.id})
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
  })

  it('asks for the journal password before showing any row',async()=>{
    const passwords:string[]=[]
    invokeMock.mockImplementation((cmd:string,args?:{password?:string})=>{
      if(cmd==='get_deck')return Promise.resolve({deck:{...deckFixture,buttons:[]},recovered:false})
      if(cmd==='get_runs')return Promise.resolve({rows:[summaryFixture],skipped:0,locked:false})
      if(cmd==='service_status')return Promise.resolve({state:'stopped',installed:true,running:false})
      if(cmd==='journal_status')return Promise.resolve(passwords.length?unlockedJournal:lockedJournal)
      if(cmd==='journal_unlock'){
        if(args?.password!=='верный пароль')return Promise.reject('Неверный пароль журнала')
        passwords.push(args.password)
        return Promise.resolve(unlockedJournal)
      }
      return Promise.resolve(1)
    })
    await mount(true)
    await userEvent.click(screen.getByRole('button',{name:'Журнал'}))
    expect(await screen.findByRole('heading',{name:'Журнал зашифрован'})).toBeInTheDocument()
    expect(screen.queryByText('Бэкап-журнал')).not.toBeInTheDocument()
    const open=screen.getByRole('button',{name:/Открыть журнал/})
    expect(open).toBeDisabled()
    await userEvent.type(screen.getByLabelText('Пароль журнала'),'неверный пароль')
    await userEvent.click(open)
    expect(await screen.findByRole('alert')).toHaveTextContent('Неверный пароль журнала')
    await userEvent.clear(screen.getByLabelText('Пароль журнала'))
    await userEvent.type(screen.getByLabelText('Пароль журнала'),'верный пароль')
    await userEvent.click(screen.getByRole('button',{name:/Открыть журнал/}))
    expect(await screen.findByText('Бэкап-журнал')).toBeInTheDocument()
    expect(invokeMock).toHaveBeenCalledWith('journal_unlock',{password:'верный пароль'})
  })

  it('hides the service install button until the journal has a password',async()=>{
    invokeMock.mockImplementation((cmd:string)=>{
      if(cmd==='get_deck')return Promise.resolve({deck:{...deckFixture,buttons:[]},recovered:false})
      if(cmd==='journal_status')return Promise.resolve({...lockedJournal,password:false})
      if(cmd==='service_status')return Promise.resolve({state:'missing',installed:false,running:false,name:'ScriptDeck'})
      if(cmd==='get_runs')return Promise.resolve({rows:[],skipped:0,locked:true})
      return Promise.resolve(1)
    })
    await mount(true)
    await userEvent.click(screen.getByRole('button',{name:'Настройки'}))
    const install=await screen.findByRole('button',{name:/Установить службу/})
    expect(install).toBeDisabled()
    expect(screen.getByRole('note')).toHaveTextContent(/Сначала|пароль журнала|Установка недоступна/)
  })

  it('saves the administrator flag of a button',async()=>{
    const put:unknown[]=[]
    invokeMock.mockImplementation((cmd:string,args?:{deck?:unknown})=>{
      if(cmd==='get_deck')return Promise.resolve({deck:deckFixture,recovered:false})
      if(cmd==='get_runs')return Promise.resolve({rows:[],skipped:0})
      if(cmd==='put_deck'){put.push(args?.deck);return Promise.resolve(8)}
      if(cmd==='service_status')return Promise.resolve({state:'stopped',installed:true,running:false,name:'ScriptDeck'})
      return Promise.resolve(1)
    })
    await mount(true)
    await userEvent.click(await screen.findByRole('button',{name:'Изменить: Бэкап'}))
    const admin=screen.getByRole('checkbox',{name:'Запускать от имени администратора'})
    expect(admin).not.toBeChecked()
    expect(screen.getByRole('button',{name:'Сохранить'})).toBeEnabled()
    await userEvent.click(admin)
    expect(screen.getByRole('checkbox',{name:'Запускать от имени администратора'})).toBeChecked()
    expect(await screen.findByRole('note')).toHaveTextContent(/UAC/)
    const save=screen.getByRole('button',{name:'Сохранить'})
    expect(save).toBeEnabled()
    await userEvent.click(save)
    await waitFor(()=>expect(put.length).toBeGreaterThan(0),{timeout:4000})
    expect((put.at(-1) as {buttons:{elevated:boolean}[]}).buttons[0].elevated).toBe(true)
  })

  it('refuses to schedule an administrator button',async()=>{
    invokeMock.mockImplementation((cmd:string)=>{
      if(cmd==='get_deck')return Promise.resolve({deck:{...deckFixture,buttons:[{...deckFixture.buttons[0],elevated:true}]},recovered:false})
      if(cmd==='get_runs')return Promise.resolve({rows:[],skipped:0})
      if(cmd==='service_status')return Promise.resolve({state:'stopped',installed:true,running:false,name:'ScriptDeck'})
      return Promise.resolve(1)
    })
    await mount(true)
    await userEvent.click(await screen.findByRole('button',{name:'Изменить: Бэкап'}))
    // В фикстуре кнопка уже включена в планировщик, поэтому достаточно
    // ввести выражение: комбинация «администратор + расписание» запрещена.
    expect(screen.getByRole('button',{name:'Сохранить'})).toBeEnabled()
    await userEvent.type(screen.getByLabelText('Расписание (cron)'),'0 20 * * *')
    expect(await screen.findByRole('alert')).toHaveTextContent(/расписание/i)
    expect(screen.getByRole('button',{name:'Сохранить'})).toBeDisabled()
    // Отключение от администратора снимает запрет.
    await userEvent.click(screen.getByRole('checkbox',{name:'Запускать от имени администратора'}))
    await waitFor(()=>
      expect(screen.getByRole('button',{name:'Сохранить'})).toBeEnabled(),{timeout:4000})
  })

  it('reorders buttons from the keyboard in edit mode',async()=>{
    const put:unknown[]=[]
    const twoButtons={...deckFixture,buttons:[...deckFixture.buttons,{...deckFixture.buttons[0],id:'33333333-3333-3333-3333-333333333333',name:'Логи'}]}
    invokeMock.mockImplementation((cmd:string,args?:{deck?:unknown})=>{
      if(cmd==='get_deck')return Promise.resolve({deck:twoButtons,recovered:false})
      if(cmd==='get_runs')return Promise.resolve({rows:[],skipped:0})
      if(cmd==='put_deck'){put.push(args?.deck);return Promise.resolve(8)}
      if(cmd==='service_status')return Promise.resolve({state:'stopped',installed:true,running:false})
      return Promise.resolve(1)
    })
    await mount(true)
    await userEvent.click(screen.getByRole('button',{name:'Настроить'}))
    expect(await screen.findByRole('button',{name:'Готово'})).toBeInTheDocument()
    const before=screen.getAllByLabelText(/^Изменить: /).map(b=>b.getAttribute('aria-label'))
    await userEvent.click(screen.getAllByRole('button',{name:/Переместить правее: /})[0])
    await waitFor(()=>{
      const after=screen.getAllByLabelText(/^Изменить: /).map(b=>b.getAttribute('aria-label'))
      expect(after[0]).toBe(before[1])
      expect(after[1]).toBe(before[0])
    })
    await waitFor(()=>expect(put.length).toBeGreaterThan(0),{timeout:2000})
    const saved=(put.at(-1) as {buttons:{name:string}[]}).buttons.map(b=>b.name)
    expect(saved[0]).toBe(before[1]!.replace('Изменить: ',''))
  })

  it('reports unreadable journal rows instead of an empty journal',async()=>{
    invokeMock.mockImplementation((cmd:string)=>{
      if(cmd==='get_deck')return Promise.resolve({deck:{...deckFixture,buttons:[]},recovered:false})
      if(cmd==='get_runs')return Promise.resolve({rows:[],skipped:3,locked:false})
      if(cmd==='journal_status')return Promise.resolve(unlockedJournal)
      if(cmd==='service_status')return Promise.resolve({state:'stopped',installed:true,running:false})
      return Promise.resolve(1)
    })
    await mount(true)
    await userEvent.click(screen.getByRole('button',{name:'Журнал'}))
    expect(await screen.findByText(/3 записей не удалось прочитать/)).toBeInTheDocument()
  })

  it('mergeByKey never duplicates a run row across polls',()=>{
    const prev=[{key:'a'},{key:'b'}]
    const incoming=[{key:'a'},{key:'c'}]
    expect(mergeByKey(prev,incoming).map(x=>x.key)).toEqual(['a','c','b'])
    expect(mergeByKey(prev,incoming)).toHaveLength(3)
  })
})

describe('run without modal windows',()=>{
  it('shows a running run inline and never opens a dialog',async()=>{
    let resolveRun:(value:unknown)=>void=()=>{}
    invokeMock.mockImplementation((cmd:string)=>{
      if(cmd==='get_deck')return Promise.resolve({deck:deckFixture,recovered:false})
      if(cmd==='get_runs')return Promise.resolve({rows:[],skipped:0})
      if(cmd==='service_status')return Promise.resolve({state:'running',installed:true,running:true})
      if(cmd==='run_button')return new Promise(resolve=>{resolveRun=resolve})
      return Promise.resolve(1)
    })
    await mount(true)
    const padFace=(await screen.findByText('Бэкап')).closest('button')
    expect(padFace).not.toBeNull()
    await userEvent.click(padFace as HTMLElement)
    expect(await screen.findAllByText('Выполняется…')).not.toHaveLength(0)
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
    expect(screen.queryByText(/Демонстрация ·/)).not.toBeInTheDocument()
    resolveRun(runOutputFixture)
    expect(await screen.findByText(/STDOUT/)).toBeInTheDocument()
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
  })
})

describe('examples',()=>{
  it('adds the missing examples without touching the user buttons',async()=>{
    await mount()
    await userEvent.click(screen.getByRole('button',{name:/Новая кнопка/}))
    await userEvent.type(screen.getByLabelText('Название'),'Моя кнопка')
    await userEvent.type(screen.getByLabelText('Команда'),'Write-Output mine')
    await userEvent.click(screen.getByRole('button',{name:'Сохранить'}))
    expect(await screen.findByText('Моя кнопка')).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button',{name:'Настройки'}))
    await userEvent.click(screen.getByRole('button',{name:/Добавить примеры/}))
    await userEvent.click(screen.getByRole('button',{name:'Панель'}))
    expect(await screen.findByText('Моя кнопка')).toBeInTheDocument()
    expect(await screen.findByText('Все примеры уже на панели.')).toBeInTheDocument()
  })
})

describe('debounced save',()=>{
  it('coalesces rapid panel edits into a single put_deck call',async()=>{
    invokeMock.mockImplementation((cmd:string)=>{
      if(cmd==='get_deck')return Promise.resolve({deck:deckFixture,recovered:false})
      if(cmd==='get_runs')return Promise.resolve({rows:[],skipped:0})
      if(cmd==='service_status')return Promise.resolve({state:'stopped',installed:true,running:false})
      return Promise.resolve(1)
    })
    await mount(true)
    await waitFor(()=>expect(invokeMock).toHaveBeenCalledWith('get_deck'))
    // Loading the panel must not write it back (R1: гидратация не пишет).
    await new Promise(resolve=>setTimeout(resolve,500))
    expect(invokeMock.mock.calls.filter(call=>call[0]==='put_deck')).toHaveLength(0)
    await userEvent.click(screen.getByRole('button',{name:'Настроить'}))
    const colsSelect=screen.getByLabelText('Столбцов')
    fireEvent.change(colsSelect,{target:{value:'3'}})
    fireEvent.change(colsSelect,{target:{value:'5'}})
    await new Promise(resolve=>setTimeout(resolve,400))
    const putCalls=invokeMock.mock.calls.filter(call=>call[0]==='put_deck')
    expect(putCalls).toHaveLength(1)
  })
})

describe('cron field',()=>{
  it('keeps typed spaces and never assigns a schedule by itself',async()=>{
    await mount()
    await userEvent.click(screen.getByRole('button',{name:/Новая кнопка/}))
    const field=screen.getByLabelText(/Расписание \(cron\)/)
    // Пустое поле — «без расписания»; шаблон только подсказка в placeholder.
    expect(field).toHaveValue('')
    expect(field).toHaveAttribute('placeholder','0 20 * * *')
    expect(screen.getByLabelText('Включено в планировщик')).toBeDisabled()
    await userEvent.type(field,'0 20 * * *')
    expect(field).toHaveValue('0 20 * * *')
    expect(field).toHaveClass('valid')
    expect(screen.getByRole('status')).toHaveTextContent('Пять полей')
  })

  it('blocks saving when the field count is wrong',async()=>{
    await mount()
    await userEvent.click(screen.getByRole('button',{name:/Новая кнопка/}))
    await userEvent.type(screen.getByLabelText('Название'),'Плохое расписание')
    await userEvent.type(screen.getByLabelText('Команда'),'Get-Date')
    const field=screen.getByLabelText(/Расписание \(cron\)/)
    await userEvent.type(field,'0 20 * *')
    expect(field).toHaveClass('invalid')
    expect(field).toHaveAttribute('aria-invalid','true')
    expect(screen.getByRole('button',{name:'Сохранить'})).toBeDisabled()
  })

  it('highlights what the backend rejects and blocks saving',async()=>{
    invokeMock.mockImplementation((cmd:string,args?:{expression?:string})=>{
      if(cmd==='get_deck')return Promise.resolve({deck:{...deckFixture,buttons:[]},recovered:false})
      if(cmd==='get_runs')return Promise.resolve({rows:[],skipped:0})
      if(cmd==='service_status')return Promise.resolve({state:'stopped',installed:true,running:false})
      if(cmd==='preview_cron')return args?.expression?.includes('99')
        ? Promise.reject('поле «час»: значение 99 вне диапазона 0–23')
        : Promise.resolve(['2026-05-18T20:00:00+03:00'])
      return Promise.resolve(1)
    })
    await mount(true)
    await waitFor(()=>expect(invokeMock).toHaveBeenCalledWith('get_deck'))
    await userEvent.click(screen.getByRole('button',{name:/Новая кнопка/}))
    await userEvent.type(screen.getByLabelText('Название'),'Плохой час')
    await userEvent.type(screen.getByLabelText('Команда'),'Get-Date')
    const field=screen.getByLabelText(/Расписание \(cron\)/)
    await userEvent.type(field,'0 99 * * *')
    await waitFor(()=>expect(field).toHaveClass('invalid'))
    expect(field).toHaveAttribute('aria-invalid','true')
    expect(screen.getByRole('status')).toHaveTextContent('час')
    expect(screen.getByRole('button',{name:'Сохранить'})).toBeDisabled()
  })

  it('stores the template cron with enabled=true after the schedule box is checked',async()=>{
    invokeMock.mockImplementation((cmd:string)=>{
      if(cmd==='get_deck')return Promise.resolve({deck:{...deckFixture,buttons:[]},recovered:false})
      if(cmd==='get_runs')return Promise.resolve({rows:[],skipped:0})
      if(cmd==='service_status')return Promise.resolve({state:'stopped',installed:true,running:false})
      if(cmd==='preview_cron')return Promise.resolve(['2026-05-18T20:00:00+03:00'])
      return Promise.resolve(1)
    })
    await mount(true)
    await waitFor(()=>expect(invokeMock).toHaveBeenCalledWith('get_deck'))
    invokeMock.mockClear()
    await userEvent.click(screen.getByRole('button',{name:/Новая кнопка/}))
    await userEvent.type(screen.getByLabelText('Название'),'Плановая копия')
    await userEvent.type(screen.getByLabelText('Команда'),'Write-Output plan')
    const field=screen.getByLabelText(/Расписание \(cron\)/)
    await userEvent.type(field,'0 20 * * *')
    const toggle=screen.getByLabelText('Включено в планировщик')
    expect(toggle).not.toBeChecked()
    await userEvent.click(toggle)
    // Проверку выражения делает бэкенд: кнопка сохранения включается ответом.
    await waitFor(()=>expect(screen.getByRole('button',{name:'Сохранить'})).toBeEnabled())
    await userEvent.click(screen.getByRole('button',{name:'Сохранить'}))
    const saved=await waitFor(()=>{
      const calls=invokeMock.mock.calls.filter(call=>call[0]==='put_deck')
      expect(calls.length).toBeGreaterThan(0)
      return calls[calls.length-1][1] as {deck:{buttons:Array<Record<string,unknown>>}}
    })
    expect(saved.deck.buttons[0]).toMatchObject({name:'Плановая копия',cron:'0 20 * * *',enabled:true})
  })

  it('keeps the schedule stored but disabled when the box is left unchecked',async()=>{
    invokeMock.mockImplementation((cmd:string)=>{
      if(cmd==='get_deck')return Promise.resolve({deck:{...deckFixture,buttons:[]},recovered:false})
      if(cmd==='get_runs')return Promise.resolve({rows:[],skipped:0})
      if(cmd==='service_status')return Promise.resolve({state:'stopped',installed:true,running:false})
      if(cmd==='preview_cron')return Promise.resolve(['2026-05-18T20:00:00+03:00'])
      return Promise.resolve(1)
    })
    await mount(true)
    await waitFor(()=>expect(invokeMock).toHaveBeenCalledWith('get_deck'))
    invokeMock.mockClear()
    await userEvent.click(screen.getByRole('button',{name:/Новая кнопка/}))
    await userEvent.type(screen.getByLabelText('Название'),'Ручная кнопка')
    await userEvent.type(screen.getByLabelText('Команда'),'Get-Date')
    await userEvent.type(screen.getByLabelText(/Расписание \(cron\)/),'0 20 * * *')
    await waitFor(()=>expect(screen.getByRole('button',{name:'Сохранить'})).toBeEnabled())
    await userEvent.click(screen.getByRole('button',{name:'Сохранить'}))
    const saved=await waitFor(()=>{
      const calls=invokeMock.mock.calls.filter(call=>call[0]==='put_deck')
      expect(calls.length).toBeGreaterThan(0)
      return calls[calls.length-1][1] as {deck:{buttons:Array<Record<string,unknown>>}}
    })
    expect(saved.deck.buttons[0]).toMatchObject({name:'Ручная кнопка',cron:'0 20 * * *',enabled:false})
  })

  it('does not add a schedule to an existing button that has none',async()=>{
    invokeMock.mockImplementation((cmd:string)=>{
      if(cmd==='get_deck')return Promise.resolve({deck:deckFixture,recovered:false})
      if(cmd==='get_runs')return Promise.resolve({rows:[],skipped:0})
      if(cmd==='service_status')return Promise.resolve({state:'stopped',installed:true,running:false})
      return Promise.resolve(1)
    })
    await mount(true)
    await waitFor(()=>expect(invokeMock).toHaveBeenCalledWith('get_deck'))
    await userEvent.click(screen.getByRole('button',{name:/Изменить: Бэкап/}))
    const field=screen.getByLabelText(/Расписание \(cron\)/)
    expect(field).toHaveValue('')
    await userEvent.click(screen.getByRole('button',{name:'Сохранить'}))
    await new Promise(resolve=>setTimeout(resolve,400))
    expect(invokeMock.mock.calls.filter(call=>call[0]==='put_deck')).toHaveLength(0)
  })
})
