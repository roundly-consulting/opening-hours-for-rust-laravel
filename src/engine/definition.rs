//! A compiled definition and the day resolution order.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use serde_json::Value;

use crate::data::{CalendarData, ExceptionData, ScheduleData};
use crate::dynamic::DynamicExceptionProvider;
use crate::enums::{DaySource, Recurrence};
use crate::values::{DateWindow, LocalDate, TimeRange};

/// One-off exceptions spanning at most this many days are indexed per day.
const EXPAND_MAX_SPAN: i64 = 31;

/// The hours one date resolved to, and where they came from.
#[derive(Debug, Clone, PartialEq)]
pub struct DayPlan {
    /// The ranges (closed when empty).
    pub ranges: Vec<TimeRange>,
    /// Where they came from.
    pub source: DaySource,
    /// The schedule's or exception's label.
    pub label: Option<String>,
    /// The schedule's or exception's metadata.
    pub meta: Option<Value>,
}

impl DayPlan {
    fn of_exception(exception: &ExceptionData, source: DaySource) -> Self {
        Self {
            ranges: exception.ranges.clone(),
            source,
            label: exception.label.clone(),
            meta: exception.meta.clone(),
        }
    }
}

#[derive(Debug, Default)]
struct OneOffIndex {
    short: HashMap<i64, usize>,
    /// `(exception, from, until, span)` sorted by `from`.
    long: Vec<(usize, i64, i64, i64)>,
}

/// A definition compiled for lookups: schedules in precedence order, exceptions split into
/// one-off and yearly, each with a per-day index.
#[derive(Debug)]
pub struct Definition {
    /// The definition as given.
    pub data: CalendarData,
    /// The schedules by precedence: priority (high first), windowed before base, id, position.
    pub schedules: Vec<ScheduleData>,
    one_off: Vec<ExceptionData>,
    yearly_exceptions: Vec<ExceptionData>,
    one_off_index: OnceLock<OneOffIndex>,
    /// `leap? → month·100+day → exception`.
    yearly_index: Mutex<HashMap<bool, Arc<HashMap<i64, usize>>>>,
}

impl Definition {
    /// Compiles `data`.
    #[must_use]
    pub fn compile(data: CalendarData) -> Self {
        let mut indexed: Vec<(usize, &ScheduleData)> = data.schedules.iter().enumerate().collect();
        indexed.sort_by(|(a_position, a), (b_position, b)| {
            b.priority
                .cmp(&a.priority)
                .then_with(|| a.is_base().cmp(&b.is_base()))
                .then_with(|| a.id.unwrap_or(i64::MAX).cmp(&b.id.unwrap_or(i64::MAX)))
                .then_with(|| a_position.cmp(b_position))
        });
        let schedules = indexed.into_iter().map(|(_, schedule)| schedule.clone()).collect();
        let (yearly_exceptions, one_off) = data
            .exceptions
            .iter()
            .cloned()
            .partition(|exception| exception.recurrence() == Recurrence::Yearly);
        Self {
            schedules,
            one_off,
            yearly_exceptions,
            one_off_index: OnceLock::new(),
            yearly_index: Mutex::new(HashMap::new()),
            data,
        }
    }

    /// It has exceptions.
    #[must_use]
    pub fn has_exceptions(&self) -> bool {
        !self.one_off.is_empty() || !self.yearly_exceptions.is_empty()
    }

    /// The schedule that applies on `date`.
    #[must_use]
    pub fn schedule_for(&self, date: LocalDate) -> Option<&ScheduleData> {
        self.schedules
            .iter()
            .find(|schedule| schedule.is_base() || schedule.window.is_some_and(|window| window.contains(date)))
    }

    /// The one-off exception covering `date` (the narrowest, the first on ties).
    #[must_use]
    pub fn one_off_exception_for(&self, date: LocalDate) -> Option<&ExceptionData> {
        if self.one_off.is_empty() {
            return None;
        }
        let index = self.one_off_index.get_or_init(|| self.build_one_off_index());
        let day = date.to_epoch_day();
        if let Some(position) = index.short.get(&day) {
            return self.one_off.get(*position);
        }
        let mut best = None;
        let mut best_span = i64::MAX;
        for (position, from, until, span) in &index.long {
            if *from > day {
                break;
            }
            if day <= *until && *span < best_span {
                best = Some(*position);
                best_span = *span;
            }
        }
        best.and_then(|position| self.one_off.get(position))
    }

    /// The yearly exception covering `date`.
    #[must_use]
    pub fn yearly_exception_for(&self, date: LocalDate) -> Option<&ExceptionData> {
        if self.yearly_exceptions.is_empty() {
            return None;
        }
        let leap = date.is_leap_year();
        let index = {
            let mut cache = self.yearly_index.lock().unwrap_or_else(PoisonError::into_inner);
            Arc::clone(
                cache
                    .entry(leap)
                    .or_insert_with(|| Arc::new(self.build_yearly_index(if leap { 2000 } else { 2001 }))),
            )
        };
        index
            .get(&(date.month() * 100 + date.day()))
            .and_then(|position| self.yearly_exceptions.get(*position))
    }

    fn build_one_off_index(&self) -> OneOffIndex {
        let mut index = OneOffIndex::default();
        let mut spans: HashMap<i64, i64> = HashMap::new();
        for (position, exception) in self.one_off.iter().enumerate() {
            let DateWindow::Absolute(window) = &exception.window else {
                continue;
            };
            let (Some(from), Some(until)) = (window.from, window.until) else {
                continue;
            };
            let (from, until) = (from.to_epoch_day(), until.to_epoch_day());
            let span = until - from + 1;
            if span > EXPAND_MAX_SPAN {
                index.long.push((position, from, until, span));
                continue;
            }
            for day in from..=until {
                if spans.get(&day).is_none_or(|existing| span < *existing) {
                    index.short.insert(day, position);
                    spans.insert(day, span);
                }
            }
        }
        index.long.sort_by_key(|entry| entry.1);
        index
    }

    fn build_yearly_index(&self, year: i64) -> HashMap<i64, usize> {
        let mut index = HashMap::new();
        let mut spans: HashMap<i64, i64> = HashMap::new();
        for (position, exception) in self.yearly_exceptions.iter().enumerate() {
            let DateWindow::Yearly(window) = &exception.window else {
                continue;
            };
            let span = window.span_days();
            let start = window.from.to_date_in(year, false).to_epoch_day();
            let end = window.until.to_date_in(year, true).to_epoch_day();
            let segments = if window.wraps() {
                vec![
                    (start, LocalDate::unchecked(year, 12, 31).to_epoch_day()),
                    (LocalDate::unchecked(year, 1, 1).to_epoch_day(), end),
                ]
            } else {
                vec![(start, end)]
            };
            for (from, until) in segments {
                for day in from..=until {
                    let date = LocalDate::from_epoch_day(day);
                    let key = date.month() * 100 + date.day();
                    if spans.get(&key).is_none_or(|existing| span < *existing) {
                        index.insert(key, position);
                        spans.insert(key, span);
                    }
                }
            }
        }
        index
    }
}

/// Resolves a date's hours: one-off exception → dynamic providers → yearly exception → the
/// schedule in effect → closed.
#[derive(Clone)]
pub struct DayResolver {
    /// The compiled definition.
    pub definition: Arc<Definition>,
    /// The dynamic exception providers, in order.
    pub providers: Vec<Arc<dyn DynamicExceptionProvider>>,
}

impl std::fmt::Debug for DayResolver {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("DayResolver")
            .field("definition", &self.definition)
            .field("providers", &self.providers.len())
            .finish()
    }
}

impl DayResolver {
    /// The hours of `date`.
    #[must_use]
    pub fn plan(&self, date: LocalDate) -> DayPlan {
        if let Some(exception) = self.definition.one_off_exception_for(date) {
            return DayPlan::of_exception(exception, DaySource::Exception);
        }
        for provider in &self.providers {
            if let Some(dynamic) = provider.exception_for(date) {
                return DayPlan::of_exception(&dynamic, DaySource::Dynamic);
            }
        }
        if let Some(exception) = self.definition.yearly_exception_for(date) {
            return DayPlan::of_exception(exception, DaySource::Exception);
        }
        self.regular(date)
    }

    /// The schedule's hours on `date`, ignoring exceptions.
    #[must_use]
    pub fn regular(&self, date: LocalDate) -> DayPlan {
        match self.definition.schedule_for(date) {
            None => DayPlan {
                ranges: Vec::new(),
                source: DaySource::None,
                label: None,
                meta: None,
            },
            Some(schedule) => DayPlan {
                ranges: schedule.week.day(date.weekday()).to_vec(),
                source: DaySource::Schedule,
                label: schedule.label.clone(),
                meta: schedule.meta.clone(),
            },
        }
    }
}
