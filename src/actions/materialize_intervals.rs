//! Rebuilds a calendar's materialized intervals.

use laravel::model::row;
use laravel::time::civil::DateTime;
use laravel::time::tz::TimeZone;

use crate::error::OpeningHoursError;
use crate::models::{Calendar, Interval};
use crate::opening_hours::OpeningHours;
use crate::support::{time, writer};
use crate::values::LocalDate;

/// Rows per insert.
const CHUNK: usize = 500;

/// Replaces ALL of a calendar's materialized intervals with the coalesced periods of
/// `from … to` (calendar-local days, UTC rows). A full replace keeps the table bounded:
/// trimming only the future would leave every past day behind forever. Trashed calendars hold
/// no intervals.
#[derive(Debug, Clone, Copy, Default)]
pub struct MaterializeIntervals;

impl MaterializeIntervals {
    /// The number of intervals stored.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn execute(
        self,
        calendar: &Calendar,
        hours: &OpeningHours,
        from: LocalDate,
        to: LocalDate,
    ) -> Result<u64, OpeningHoursError> {
        if calendar.trashed() {
            Interval::query()
                .filter(Interval::calendar_id.eq(calendar.id))
                .delete()
                .await?;
            return Ok(0);
        }
        let rows = periods(hours, from, to)?;
        let count = u64::try_from(rows.len()).unwrap_or(u64::MAX);
        let calendar = calendar.clone();
        let created = laravel::time::Timestamp::from_second(time::now()).ok();
        writer::transaction(async move || {
            Interval::query()
                .filter(Interval::calendar_id.eq(calendar.id))
                .delete()
                .await?;
            for chunk in rows.chunks(CHUNK) {
                let batch: Vec<_> = chunk
                    .iter()
                    .map(|(opens, closes)| {
                        row!(Interval {
                            calendar_id: calendar.id,
                            owner_type: calendar.owner_type.clone(),
                            owner_id: calendar.owner_id,
                            calendar_key: calendar.key.clone(),
                            opens_at: utc(*opens),
                            closes_at: utc(*closes),
                            created_at: created,
                        })
                    })
                    .collect();
                Interval::insert(batch).await?;
            }
            Ok(())
        })
        .await?;
        Ok(count)
    }
}

/// The coalesced open runs of `from … to` as `(opens, closes)` seconds, cut into chunks of at
/// most `max_query_days` and stitched back together.
fn periods(hours: &OpeningHours, from: LocalDate, to: LocalDate) -> Result<Vec<(i64, i64)>, OpeningHoursError> {
    let clock = &hours.timeline().clock;
    let chunk = (hours.settings().max_query_days - 1).max(1);
    let end = clock.boundary(to.add_days(1), 0);
    let mut start = clock.boundary(from, 0);
    let mut rows: Vec<(i64, i64)> = Vec::new();
    while start < end {
        // Break at local midnight where possible; a DST-long day is cut by real time instead,
        // so no chunk spans more than max_query_days.
        let chunk_end = clock
            .boundary_at(clock.local_epoch_day(start).saturating_add(chunk), 0)
            .min(start.saturating_add(chunk.saturating_mul(86_400)))
            .min(end);
        if chunk_end <= start {
            break;
        }
        for period in hours.opening_periods_between(time::timestamp(start), time::timestamp(chunk_end))? {
            let opens = period.start.timestamp().as_second();
            let closes = period.end.timestamp().as_second();
            // A run clipped at a chunk edge continues in the next chunk: stitch it.
            match rows.last_mut() {
                Some(last) if last.1 == opens => last.1 = closes,
                _ => rows.push((opens, closes)),
            }
        }
        start = chunk_end;
    }
    Ok(rows)
}

fn utc(seconds: i64) -> DateTime {
    time::timestamp(seconds).to_zoned_datetime(TimeZone::UTC).datetime()
}
