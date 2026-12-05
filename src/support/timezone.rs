//! IANA timezone names: exact-case validation and resolution.

use std::collections::HashSet;
use std::sync::LazyLock;

use laravel::time::tz::{self, TimeZone};

use crate::error::OpeningHoursError;

static NAMES: LazyLock<HashSet<String>> = LazyLock::new(|| tz::db().available().map(|name| name.to_string()).collect());

/// Whether `name` is an IANA identifier, spelled exactly (the lookup itself ignores case, PHP's
/// list doesn't).
#[must_use]
pub fn is_valid(name: &str) -> bool {
    name == "UTC" || NAMES.contains(name)
}

/// The timezone `name`.
///
/// # Errors
///
/// [`OpeningHoursError::InvalidTimezone`] when it isn't an IANA identifier.
pub fn get(name: &str) -> Result<TimeZone, OpeningHoursError> {
    if !is_valid(name) {
        return Err(OpeningHoursError::InvalidTimezone {
            timezone: name.to_owned(),
        });
    }
    if name == "UTC" {
        return Ok(TimeZone::UTC);
    }
    tz::db().get(name).map_err(|_| OpeningHoursError::InvalidTimezone {
        timezone: name.to_owned(),
    })
}

/// The first non-blank candidate, else `fallback`, else UTC.
///
/// # Errors
///
/// [`OpeningHoursError::InvalidTimezone`] when the chosen name isn't an IANA identifier.
pub fn resolve(candidates: &[Option<&str>], fallback: Option<&str>) -> Result<TimeZone, OpeningHoursError> {
    let chosen = candidates
        .iter()
        .flatten()
        .find(|name| !name.is_empty())
        .copied()
        .or(fallback.filter(|name| !name.trim().is_empty()))
        .unwrap_or("UTC");
    get(chosen)
}

/// The name of `zone`: its IANA name, `±HH:MM` for a fixed offset (PHP's `getName()`), or the
/// POSIX string; `UTC` for a zone with no printable name.
#[must_use]
pub fn name(zone: &TimeZone) -> String {
    key(zone).unwrap_or_else(|| "UTC".to_owned())
}

/// The printable name of `zone`, `None` when it has none (a system zone with no IANA name).
pub(crate) fn key(zone: &TimeZone) -> Option<String> {
    if let Some(name) = zone.iana_name() {
        return Some(name.to_owned());
    }
    laravel::time::fmt::temporal::DateTimePrinter::new()
        .time_zone_to_string(zone)
        .ok()
}
