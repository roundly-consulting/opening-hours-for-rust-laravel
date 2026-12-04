//! The definition shapes: a calendar, its schedules, weeks and exceptions.

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use crate::enums::{Recurrence, Weekday};
use crate::error::OpeningHoursError;
use crate::validation::{CalendarParser, ParseOptions, WeekArrayParser};
use crate::values::{AbsoluteWindow, DateWindow, LocalDate, MonthDay, TimeRange, YearlyWindow};

fn opt_string(value: Option<&String>) -> Value {
    value.map_or(Value::Null, |text| Value::String(text.clone()))
}

/// A weekly template: ranges per ISO weekday. A missing weekday is closed.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct WeekData {
    ranges: BTreeMap<i64, Vec<TimeRange>>,
}

impl WeekData {
    /// A week from ranges keyed by ISO weekday (1–7); other keys and empty days are dropped.
    #[must_use]
    pub fn new(ranges: impl IntoIterator<Item = (i64, Vec<TimeRange>)>) -> Self {
        let mut normalised = BTreeMap::new();
        for (iso, day) in ranges {
            if (1..=7).contains(&iso) && !day.is_empty() {
                normalised.insert(iso, day);
            }
        }
        Self { ranges: normalised }
    }

    /// A week from ranges keyed by weekday.
    #[must_use]
    pub fn of(days: impl IntoIterator<Item = (Weekday, Vec<TimeRange>)>) -> Self {
        Self::new(days.into_iter().map(|(day, ranges)| (day.iso(), ranges)))
    }

    /// The ranges of `day`.
    #[must_use]
    pub fn day(&self, day: Weekday) -> &[TimeRange] {
        self.ranges.get(&day.iso()).map_or(&[], Vec::as_slice)
    }

    /// The open days, keyed by ISO weekday, in week order.
    #[must_use]
    pub const fn ranges(&self) -> &BTreeMap<i64, Vec<TimeRange>> {
        &self.ranges
    }

    /// No open day.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ranges.is_empty()
    }

    /// Every weekday key, closed days as `[]`.
    #[must_use]
    pub fn to_json(&self, with_meta: bool) -> Value {
        let mut map = Map::new();
        for weekday in Weekday::ordered(None) {
            map.insert(
                weekday.as_str().to_owned(),
                Value::Array(self.day(weekday).iter().map(|range| range.to_json(with_meta)).collect()),
            );
        }
        Value::Object(map)
    }
}

/// A weekly schedule. Without a window it is the calendar's base schedule; with one it is
/// seasonal and competes by `priority`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ScheduleData {
    /// The week.
    pub week: WeekData,
    /// When it applies (always when `None`).
    pub window: Option<DateWindow>,
    /// Its precedence among overlapping windows (−1000…1000).
    pub priority: i64,
    /// Its label.
    pub label: Option<String>,
    /// Its metadata.
    pub meta: Option<Value>,
    /// Its stored row id.
    pub id: Option<i64>,
}

impl ScheduleData {
    /// A base schedule with `week`.
    #[must_use]
    pub fn new(week: WeekData) -> Self {
        Self {
            week,
            ..Self::default()
        }
    }

    /// No window, or an unbounded dated one.
    #[must_use]
    pub const fn is_base(&self) -> bool {
        match &self.window {
            None => true,
            Some(DateWindow::Absolute(window)) => window.is_unbounded(),
            Some(DateWindow::Yearly(_)) => false,
        }
    }

    /// `{id, label, priority, window, week, meta?}`.
    #[must_use]
    pub fn to_json(&self, with_meta: bool) -> Value {
        let mut map = Map::new();
        map.insert("id".to_owned(), self.id.map_or(Value::Null, Value::from));
        map.insert("label".to_owned(), opt_string(self.label.as_ref()));
        map.insert("priority".to_owned(), Value::from(self.priority));
        map.insert(
            "window".to_owned(),
            if self.is_base() {
                Value::Null
            } else {
                self.window.map_or(Value::Null, |window| window.to_json())
            },
        );
        map.insert("week".to_owned(), self.week.to_json(with_meta));
        if with_meta {
            map.insert("meta".to_owned(), self.meta.clone().unwrap_or(Value::Null));
        }
        Value::Object(map)
    }
}

/// An exception rule: on every date of its window the given ranges replace the schedule (no
/// ranges = closed).
#[derive(Debug, Clone, PartialEq)]
pub struct ExceptionData {
    /// The dates it applies to.
    pub window: DateWindow,
    /// The hours (closed when empty).
    pub ranges: Vec<TimeRange>,
    /// Its label.
    pub label: Option<String>,
    /// Its metadata.
    pub meta: Option<Value>,
    /// Its stored row id.
    pub id: Option<i64>,
}

impl ExceptionData {
    /// An exception on `window` with `ranges`.
    #[must_use]
    pub const fn new(window: DateWindow, ranges: Vec<TimeRange>) -> Self {
        Self {
            window,
            ranges,
            label: None,
            meta: None,
            id: None,
        }
    }

    /// Custom hours on a date or date span (`Y-m-d`), or every year (`m-d`, or `yearly`). No
    /// ranges means closed.
    ///
    /// # Errors
    ///
    /// When a date, month/day or range doesn't parse, or the span is inverted.
    pub fn make(
        from: &str,
        until: Option<&str>,
        ranges: &[&str],
        label: Option<&str>,
        yearly: bool,
    ) -> Result<Self, OpeningHoursError> {
        let until = until.unwrap_or(from);
        let window = if yearly || MonthDay::is_valid(from) {
            DateWindow::Yearly(YearlyWindow::new(MonthDay::parse(from)?, MonthDay::parse(until)?))
        } else {
            DateWindow::Absolute(AbsoluteWindow::new(
                Some(LocalDate::parse(from)?),
                Some(LocalDate::parse(until)?),
            )?)
        };
        Ok(Self {
            window,
            ranges: ranges
                .iter()
                .map(|range| TimeRange::parse(range))
                .collect::<Result<_, _>>()?,
            label: label.map(str::to_owned),
            meta: None,
            id: None,
        })
    }

    /// The same exception with a label.
    #[must_use]
    pub fn labelled(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// The same exception with metadata.
    #[must_use]
    pub fn with_meta(mut self, meta: Value) -> Self {
        self.meta = Some(meta);
        self
    }

    /// Closed on its dates.
    #[must_use]
    pub const fn is_closed(&self) -> bool {
        self.ranges.is_empty()
    }

    /// One-off or yearly.
    #[must_use]
    pub const fn recurrence(&self) -> Recurrence {
        self.window.recurrence()
    }

    /// `{id, from, until, recurrence, ranges, label, meta?}`.
    #[must_use]
    pub fn to_json(&self, with_meta: bool) -> Value {
        let (from, until) = self.window.bounds();
        let mut map = Map::new();
        map.insert("id".to_owned(), self.id.map_or(Value::Null, Value::from));
        map.insert("from".to_owned(), from.map_or(Value::Null, Value::String));
        map.insert("until".to_owned(), until.map_or(Value::Null, Value::String));
        map.insert(
            "recurrence".to_owned(),
            Value::String(self.recurrence().as_str().to_owned()),
        );
        map.insert(
            "ranges".to_owned(),
            Value::Array(self.ranges.iter().map(|range| range.to_json(with_meta)).collect()),
        );
        map.insert("label".to_owned(), opt_string(self.label.as_ref()));
        if with_meta {
            map.insert("meta".to_owned(), self.meta.clone().unwrap_or(Value::Null));
        }
        Value::Object(map)
    }
}

/// A complete opening-hours definition: timezone, schedules, exceptions. The one shape every
/// write path, the cache and the engine agree on.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CalendarData {
    /// Its IANA timezone (the owner's or the configured one when `None`).
    pub timezone: Option<String>,
    /// Its label.
    pub label: Option<String>,
    /// The schedules.
    pub schedules: Vec<ScheduleData>,
    /// The exceptions.
    pub exceptions: Vec<ExceptionData>,
    /// Its metadata.
    pub meta: Option<Value>,
    /// The stored revision it was read at.
    pub revision: Option<i64>,
}

impl CalendarData {
    /// Parses the canonical (untrusted) JSON shape.
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::InvalidOpeningHours`] with every violation.
    pub fn from_json(input: &Value, options: &ParseOptions) -> Result<Self, OpeningHoursError> {
        CalendarParser::parse(input, options).data_or_fail()
    }

    /// Parses the weekday-keyed week-array format.
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::InvalidOpeningHours`] with every violation.
    pub fn from_week_array(input: &Value, options: &ParseOptions) -> Result<Self, OpeningHoursError> {
        WeekArrayParser::parse(input, options).data_or_fail()
    }

    /// Rehydrates a payload this package produced itself (the cache): structural checks only.
    ///
    /// # Errors
    ///
    /// When the payload is malformed (the cache treats it as a miss).
    pub fn from_trusted_json(cached: &Value) -> Result<Self, OpeningHoursError> {
        CalendarParser::parse_trusted(cached).data_or_fail()
    }

    /// The schedule without a window.
    #[must_use]
    pub fn base_schedule(&self) -> Option<&ScheduleData> {
        self.schedules.iter().find(|schedule| schedule.is_base())
    }

    /// The same definition at `revision`.
    #[must_use]
    pub fn with_revision(mut self, revision: Option<i64>) -> Self {
        self.revision = revision;
        self
    }

    /// The same definition in `timezone`.
    #[must_use]
    pub fn with_timezone(mut self, timezone: Option<String>) -> Self {
        self.timezone = timezone;
        self
    }

    /// The canonical long form; round-trips through [`from_json`](Self::from_json).
    #[must_use]
    pub fn to_json(&self, with_meta: bool) -> Value {
        let mut map = Map::new();
        map.insert("timezone".to_owned(), opt_string(self.timezone.as_ref()));
        map.insert("label".to_owned(), opt_string(self.label.as_ref()));
        map.insert(
            "schedules".to_owned(),
            Value::Array(
                self.schedules
                    .iter()
                    .map(|schedule| schedule.to_json(with_meta))
                    .collect(),
            ),
        );
        map.insert(
            "exceptions".to_owned(),
            Value::Array(
                self.exceptions
                    .iter()
                    .map(|exception| exception.to_json(with_meta))
                    .collect(),
            ),
        );
        if with_meta {
            map.insert("meta".to_owned(), self.meta.clone().unwrap_or(Value::Null));
        }
        Value::Object(map)
    }
}

/// What a prune run removed (or would remove, on a dry run).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PruneResult {
    /// One-off exceptions soft-deleted.
    pub exceptions_pruned: i64,
    /// Soft-deleted rows purged.
    pub rows_purged: i64,
}
