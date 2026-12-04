//! Instants: Unix seconds inside the engine, jiff values at the edges.

use laravel::time::tz::TimeZone;
use laravel::time::{Timestamp, ZonedDateTime};

/// Now, honouring test time travel, as Unix seconds. Outside the application (a plain unit
/// test, a task spawned without its context) it is the system clock: `laravel::now()` panics
/// there.
#[must_use]
pub(crate) fn now() -> i64 {
    if laravel::context::Context::current().is_some() {
        return laravel::now().timestamp().as_second();
    }
    Timestamp::now().as_second()
}

/// The jiff timestamp of `seconds`, clamped to jiff's range (years −9999…9999).
#[must_use]
pub(crate) fn timestamp(seconds: i64) -> Timestamp {
    let clamped = seconds.clamp(Timestamp::MIN.as_second(), Timestamp::MAX.as_second());
    Timestamp::from_second(clamped).unwrap_or(Timestamp::UNIX_EPOCH)
}

/// `seconds` in `zone`.
#[must_use]
pub(crate) fn zoned(seconds: i64, zone: &TimeZone) -> ZonedDateTime {
    timestamp(seconds).to_zoned_datetime(zone.clone())
}

/// PHP's `toIso8601String()`: `2026-09-26T12:00:00+02:00`.
#[must_use]
pub fn iso(instant: &ZonedDateTime) -> String {
    instant.strftime("%Y-%m-%dT%H:%M:%S%:z").to_string()
}
