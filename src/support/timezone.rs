//! IANA timezone names: exact-case validation and resolution.

use laravel::time::tz::TimeZone;

use crate::error::OpeningHoursError;

/// Whether `name` is in PHP's `DateTimeZone::listIdentifiers(ALL_WITH_BC)`, spelled exactly (the
/// lookup itself ignores case, PHP's list doesn't). The toolkit carries PHP's list, so links such
/// as `US/Eastern` pass whatever the host's tz database holds.
#[must_use]
pub fn is_valid(name: &str) -> bool {
    package_toolkit_for_rust_laravel::timezone::is_valid_with_bc(name)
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
    // The toolkit falls back to the bundled IANA copy for a link the host's tz database lacks.
    package_toolkit_for_rust_laravel::timezone::get_with_bc(name).ok_or_else(|| OpeningHoursError::InvalidTimezone {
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

#[cfg(test)]
mod tests {
    use super::*;

    /// PHP's `listIdentifiers(ALL_WITH_BC)` decides, not the host's tz database: links pass on any
    /// host, and a database file PHP doesn't list is refused.
    #[test]
    fn names_follow_phps_all_with_bc_list() {
        assert!(is_valid("US/Eastern"));
        assert!(is_valid("Europe/Bratislava"));
        assert!(is_valid("UTC"));
        assert!(!is_valid("posixrules"));
        assert!(!is_valid("us/eastern"));
    }
}
