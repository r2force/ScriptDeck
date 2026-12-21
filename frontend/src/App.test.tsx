// @vitest-environment jsdom
import {afterEach, describe, expect, it, vi} from 'vitest'
import '@testing-library/jest-dom/vitest'
import {cleanup, render, screen} from '@testing-library/react'
import fs from 'node:fs'

const invokeMock=vi.fn()
vi.mock('@tauri-apps/api/core',()=>({invoke:(...args:unknown[])=>invokeMock(...args)}))
vi.mock('@tauri-apps/plugin-dialog',()=>({open:vi.fn()}))

afterEach(()=>{cleanup();localStorage.clear();invokeMock.mockReset();location.hash='';delete (window as Window & {__TAURI_INTERNALS__?:unknown}).__TAURI_INTERNALS__})

describe('production entry',()=>{
  it('renders the script panel even when the hash points at the old plan route',async()=>{
    location.hash='#plan'
    const {default:App}=await import('./App')
    render(<App/>)
    expect(screen.getByRole('heading',{name:'Панель скриптов'})).toBeInTheDocument()
    expect(screen.queryByRole('heading',{name:'План разработки'})).not.toBeInTheDocument()
    expect(screen.queryByRole('link',{name:/План разработки/})).not.toBeInTheDocument()
  })

  // Regression: plan-only checkbox styles (`label input{position:absolute;opacity:0}`)
  // leaked into the shared stylesheet and made every dialog field invisible.
  it('keeps the plan checkbox hack out of the shared stylesheet',()=>{
    const file=['src/index.css','frontend/src/index.css'].find(p=>fs.existsSync(p))
    expect(file,'index.css not found from test cwd').toBeDefined()
    const css=fs.readFileSync(file!,'utf8')
    expect(css).not.toMatch(/label\s+input\s*\{[^}]*opacity:\s*0/)
    expect(css).not.toContain('.layout')
    expect(css).not.toContain('position:absolute;opacity:0')
  })
})
