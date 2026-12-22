import type { FormEvent } from 'react'
import { Monitor, Lock, Server, TriangleAlert, RotateCcw } from 'lucide-react'
import { installService, uninstallService, type ServiceStatus, type JournalStatus } from '../ipc'
import { serviceLabels } from '../panel'
import { nativeApp } from '../runtime'

interface SettingsPageProps {
  cols: number
  columns: (value: number) => void
  rows: number
  setRows: (value: number) => void
  buttonSize: number
  setButtonSize: (value: number) => void
  journalState: JournalStatus
  currentPassword: string
  setCurrentPassword: (value: string) => void
  newPassword: string
  setNewPassword: (value: string) => void
  repeatPassword: string
  setRepeatPassword: (value: string) => void
  resetPassword: string
  setResetPassword: (value: string) => void
  resetRepeat: string
  setResetRepeat: (value: string) => void
  passwordNotice: string
  saveJournalPassword: (event: FormEvent) => void
  changeJournalPassword: (event: FormEvent) => void
  forgetJournalPassword: (event: FormEvent) => void
  service: ServiceStatus
  setNotice: (message: string) => void
  ask: (message: string) => Promise<boolean>
  restoreExamples: () => void
  ready: boolean
}

export default function SettingsPage({
  cols, columns, rows, setRows, buttonSize, setButtonSize,
  journalState, currentPassword, setCurrentPassword, newPassword, setNewPassword,
  repeatPassword, setRepeatPassword, resetPassword, setResetPassword,
  resetRepeat, setResetRepeat, passwordNotice,
  saveJournalPassword, changeJournalPassword, forgetJournalPassword,
  service, setNotice, ask, restoreExamples, ready,
}: SettingsPageProps) {
  // Пароль журнала повторён верно и не пуст — иначе кнопки задания пароля
  // не активны.
  const passwordReady = newPassword.length >= 4 && newPassword === repeatPassword
  const resetReady = resetPassword.length >= 4 && resetPassword === resetRepeat
  const serviceLabel = service.state
    ? serviceLabels[service.state] ?? service.state
    : service.running ? 'работает' : service.installed ? 'остановлена' : 'не установлена'

  return (
    <>
            <div className="pref gridSettings">
              <Monitor />
              <label>Столбцов
                <select value={cols} onChange={e => columns(+e.target.value)}>
                  {[1, 2, 3, 4, 5, 6, 7, 8].map(n => <option key={n}>{n}</option>)}
                </select>
              </label>
              <label>Строк
                <select value={rows} onChange={e => setRows(+e.target.value)}>
                  {[1, 2, 3, 4, 5, 6, 7, 8].map(n => <option key={n}>{n}</option>)}
                </select>
              </label>
              <label>Размер кнопок: {buttonSize}%
                <input type="range" min="70" max="150" step="10" value={buttonSize} onChange={e => setButtonSize(+e.target.value)} />
              </label>
            </div>
            {nativeApp && (
              <>
                <section className="journalCard" aria-labelledby="journalEncryptionTitle">
                  <div className="journalCardHead">
                    <span className="journalCardIcon" aria-hidden="true"><Lock size={20} /></span>
                    <div className="journalCardIntro">
                      <h3 className="journalCardTitle" id="journalEncryptionTitle">Шифрование журнала</h3>
                      <p className="journalCardText">
                        {journalState.password
                          ? 'Журнал защищён паролем: команда, рабочая папка и вывод каждого запуска хранятся зашифрованными.'
                          : journalState.legacy
                            ? 'Журнал пока зашифрован ключом из файла. Задайте пароль — старые записи останутся читаемыми.'
                            : 'Пароль не задан, журнал не ведётся. Пароль нужен и службе: без него она не устанавливается.'}
                      </p>
                    </div>
                    <span className={'journalStatePill' + (journalState.password ? ' ok' : '')}>
                      {journalState.password ? 'Пароль задан' : 'Пароль не задан'}
                    </span>
                  </div>

                  <div className="journalCardBody">
                    {!journalState.password ? (
                      <form className="journalForm" onSubmit={saveJournalPassword}>
                        <div className="passwordPair">
                          <label>Новый пароль
                            <input
                              type="password"
                              autoComplete="new-password"
                              value={newPassword}
                              onChange={e => setNewPassword(e.target.value)}
                            />
                          </label>
                          <label>Повтор пароля
                            <input
                              type="password"
                              autoComplete="new-password"
                              value={repeatPassword}
                              onChange={e => setRepeatPassword(e.target.value)}
                            />
                          </label>
                        </div>
                        <div className="passwordActions">
                          <button className="control gold" type="submit" disabled={!passwordReady}>
                            <Lock />Задать пароль
                          </button>
                        </div>
                        <p className="passwordHint">
                          Пароль не хранится на диске: им выводится ключ журнала. Забытый пароль
                          восстановить нельзя — останется только сбросить журнал.
                        </p>
                      </form>
                    ) : (
                      <>
                        <form className="journalForm" onSubmit={changeJournalPassword}>
                          <label className="currentPasswordField">Текущий пароль
                            <input
                              type="password"
                              autoComplete="current-password"
                              value={currentPassword}
                              onChange={e => setCurrentPassword(e.target.value)}
                            />
                          </label>
                          <div className="passwordPair">
                            <label>Новый пароль
                              <input
                                type="password"
                                autoComplete="new-password"
                                value={newPassword}
                                onChange={e => setNewPassword(e.target.value)}
                              />
                            </label>
                            <label>Повтор нового пароля
                              <input
                                type="password"
                                autoComplete="new-password"
                                value={repeatPassword}
                                onChange={e => setRepeatPassword(e.target.value)}
                              />
                            </label>
                          </div>
                          <div className="passwordActions">
                            <button
                              className="control"
                              type="submit"
                              disabled={!currentPassword || !passwordReady}
                            >
                              <Lock />Сменить пароль
                            </button>
                          </div>
                          <p className="passwordHint">
                            Не меньше 4 символов; новый пароль и его повтор должны совпадать.
                            Старые записи останутся читаемыми.
                          </p>
                        </form>
                        <details className="passwordReset">
                          <summary>Забыли пароль?</summary>
                          <form className="journalForm resetPasswordForm" onSubmit={forgetJournalPassword}>
                            <p className="passwordResetText">
                              Сброс создаёт новый ключ, поэтому старые записи журнала удаляются
                              безвозвратно. Служба продолжит писать журнал: ключ для неё
                              запечатывается заново.
                            </p>
                            <div className="passwordPair">
                              <label>Новый пароль
                                <input
                                  type="password"
                                  autoComplete="new-password"
                                  value={resetPassword}
                                  onChange={e => setResetPassword(e.target.value)}
                                />
                              </label>
                              <label>Повтор
                                <input
                                  type="password"
                                  autoComplete="new-password"
                                  value={resetRepeat}
                                  onChange={e => setResetRepeat(e.target.value)}
                                />
                              </label>
                            </div>
                            <div className="passwordActions">
                              <button className="control" type="submit" disabled={!resetReady}>
                                Сбросить журнал и задать пароль
                              </button>
                            </div>
                          </form>
                        </details>
                      </>
                    )}
                    {passwordNotice && <p className="journalPasswordNotice" role="status">{passwordNotice}</p>}
                  </div>
                </section>
                <div className="pref">
                  <Server />
                  Служба планировщика
                  <span>
                    Служба: <code>{service.name || 'ScriptDeck'}</code> — {serviceLabel}
                    {service.message ? ` — ${service.message}` : ''}
                  </span>
                  {!service.installed ? (
                    <>
                      <button
                        className="control gold"
                        disabled={!journalState.password}
                        title={journalState.password
                          ? ''
                          : 'Сначала задайте пароль журнала: служба пишет журнал и должна уметь его читать'}
                        onClick={() => installService()
                          .then(() => setNotice('Открыт запрос прав администратора. Подтвердите его, чтобы установить службу.'))
                          .catch(e => setNotice(String(e)))}
                      >
                        Установить службу
                      </button>
                      {!journalState.password && (
                        <small role="note">
                          Установка недоступна, пока не задан пароль журнала: служба пишет
                          журнал запусков и получает тот же ключ, запечатанный для этой машины.
                        </small>
                      )}
                    </>
                  ) : (
                    <button
                      className="control"
                      onClick={async () => {
                        if (!(await ask('Остановить и удалить фоновую службу? Панель и scripts останутся на месте.'))) return
                        uninstallService()
                          .then(() => setNotice('Открыт запрос прав администратора для удаления службы.'))
                          .catch(e => setNotice(String(e)))
                      }}
                    >
                      Удалить службу
                    </button>
                  )}
                </div>
                <p>
                  Служба запускает cron-задания, даже когда окно ScriptDeck закрыто. Для установки
                  Windows запросит права администратора. Задания выполняются от низкопривилегированной
                  учётной записи службы.
                </p>
                <details>
                  <summary>Управление службой из PowerShell или cmd</summary>
                  <ul className="serviceCommands">
                    <li><code>sc queryex {service.name || 'ScriptDeck'}</code> — состояние, PID и флаги</li>
                    <li><code>sc stop {service.name || 'ScriptDeck'}</code> — остановить</li>
                    <li><code>sc delete {service.name || 'ScriptDeck'}</code> — удалить (только остановленную)</li>
                    <li><code>taskkill /PID &lt;PID&gt; /F</code> — снять зависший процесс службы</li>
                  </ul>
                  <p className="cronHelp">
                    Полные инструкции, включая порядок действий при зависшей службе, — в разделе «Справка».
                  </p>
                </details>
              </>
            )}
            <div className="pref">
              <TriangleAlert />
              {nativeApp
                ? 'Без запущенной службы cron-расписания не выполняются. Ручной запуск — от текущего пользователя.'
                : 'Демо-режим: команды не исполняются, настройки хранятся в браузере.'}
            </div>
            <button className="control" onClick={restoreExamples} disabled={!ready}>
              <RotateCcw />Добавить примеры
            </button>
    </>
  )
}
