// @vitest-environment jsdom
import {afterEach,describe,expect,it} from 'vitest'
import '@testing-library/jest-dom/vitest'
import {cleanup,render,screen} from '@testing-library/react'
import Help,{parseMarkdown,renderInline} from './Help'
import readme from '../../README.md?raw'

afterEach(()=>cleanup())

describe('help page',()=>{
  it('renders headings, code blocks and lists from the bundled README',()=>{
    const source=['# Заголовок','','Текст с `sc queryex ScriptDeck`.','','```powershell','sc stop ScriptDeck','```','','- первый','- второй'].join('\n')
    render(<Help source={source}/>)
    expect(screen.getByRole('heading',{name:'Заголовок'})).toBeInTheDocument()
    expect(screen.getByText('sc queryex ScriptDeck')).toBeInTheDocument()
    expect(screen.getByText('sc stop ScriptDeck')).toBeInTheDocument()
    expect(screen.getByText('первый')).toBeInTheDocument()
    expect(screen.getByText('второй')).toBeInTheDocument()
  })

  it('splits blocks and keeps a fenced block verbatim',()=>{
    const blocks=parseMarkdown('## Раздел\n\nАбзац\nпродолжение\n\n```\nстрока\n```\n\n1. один\n2. два')
    expect(blocks).toEqual([
      {kind:'heading',level:2,text:'Раздел'},
      {kind:'paragraph',text:'Абзац продолжение'},
      {kind:'code',text:'строка'},
      {kind:'list',ordered:true,items:['один','два']},
    ])
  })

  it('escapes markup instead of trusting the source',()=>{
    const node=renderInline('a `<img src=x onerror=alert(1)>` b','k')
    const {container}=render(<p>{node}</p>)
    expect(container.querySelector('img')).toBeNull()
    expect(container.textContent).toContain('<img src=x onerror=alert(1)>')
  })

  it('ships the service commands in the help',()=>{
    render(<Help/>)
    expect(screen.getAllByText('sc queryex ScriptDeck').length).toBeGreaterThan(0)
    expect(screen.getAllByText('sc stop ScriptDeck').length).toBeGreaterThan(0)
    expect(screen.getAllByText('sc delete ScriptDeck').length).toBeGreaterThan(0)
    expect(readme).toContain('taskkill /PID <PID> /F')
  })
})
