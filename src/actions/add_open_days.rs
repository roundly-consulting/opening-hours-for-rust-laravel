//! Adds open days to an instant.

use laravel::time::{Timestamp, ZonedDateTime};

use crate::error::OpeningHoursError;
use crate::opening_hours::OpeningHours;
use crate::values::LocalDate;

/// The same local time of day, `days` open days later. A time of day the target date doesn't
/// have (a DST gap) moves forward by the gap, an ambiguous one takes its first occurrence.
#[derive(Debug, Clone, Copy, Default)]
pub struct AddOpenDays;

impl AddOpenDays {
    /// `from` plus `days` open days (`from` itself, in the output timezone, when `days ≤ 0`).
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::OpenTimeNotFound`] when fewer open days fall within `search_days`.
    pub fn execute(self, hours: &OpeningHours, from: Timestamp, days: i64) -> Result<ZonedDateTime, OpeningHoursError> {
        let start = from.as_second();
        if days <= 0 {
            return Ok(hours.instant(start));
        }
        let clock = &hours.timeline().clock;
        let day = clock.local_epoch_day(start);
        let second = clock.local_second_of_day(start);
        let max = hours.settings().search_days;
        let mut found = 0;
        for i in 1..=max {
            let target = day.saturating_add(i);
            if hours.is_open_on_date(LocalDate::from_epoch_day(target)) {
                found += 1;
                if found == days {
                    return Ok(hours.instant(clock.wall_time(target, second)));
                }
            }
        }
        Err(OpeningHoursError::OpenTimeNotFound { search_days: max })
    }
}
