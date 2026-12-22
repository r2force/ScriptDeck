// @vitest-environment node
// The IPC contract used to be typed by hand twice and drifted: the journal
// row field was `id` in Rust and `runId` in TypeScript, so every row lost its
// key. ts-rs is not wired in yet (plan/rust/REVIEW.md, F-16), so this test
// compares both sides by reading the sources: the command list from
// `generate_handler!` and the serialized field names of the shapes the UI
// receives.
import { readFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { describe, expect, it } from 'vitest'

const here = dirname(fileURLToPath(import.meta.url))
const repo = resolve(here, '../..')
const read = (path: string) => readFileSync(resolve(repo, path), 'utf8')

const camel = (name: string) => name.replace(/_([a-z0-9])/g, (_, c: string) => c.toUpperCase())

const rustStruct = (source: string, name: string): string[] => {
  const start = source.indexOf(`pub struct ${name} {`)
  expect(start, `Rust struct ${name} not found`).toBeGreaterThanOrEqual(0)
  const body = source.slice(start, source.indexOf('\n}', start))
  const fields = [...body.matchAll(/^\s+(?:pub )?(\w+):/gm)].map(match => match[1])
  return fields.filter(field => !body.includes(`#[serde(skip)]\n    ${field}`)).map(camel)
}

const tsFields = (source: string, name: string): string[] => {
  const start = source.indexOf(`export type ${name} = {`)
  expect(start, `TS type ${name} not found`).toBeGreaterThanOrEqual(0)
  const body = source.slice(start, source.indexOf('\n}', start))
  return [...body.matchAll(/^\s{2}(\w+)\??:/gm)].map(match => match[1])
}

const ipc = read('frontend/src/ipc.ts')
const mainRs = read('src-tauri/src/main.rs')

describe('the IPC contract matches Rust', () => {
  it('every command the UI calls is registered, and nothing else', () => {
    const handlers = mainRs.match(/generate_handler!\[([\s\S]*?)\]/)
    expect(handlers, 'generate_handler! not found in main.rs').toBeTruthy()
    const registered = handlers![1]
      .replace(/\/\/[^\n]*/g, '')
      .split(',')
      .map(name => name.trim())
      .filter(Boolean)
      .sort()
    const called = [...ipc.matchAll(/invoke<[^>]*>\(\s*'([a-z_]+)'/g)].map(match => match[1]).sort()
    expect(called.length).toBeGreaterThan(6)
    expect(called).toEqual(registered)
  })

  it('the panel and its buttons serialize the fields the UI expects', () => {
    const core = read('crates/deck-core/src/lib.rs')
    expect(tsFields(ipc, 'Deck').sort()).toEqual(rustStruct(core, 'Deck').sort())
    expect(tsFields(ipc, 'LoadedDeck').sort()).toEqual(rustStruct(core, 'Loaded').sort())
    expect(tsFields(ipc, 'BackendButton').sort()).toEqual(rustStruct(core, 'ScriptButton').sort())
  })

  it('the journal row and the page keep the same fields', () => {
    const history = read('crates/history/src/lib.rs')
    expect(tsFields(ipc, 'RunSummary').sort()).toEqual(rustStruct(history, 'RunSummary').sort())
    expect(tsFields(ipc, 'JournalPage').sort()).toEqual(rustStruct(history, 'HistoryPage').sort())
  })

  it('the journal details and the journal status keep the same fields', () => {
    const history = read('crates/history/src/lib.rs')
    expect(tsFields(ipc, 'RunDetails').sort()).toEqual(rustStruct(history, 'RunDetails').sort())
    const journal = read('src-tauri/src/journal.rs')
    expect(tsFields(ipc, 'JournalStatus').sort()).toEqual(rustStruct(journal, 'JournalStatus').sort())
  })

  it('the service status keeps the same fields', () => {
    const service = read('src-tauri/src/service_ops.rs')
    expect(tsFields(ipc, 'ServiceStatus').sort()).toEqual(rustStruct(service, 'Status').sort())
  })

  it('the run result keeps the same fields', () => {
    const runner = read('crates/runner/src/lib.rs')
    expect(tsFields(ipc, 'RunOutput').sort()).toEqual(rustStruct(runner, 'RunOutput').sort())
  })
})
