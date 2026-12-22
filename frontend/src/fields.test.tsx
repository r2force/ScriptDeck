// @vitest-environment jsdom
// Правило из harness/observations.md: любое текстовое поле диалога обязано
// сохранять ровно введённый текст (включая пробелы и длинные строки) и не быть
// сжатым соседом по сетке. Тест обходит все поля автоматически, поэтому новое
// поле, добавленное без этих свойств, роняет прогон.
import {afterEach,describe,expect,it,vi} from 'vitest'
import '@testing-library/jest-dom/vitest'
import {cleanup,render,screen} from '@testing-library/react'
import userEvent from '@testing-library/user-event'

// delay:null — ввод без искусственных пауз: длинные значения в нескольких
// полях иначе не успевают в лимит теста на медленном Windows-раннере.
const ui=userEvent.setup({delay:null})
import {existsSync,readFileSync} from 'node:fs'
import {resolve} from 'node:path'

const invokeMock=vi.fn()
vi.mock('@tauri-apps/api/core',()=>({invoke:(...args:unknown[])=>invokeMock(...args)}))
vi.mock('@tauri-apps/plugin-dialog',()=>({open:vi.fn()}))

async function openDialog(){
  vi.resetModules()
  delete (window as Window & {__TAURI_INTERNALS__?:unknown}).__TAURI_INTERNALS__
  const {default:Deck}=await import('./Deck')
  render(<Deck/>)
  await ui.click(screen.getByRole('button',{name:/Новая кнопка/}))
  return screen.getByRole('dialog')
}

type Field=HTMLInputElement|HTMLTextAreaElement

const textFields=(dialog:HTMLElement)=>
  [...dialog.querySelectorAll('input:not([type=checkbox]):not([type=radio]),textarea')] as Field[]

// Значение с пробелами, спецсимволами и cron-шаблоном: раньше контролируемый
// input терял пробелы и текст после пробела.
const markerFor=(field:Field,index:number)=>
  field.type==='number' ? '240' : `знач ${index}  два пробела 0 20 * * *`

// Исходник стилей читаем с диска: в тестовой среде CSS-импорты заглушаются.
const deckCss=readFileSync(
  ['src/deck.css','frontend/src/deck.css'].map(path=>resolve(process.cwd(),path)).find(existsSync)!,
  'utf8',
)

afterEach(()=>{cleanup();localStorage.clear();invokeMock.mockReset()})

describe('текстовые поля диалога',()=>{
  it('сохраняют ровно введённый текст, включая пробелы, во всех полях',async()=>{
    const dialog=await openDialog()
    const fields=textFields(dialog)
    expect(fields.length).toBeGreaterThanOrEqual(5)

    const typed:Array<{field:Field;value:string}>=[]
    for(const [index,field] of fields.entries()){
      const value=markerFor(field,index)
      await ui.clear(field)
      await ui.type(field,value)
      expect(field.value).toBe(value)
      typed.push({field,value})
    }

    // Перерисовка диалога (галочка меняет состояние draft) не должна затирать
    // то, что уже введено ни в одном поле.
    await ui.click(screen.getByLabelText('Подтверждать запуск'))
    await ui.click(screen.getByLabelText('Включено в планировщик'))
    for(const {field,value} of typed){
      expect(field.value).toBe(value)
    }
  })

  it('у каждого поля есть подпись, поэтому его можно проверить автоматически',async()=>{
    const dialog=await openDialog()
    for(const field of textFields(dialog)){
      expect(field.closest('label')).not.toBeNull()
    }
  })

  it('поле cron занимает отдельную строку и не сжимается соседом по сетке',async()=>{
    await openDialog()
    const cron=screen.getByLabelText(/Расписание \(cron\)/)
    // Регрессия: поле стояло в одной паре с «Рабочая папка», где кнопка
    // «Обзор…» отбирала ширину, и из пяти полей выражения было видно три.
    expect(cron.closest('.pair')).toBeNull()
    expect(cron.closest('.cronField')?.parentElement?.tagName).toBe('FORM')
    // Пустое значение: шаблон живёт в placeholder и не назначает расписание.
    expect(cron).toHaveValue('')
    expect(cron).toHaveAttribute('placeholder','0 20 * * *')
  })

  it('у полей ввода в стилях задана полная ширина, а не сжатие по содержимому',async()=>{
    const cronRule=/\.deck\s*\.cronInput\s*\{([^}]*)\}/.exec(deckCss)?.[1] ?? ''
    expect(cronRule.replace(/\s+/g,'')).toContain('width:100%')
    const fieldRule=/\.deck\s*\.cronField\s*\{([^}]*)\}/.exec(deckCss)?.[1] ?? ''
    expect(fieldRule.replace(/\s+/g,'')).toContain('width:100%')
    expect(fieldRule.replace(/\s+/g,'')).toContain('grid-column:1/-1')
  })
})
