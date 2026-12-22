import { readFileSync } from 'node:fs'
import { describe, expect, it } from 'vitest'
import viteConfig from '../vite.config'

describe('конфигурация dev-сервера Vite (N-19)', () => {
  it('слушает только loopback 127.0.0.1 в конфиге и скрипте dev', () => {
    expect(viteConfig.server?.host).toBe('127.0.0.1')
    const pkg = JSON.parse(readFileSync(new URL('../package.json', import.meta.url), 'utf8')) as {
      scripts: Record<string, string>
    }
    expect(pkg.scripts.dev).toContain('--host 127.0.0.1')
    expect(pkg.scripts.dev).not.toContain('0.0.0.0')
  })

  it('прокидывает в сборку только явные префиксы без шаблона со звёздочкой', () => {
    expect(viteConfig.envPrefix).toEqual(['VITE_', 'TAURI_ENV_'])
  })
})
