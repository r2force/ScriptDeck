// Клиентская проверка пятипольного cron-выражения.
// Правила совпадают с разбором `deck_scheduler::CronExpression`: пять полей,
// поддерживаются `*`, числа, диапазоны, шаги, списки и имена месяцев/дней.
export const CRON_TEMPLATE = '0 20 * * *'

export type CronCheck = { ok: boolean; message: string }

const FIELD_NAMES = ['минута', 'час', 'день месяца', 'месяц', 'день недели'] as const
const LIMITS: ReadonlyArray<readonly [number, number]> = [[0, 59], [0, 23], [1, 31], [1, 12], [0, 7]]
const MONTH_NAMES = ['jan', 'feb', 'mar', 'apr', 'may', 'jun', 'jul', 'aug', 'sep', 'oct', 'nov', 'dec']
const DAY_NAMES = ['sun', 'mon', 'tue', 'wed', 'thu', 'fri', 'sat']

function isNumeric(token: string) {
  return /^\d+$/.test(token)
}

function namedValue(token: string, index: number): number | null {
  const lower = token.toLowerCase()
  if (index === 3) {
    const position = MONTH_NAMES.indexOf(lower)
    return position >= 0 ? position + 1 : null
  }
  if (index === 4) {
    const position = DAY_NAMES.indexOf(lower)
    return position >= 0 ? position : null
  }
  return null
}

function checkField(field: string, index: number): string | null {
  const [min, max] = LIMITS[index]
  const name = FIELD_NAMES[index]
  for (const part of field.split(',')) {
    if (!part) return `Поле «${name}»: пустое значение рядом с запятой`
    const segments = part.split('/')
    if (segments.length > 2) return `Поле «${name}»: неверный шаг «${part}»`
    if (segments.length === 2) {
      const step = segments[1]
      if (!isNumeric(step)) return `Поле «${name}»: шаг «${step}» должен быть числом`
      const size = Number(step)
      if (size < 1 || size > max) return `Поле «${name}»: шаг должен быть от 1 до ${max}`
    }
    const base = segments[0]
    if (!base) return `Поле «${name}»: пропущено значение перед «/»`
    if (base === '*') continue
    const range = base.split('-')
    if (range.length > 2) return `Поле «${name}»: неверный диапазон «${base}»`
    if (range.length === 2) {
      if (!isNumeric(range[0]) || !isNumeric(range[1])) {
        return `Поле «${name}»: в диапазоне нужны числа, например 1-5`
      }
      const from = Number(range[0])
      const to = Number(range[1])
      if (from < min || from > max || to < min || to > max) {
        return `Поле «${name}»: допустимые значения от ${min} до ${max}`
      }
      if (from > to) return `Поле «${name}»: начало диапазона больше конца`
      continue
    }
    const value = isNumeric(base) ? Number(base) : namedValue(base, index)
    if (value === null) return `Поле «${name}»: недопустимое значение «${base}»`
    if (value < min || value > max) return `Поле «${name}»: допустимые значения от ${min} до ${max}`
  }
  return null
}

export function checkCron(expression: string): CronCheck {
  const fields = expression.trim().split(/\s+/).filter(Boolean)
  if (fields.length !== 5) {
    return {
      ok: false,
      message: `Нужно ровно 5 полей, сейчас ${fields.length}. Формат: минута час день месяца месяц день недели.`,
    }
  }
  for (let index = 0; index < 5; index += 1) {
    const error = checkField(fields[index], index)
    if (error) return { ok: false, message: error }
  }
  return { ok: true, message: 'Выражение корректно' }
}
