//! Date windows: one-off spans of real dates, and spans repeating every year.

use serde_json::{Map, Value};

use crate::enums::Recurrence;
use crate::error::OpeningHoursError;
use crate::values::{LocalDate, MonthDay};

/// A one-off window of real dates, both bounds inclusive; either may be open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AbsoluteWindow {
    /// The first date (open when `None`).
    pub from: Option<LocalDate>,
    /// The last date (open when `None`).
    pub until: Option<LocalDate>,
}

impl AbsoluteWindow {
    /// The window `from` … `until`.
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::InvertedWindow`] when `until` is before `from`.
    pub fn new(from: Option<LocalDate>, until: Option<LocalDate>) -> Result<Self, OpeningHoursError> {
        if let (Some(from), Some(until)) = (from, until)
            && until < from
        {
            return Err(OpeningHoursError::InvertedWindow {
                from: from.to_date_string(),
                until: until.to_date_string(),
            });
        }
        Ok(Self { from, until })
    }

    /// One date.
    #[must_use]
    pub const fn single(date: LocalDate) -> Self {
        Self {
            from: Some(date),
            until: Some(date),
        }
    }

    /// Whether `date` falls inside.
    #[must_use]
    pub fn contains(&self, date: LocalDate) -> bool {
        self.from.is_none_or(|from| date >= from) && self.until.is_none_or(|until| date <= until)
    }

    /// Days covered, or `None` when a bound is open.
    #[must_use]
    pub fn span_days(&self) -> Option<i64> {
        Some(self.from?.diff_in_days(self.until?) + 1)
    }

    /// Neither bound is set.
    #[must_use]
    pub const fn is_unbounded(&self) -> bool {
        self.from.is_none() && self.until.is_none()
    }

    fn overlaps_absolute(&self, other: &Self) -> bool {
        let starts_before_other_ends = match (self.from, other.until) {
            (Some(from), Some(until)) => from <= until,
            _ => true,
        };
        let other_starts_before_this_ends = match (other.from, self.until) {
            (Some(from), Some(until)) => from <= until,
            _ => true,
        };
        starts_before_other_ends && other_starts_before_this_ends
    }
}

/// A window repeating every year, `from` … `until` inclusive. `until < from` wraps the year end
/// (`12-24` … `01-02`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct YearlyWindow {
    /// The first day.
    pub from: MonthDay,
    /// The last day.
    pub until: MonthDay,
}

impl YearlyWindow {
    /// The window `from` … `until`.
    #[must_use]
    pub const fn new(from: MonthDay, until: MonthDay) -> Self {
        Self { from, until }
    }

    /// One day every year.
    #[must_use]
    pub const fn single(day: MonthDay) -> Self {
        Self { from: day, until: day }
    }

    /// Whether it wraps the year end.
    #[must_use]
    pub fn wraps(&self) -> bool {
        self.until < self.from
    }

    /// Whether `date` falls inside.
    #[must_use]
    pub fn contains(&self, date: LocalDate) -> bool {
        let start = self.from.to_date_in(date.year(), false);
        let end = self.until.to_date_in(date.year(), true);
        if self.wraps() {
            return date >= start || date <= end;
        }
        date >= start && date <= end
    }

    /// Days covered in a leap year (1..366).
    #[must_use]
    pub const fn span_days(&self) -> i64 {
        let from = self.from.day_of_leap_year();
        let until = self.until.day_of_leap_year();
        if until < from {
            366 - from + 1 + until
        } else {
            until - from + 1
        }
    }

    fn segments(&self) -> Vec<(i64, i64)> {
        let from = self.from.day_of_leap_year();
        let until = self.until.day_of_leap_year();
        if self.wraps() {
            vec![(from, 366), (1, until)]
        } else {
            vec![(from, until)]
        }
    }

    fn only_in_leap_years(&self) -> bool {
        self.from == self.until && self.from.month() == 2 && self.from.day() == 29
    }

    fn overlaps_absolute(&self, other: &AbsoluteWindow) -> bool {
        let (Some(from), Some(until)) = (other.from, other.until) else {
            // Open-ended: some occurrence always falls inside.
            return true;
        };
        let span = from.diff_in_days(until) + 1;
        // A lone Feb 29 occurs only in leap years, which a span of several years can miss.
        if self.only_in_leap_years() {
            return (from.year()..=until.year())
                .filter(|year| LocalDate::leap(*year))
                .filter_map(|year| LocalDate::new(year, 2, 29).ok())
                .any(|leap_day| other.contains(leap_day));
        }
        // Longer than a year: some occurrence always falls inside.
        if span > 366 {
            return true;
        }
        (0..span).any(|offset| self.contains(from.add_days(offset)))
    }
}

/// A span of local dates: one-off or repeating every year.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DateWindow {
    /// Real dates.
    Absolute(AbsoluteWindow),
    /// Every year.
    Yearly(YearlyWindow),
}

impl DateWindow {
    /// Whether `date` falls inside.
    #[must_use]
    pub fn contains(&self, date: LocalDate) -> bool {
        match self {
            Self::Absolute(window) => window.contains(date),
            Self::Yearly(window) => window.contains(date),
        }
    }

    /// Days covered, or `None` when a bound is open.
    #[must_use]
    pub fn span_days(&self) -> Option<i64> {
        match self {
            Self::Absolute(window) => window.span_days(),
            Self::Yearly(window) => Some(window.span_days()),
        }
    }

    /// Whether the two windows share a date.
    #[must_use]
    pub fn overlaps(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Absolute(a), Self::Absolute(b)) => a.overlaps_absolute(b),
            (Self::Yearly(a), Self::Absolute(b)) | (Self::Absolute(b), Self::Yearly(a)) => a.overlaps_absolute(b),
            (Self::Yearly(a), Self::Yearly(b)) => a.segments().iter().any(|(start, end)| {
                b.segments()
                    .iter()
                    .any(|(other_start, other_end)| start <= other_end && other_start <= end)
            }),
        }
    }

    /// One-off or yearly.
    #[must_use]
    pub const fn recurrence(&self) -> Recurrence {
        match self {
            Self::Absolute(_) => Recurrence::None,
            Self::Yearly(_) => Recurrence::Yearly,
        }
    }

    /// The bounds as written: `(from, until)` (`Y-m-d` or `m-d`).
    #[must_use]
    pub fn bounds(&self) -> (Option<String>, Option<String>) {
        match self {
            Self::Absolute(window) => (
                window.from.map(LocalDate::to_date_string),
                window.until.map(LocalDate::to_date_string),
            ),
            Self::Yearly(window) => (
                Some(window.from.to_month_day_string()),
                Some(window.until.to_month_day_string()),
            ),
        }
    }

    /// `{from, until, recurrence}`.
    #[must_use]
    pub fn to_json(&self) -> Value {
        let (from, until) = self.bounds();
        let mut map = Map::new();
        map.insert("from".to_owned(), from.map_or(Value::Null, Value::String));
        map.insert("until".to_owned(), until.map_or(Value::Null, Value::String));
        map.insert(
            "recurrence".to_owned(),
            Value::String(self.recurrence().as_str().to_owned()),
        );
        Value::Object(map)
    }
}

impl From<AbsoluteWindow> for DateWindow {
    fn from(window: AbsoluteWindow) -> Self {
        Self::Absolute(window)
    }
}

impl From<YearlyWindow> for DateWindow {
    fn from(window: YearlyWindow) -> Self {
        Self::Yearly(window)
    }
}
