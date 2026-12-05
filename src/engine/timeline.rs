//! Concrete periods per local day, and forward/backward scans of coalesced runs.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use crate::engine::{DayPlan, DayResolver, WallClock};
use crate::enums::DaySource;
use crate::values::{LocalDate, TimeRange};

/// Days memoised per timeline.
pub const MEMO_SIZE: usize = 512;

/// The longest scan in local days, whatever a caller asks for: the `search_days` setting's
/// maximum (the PHP twin's `PeriodTimeline::MAX_SCAN_DAYS`).
pub const MAX_SCAN_DAYS: i64 = 3660;

/// One range of one day as concrete instants `[start, end)`.
#[derive(Debug, Clone, PartialEq)]
pub struct RawPeriod {
    /// The start (Unix seconds).
    pub start: i64,
    /// The end (Unix seconds).
    pub end: i64,
    /// The range it came from.
    pub range: TimeRange,
    /// Where the range came from.
    pub source: DaySource,
    /// The local day it belongs to.
    pub epoch_day: i64,
}

/// Touching or overlapping periods merged into one opening.
// Independent facts about one run, not a state machine.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    /// The start (Unix seconds).
    pub start: i64,
    /// The end (Unix seconds).
    pub end: i64,
    /// The label every part shares.
    pub label: Option<String>,
    /// The first part's source.
    pub source: DaySource,
    /// The capacity every part shares.
    pub capacity: Option<i64>,
    /// It began before the scan window.
    pub starts_before_scan: bool,
    /// It continues after the scan window.
    pub ends_after_scan: bool,
    label_agrees: bool,
    capacity_agrees: bool,
}

impl Run {
    fn from_period(period: &RawPeriod) -> Self {
        Self {
            start: period.start,
            end: period.end,
            label: period.range.label.clone(),
            source: period.source,
            capacity: period.range.capacity,
            starts_before_scan: false,
            ends_after_scan: false,
            label_agrees: true,
            capacity_agrees: true,
        }
    }

    fn absorb(&mut self, period: &RawPeriod) {
        self.end = self.end.max(period.end);
        if self.label_agrees && self.label != period.range.label {
            self.label_agrees = false;
            self.label = None;
        }
        if self.capacity_agrees && self.capacity != period.range.capacity {
            self.capacity_agrees = false;
            self.capacity = None;
        }
    }
}

/// Merges sorted periods into runs.
fn coalesce(periods: impl IntoIterator<Item = RawPeriod>) -> Vec<Run> {
    let mut runs = Vec::new();
    let mut current: Option<Run> = None;
    for period in periods {
        match current.as_mut() {
            Some(run) if period.start <= run.end => run.absorb(&period),
            _ => {
                if let Some(run) = current.take() {
                    runs.push(run);
                }
                current = Some(Run::from_period(&period));
            }
        }
    }
    runs.extend(current);
    runs
}

type Entry = (Arc<DayPlan>, Arc<Vec<RawPeriod>>);

#[derive(Debug, Default)]
struct Memo {
    entries: HashMap<i64, (Entry, u64)>,
    tick: u64,
}

/// Each local day's plan as concrete periods (memoised, least recently used out first), and the
/// scans every query runs on.
#[derive(Debug)]
pub struct PeriodTimeline {
    /// The clock.
    pub clock: Arc<WallClock>,
    /// The resolver.
    pub resolver: DayResolver,
    memo: Mutex<Memo>,
}

impl PeriodTimeline {
    /// A timeline over `resolver` on `clock`.
    #[must_use]
    pub fn new(clock: Arc<WallClock>, resolver: DayResolver) -> Self {
        Self {
            clock,
            resolver,
            memo: Mutex::new(Memo::default()),
        }
    }

    /// The plan of the local day `epoch_day`.
    #[must_use]
    pub fn plan(&self, epoch_day: i64) -> Arc<DayPlan> {
        self.entry(epoch_day).0
    }

    /// The concrete periods of the local day `epoch_day`, sorted by start then end.
    #[must_use]
    pub fn raw_periods(&self, epoch_day: i64) -> Arc<Vec<RawPeriod>> {
        self.entry(epoch_day).1
    }

    /// Days currently memoised.
    #[must_use]
    pub fn memo_size(&self) -> usize {
        self.memo.lock().unwrap_or_else(PoisonError::into_inner).entries.len()
    }

    /// Open at `instant`.
    #[must_use]
    pub fn is_open_at(&self, instant: i64) -> bool {
        self.raw_period_at(instant).is_some()
    }

    /// The period containing `instant` (the earliest-starting one).
    #[must_use]
    pub fn raw_period_at(&self, instant: i64) -> Option<RawPeriod> {
        let day = self.clock.local_epoch_day(instant);
        let mut found: Option<RawPeriod> = None;
        for candidate in [day.saturating_sub(1), day, day.saturating_add(1)] {
            for period in self.raw_periods(candidate).iter() {
                if period.start <= instant
                    && instant < period.end
                    && found.as_ref().is_none_or(|existing| period.start < existing.start)
                {
                    found = Some(period.clone());
                }
            }
        }
        found
    }

    /// Runs ending after `from`, in order, over the next `limit_days` days. `visit` returns
    /// `true` to stop. A run reaching the scan edge is clipped to it with `ends_after_scan`.
    pub fn forward(&self, from: i64, limit_days: i64, mut visit: impl FnMut(Run) -> bool) {
        let limit_days = limit_days.min(MAX_SCAN_DAYS);
        // Two days back: an overnight range reaches the next day, or past a skipped one
        // (Pacific/Apia 2011-12-30) the day after it.
        let first_day = self.clock.local_epoch_day(from).saturating_sub(2);
        // One lookahead day beyond the scan limit decides whether the last run truly ends.
        let last_day = first_day.saturating_add(3).saturating_add(limit_days);
        let edge = self.clock.boundary_at(last_day.saturating_add(1), 0);
        let mut current: Option<Run> = None;
        for day in first_day..=last_day {
            for period in self.raw_periods(day).iter() {
                match current.as_mut() {
                    Some(run) if period.start <= run.end => run.absorb(period),
                    _ => {
                        if let Some(run) = current.take()
                            && run.end > from
                            && visit(run)
                        {
                            return;
                        }
                        current = Some(Run::from_period(period));
                    }
                }
            }
        }
        if let Some(mut run) = current
            && run.end > from
        {
            if run.end >= edge {
                run.end = edge;
                run.ends_after_scan = true;
            }
            visit(run);
        }
    }

    /// The first forward run.
    #[must_use]
    pub fn first_forward(&self, from: i64, limit_days: i64) -> Option<Run> {
        let mut first = None;
        self.forward(from, limit_days, |run| {
            first = Some(run);
            true
        });
        first
    }

    /// Where a forward scan of `limit_days` from `from` stops.
    #[must_use]
    pub fn forward_edge(&self, from: i64, limit_days: i64) -> i64 {
        self.clock.boundary_at(
            self.clock
                .local_epoch_day(from)
                .saturating_add(limit_days.min(MAX_SCAN_DAYS))
                .saturating_add(1),
            0,
        )
    }

    /// Runs starting before `from`, latest first, over the previous `limit_days` days. `visit`
    /// returns `true` to stop. A run reaching back past the scan edge is clipped to it with
    /// `starts_before_scan`.
    pub fn backward(&self, from: i64, limit_days: i64, mut visit: impl FnMut(Run) -> bool) {
        let limit_days = limit_days.min(MAX_SCAN_DAYS);
        let high_day = self.clock.local_epoch_day(from);
        let mut last_yielded_start = i64::MAX;
        let mut window = 7.min(limit_days);
        loop {
            let low_day = high_day.saturating_sub(window);
            let is_final = window >= limit_days;
            let low_edge = self.clock.boundary_at(low_day, 0);
            let runs = coalesce(self.periods_between(low_day.saturating_sub(2), high_day.saturating_add(1)));
            for mut run in runs.into_iter().rev() {
                if run.start >= from || run.start >= last_yielded_start {
                    continue;
                }
                if run.start >= low_edge {
                    last_yielded_start = run.start;
                    if visit(run) {
                        return;
                    }
                    continue;
                }
                // The run may begin before this window: widen it, or stop at the scan edge.
                if !is_final {
                    break;
                }
                if run.end > low_edge {
                    run.start = low_edge;
                    run.starts_before_scan = true;
                    visit(run);
                }
                return;
            }
            if is_final {
                return;
            }
            window = window.saturating_mul(2).min(limit_days);
        }
    }

    /// The first backward run.
    #[must_use]
    pub fn first_backward(&self, from: i64, limit_days: i64) -> Option<Run> {
        let mut first = None;
        self.backward(from, limit_days, |run| {
            first = Some(run);
            true
        });
        first
    }

    /// Every period of the local days `from_day` … `to_day`, in order.
    #[must_use]
    pub fn periods_between(&self, from_day: i64, to_day: i64) -> Vec<RawPeriod> {
        let mut periods = Vec::new();
        let mut day = from_day;
        while day <= to_day {
            periods.extend(self.raw_periods(day).iter().cloned());
            day = day.saturating_add(1);
            if day == i64::MAX {
                break;
            }
        }
        periods
    }

    fn entry(&self, epoch_day: i64) -> Entry {
        {
            let mut memo = self.memo.lock().unwrap_or_else(PoisonError::into_inner);
            memo.tick += 1;
            let tick = memo.tick;
            if let Some((entry, used)) = memo.entries.get_mut(&epoch_day) {
                *used = tick;
                return entry.clone();
            }
        }
        let plan = self.resolver.plan(LocalDate::from_epoch_day(epoch_day));
        let mut periods: Vec<RawPeriod> = plan
            .ranges
            .iter()
            .filter_map(|range| {
                let start = self.clock.boundary_at(epoch_day, range.start.minutes());
                let end = if range.is_overnight() {
                    self.clock.boundary_at(epoch_day.saturating_add(1), range.end.minutes())
                } else {
                    self.clock.boundary_at(epoch_day, range.end.minutes())
                };
                (end > start).then(|| RawPeriod {
                    start,
                    end,
                    range: range.clone(),
                    source: plan.source,
                    epoch_day,
                })
            })
            .collect();
        periods.sort_by_key(|period| (period.start, period.end));
        let entry: Entry = (Arc::new(plan), Arc::new(periods));
        let mut memo = self.memo.lock().unwrap_or_else(PoisonError::into_inner);
        if memo.entries.len() >= MEMO_SIZE
            && let Some(oldest) = memo
                .entries
                .iter()
                .min_by_key(|(_, (_, used))| *used)
                .map(|(day, _)| *day)
        {
            memo.entries.remove(&oldest);
        }
        memo.tick += 1;
        let tick = memo.tick;
        memo.entries.insert(epoch_day, (entry.clone(), tick));
        entry
    }
}
