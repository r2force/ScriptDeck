pub mod dispatch;

use chrono::{DateTime, Local};
use cron::Schedule;
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, str::FromStr};
use thiserror::Error;
use uuid::Uuid;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum CronError {
    #[error("Cron должен содержать ровно пять полей: минута час день месяц день-недели")]
    FieldCount,
    #[error("Недопустимое выражение cron: {0}")]
    Invalid(String),
}

/// Five-field user cron. Seconds are pinned to zero and year is unrestricted internally.
#[derive(Clone, Debug)]
pub struct CronExpression {
    source: String,
    schedule: Schedule,
}

impl CronExpression {
    pub fn parse(source: &str) -> Result<Self, CronError> {
        let fields: Vec<&str> = source.split_whitespace().collect();
        if fields.len() != 5 {
            return Err(CronError::FieldCount);
        }
        let mut normalized = fields
            .iter()
            .map(|field| (*field).to_owned())
            .collect::<Vec<_>>();
        normalized[4] = normalize_weekdays(fields[4]);
        let expanded = format!("0 {} *", normalized.join(" "));
        let schedule =
            Schedule::from_str(&expanded).map_err(|e| CronError::Invalid(e.to_string()))?;
        Ok(Self {
            source: source.to_owned(),
            schedule,
        })
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    pub fn next_after(&self, after: DateTime<Local>) -> Option<DateTime<Local>> {
        self.schedule.after(&after).next()
    }

    pub fn upcoming(&self, after: DateTime<Local>, count: usize) -> Vec<DateTime<Local>> {
        self.schedule.after(&after).take(count).collect()
    }
}

// cron crate numbers Sunday as 1; five-field Unix cron uses Sunday as 0 (or 7).
fn normalize_weekdays(field: &str) -> String {
    field
        .split(',')
        .map(|item| {
            let (range, step) = item
                .split_once('/')
                .map_or((item, None), |(range, step)| (range, Some(step)));
            let range = range
                .split('-')
                .map(|value| {
                    value
                        .parse::<u8>()
                        .ok()
                        .map(|day| if day == 0 || day == 7 { 1 } else { day + 1 })
                        .map_or_else(|| value.to_owned(), |day| day.to_string())
                })
                .collect::<Vec<_>>()
                .join("-");
            match step {
                Some(step) => format!("{range}/{step}"),
                None => range,
            }
        })
        .collect::<Vec<_>>()
        .join(",")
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
}

impl Scheduler {
    /// Returns due task IDs once. New or edited schedules begin with the next future occurrence;
    /// missed ticks are skipped rather than replayed.
    pub fn poll(&mut self, buttons: &[ScheduledButton], now: DateTime<Local>) -> Vec<Uuid> {
        let active: std::collections::HashSet<Uuid> =
            buttons.iter().filter(|b| b.enabled).map(|b| b.id).collect();
        self.next.retain(|id, _| active.contains(id));
        self.last_dispatched.retain(|id, _| active.contains(id));
        let mut due = Vec::new();
        for button in buttons.iter().filter(|b| b.enabled) {
            let Ok(expression) = CronExpression::parse(&button.cron) else {
                self.next.remove(&button.id);
                continue;
            };
            let changed = self
                .next
                .get(&button.id)
                .map_or(true, |(source, _)| source != &button.cron);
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
                continue;
            }
            let occurrence = *occurrence;
            let slot = occurrence.timestamp();
            let within_grace = now.signed_duration_since(occurrence).num_seconds() <= 2;
            if within_grace
                && self
                    .last_dispatched
                    .get(&button.id)
                    .map_or(true, |last| *last != slot)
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Datelike, NaiveDate, TimeZone, Timelike};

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
        assert!(matches!(
            CronExpression::parse("90 * * * *"),
            Err(CronError::Invalid(_))
        ));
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
}
