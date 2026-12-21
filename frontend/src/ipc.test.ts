import { describe, expect, it } from 'vitest'
import { mergeByKey, shellFromBackend, shellToBackend } from './ipc'

// Regression: the panel save failed with
// "unknown variant 'Powershell', expected 'powershell' or 'cmd'"
// because shellToBackend sent the Rust variant names.
describe('shell serde bridge', () => {
  it('sends the lowercase wire values Rust expects', () => {
    expect(shellToBackend('PowerShell')).toBe('powershell')
    expect(shellToBackend('cmd')).toBe('cmd')
  })

  it('accepts any casing coming back from the backend', () => {
    expect(shellFromBackend('powershell')).toBe('PowerShell')
    expect(shellFromBackend('PowerShell')).toBe('PowerShell')
    expect(shellFromBackend('cmd')).toBe('cmd')
  })
})

describe('journal merge', () => {
  it('replaces matched keys and never duplicates rows', () => {
    const prev = [
      { key: 'a', label: 'old' },
      { key: 'b', label: 'keep' },
    ]
    const incoming = [
      { key: 'a', label: 'new' },
      { key: 'c', label: 'fresh' },
    ]
    const merged = mergeByKey(prev, incoming)
    expect(merged.map(row => row.key)).toEqual(['a', 'c', 'b'])
    expect(merged[0].label).toBe('new')
  })
})
