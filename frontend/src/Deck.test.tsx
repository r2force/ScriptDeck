// @vitest-environment jsdom
import {afterEach,describe,expect,it,vi} from 'vitest'
import '@testing-library/jest-dom/vitest'
import {cleanup,render,screen,waitFor} from '@testing-library/react'
import userEvent from '@testing-library/user-event'

const invokeMock=vi.fn()
vi.mock('@tauri-apps/api/core',()=>({invoke:(...args:unknown[])=>invokeMock(...args)}))
vi.mock('@tauri-apps/plugin-dialog',()=>({open:vi.fn()}))

type DeckBody={version:number;columns:number;rows:number;buttonSize:number;buttons:unknown[]}
const emptyDeck:DeckBody={version:1,columns:4,rows:2,buttonSize:100,buttons:[]}

async function mount(native=false,commands:Record<string,(args?:unknown)=>unknown>={}){
  vi.resetModules()
  if(native) Object.defineProperty(window,'__TAURI_INTERNALS__',{value:{},configurable:true})
  else delete (window as Window & {__TAURI_INTERNALS__?:unknown}).__TAURI_INTERNALS__
  if(native){
    invokeMock.mockImplementation((command:string,args?:unknown)=>{
      if(command==='get_deck')return Promise.resolve(commands.get_deck?commands.get_deck(args):{revision:'rev-1',deck:emptyDeck})
      if(command==='get_runs')return Promise.resolve([])
      if(command==='service_status')return Promise.resolve(commands.service_status?commands.service_status(args):{installed:false,running:false,state:'notInstalled'})
      if(command==='put_deck')return commands.put_deck?Promise.resolve(commands.put_deck(args)):Promise.resolve('rev-2')
      return Promise.resolve(undefined)
    })
  }
  const {default:Deck}=await import('./Deck')
  return render(<Deck/>)
}

afterEach(()=>{cleanup();localStorage.clear();invokeMock.mockReset();delete (window as Window & {__TAURI_INTERNALS__?:unknown}).__TAURI_INTERNALS__})

function lastDeckPayload():DeckBody{
  const calls=invokeMock.mock.calls.filter(([command])=>command==='put_deck')
  expect(calls.length).toBeGreaterThan(0)
  return (calls[calls.length-1][1] as {deck:DeckBody}).deck
}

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
    await mount(true,{service_status:()=>({installed:true,running:true,state:'running'})})
    await waitFor(()=>expect(document.querySelector('.demo i')).toHaveClass('service-running'))
    expect(document.querySelector('.demo i')).not.toHaveClass('service-stopped')
  })

  it('keeps the service indicator yellow when the service is stopped',async()=>{
    await mount(true,{service_status:()=>({installed:true,running:false,state:'stopped'})})
    await waitFor(()=>expect(document.querySelector('.demo i')).toHaveClass('service-stopped'))
    expect(document.querySelector('.demo i')).not.toHaveClass('service-running')
  })

  it('refreshes service status while the dashboard is open',async()=>{
    await mount(true,{service_status:()=>({installed:true,running:true,state:'running'})})
    await waitFor(()=>expect(invokeMock).toHaveBeenCalledWith('service_status'))
    expect(screen.getByRole('heading',{name:'Панель скриптов'})).toBeInTheDocument()
  })
})

describe('cron field',()=>{
  it('prefills the template and keeps spaces while typing',async()=>{
    await mount()
    await userEvent.click(screen.getByRole('button',{name:/Новая кнопка/}))
    const field=screen.getByLabelText(/Расписание \(cron\)/)
    expect(field).toHaveValue('0 20 * * *')
    await userEvent.clear(field)
    await userEvent.type(field,'0 20 * * *')
    expect(field).toHaveValue('0 20 * * *')
    expect(field).toHaveClass('valid')
    expect(screen.getByRole('status')).toHaveTextContent('Выражение корректно')
  })

  it('highlights an invalid expression red and blocks saving',async()=>{
    await mount()
    await userEvent.click(screen.getByRole('button',{name:/Новая кнопка/}))
    await userEvent.type(screen.getByLabelText('Название'),'Плохое расписание')
    await userEvent.type(screen.getByLabelText('Команда'),'Get-Date')
    const field=screen.getByLabelText(/Расписание \(cron\)/)
    await userEvent.clear(field)
    await userEvent.type(field,'0 99 * * *')
    expect(field).toHaveClass('invalid')
    expect(field).toHaveAttribute('aria-invalid','true')
    expect(screen.getByRole('status')).toHaveTextContent('час')
    expect(screen.getByRole('button',{name:'Сохранить'})).toBeDisabled()
  })

  it('stores the cron expression only as an enabled schedule when the box is checked',async()=>{
    await mount(true)
    await userEvent.click(screen.getByRole('button',{name:/Новая кнопка/}))
    await userEvent.type(screen.getByLabelText('Название'),'Плановая копия')
    await userEvent.type(screen.getByLabelText('Команда'),'Write-Output plan')
    const toggle=screen.getByLabelText('Включено в планировщик')
    expect(toggle).not.toBeChecked()
    await userEvent.click(toggle)
    await userEvent.click(screen.getByRole('button',{name:'Сохранить'}))
    await waitFor(()=>expect(lastDeckPayload().buttons).toHaveLength(1))
    expect(lastDeckPayload().buttons[0]).toMatchObject({name:'Плановая копия',cron:'0 20 * * *',enabled:true})
  })

  it('keeps the schedule in the deck but disabled when the box is left unchecked',async()=>{
    await mount(true)
    await userEvent.click(screen.getByRole('button',{name:/Новая кнопка/}))
    await userEvent.type(screen.getByLabelText('Название'),'Ручная кнопка')
    await userEvent.type(screen.getByLabelText('Команда'),'Get-Date')
    await userEvent.click(screen.getByRole('button',{name:'Сохранить'}))
    await waitFor(()=>expect(lastDeckPayload().buttons).toHaveLength(1))
    expect(lastDeckPayload().buttons[0]).toMatchObject({name:'Ручная кнопка',cron:'0 20 * * *',enabled:false})
  })
})

describe('deck saving',()=>{
  it('sends the loaded revision and adopts the returned one',async()=>{
    await mount(true,{put_deck:()=>'rev-7'})
    await userEvent.click(screen.getByRole('button',{name:/Новая кнопка/}))
    await userEvent.type(screen.getByLabelText('Название'),'Новая')
    await userEvent.type(screen.getByLabelText('Команда'),'Get-Date')
    await userEvent.click(screen.getByRole('button',{name:'Сохранить'}))
    await waitFor(()=>expect(invokeMock.mock.calls.some(([command])=>command==='put_deck')).toBe(true))
    const call=invokeMock.mock.calls.filter(([command])=>command==='put_deck').at(-1)
    expect((call?.[1] as {expectedRevision:string}).expectedRevision).toBe('rev-1')
  })

  it('does not rewrite the deck right after loading it',async()=>{
    await mount(true)
    await waitFor(()=>expect(invokeMock.mock.calls.some(([command])=>command==='get_deck')).toBe(true))
    expect(invokeMock.mock.calls.some(([command])=>command==='put_deck')).toBe(false)
  })

  it('retries once after a revision conflict instead of losing the change',async()=>{
    let attempts=0
    await mount(true,{
      put_deck:()=>{
        attempts+=1
        if(attempts===1)throw new Error('conflict:rev-9')
        return 'rev-4'
      },
      get_deck:()=>({revision:'rev-9',deck:emptyDeck}),
    })
    await userEvent.click(screen.getByRole('button',{name:/Новая кнопка/}))
    await userEvent.type(screen.getByLabelText('Название'),'После конфликта')
    await userEvent.type(screen.getByLabelText('Команда'),'Get-Process')
    await userEvent.click(screen.getByRole('button',{name:'Сохранить'}))
    await waitFor(()=>expect(screen.queryByRole('dialog')).not.toBeInTheDocument())
    expect(await screen.findByText('После конфликта')).toBeInTheDocument()
    const revisions=invokeMock.mock.calls.filter(([command])=>command==='put_deck').map(([,args])=>(args as {expectedRevision:string}).expectedRevision)
    expect(revisions).toContain('rev-9')
    expect(await screen.findByRole('button',{name:/другом окне/})).toBeInTheDocument()
  })

  it('keeps the editor open and shows the error when saving fails',async()=>{
    await mount(true,{put_deck:()=>{throw new Error('нет доступа к папке')}})
    await userEvent.click(screen.getByRole('button',{name:/Новая кнопка/}))
    await userEvent.type(screen.getByLabelText('Название'),'Несохранённая')
    await userEvent.type(screen.getByLabelText('Команда'),'Get-Date')
    await userEvent.click(screen.getByRole('button',{name:'Сохранить'}))
    expect(await screen.findByRole('alert')).toHaveTextContent('Не удалось сохранить панель')
    expect(screen.getByRole('dialog')).toBeInTheDocument()
    expect(screen.getByLabelText('Название')).toHaveValue('Несохранённая')
  })
})
