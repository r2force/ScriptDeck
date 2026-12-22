import { Fragment, type FormEvent } from 'react'
import { Lock, LockOpen, CalendarClock, Hand, ChevronRight } from 'lucide-react'
import { icons, colors, RunDetails, type Log } from '../panel'
import type { JournalStatus, RunDetails as RunDetailsWire } from '../ipc'
import { nativeApp } from '../runtime'

interface JournalPageProps {
  journalState: JournalStatus
  matches: Log[]
  skippedRuns: number
  openEntry: string | null
  journalDetails: Record<string, RunDetailsWire | null>
  toggleEntry: (log: Log) => void
  lockJournal: () => void
  unlockJournal: (event: FormEvent) => void
  unlockPassword: string
  setUnlockPassword: (value: string) => void
  unlockError: string
}

export default function JournalPage({
  journalState, matches, skippedRuns, openEntry, journalDetails,
  toggleEntry, lockJournal, unlockJournal, unlockPassword, setUnlockPassword, unlockError,
}: JournalPageProps) {
  return (
    <>
            <div className="logTitle">
              <h2>Журнал запусков</h2>
              {nativeApp && journalState.unlocked && (
                <button className="control" onClick={lockJournal}><Lock />Заблокировать</button>
              )}
            </div>
            {nativeApp && !journalState.unlocked ? (
              <form className="journalGate" onSubmit={unlockJournal}>
                <Lock size={28} />
                <h3>Журнал зашифрован</h3>
                {journalState.password ? (
                  <p>
                    Команда, рабочая папка и вывод каждого запуска хранятся только в
                    зашифрованном виде. Введите пароль журнала, чтобы прочитать записи.
                  </p>
                ) : journalState.legacy ? (
                  <p>
                    Журнал зашифрован ключом из файла и пока открывается без пароля.
                    Откройте его и задайте пароль в «Настройках» — старые записи останутся.
                  </p>
                ) : (
                  <p>
                    Пароль журнала не задан, поэтому журнал не ведётся. Задайте пароль
                    в «Настройках»: им шифруются команды и вывод запусков.
                  </p>
                )}
                <label>Пароль журнала
                  <input
                    type="password"
                    autoComplete="current-password"
                    value={unlockPassword}
                    onChange={e => setUnlockPassword(e.target.value)}
                  />
                </label>
                <button
                  className="control gold"
                  type="submit"
                  disabled={journalState.password && !unlockPassword}
                >
                  <LockOpen />Открыть журнал
                </button>
                {journalState.pending > 0 && (
                  <p role="status">
                    {journalState.pending} запусков готовы, но ждут пароля: они запишутся в
                    журнал сразу после разблокировки.
                  </p>
                )}
                {unlockError && <p role="alert">{unlockError}</p>}
              </form>
            ) : (
              <>
                {skippedRuns > 0 && (
                  <p role="status">
                    {skippedRuns} записей не удалось прочитать: возможно, журнал сбросили
                    и записи остались от старого ключа. Остальные записи показаны ниже.
                  </p>
                )}
                <div className="logBox">
                  <div className="entry headings">
                    <span>Скрипт</span><span>Источник</span><span>Время</span><span>Длительность</span><span>Статус</span><span />
                  </div>
                  {matches.map(l => {
                    const Icon = icons[l.icon]
                    const opened = openEntry === l.key
                    return (
                      <Fragment key={l.key}>
                        <button className="entry" onClick={() => toggleEntry(l)}>
                          <span><Icon size={19} color={colors[l.icon]} />{l.name}</span>
                          <span>{l.auto ? <CalendarClock size={16} /> : <Hand size={16} />}{l.auto ? 'Расписание' : 'Вручную'}</span>
                          <span>{l.time}</span>
                          <span>{l.duration === '—' ? '—' : l.duration + ' с'}</span>
                          <span className={'result ' + (l.result === 'Успешно' ? 'ok' : l.result === 'Ошибка' ? 'err' : '')}><i />{l.result}</span>
                          <ChevronRight size={16} className={opened ? 'turned' : ''} />
                        </button>
                        {opened && (
                          <div className="entryDetails">
                            {l.nativeId ? (
                              <RunDetails
                                log={l}
                                details={journalDetails[l.key]}
                                pending={journalDetails[l.key] === undefined}
                              />
                            ) : (
                              <RunDetails log={l} />
                            )}
                          </div>
                        )}
                      </Fragment>
                    )
                  })}
                  {!matches.length && <p>Нет запусков с этим статусом.</p>}
                </div>
              </>
            )}
    </>
  )
}
