// Typed IPC layer: every command the UI may call, with the exact
// shapes the Rust side serializes (camelCase).
import { invoke } from '@tauri-apps/api/core'

export type Shell = 'PowerShell' | 'cmd'

export type BackendButton = {
  id: string
  name: string
  icon: number
  color: number
  shell: string
  command: string
  workingDir: string
  timeoutSeconds: number
  confirm: boolean
  cron: string | null
  enabled: boolean
  // Run through the UAC prompt under the administrator token.
  elevated: boolean
}

export type Deck = {
  // `version` is the schema version, `revision` is the data revision the
  // backend compares on save. Sending a stale revision (or omitting it, which
  // serde would default to 0) makes every save fail with "changed in another
  // window", so both travel with the panel.
  version: number
  revision: number
  columns: number
  rows: number
  buttonSize: number
  buttons: BackendButton[]
}

// Encrypted journal row: the summary. The command text and the output are
// part of the same encrypted record and come from `get_run_details` only
// after the journal is unlocked.
export type RunSummary = {
  // The wire field is `id`: with `rename_all = "camelCase"` serde maps
  // `RunSummary.id` to `id`, not to `runId`. The contract test
  // (ipc.contract.test.ts) compares both sides field by field.
  id: string
  buttonId: string
  buttonName: string
  shell: string
  source: string
  startedAt: string
  durationMs: number
  exitCode: number | null
  cancelled: boolean
  timedOut: boolean
  error: string | null
}

// Full result of one run, returned only to the window that started it.
export type RunOutput = {
  runId: string
  buttonId: string
  startedAt: string
  durationMs: number
  exitCode: number | null
  cancelled: boolean
  timedOut: boolean
  stdout: string
  stderr: string
  executedCommand: string
  outputTruncated: boolean
  error: string | null
}

export type ServiceStatus = {
  state?: string
  installed: boolean
  running: boolean
  message?: string | null
  // The Windows service name (`ScriptDeck`). It is shown to the user and
  // repeated in the logs so the service can be managed from PowerShell:
  // sc queryex ScriptDeck, sc stop ScriptDeck, sc delete ScriptDeck.
  name?: string
}

export const shellFromBackend = (shell: string): Shell =>
  shell.toLowerCase() === 'cmd' ? 'cmd' : 'PowerShell'

// Rust deserializes Shell with rename_all = "lowercase": the wire
// values are exactly 'powershell' | 'cmd'.
export const shellToBackend = (shell: Shell): string =>
  shell === 'cmd' ? 'cmd' : 'powershell'

// Ответ get_deck: панель и признак того, что она прочитана из `.json.bak`
// из-за повреждения `deck.json` (N-07).
export type LoadedDeck = {
  deck: Deck
  recovered: boolean
}

export const getDeck = () => invoke<LoadedDeck>('get_deck')

export const putDeck = (deck: Deck) => invoke<number>('put_deck', { deck })

// One page of the journal plus rows the store could not decode (a replaced
// key, a damaged payload): the UI reports the count instead of showing an
// unexplained empty journal. `locked` means the page is empty because the
// journal password has not been entered, not because there is nothing to
// show.
export type JournalPage = {
  rows: RunSummary[]
  skipped: number
  locked: boolean
}

// What the UI knows about the journal without decrypting anything.
export type JournalStatus = {
  // A password protects the journal.
  password: boolean
  // The journal still uses the pre-password raw key: it opens without a
  // password and setting one keeps the old records.
  legacy: boolean
  // The key is in memory: rows can be listed and written.
  unlocked: boolean
  // Runs that finished while the journal was locked (kept in memory by the
  // backend until the password is entered).
  pending: number
  error: string | null
}

// The rest of one encrypted record: what ran, where, and what it printed.
export type RunDetails = {
  command: string
  executedCommand: string
  workingDir: string
  stdout: string
  stderr: string
  outputTruncated: boolean
}

// May reject when the encrypted store is unavailable; callers fall
// back to an empty journal instead of breaking the panel.
export const getRuns = () => invoke<JournalPage>('get_runs')

// Command and output of one run, decrypted on demand. `null` — the record
// has no details (written before they were stored, or the run never
// started).
export const getRunDetails = (runId: string) =>
  invoke<RunDetails | null>('get_run_details', { runId })

export const journalStatus = () => invoke<JournalStatus>('journal_status')

// The password is sent to the backend and never stored in the frontend.
export const journalUnlock = (password: string) =>
  invoke<JournalStatus>('journal_unlock', { password })

export const journalLock = () => invoke<JournalStatus>('journal_lock')

// Sets the password of a journal that has none (the old records stay
// readable: the data key is wrapped, not replaced).
export const journalSetPassword = (password: string) =>
  invoke<JournalStatus>('journal_set_password', { password })

export const journalChangePassword = (current: string, next: string) =>
  invoke<JournalStatus>('journal_change_password', { current, next })

// Forgets the old password: a new key, the old records are deleted.
export const journalReset = (password: string) =>
  invoke<JournalStatus>('journal_reset', { password })

// `expectedRevision` — ревизия, которую видит пользователь. Бэкенд сверяет её
// с файлом и отказывает, если запускается не та версия команды.
export const runButton = (buttonId: string, expectedRevision?: number) =>
  invoke<RunOutput>('run_button', { buttonId, expectedRevision })

export const cancelButton = (buttonId: string) =>
  invoke<boolean>('cancel_button', { buttonId })

export const previewCron = (expression: string, count: number) =>
  invoke<string[]>('preview_cron', { expression, count })

export const serviceStatus = () => invoke<ServiceStatus>('service_status')

export const installService = () => invoke<void>('install_service')

export const uninstallService = () => invoke<void>('uninstall_service')

// Journal polling merges by run id so a row never appears twice even
// when the same fetch lands twice in a row.
export function mergeByKey<T extends { key: string }>(prev: T[], incoming: T[]): T[] {
  const keys = new Set(incoming.map(item => item.key))
  return [...incoming, ...prev.filter(item => !keys.has(item.key))].slice(0, 200)
}
