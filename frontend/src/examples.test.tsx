// Проверяем, что примеры и README соответствуют реальному интерфейсу и поставке
// (раздел «Мелочи» ревью 2026-12-22: нет `.\scripts\*.ps1` в примерах, cron —
// placeholder, кнопка «Добавить примеры», отдельного окна запуска нет).
import {describe,expect,it} from 'vitest'
import {readFileSync} from 'node:fs'
import {resolve} from 'node:path'
import {initial} from './panel'

describe('примеры и документация',()=>{
  it('примеры не ссылаются на отсутствующие в поставке скрипты и работают в папке приложения',()=>{
    expect(initial.length).toBe(7)
    expect(initial.some(i=>i.name==='Очистка Temp')).toBe(true)
    for(const item of initial){
      const lower=item.command.toLowerCase()
      expect(lower,item.name).not.toContain('.ps1')
      expect(lower.replace(/\//g,'\\'),item.name).not.toContain('\\scripts\\')
      // Рабочая папка по умолчанию «.» — каталог ScriptDeck.exe, а не tmp или несуществующая папка.
      expect(item.dir).toBe('.')
      expect(['PowerShell','cmd']).toContain(item.shell)
      expect(item.command.trim().length).toBeGreaterThan(0)
      expect(item.command.length).toBeLessThanOrEqual(32*1024)
    }
  })

  it('README называет реальные элементы интерфейса и места хранения журнала',()=>{
    const readme=readFileSync(resolve(process.cwd(),'../README.md'),'utf8')
    expect(readme).toContain('Добавить примеры')
    expect(readme).not.toContain('Восстановить примеры')
    expect(readme).toContain('placeholder')
    expect(readme).not.toContain('уже заполнено шаблоном')
    expect(readme).not.toContain('окно запуска и журнале')
    expect(readme).toContain('data/history/history.db')
    expect(readme).toContain('data/history/history.key')
    expect(readme).not.toContain('Восстановить примеры')
  })
})
