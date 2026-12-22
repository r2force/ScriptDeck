// @vitest-environment jsdom
// Проверки раскладки «Шифрование журнала» в «Настройках» и широкого диалога
// настройки кнопки. jsdom не считает пиксели, поэтому проверяем структуру DOM
// (какое поле рядом с каким стоит, где стоят кнопки) и правила deck.css, а
// пиксели сверяются визуально в WebView2/Chromium.
import {afterEach,describe,expect,it,vi} from 'vitest'
import '@testing-library/jest-dom/vitest'
import {cleanup,fireEvent,render,screen,within} from '@testing-library/react'
import {existsSync,readFileSync} from 'node:fs'
import {resolve} from 'node:path'

const invokeMock=vi.fn()
vi.mock('@tauri-apps/api/core',()=>({invoke:(...args:unknown[])=>invokeMock(...args)}))
vi.mock('@tauri-apps/plugin-dialog',()=>({open:vi.fn(),confirm:vi.fn().mockResolvedValue(true)}))

const button={
  id:'11111111-1111-1111-1111-111111111111',
  name:'dns_reset',
  icon:2,
  color:2,
  shell:'powershell',
  command:'Get-NetAdapter -Physical | Where-Object Status -eq Up',
  workingDir:'.',
  timeoutSeconds:300,
  confirm:false,
  cron:'12 19 * * *',
  enabled:false,
  elevated:true,
}

function mockNative(journalPassword:boolean){
  Object.defineProperty(window,'__TAURI_INTERNALS__',{value:{},configurable:true})
  invokeMock.mockImplementation((cmd:string)=>{
    if(cmd==='get_deck')return Promise.resolve({deck:{version:1,revision:1,columns:4,rows:2,buttonSize:100,buttons:[button]},recovered:false})
    if(cmd==='journal_status')return Promise.resolve({password:journalPassword,legacy:false,unlocked:journalPassword,pending:0,error:null})
    if(cmd==='service_status')return Promise.resolve({state:'running',installed:true,running:true,name:'ScriptDeck'})
    if(cmd==='get_runs')return Promise.resolve({rows:[],skipped:0,locked:!journalPassword})
    if(cmd==='preview_cron')return Promise.resolve(['2026-12-23T19:12:00+03:00'])
    return Promise.resolve(1)
  })
}

async function mountSettings(journalPassword:boolean){
  vi.resetModules()
  mockNative(journalPassword)
  const {default:Deck}=await import('./Deck')
  render(<Deck/>)
  await screen.findByText('dns_reset')
  fireEvent.click(screen.getByRole('button',{name:'Настройки'}))
  return screen.findByRole('heading',{name:'Шифрование журнала'})
}

const deckCss=readFileSync(
  ['src/deck.css','frontend/src/deck.css'].map(path=>resolve(process.cwd(),path)).find(existsSync)!,
  'utf8',
)
const rule=(selector:string)=>
  new RegExp('(^|\\n)' + selector.replace(/[.*+?^${}()|[\]\\]/g,'\\$&') + '\\s*\\{([^}]*)\\}','m')
const bodyOf=(css:string,selector:string)=>(rule(selector).exec(css)?.[2] ?? '').replace(/\s+/g,'')

afterEach(()=>{
  cleanup()
  localStorage.clear()
  invokeMock.mockReset()
  delete (window as Window & {__TAURI_INTERNALS__?:unknown}).__TAURI_INTERNALS__
})

describe('раскладка «Шифрование журнала»',()=>{
  it('положение полей понятное: «Текущий пароль» отдельно, «Новый пароль» и «Повтор» рядом, кнопка в своём ряду',async()=>{
    const heading=await mountSettings(true)
    const card=heading.closest('.journalCard') as HTMLElement
    expect(card).not.toBeNull()

    const current=within(card).getByLabelText('Текущий пароль')
    const form=current.closest('form')!
    const next=within(form).getByLabelText('Новый пароль')
    const repeat=within(form).getByLabelText('Повтор нового пароля')
    const submit=within(form).getByRole('button',{name:'Сменить пароль'})

    expect(current.closest('.passwordPair')).toBeNull()
    const pair=next.closest('.passwordPair')
    expect(pair).not.toBeNull()
    expect(repeat.closest('.passwordPair')).toBe(pair)
    expect(submit.closest('.passwordPair')).toBeNull()
    expect(submit.closest('label')).toBeNull()

    // Подписи полей не содержат вложенных подсказок: доступное имя остаётся ровно текстом подписи.
    for(const field of [current,next,repeat]){
      expect(field.closest('label')).not.toBeNull()
    }

    const pairCss=bodyOf(deckCss,'.passwordPair')
    expect(pairCss).toMatch(/display:grid/)
    expect(pairCss).toMatch(/repeat\(2,\s*minmax\(0,\s*1fr\)\)/)
    // Значок замка не сжимается до 8px в соседстве с формой, а карточка идёт сверху вниз.
    const iconCss=bodyOf(deckCss,'.journalCardIcon')
    expect(iconCss).toMatch(/flex:none/)
    const cardCss=bodyOf(deckCss,'.journalCard')
    expect(cardCss).not.toContain('display:flex')
  })

  it('форма сброса в «Забыли пароль?» не делит значения полей с формой смены пароля',async()=>{
    const heading=await mountSettings(true)
    const card=heading.closest('.journalCard') as HTMLElement

    const current=within(card).getByLabelText('Текущий пароль') as HTMLInputElement
    const form=current.closest('form')!
    const changeNew=within(form).getByLabelText('Новый пароль') as HTMLInputElement
    const changeRepeat=within(form).getByLabelText('Повтор нового пароля') as HTMLInputElement

    fireEvent.change(current,{target:{value:'старый-пароль'}})
    fireEvent.change(changeNew,{target:{value:'новый-пароль-1'}})
    fireEvent.change(changeRepeat,{target:{value:'новый-пароль-1'}})

    const details=within(card).getByText('Забыли пароль?').closest('details') as HTMLElement
    expect(details).not.toBeNull()
    const resetNew=within(details).getByLabelText('Новый пароль') as HTMLInputElement
    const resetRepeat=within(details).getByLabelText('Повтор') as HTMLInputElement

    // До ввода в сбросе поля пустые, хотя в форме смены уже что-то напечатано.
    expect(resetNew).toHaveValue('')
    expect(resetRepeat).toHaveValue('')

    fireEvent.change(resetNew,{target:{value:'другой-новый'}})
    fireEvent.change(resetRepeat,{target:{value:'другой-новый'}})
    expect(current).toHaveValue('старый-пароль')
    expect(changeNew).toHaveValue('новый-пароль-1')
    expect(changeRepeat).toHaveValue('новый-пароль-1')
  })

  it('когда пароль ещё не задан: два поля в одной паре, кнопка «Задать пароль» под ними отдельно',async()=>{
    const heading=await mountSettings(false)
    const card=heading.closest('.journalCard') as HTMLElement
    const next=within(card).getByLabelText('Новый пароль')
    const repeat=within(card).getByLabelText('Повтор пароля')
    const submit=within(card).getByRole('button',{name:'Задать пароль'})

    expect(next.closest('.passwordPair')).not.toBeNull()
    expect(repeat.closest('.passwordPair')).toBe(next.closest('.passwordPair'))
    expect(submit.closest('.passwordPair')).toBeNull()
    expect(submit.closest('label')).toBeNull()
  })
})

describe('широкий диалог настройки кнопки',()=>{
  it('диалог почти на весь экран, «Команда» — большой редактор, а кнопки сохранения в фиксированной нижней строке',async()=>{
    vi.resetModules()
    mockNative(true)
    const {default:Deck}=await import('./Deck')
    render(<Deck/>)
    fireEvent.click(await screen.findByRole('button',{name:'Изменить: dns_reset'}))
    const dialog=await screen.findByRole('dialog')

    const command=within(dialog).getByLabelText('Команда') as HTMLTextAreaElement
    expect(command.tagName).toBe('TEXTAREA')
    expect(Number(command.getAttribute('rows'))).toBeGreaterThanOrEqual(10)
    expect(command.classList.contains('commandEditor')).toBe(true)

    // Пункт полей формы: расписание — прямой потомок form и не сидит в паре с «Обзор…».
    const form=dialog.querySelector('form')!
    const cronField=dialog.querySelector('.cronField') as HTMLElement
    expect(cronField.parentElement).toBe(form)

    const browse=within(dialog).getByRole('button',{name:'Обзор…'})
    const dirInput=within(dialog).getByLabelText('Рабочая папка')
    expect(browse.closest('label')).toBeNull()
    expect(browse.closest('.fieldWithButton')).not.toBeNull()
    expect(browse.closest('.fieldWithButton')).toBe(dirInput.closest('.fieldWithButton'))

    const actions=dialog.querySelector('.actions') as HTMLElement
    expect(actions.parentElement).toBe(form)
    expect(within(actions).getByRole('button',{name:'Сохранить'})).toBeInTheDocument()

    const dialogCss=bodyOf(deckCss,'.buttonDialog')
    expect(dialogCss).toMatch(/width:\s*9[2-9]vw/)
    expect(dialogCss).toMatch(/display:flex/)
    expect(dialogCss).toMatch(/flex-direction:column/)
    expect(dialogCss).toMatch(/overflow:hidden/)

    const editorCss=bodyOf(deckCss,'.deck .buttonDialog .commandEditor')
    expect(editorCss).toMatch(/flex:1/)
    const minHeight=Number(/min-height:\s*(\d+)px/.exec(editorCss)?.[1] ?? 0)
    expect(minHeight).toBeGreaterThanOrEqual(240)
  })
})
