// @vitest-environment jsdom
import {afterEach,describe,expect,it,vi} from 'vitest'
import '@testing-library/jest-dom/vitest'
import {cleanup,render,screen,waitFor} from '@testing-library/react'
import userEvent from '@testing-library/user-event'

const invokeMock=vi.fn()
vi.mock('@tauri-apps/api/core',()=>({invoke:(...args:unknown[])=>invokeMock(...args)}))
vi.mock('@tauri-apps/plugin-dialog',()=>({open:vi.fn()}))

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
