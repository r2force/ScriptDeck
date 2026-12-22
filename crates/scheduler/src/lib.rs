//! Cron parsing with classic (Vixie) five-field semantics and the
//! occurrence guard shared by the service and the UI.
//!
//! The user writes five fields (minute, hour, day of month, month, day of
//! week). Three rules the old normalisation got wrong live here:
//!
//! * `7` is Sunday: ranges such as `5-7` (Friday–Sunday) are valid and
//!   expand to explicit days instead of a reversed internal range;
//! * when *both* day-of-month and day-of-week are restricted, an
//!   occurrence matches **either** of them, not both;
//! * an expression that can never fire (`0 0 30 2 *`) is an error, not a
//!   silently accepted schedule.
//!
//! Errors name the field that is wrong and never echo the expanded
//! internal expression back to the user.

pub mod dispatch;

use chrono::{DateTime, Local};
use cron::Schedule;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::str::FromStr;
use thiserror::Error;
use uuid::Uuid;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum CronError {
    #[error("Cron должен содержать ровно пять полей: минута час день месяца месяц день-недели")]
    FieldCount,
    #[error("{0}")]
    Invalid(String),
    #[error("Расписание не сработает никогда: такой даты не существует")]
    NeverFires,
}

fn invalid(field: Field, reason: impl std::fmt::Display) -> CronError {
    CronError::Invalid(format!("поле «{}»: {reason}", field.name()))
}

/// The five user-facing fields, with their accepted ranges.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    Minute,
    Hour,
    DayOfMonth,
    Month,
    DayOfWeek,
}

const MONTH_NAMES: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];
const DAY_NAMES: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];

impl Field {
    fn name(self) -> &'static str {
        match self {
            Field::Minute => "минута",
            Field::Hour => "час",
            Field::DayOfMonth => "день месяца",
            Field::Month => "месяц",
            Field::DayOfWeek => "день недели",
        }
    }

    fn range(self) -> (u32, u32) {
        match self {
            Field::Minute => (0, 59),
            Field::Hour => (0, 23),
            Field::DayOfMonth => (1, 31),
            Field::Month => (1, 12),
            // 0 and 7 both mean Sunday, as in Unix cron.
            Field::DayOfWeek => (0, 7),
        }
    }
}

fn is_wild(field: &str) -> bool {
    matches!(field, "*" | "?")
}

/// Resolves one value token: a number or a month/day name.
fn field_value(field: Field, token: &str) -> Result<u32, CronError> {
    let token = token.trim();
    let (min, max) = field.range();
    let parsed = match token.parse::<u32>() {
        Ok(number) => number,
        Err(_) => {
            let lowered = token.to_ascii_lowercase();
            let named = match field {
                Field::Month => MONTH_NAMES
                    .iter()
                    .position(|name| *name == lowered)
                    .map(|index| index as u32 + 1),
                Field::DayOfWeek => DAY_NAMES
                    .iter()
                    .position(|name| *name == lowered)
                    .map(|index| index as u32),
                _ => None,
            };
            named.ok_or_else(|| {
                invalid(
                    field,
                    format!("недопустимое значение «{token}» (ожидается {min}–{max})"),
                )
            })?
        }
    };
    if parsed < min || parsed > max {
        return Err(invalid(
            field,
            format!("значение {parsed} вне диапазона {min}–{max}"),
        ));
    }
    Ok(parsed)
}

/// Checks every list item, range and step of one field and reports the
/// exact problem with the field name.
fn check_field(field: Field, value: &str) -> Result<(), CronError> {
    let (_, max) = field.range();
    for item in value.split(',') {
        let item = item.trim();
        if item.is_empty() {
            return Err(invalid(field, "пустое значение рядом с запятой"));
        }
        let mut parts = item.split('/');
        let base = parts.next().unwrap_or_default().trim();
        let step = parts.next();
        if parts.next().is_some() {
            return Err(invalid(field, format!("неверный шаг «{item}»")));
        }
        if let Some(step) = step {
            let size: u32 = step
                .trim()
                .parse()
                .map_err(|_| invalid(field, format!("шаг «{}» должен быть числом", step.trim())))?;
            if size == 0 {
                return Err(invalid(field, "шаг не может быть нулевым"));
            }
            if size > max {
                return Err(invalid(field, format!("шаг должен быть от 1 до {max}")));
            }
        }
        if is_wild(base) {
            continue;
        }
        match base.split_once('-') {
            Some((from, to)) => {
                if to.contains('-') {
                    return Err(invalid(field, format!("неверный диапазон «{base}»")));
                }
                let from = field_value(field, from)?;
                let to = field_value(field, to)?;
                if from > to {
                    return Err(invalid(
                        field,
                        format!("начало диапазона больше конца: «{base}»"),
                    ));
                }
            }
            None => {
                field_value(field, base)?;
            }
        }
    }
    Ok(())
}

/// One schedule in the internal seven-field form the `cron` crate needs.
fn build(
    minute: &str,
    hour: &str,
    day: &str,
    month: &str,
    weekday: &str,
) -> Result<Schedule, CronError> {
    let expanded = format!("0 {minute} {hour} {day} {month} {weekday} *");
    Schedule::from_str(&expanded).map_err(|_| {
        CronError::Invalid(
            "не удалось разобрать выражение: проверьте диапазоны, шаги и имена месяцев/дней".into(),
        )
    })
}

/// Unix weekday numbers (Sun = 0 or 7 … Sat = 6) to the numbering of the
/// `cron` crate (Sun = 1 … Sat = 7). Each item is expanded into explicit
/// days, so `5-7`, `6-7`, `mon-fri` and `1-5/2` all keep their meaning.
fn normalize_weekdays(field: &str) -> Result<String, CronError> {
    if is_wild(field) {
        return Ok("*".into());
    }
    let mut days = BTreeSet::new();
    for item in field.split(',') {
        let item = item.trim();
        let (base, step) = match item.split_once('/') {
            Some((base, step)) => (base.trim(), step.trim().parse::<usize>().unwrap_or(1)),
            None => (item, 1),
        };
        let (low, high) = if is_wild(base) {
            (0, 6)
        } else if let Some((from, to)) = base.split_once('-') {
            (
                field_value(Field::DayOfWeek, from)?,
                field_value(Field::DayOfWeek, to)?,
            )
        } else {
            let value = field_value(Field::DayOfWeek, base)?;
            (value, if item.contains('/') { 6 } else { value })
        };
        for day in (low..=high).step_by(step.max(1)) {
            // 7 and 0 both mean Sunday; the crate numbers it 1.
            days.insert(day % 7 + 1);
        }
    }
    Ok(days
        .into_iter()
        .map(|day| day.to_string())
        .collect::<Vec<_>>()
        .join(","))
}

/// Five-field user cron (Vixie semantics). Seconds are pinned to zero.
#[derive(Clone, Debug)]
pub struct CronExpression {
    source: String,
    /// One schedule, or two when *both* day-of-month and day-of-week are
    /// restricted: classic cron fires when **either** of them matches.
    schedules: Vec<Schedule>,
}

impl CronExpression {
    pub fn parse(source: &str) -> Result<Self, CronError> {
        let fields: Vec<&str> = source.split_whitespace().collect();
        if fields.len() != 5 {
            return Err(CronError::FieldCount);
        }
        for (field, value) in [
            (Field::Minute, fields[0]),
            (Field::Hour, fields[1]),
            (Field::DayOfMonth, fields[2]),
            (Field::Month, fields[3]),
            (Field::DayOfWeek, fields[4]),
        ] {
            check_field(field, value)?;
        }
        let minute = fields[0];
        let hour = fields[1];
        let day_of_month = if is_wild(fields[2]) { "*" } else { fields[2] };
        let month = if is_wild(fields[3]) { "*" } else { fields[3] };
        let weekday = normalize_weekdays(fields[4])?;

        // Vixie cron: поле, начинающееся с `*` (в том числе `*/2`), не считается
        // ограничением для правила ИЛИ, такие выражения объединяются по И.
        let starred = |field: &str| field.starts_with(['*', '?']);
        let schedules = if !starred(fields[2]) && !starred(fields[4]) {
            vec![
                // Day of month matched, weekday unrestricted.
                build(minute, hour, day_of_month, month, "*")?,
                // Weekday matched, day of month unrestricted.
                build(minute, hour, "*", month, &weekday)?,
            ]
        } else {
            vec![build(minute, hour, day_of_month, month, &weekday)?]
        };

        let expression = Self {
            source: source.to_owned(),
            schedules,
        };
        if expression.next_after(Local::now()).is_none() {
            return Err(CronError::NeverFires);
        }
        Ok(expression)
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    pub fn next_after(&self, after: DateTime<Local>) -> Option<DateTime<Local>> {
        self.schedules
            .iter()
            .filter_map(|schedule| schedule.after(&after).next())
            .min()
    }

    pub fn upcoming(&self, after: DateTime<Local>, count: usize) -> Vec<DateTime<Local>> {
        let mut all: Vec<DateTime<Local>> = self
            .schedules
            .iter()
            .flat_map(|schedule| schedule.after(&after).take(count))
            .collect();
        all.sort();
        all.dedup();
        all.truncate(count);
        all
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ScheduledButton {
    pub id: Uuid,
    pub cron: String,
    pub enabled: bool,
}

/// In-memory occurrence guard. It prevents duplicate dispatch in one process and deliberately
/// does not catch up missed ticks after sleep/restart.
#[derive(Default)]
pub struct Scheduler {
    next: HashMap<Uuid, (String, DateTime<Local>)>,
    last_dispatched: HashMap<Uuid, i64>,
    /// Parsed expressions cached by button id and source text: polling
    /// once a second must not re-parse every schedule.
    parsed: HashMap<Uuid, (String, Option<CronExpression>)>,
}

impl Scheduler {
    /// Returns due task IDs once. New or edited schedules begin with the next future occurrence;
    /// missed ticks are skipped rather than replayed.
    pub fn poll(&mut self, buttons: &[ScheduledButton], now: DateTime<Local>) -> Vec<Uuid> {
        let active: std::collections::HashSet<Uuid> =
            buttons.iter().filter(|b| b.enabled).map(|b| b.id).collect();
        self.next.retain(|id, _| active.contains(id));
        self.last_dispatched.retain(|id, _| active.contains(id));
        self.parsed.retain(|id, _| active.contains(id));
        let mut due = Vec::new();
        for button in buttons.iter().filter(|b| b.enabled) {
            // Parse once per (button, expression); an expression is
            // re-parsed only when the user edits it.
            let cached = self
                .parsed
                .get(&button.id)
                .filter(|(source, _)| source == &button.cron)
                .map(|(_, parsed)| parsed.clone());
            let expression = cached.unwrap_or_else(|| {
                let parsed = CronExpression::parse(&button.cron).ok();
                self.parsed
                    .insert(button.id, (button.cron.clone(), parsed.clone()));
                parsed
            });
            let Some(expression) = expression else {
                self.next.remove(&button.id);
                continue;
            };
            let changed = self
                .next
                .get(&button.id)
                .is_none_or(|(source, _)| source != &button.cron);
            if changed {
                if let Some(next) = expression.next_after(now) {
                    self.next.insert(button.id, (button.cron.clone(), next));
                }
                continue;
            }
            let Some((_, occurrence)) = self.next.get(&button.id) else {
                continue;
            };
            if now < *occurrence {
                // Часы перевели назад: сохранённый `occurrence` может стоять
                // через час после уже прошедшего (по новым часам) слота.
                // Пересчитываем следующий запуск только если он раньше
                // сохранённого, чтобы обычный опрос ничего не менял.
                if let Some(next) = expression.next_after(now) {
                    if next < *occurrence {
                        self.next.insert(button.id, (button.cron.clone(), next));
                    }
                }
                continue;
            }
            let occurrence = *occurrence;
            let slot = occurrence.timestamp();
            let within_grace = now.signed_duration_since(occurrence) <= DISPATCH_GRACE;
            if within_grace
                && self
                    .last_dispatched
                    .get(&button.id)
                    .is_none_or(|last| *last != slot)
            {
                due.push(button.id);
                self.last_dispatched.insert(button.id, slot);
            }
            // Catch up at most once: compute strictly after current time, not after old due time.
            if let Some(next) = expression.next_after(now) {
                self.next.insert(button.id, (button.cron.clone(), next));
            }
        }
        due
    }

    pub fn next_occurrence(&self, id: Uuid) -> Option<DateTime<Local>> {
        self.next.get(&id).map(|(_, at)| *at)
    }

    pub fn forget(&mut self, id: Uuid) {
        self.next.remove(&id);
        self.last_dispatched.remove(&id);
        self.parsed.remove(&id);
    }
}

/// How late an occurrence may still be dispatched. A wider window covers
/// a slow service tick; duplicates are already prevented per slot by
/// `last_dispatched`, and a missed slot after sleep is still not replayed.
pub const DISPATCH_GRACE: chrono::Duration = chrono::Duration::seconds(15);

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Datelike, NaiveDate, TimeZone, Timelike};

    fn at(year: i32, month: u32, day: u32, hour: u32, minute: u32) -> DateTime<Local> {
        Local
            .from_local_datetime(
                &NaiveDate::from_ymd_opt(year, month, day)
                    .unwrap()
                    .and_hms_opt(hour, minute, 0)
                    .unwrap(),
            )
            .single()
            .unwrap()
    }

    #[test]
    fn parses_five_field_weekday_expression_and_returns_local_occurrences() {
        let expression = CronExpression::parse("0 9 * * 1-5").unwrap();
        let start = Local
            .from_local_datetime(
                &NaiveDate::from_ymd_opt(2026, 12, 18)
                    .unwrap()
                    .and_hms_opt(9, 0, 1)
                    .unwrap(),
            )
            .single()
            .unwrap();
        let next = expression.next_after(start).unwrap();
        assert_eq!(
            next.weekday().num_days_from_monday(),
            0,
            "unexpected cron weekday: {next}"
        );
        assert_eq!((next.hour(), next.minute(), next.second()), (9, 0, 0));
    }

    #[test]
    fn rejects_blank_expression_from_legacy_data() {
        // Старые панели могли сохранить пустое расписание; это «нет расписания», а не валидный cron.
        assert!(matches!(
            CronExpression::parse("   "),
            Err(CronError::FieldCount)
        ));
    }

    #[test]
    fn rejects_wrong_field_count_and_out_of_range_values() {
        assert!(matches!(
            CronExpression::parse("* * * *"),
            Err(CronError::FieldCount)
        ));
        let error = CronExpression::parse("90 * * * *").unwrap_err();
        assert!(matches!(error, CronError::Invalid(_)), "{error}");
        assert!(error.to_string().contains("минута"), "{error}");
    }

    /// Pins the contract for any client: what the UI accepts must parse
    /// here too, and impossible schedules must be rejected.
    #[test]
    fn contract_table() {
        for (expression, expected) in [
            ("0 20 * * *", true),
            ("0 0 * * 5-7", true),
            ("0 0 * * 6-7", true),
            ("0 0 * * mon-fri", true),
            ("*/15 9-18 * * 1-5", true),
            ("0 0 1 jan-mar *", true),
            ("0 0 ? * *", true),
            ("0 0 13 * 5", true),
            ("0 0 30 2 *", false),
            ("0 0 31 2 *", false),
            ("0 0 * * 8", false),
            ("0 0 * * 5-1", false),
            ("-1 * * * *", false),
            ("@daily", false),
            ("0 0 15 * *", true),
        ] {
            assert_eq!(
                CronExpression::parse(expression).is_ok(),
                expected,
                "{expression}"
            );
        }
    }

    #[test]
    fn weekday_ranges_ending_on_seven_include_sunday() {
        // 2026-01-02 is a Friday: Friday through Sunday must all appear.
        let fridays = CronExpression::parse("0 0 * * 5-7").unwrap();
        let days: Vec<chrono::Weekday> = fridays
            .upcoming(at(2026, 1, 1, 0, 0), 6)
            .iter()
            .map(|date| date.weekday())
            .collect();
        for expected in [
            chrono::Weekday::Fri,
            chrono::Weekday::Sat,
            chrono::Weekday::Sun,
        ] {
            assert!(days.contains(&expected), "{expected} missing in {days:?}");
        }
        let weekend = CronExpression::parse("0 0 * * 6-7").unwrap();
        let weekend_days: Vec<chrono::Weekday> = weekend
            .upcoming(at(2026, 1, 1, 0, 0), 4)
            .iter()
            .map(|date| date.weekday())
            .collect();
        let only_weekend = weekend_days
            .iter()
            .all(|day| matches!(day, chrono::Weekday::Sat | chrono::Weekday::Sun));
        assert!(only_weekend, "{weekend_days:?}");
    }

    #[test]
    fn day_of_month_and_weekday_use_or_semantics() {
        // Classic cron fires on the 13th OR on any Friday, not only Friday 13th.
        let expression = CronExpression::parse("0 0 13 * 5").unwrap();
        let upcoming = expression.upcoming(at(2026, 1, 1, 0, 0), 6);
        let days: Vec<u32> = upcoming.iter().map(|date| date.day()).collect();
        assert!(days.contains(&13), "{days:?} must contain the 13th");
        assert!(
            upcoming
                .iter()
                .any(|date| date.weekday() == chrono::Weekday::Fri),
            "{upcoming:?} must contain a Friday"
        );
    }

    #[test]
    fn a_stepped_star_day_is_combined_with_the_weekday_by_and() {
        // `*/2` начинается со звезды: только нечётные числа, и только понедельники.
        let expression = CronExpression::parse("0 0 */2 * 1").unwrap();
        for date in expression.upcoming(at(2026, 1, 1, 0, 0), 8) {
            assert_eq!(date.weekday(), chrono::Weekday::Mon, "{date}");
            assert_eq!(date.day() % 2, 1, "{date}");
        }
    }

    #[test]
    fn errors_never_echo_the_internal_expression() {
        let error = CronExpression::parse("0 0 * * 5-1")
            .unwrap_err()
            .to_string();
        assert!(error.contains("день недели"), "{error}");
        assert!(
            !error.contains("0 0 0 ") && !error.contains('*'),
            "внутренний формат не должен попадать в сообщение: {error}"
        );
        let impossible = CronExpression::parse("0 0 30 2 *").unwrap_err();
        assert!(matches!(impossible, CronError::NeverFires), "{impossible}");
    }

    #[test]
    fn dispatches_due_schedule_once_and_skips_missed_slots() {
        let id = Uuid::new_v4();
        let start = Local
            .from_local_datetime(
                &NaiveDate::from_ymd_opt(2026, 12, 18)
                    .unwrap()
                    .and_hms_opt(9, 0, 1)
                    .unwrap(),
            )
            .single()
            .unwrap();
        let button = ScheduledButton {
            id,
            cron: "* * * * *".into(),
            enabled: true,
        };
        let mut scheduler = Scheduler::default();
        assert!(scheduler
            .poll(std::slice::from_ref(&button), start)
            .is_empty());
        let due = scheduler.next_occurrence(id).unwrap();
        assert_eq!(
            scheduler
                .poll(std::slice::from_ref(&button), due)
                .as_slice(),
            &[id],
            "due={due}"
        );
        assert!(scheduler
            .poll(std::slice::from_ref(&button), due)
            .is_empty());
        assert!(scheduler
            .poll(
                std::slice::from_ref(&button),
                due + chrono::Duration::minutes(5)
            )
            .is_empty());
    }

    #[test]
    fn a_late_tick_within_the_grace_window_still_fires_once() {
        let id = Uuid::new_v4();
        let button = ScheduledButton {
            id,
            cron: "* * * * *".into(),
            enabled: true,
        };
        let mut scheduler = Scheduler::default();
        let start = at(2026, 3, 1, 11, 59);
        assert!(scheduler
            .poll(std::slice::from_ref(&button), start)
            .is_empty());
        let due = scheduler.next_occurrence(id).unwrap();
        // The service tick was slow by ten seconds; the slot is not lost.
        assert_eq!(
            scheduler
                .poll(
                    std::slice::from_ref(&button),
                    due + chrono::Duration::seconds(10)
                )
                .as_slice(),
            &[id]
        );
        // A tick after the window skips the slot instead of replaying it.
        assert!(scheduler
            .poll(
                std::slice::from_ref(&button),
                due + chrono::Duration::seconds(120)
            )
            .is_empty());
    }

    #[test]
    fn a_broken_schedule_does_not_block_other_buttons() {
        let broken = Uuid::new_v4();
        let healthy = Uuid::new_v4();
        let buttons = vec![
            ScheduledButton {
                id: broken,
                cron: "90 * * * *".into(),
                enabled: true,
            },
            ScheduledButton {
                id: healthy,
                cron: "* * * * *".into(),
                enabled: true,
            },
        ];
        let mut scheduler = Scheduler::default();
        assert!(scheduler.poll(&buttons, at(2026, 3, 1, 12, 0)).is_empty());
        let due = scheduler.next_occurrence(healthy).unwrap();
        assert_eq!(scheduler.poll(&buttons, due), vec![healthy]);
        assert!(scheduler.next_occurrence(broken).is_none());
    }

    #[test]
    fn moving_the_clock_back_recomputes_an_overdue_next_slot() {
        let id = Uuid::new_v4();
        let button = ScheduledButton {
            id,
            cron: "*/5 * * * *".into(),
            enabled: true,
        };
        let buttons = std::slice::from_ref(&button);
        let mut scheduler = Scheduler::default();
        assert!(scheduler.poll(buttons, at(2026, 3, 1, 14, 1)).is_empty());
        assert_eq!(
            scheduler.next_occurrence(id),
            Some(at(2026, 3, 1, 14, 5)),
            "обычный первый прогон ставит следующий слот в 14:05"
        );
        // Часы перевели на 2 часа назад: 14:05 ещё далеко, а ближайший слот — 12:05.
        assert!(scheduler.poll(buttons, at(2026, 3, 1, 12, 1)).is_empty());
        assert_eq!(
            scheduler.next_occurrence(id),
            Some(at(2026, 3, 1, 12, 5)),
            "после перевода часов назад ожидание старого next (14:05) потеряло бы запуски в 12:05"
        );
        assert_eq!(scheduler.poll(buttons, at(2026, 3, 1, 12, 5)), vec![id]);
        // Обычный опрос между слотами ничего не сдвигает.
        assert!(scheduler.poll(buttons, at(2026, 3, 1, 12, 6)).is_empty());
        assert_eq!(scheduler.next_occurrence(id), Some(at(2026, 3, 1, 12, 10)));
    }
}
