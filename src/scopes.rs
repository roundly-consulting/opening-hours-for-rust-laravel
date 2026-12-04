//! Owners open at an instant or throughout a span, answered in SQL from the materialized
//! intervals (the PHP trait's `whereOpenAt` / `whereOpenThroughout` scopes). They need
//! `OPENING_HOURS_MATERIALIZE=true` and a daily `opening-hours:materialize`.
//!
//! ```ignore
//! let open = Shop::query().filter(open_at_condition::<Shop>(now, None)?).get().await?;
//! ```

use laravel::db::{self, Condition, col};
use laravel::model::Model;
use laravel::time::Timestamp;
use laravel::time::civil::DateTime;
use laravel::time::tz::TimeZone;

use crate::config::OpeningHoursConfig;
use crate::error::OpeningHoursError;
use crate::manager::key_of;
use crate::models::Interval;
use crate::owner::HasOpeningHours;
use crate::support::time::{self, iso};

/// Owners of type `M` whose calendar (`None` = the default one) is open at `at`.
///
/// # Errors
///
/// [`OpeningHoursError::OutsideMaterializedHorizon`] for an instant the intervals don't cover,
/// where the condition would silently answer "closed".
pub fn open_at_condition<M: HasOpeningHours>(
    at: Timestamp,
    calendar: Option<&str>,
) -> Result<Condition, OpeningHoursError> {
    let instant = utc(at)?;
    Ok(exists::<M>(
        calendar,
        Interval::opens_at.le(instant) & Interval::closes_at.gt(instant),
    ))
}

/// Owners of type `M` open for the whole of `start … end`.
///
/// # Errors
///
/// [`OpeningHoursError::OutsideMaterializedHorizon`] for a bound the intervals don't cover.
pub fn open_throughout_condition<M: HasOpeningHours>(
    start: Timestamp,
    end: Timestamp,
    calendar: Option<&str>,
) -> Result<Condition, OpeningHoursError> {
    let from = utc(start)?;
    let until = utc(end)?;
    Ok(exists::<M>(
        calendar,
        Interval::opens_at.le(from) & Interval::closes_at.ge(until),
    ))
}

/// An owner-correlated `exists` over the intervals.
fn exists<M: HasOpeningHours>(calendar: Option<&str>, constraint: Condition) -> Condition {
    let table = Interval::META.table;
    db::exists(
        Interval::query()
            .filter(Interval::owner_type.eq(M::META.morph))
            .filter(col(format!("{table}.owner_id")).eq(col(format!("{}.{}", M::META.table, M::META.key.name()))))
            .filter(Interval::calendar_key.eq(key_of(calendar)))
            .filter(constraint),
    )
}

/// The instant as a UTC wall time, inside the horizon `now − days_behind … now + days_ahead −
/// 1 day`: a run stores whole local days up to its own `today + days_ahead`, so with daily runs
/// at least that much is materialized until the next one.
fn utc(instant: Timestamp) -> Result<DateTime, OpeningHoursError> {
    let config = OpeningHoursConfig::current();
    let now = time::now();
    let from = now.saturating_sub(config.materialize_days_behind.get().saturating_mul(86_400));
    let until = now.saturating_add((config.materialize_days_ahead.get() - 1).saturating_mul(86_400));
    let seconds = instant.as_second();
    if seconds < from || seconds > until {
        let atom = |seconds: i64| iso(&time::zoned(seconds, &TimeZone::UTC));
        return Err(OpeningHoursError::OutsideMaterializedHorizon {
            instant: atom(seconds),
            from: atom(from),
            until: atom(until),
        });
    }
    Ok(time::zoned(seconds, &TimeZone::UTC).datetime())
}
