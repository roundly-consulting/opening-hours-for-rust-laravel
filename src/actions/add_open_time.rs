//! Adds open time to an instant.

use laravel::time::{SignedDuration, Timestamp, ZonedDateTime};

use crate::error::OpeningHoursError;
use crate::opening_hours::OpeningHours;

/// The instant a given amount of open time after a start: closed stretches don't count.
#[derive(Debug, Clone, Copy, Default)]
pub struct AddOpenTime;

impl AddOpenTime {
    /// `from` plus `duration` of open time, in whole seconds (`from` itself, in the output
    /// timezone, when it is not positive).
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::OpenTimeNotFound`] when less open time falls within `search_days`.
    pub fn execute(
        self,
        hours: &OpeningHours,
        from: Timestamp,
        duration: SignedDuration,
    ) -> Result<ZonedDateTime, OpeningHoursError> {
        let start = from.as_second();
        // PHP floors the interval's total seconds.
        let mut remaining = duration
            .as_secs()
            .saturating_sub(i64::from(duration.subsec_nanos() < 0));
        if remaining <= 0 {
            return Ok(hours.instant(start));
        }
        let timeline = hours.timeline();
        let max = hours.settings().search_days;
        let edge = timeline.forward_edge(start, max);
        let mut result = None;
        timeline.forward(start, max, |run| {
            if run.start >= edge {
                return true;
            }
            let cursor = run.start.max(start);
            let available = run.end.min(edge) - cursor;
            if remaining <= available {
                result = Some(cursor + remaining);
                return true;
            }
            remaining -= available;
            false
        });
        result
            .map(|instant| hours.instant(instant))
            .ok_or(OpeningHoursError::OpenTimeNotFound { search_days: max })
    }
}
