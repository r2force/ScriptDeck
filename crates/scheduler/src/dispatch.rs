//! Non-blocking dispatch of due cron runs with an explicit slot policy.
//!
//! The service loop must keep polling the clock while a run is active,
//! so dispatch never waits for a result: it starts bounded concurrent
//! runs and reaps finished ones on later passes. The policy is explicit:
//! one active run per button (a due occurrence of a busy button is
//! skipped, never queued twice), a hard concurrency limit (overflow
//! occurrences are skipped like missed slots), and after [`Dispatcher::stop`]
//! nothing starts anymore and active runs are asked to cancel.

use std::collections::HashMap;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use uuid::Uuid;

/// A run handed to the spawner: `finished` is set by the spawner when
/// the run ends, the handle lets the dispatcher reap the thread without
/// blocking while the run is active.
pub struct StartedRun {
    pub finished: Arc<AtomicBool>,
    pub handle: JoinHandle<()>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct DispatchReport {
    pub started: Vec<Uuid>,
    pub busy: Vec<Uuid>,
    pub overflow: Vec<Uuid>,
    pub stopped: Vec<Uuid>,
}

struct ActiveRun {
    cancel: Arc<AtomicBool>,
    finished: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

pub struct Dispatcher {
    limit: usize,
    stopped: bool,
    active: HashMap<Uuid, ActiveRun>,
}

impl Dispatcher {
    pub fn new(limit: usize) -> Self {
        Self {
            limit: limit.max(1),
            stopped: false,
            active: HashMap::new(),
        }
    }

    /// Starts as many due runs as the policy allows and reaps finished
    /// ones. Never blocks on a running job.
    pub fn dispatch<F>(&mut self, due: &[Uuid], mut spawn: F) -> DispatchReport
    where
        F: FnMut(Uuid, Arc<AtomicBool>) -> StartedRun,
    {
        self.reap_finished();
        let mut report = DispatchReport::default();
        for &id in due {
            if self.stopped {
                report.stopped.push(id);
            } else if self.active.contains_key(&id) {
                report.busy.push(id);
            } else if self.active.len() >= self.limit {
                report.overflow.push(id);
            } else {
                let cancel = Arc::new(AtomicBool::new(false));
                let started = spawn(id, cancel.clone());
                self.active.insert(
                    id,
                    ActiveRun {
                        cancel,
                        finished: started.finished,
                        handle: Some(started.handle),
                    },
                );
                report.started.push(id);
            }
        }
        report
    }

    /// Closes the intake and asks every active run to cancel; the
    /// service reports StopPending right after calling this.
    pub fn stop(&mut self) {
        self.stopped = true;
        for run in self.active.values() {
            run.cancel.store(true, Ordering::SeqCst);
        }
    }

    pub fn is_stopped(&self) -> bool {
        self.stopped
    }

    pub fn active_ids(&self) -> Vec<Uuid> {
        self.active.keys().copied().collect()
    }

    pub fn cancel_requested(&self, id: Uuid) -> bool {
        self.active
            .get(&id)
            .is_some_and(|run| run.cancel.load(Ordering::SeqCst))
    }

    /// Joins threads whose runs already finished; never blocks on a
    /// running one.
    pub fn reap_finished(&mut self) {
        let finished: Vec<Uuid> = self
            .active
            .iter()
            .filter(|(_, run)| run.finished.load(Ordering::Relaxed))
            .map(|(id, _)| *id)
            .collect();
        for id in finished {
            if let Some(run) = self.active.remove(&id) {
                if let Some(handle) = run.handle {
                    let _ = handle.join();
                }
            }
        }
    }

    /// Waits up to `budget` for every active run to finish. Returns
    /// false if some are still running when the budget expires; the
    /// service then reports Stopped anyway and exits, which ends the
    /// remaining threads together with the process.
    pub fn wait_finished(&mut self, budget: Duration) -> bool {
        let deadline = Instant::now() + budget;
        loop {
            self.reap_finished();
            if self.active.is_empty() {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            thread::sleep(Duration::from_millis(20));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ScheduledButton, Scheduler};
    use chrono::{Local, NaiveDate, TimeZone};

    /// A run that reports itself active forever without holding a live
    /// thread (the handle belongs to an already-finished thread, so the
    /// test process never leaks workers).
    fn pending() -> StartedRun {
        StartedRun {
            finished: Arc::new(AtomicBool::new(false)),
            handle: thread::spawn(|| {}),
        }
    }

    fn done() -> StartedRun {
        StartedRun {
            finished: Arc::new(AtomicBool::new(true)),
            handle: thread::spawn(|| {}),
        }
    }

    #[test]
    fn busy_button_is_not_dispatched_twice() {
        let mut dispatcher = Dispatcher::new(4);
        let id = Uuid::new_v4();
        let mut spawns = 0;
        let report = dispatcher.dispatch(&[id], |_, _| {
            spawns += 1;
            pending()
        });
        assert_eq!(report.started, vec![id]);
        let report = dispatcher.dispatch(&[id], |_, _| {
            spawns += 1;
            pending()
        });
        assert_eq!(report.busy, vec![id]);
        assert_eq!(spawns, 1, "an active button must not start a second run");
        assert!(!dispatcher.wait_finished(Duration::from_millis(30)));
        assert_eq!(dispatcher.active_ids(), vec![id]);
    }

    #[test]
    fn overflow_occurrences_are_skipped_at_the_concurrency_limit() {
        let mut dispatcher = Dispatcher::new(1);
        let a = Uuid::new_v4();
        let b = Uuid::new_v4();
        dispatcher.dispatch(&[a], |_, _| pending());
        let report = dispatcher.dispatch(&[b], |_, _| pending());
        assert_eq!(report.overflow, vec![b]);
        assert_eq!(report.started, Vec::<Uuid>::new());
    }

    #[test]
    fn finished_runs_free_their_slot() {
        let mut dispatcher = Dispatcher::new(1);
        let a = Uuid::new_v4();
        let b = Uuid::new_v4();
        dispatcher.dispatch(&[a], |_, _| done());
        // The next pass reaps `a` before dispatching `b`.
        let report = dispatcher.dispatch(&[b], |_, _| done());
        assert_eq!(report.started, vec![b]);
        assert!(dispatcher.wait_finished(Duration::from_secs(1)));
        assert!(dispatcher.active_ids().is_empty());
    }

    #[test]
    fn stop_closes_intake_and_cancels_active_runs() {
        let mut dispatcher = Dispatcher::new(4);
        let active = Uuid::new_v4();
        let later = Uuid::new_v4();
        dispatcher.dispatch(&[active], |_, _| pending());
        dispatcher.stop();
        assert!(dispatcher.is_stopped());
        assert!(dispatcher.cancel_requested(active), "active runs must be asked to cancel");
        let report = dispatcher.dispatch(&[later], |_, _| pending());
        assert_eq!(report.stopped, vec![later]);
        assert_eq!(report.started, Vec::<Uuid>::new());
        // A finished run does not reopen the intake either.
        let report = dispatcher.dispatch(&[later], |_, _| done());
        assert_eq!(report.stopped, vec![later]);
    }

    #[test]
    fn wait_finished_reports_the_budget_running_out() {
        let mut dispatcher = Dispatcher::new(4);
        dispatcher.dispatch(&[Uuid::new_v4()], |_, _| pending());
        let started = Instant::now();
        assert!(!dispatcher.wait_finished(Duration::from_millis(60)));
        assert!(started.elapsed() >= Duration::from_millis(60));
    }

    // R2 acceptance with a controlled clock: run A starts at 12:00 and
    // stays active past 12:01; B's occurrence at 12:01 must still be
    // dispatched (the old code ran jobs synchronously inside the poll
    // loop, so B was missed). One occurrence must never dispatch twice.
    #[test]
    fn long_run_a_does_not_swallow_the_next_minute_for_b() {
        let a = Uuid::new_v4();
        let b = Uuid::new_v4();
        let buttons = vec![
            ScheduledButton {
                id: a,
                cron: "* * * * *".into(),
                enabled: true,
            },
            ScheduledButton {
                id: b,
                cron: "* * * * *".into(),
                enabled: true,
            },
        ];
        let at = |h, m| {
            Local
                .from_local_datetime(
                    &NaiveDate::from_ymd_opt(2026, 3, 1)
                        .unwrap()
                        .and_hms_opt(h, m, 0)
                        .unwrap(),
                )
                .single()
                .unwrap()
        };
        let mut scheduler = Scheduler::default();
        let mut dispatcher = Dispatcher::new(4);
        let mut starts: Vec<(Uuid, u32, u32)> = Vec::new();
        let mut record = |report: &DispatchReport, h: u32, m: u32, starts: &mut Vec<(Uuid, u32, u32)>| {
            for id in &report.started {
                starts.push((*id, h, m));
            }
        };

        // Seed the next occurrence without dispatching.
        assert!(scheduler.poll(&buttons, at(11, 59)).is_empty());
        // 12:00: both due; A stays active, B finishes immediately.
        let due = scheduler.poll(&buttons, at(12, 0));
        assert_eq!(due.len(), 2);
        let report = dispatcher.dispatch(&due, |id, _| {
            if id == a {
                pending()
            } else {
                done()
            }
        });
        record(&report, 12, 0, &mut starts);
        assert_eq!(report.started.len(), 2);
        // The same occurrence must not fire again.
        assert!(scheduler.poll(&buttons, at(12, 0)).is_empty());
        // 12:01: A is still busy, but B's new occurrence starts.
        let due = scheduler.poll(&buttons, at(12, 1));
        assert_eq!(due.len(), 2, "both occurrences must be due at 12:01");
        let report = dispatcher.dispatch(&due, |id, _| {
            if id == a {
                pending()
            } else {
                done()
            }
        });
        record(&report, 12, 1, &mut starts);
        assert_eq!(report.busy, vec![a], "A keeps its single active run");
        assert_eq!(report.started, vec![b], "B must not be lost while A runs");
        let b_starts: Vec<_> = starts.iter().filter(|(id, _, _)| *id == b).collect();
        assert_eq!(b_starts.len(), 2, "B must run at 12:00 and at 12:01");
    }
}
