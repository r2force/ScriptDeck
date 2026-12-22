import type { Dispatch, SetStateAction } from 'react'
import { X, Trash2 } from 'lucide-react'
import CronField, { CRON_TEMPLATE } from '../CronField'
import { icons, colors, type Item } from '../panel'
import type { Shell } from '../ipc'
import { nativeApp } from '../runtime'

interface ButtonDialogProps {
  draft: Item
  newItem: boolean
  canSave: boolean
  elevatedSchedule: boolean
  setDraft: Dispatch<SetStateAction<Item | null>>
  setItems: Dispatch<SetStateAction<Item[]>>
  setCronOk: (ok: boolean) => void
  update: (item: Item) => void
  close: () => void
  browseDir: () => void
  ask: (message: string) => Promise<boolean>
}

export default function ButtonDialog({
  draft, newItem, canSave, elevatedSchedule,
  setDraft, setItems, setCronOk, update, close, browseDir, ask,
}: ButtonDialogProps) {
  return (
    <>
        <div className="overlay" onMouseDown={e => { if (e.target === e.currentTarget) close() }}>
          <div className="dialog buttonDialog" role="dialog" aria-modal="true">
            <div className="dialogHeader">
              <h2>{newItem ? 'Новая кнопка' : 'Настройка кнопки'}</h2>
              <button type="button" className="close" aria-label="Закрыть" onClick={close}><X size={20} /></button>
            </div>
            <form className="buttonForm" onSubmit={e => { e.preventDefault(); if (draft.name.trim() && draft.command.trim()) update(draft) }}>
              <div className="scriptPane">
                <label className="commandField">
                  Команда
                  <textarea
                    className="commandEditor"
                    required
                    rows={12}
                    spellCheck={false}
                    autoComplete="off"
                    value={draft.command}
                    onChange={e => setDraft({ ...draft, command: e.target.value })}
                  />
                </label>
                <div className="scriptMeta">
                  <span>{draft.shell}</span>
                  <span>{draft.command ? draft.command.split('\n').length : 0} стр.</span>
                </div>
              </div>
              <div className="buttonSettings">
                <label>
                  Название
                  <input autoFocus required maxLength={42} value={draft.name} onChange={e => setDraft({ ...draft, name: e.target.value })} />
                </label>
                <div className="paletteBlock">
                  <div className="paletteCaption">Значок</div>
                  <div className="palette">
                    {icons.map((Icon, i) => (
                      <button
                        key={i}
                        type="button"
                        aria-label={'Значок ' + (i + 1)}
                        style={{ color: colors[draft.color] ?? colors[0], borderColor: draft.icon === i ? (colors[draft.color] ?? colors[0]) : undefined }}
                        onClick={() => setDraft({ ...draft, icon: i })}
                      >
                        <Icon size={20} />
                      </button>
                    ))}
                  </div>
                </div>
                <div className="paletteBlock">
                  <div className="paletteCaption">Цвет</div>
                  <div className="palette colorPalette" aria-label="Цвет кнопки">
                    {colors.map((c, i) => (
                      <button
                        key={i}
                        type="button"
                        aria-label={'Цвет кнопки ' + (i + 1)}
                        style={{ backgroundColor: c, borderColor: draft.color === i ? '#ffffff' : undefined }}
                        onClick={() => setDraft({ ...draft, color: i })}
                      />
                    ))}
                  </div>
                </div>
                <div className="pair">
                  <label>
                    Интерпретатор
                    <select value={draft.shell} onChange={e => setDraft({ ...draft, shell: e.target.value as Shell })}>
                      <option>PowerShell</option>
                      <option>cmd</option>
                    </select>
                  </label>
                  <label>
                    Тайм-аут, с
                    <input type="number" min={1} max={86400} required value={draft.timeout || ''} onChange={e => setDraft({ ...draft, timeout: +e.target.value })} />
                  </label>
                </div>
                <div className="fieldWithButton">
                  <label>
                    Рабочая папка
                    <input value={draft.dir} onChange={e => setDraft({ ...draft, dir: e.target.value })} />
                  </label>
                  {nativeApp && <button type="button" className="control" onClick={browseDir}>Обзор…</button>}
                </div>
              </div>
              <CronField
                key={draft.id}
                initial={draft.cron}
                enabled={draft.active}
                onValidity={setCronOk}
                onChange={value => setDraft(current => (current ? { ...current, cron: value } : current))}
                onToggle={enabled => setDraft(current => (current ? {
                  ...current,
                  // Шаблон подставляется только по явному действию пользователя.
                  cron: enabled && !current.cron.trim() ? CRON_TEMPLATE : current.cron,
                  active: enabled,
                } : current))}
              />
              <div className="dialogFlags">
                <label className="ask">
                  <input type="checkbox" checked={draft.ask} onChange={e => setDraft({ ...draft, ask: e.target.checked })} />
                  Подтверждать запуск
                </label>
                <label className="ask">
                  <input
                    type="checkbox"
                    checked={draft.elevated}
                    onChange={e => setDraft({ ...draft, elevated: e.target.checked })}
                  />
                  Запускать от имени администратора
                </label>
              </div>
              {(draft.elevated || elevatedSchedule) && (
                <div className="dialogNotes">
                  {draft.elevated && (
                    <p className="cronHelp" role="note">
                      Windows покажет запрос прав (UAC) при каждом запуске; если вы не администратор,
                      потребуется ввести пароль администратора. Вывод команды собирается из временных
                      файлов, поэтому кнопку с правами нельзя запускать по расписанию службы и её
                      дочерние процессы не снимаются вместе с ней.
                    </p>
                  )}
                  {elevatedSchedule && (
                    <p className="cronHelp" role="alert">
                      Кнопку «от администратора» нельзя включить в расписание службы: служба не может
                      показать запрос UAC. Снимите галочку «Включено в планировщик» или отключите запуск
                      от администратора.
                    </p>
                  )}
                </div>
              )}
              <div className="actions">
                {!newItem && (
                  <button
                    type="button"
                    aria-label="Удалить"
                    className="delete"
                    onClick={async () => {
                      const id = draft.id
                      if (!(await ask('Удалить кнопку?'))) return
                      setItems(current => current.filter(i => i.id !== id))
                      close()
                    }}
                  >
                    <Trash2 size={19} />
                  </button>
                )}
                <button type="button" className="control" onClick={close}>Отмена</button>
                <button className="control gold" type="submit" disabled={!canSave}>Сохранить</button>
              </div>
            </form>
          </div>
        </div>
    </>
  )
}
