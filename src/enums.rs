//! The package's closed sets, with the PHP twin's values.

use std::fmt;

use enums_for_rust_laravel::Helpers;
use laravel::prelude::*;
use serde::{Deserialize, Serialize};

use crate::support::lang;

/// A day of the week in ISO order (Monday = 1 … Sunday = 7). Stored in the database as its ISO
/// number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, Helpers)]
#[serde(rename_all = "snake_case")]
pub enum Weekday {
    /// Monday (1).
    Monday,
    /// Tuesday (2).
    Tuesday,
    /// Wednesday (3).
    Wednesday,
    /// Thursday (4).
    Thursday,
    /// Friday (5).
    Friday,
    /// Saturday (6).
    Saturday,
    /// Sunday (7).
    Sunday,
}

const WEEK: [Weekday; 7] = [
    Weekday::Monday,
    Weekday::Tuesday,
    Weekday::Wednesday,
    Weekday::Thursday,
    Weekday::Friday,
    Weekday::Saturday,
    Weekday::Sunday,
];

impl Weekday {
    /// The weekday of an ISO number (1–7), or `None`.
    #[must_use]
    pub fn from_iso(iso: i64) -> Option<Self> {
        usize::try_from(iso - 1).ok().and_then(|index| WEEK.get(index)).copied()
    }

    /// Accepts `monday`, `Monday`, `mon`, `MON` or the ISO number `1`–`7` as digits. `0` is
    /// deliberately not Sunday.
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        if !key.is_empty() && key.bytes().all(|byte| byte.is_ascii_digit()) {
            return key.parse::<i64>().ok().and_then(Self::from_iso);
        }
        let normalised = crate::support::php::trim(key).to_ascii_lowercase();
        WEEK.into_iter()
            .find(|day| day.as_str() == normalised || day.short() == normalised)
    }

    /// The stored value (`monday` …).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Monday => "monday",
            Self::Tuesday => "tuesday",
            Self::Wednesday => "wednesday",
            Self::Thursday => "thursday",
            Self::Friday => "friday",
            Self::Saturday => "saturday",
            Self::Sunday => "sunday",
        }
    }

    /// The ISO number, 1–7.
    #[must_use]
    pub const fn iso(self) -> i64 {
        match self {
            Self::Monday => 1,
            Self::Tuesday => 2,
            Self::Wednesday => 3,
            Self::Thursday => 4,
            Self::Friday => 5,
            Self::Saturday => 6,
            Self::Sunday => 7,
        }
    }

    /// `mon` … `sun`.
    #[must_use]
    pub fn short(self) -> &'static str {
        self.as_str().get(..3).unwrap_or_default()
    }

    /// The day after.
    #[must_use]
    pub fn next(self) -> Self {
        WEEK[usize::try_from(self.iso() % 7).unwrap_or_default()]
    }

    /// The day before.
    #[must_use]
    pub fn previous(self) -> Self {
        WEEK[usize::try_from((self.iso() + 5) % 7).unwrap_or_default()]
    }

    /// Saturday or Sunday.
    #[must_use]
    pub const fn is_weekend(self) -> bool {
        matches!(self, Self::Saturday | Self::Sunday)
    }

    /// The translated name (`opening-hours::weekdays.long.*`, or `.short.*`), in `locale` or the
    /// current one.
    #[must_use]
    pub fn translated(self, locale: Option<&str>, short: bool) -> String {
        let group = if short { "short" } else { "long" };
        lang::line(&format!("weekdays.{group}.{}", self.as_str()), &[], locale)
    }

    /// All seven weekdays, starting from `first` (Monday when `None`).
    #[must_use]
    pub fn ordered(first: Option<Self>) -> [Self; 7] {
        let mut day = first.unwrap_or(Self::Monday);
        let mut days = [day; 7];
        for slot in days.iter_mut().skip(1) {
            day = day.next();
            *slot = day;
        }
        days
    }
}

impl fmt::Display for Weekday {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Where a day's hours came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Helpers)]
#[serde(rename_all = "snake_case")]
pub enum DaySource {
    /// A weekly schedule.
    Schedule,
    /// A stored exception.
    Exception,
    /// A dynamic exception provider.
    Dynamic,
    /// Nothing applies (closed).
    None,
}

impl DaySource {
    /// The value (`schedule`, `exception`, `dynamic`, `none`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Schedule => "schedule",
            Self::Exception => "exception",
            Self::Dynamic => "dynamic",
            Self::None => "none",
        }
    }
}

/// Whether a window repeats every year.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Enum, Helpers)]
#[serde(rename_all = "snake_case")]
pub enum Recurrence {
    /// One-off dates.
    None,
    /// Every year.
    Yearly,
}

impl Recurrence {
    /// The stored value (`none`, `yearly`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Yearly => "yearly",
        }
    }

    /// The recurrence of a stored value.
    #[must_use]
    pub fn from_value(value: &str) -> Option<Self> {
        match value {
            "none" => Some(Self::None),
            "yearly" => Some(Self::Yearly),
            _ => None,
        }
    }
}

/// The stable code of a validation problem.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Helpers)]
#[serde(rename_all = "snake_case")]
#[allow(missing_docs)]
pub enum ViolationCode {
    InvalidStructure,
    InvalidTime,
    EmptyRange,
    StartAt24,
    Overlap,
    InvalidDate,
    InvalidMonthDay,
    WindowInverted,
    RecurrenceMismatch,
    YearlyWindowUnbounded,
    DuplicateBaseSchedule,
    AmbiguousScheduleWindow,
    DuplicateException,
    AmbiguousException,
    InvalidTimezone,
    TimezoneRequired,
    InvalidCalendarKey,
    UnknownWeekday,
    InvalidPriority,
    InvalidCapacity,
    LimitExceeded,
    LabelTooLong,
    MetaTooLarge,
    UnknownId,
    DuplicateId,
    UnsupportedWeekArrayFeature,
}

impl ViolationCode {
    /// The value (`invalid_structure`, …).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidStructure => "invalid_structure",
            Self::InvalidTime => "invalid_time",
            Self::EmptyRange => "empty_range",
            Self::StartAt24 => "start_at_24",
            Self::Overlap => "overlap",
            Self::InvalidDate => "invalid_date",
            Self::InvalidMonthDay => "invalid_month_day",
            Self::WindowInverted => "window_inverted",
            Self::RecurrenceMismatch => "recurrence_mismatch",
            Self::YearlyWindowUnbounded => "yearly_window_unbounded",
            Self::DuplicateBaseSchedule => "duplicate_base_schedule",
            Self::AmbiguousScheduleWindow => "ambiguous_schedule_window",
            Self::DuplicateException => "duplicate_exception",
            Self::AmbiguousException => "ambiguous_exception",
            Self::InvalidTimezone => "invalid_timezone",
            Self::TimezoneRequired => "timezone_required",
            Self::InvalidCalendarKey => "invalid_calendar_key",
            Self::UnknownWeekday => "unknown_weekday",
            Self::InvalidPriority => "invalid_priority",
            Self::InvalidCapacity => "invalid_capacity",
            Self::LimitExceeded => "limit_exceeded",
            Self::LabelTooLong => "label_too_long",
            Self::MetaTooLarge => "meta_too_large",
            Self::UnknownId => "unknown_id",
            Self::DuplicateId => "duplicate_id",
            Self::UnsupportedWeekArrayFeature => "unsupported_week_array_feature",
        }
    }
}

impl fmt::Display for ViolationCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Which week the status resource lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Helpers)]
#[serde(rename_all = "snake_case")]
pub enum WeekMode {
    /// The next seven dates, from today.
    Upcoming,
    /// The calendar week containing today, from `first_day_of_week`.
    CalendarWeek,
}

/// Why `[start, end)` can't be booked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Helpers)]
#[serde(rename_all = "snake_case")]
pub enum UnavailableReason {
    /// The end isn't after the start.
    InvalidRange,
    /// It starts before now.
    InPast,
    /// It starts within the minimum notice.
    TooSoon,
    /// It starts past the booking horizon.
    TooFar,
    /// The calendar isn't open for all of it.
    Closed,
    /// Not enough capacity is free.
    Busy,
}

impl UnavailableReason {
    /// The value (`invalid_range`, …).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidRange => "invalid_range",
            Self::InPast => "in_past",
            Self::TooSoon => "too_soon",
            Self::TooFar => "too_far",
            Self::Closed => "closed",
            Self::Busy => "busy",
        }
    }

    /// The translated, user-facing explanation, in `locale` or the current one.
    #[must_use]
    pub fn message(self, locale: Option<&str>) -> String {
        lang::line(&format!("messages.unavailable.{}", self.as_str()), &[], locale)
    }
}
