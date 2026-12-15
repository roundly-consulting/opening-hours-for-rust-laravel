//! The package's models, each with its factory. Calendars, schedules and exception rules are
//! soft-deleted like the PHP twin's (`deleted_at`); every package read keeps live rows only.

mod calendar;
mod exception_range;
mod exception_rule;
mod interval;
mod schedule;
mod schedule_range;

pub use calendar::{Calendar, CalendarFactory};
pub use exception_range::{ExceptionRange, ExceptionRangeFactory};
pub use exception_rule::{ExceptionRule, ExceptionRuleFactory};
pub use interval::{Interval, IntervalFactory};
pub use schedule::{Schedule, ScheduleFactory};
pub use schedule_range::{ScheduleRange, ScheduleRangeFactory};

use crate::error::OpeningHoursError;
use crate::values::{Time, TimeRange};

/// The range a stored row describes.
pub(crate) fn time_range(
    start_minute: i64,
    end_minute: i64,
    label: Option<&String>,
    capacity: Option<i64>,
    meta: Option<&serde_json::Value>,
) -> Result<TimeRange, OpeningHoursError> {
    TimeRange::new(
        Time::new(start_minute)?,
        Time::new(end_minute)?,
        label.cloned(),
        capacity,
        meta.map(crate::support::php::normalize),
    )
}

/// The stored date of `date` (jiff's years −9999…9999; a later year is stored as the last day
/// jiff knows).
pub(crate) fn civil(date: crate::values::LocalDate) -> laravel::time::civil::Date {
    date.to_civil().unwrap_or(laravel::time::civil::Date::MAX)
}

/// A range row refuses impossible values on a direct write (the validator is bypassed there),
/// like the PHP twin's `GuardsRangeInvariants`.
pub(crate) fn guard_range(start: i64, end: i64, weekday: Option<i64>) -> Result<(), OpeningHoursError> {
    if !(0..=1439).contains(&start) {
        return Err(OpeningHoursError::TimeOutOfRange { minutes: start });
    }
    if !(1..=1440).contains(&end) {
        return Err(OpeningHoursError::TimeOutOfRange { minutes: end });
    }
    if start == end {
        return Err(OpeningHoursError::EmptyRange {
            value: format!("{start}-{end}"),
        });
    }
    if let Some(weekday) = weekday
        && !(1..=7).contains(&weekday)
    {
        return Err(OpeningHoursError::InvalidWeekday { weekday });
    }
    Ok(())
}
