//! Timezone-free calendar dates and year-agnostic month/days.

use std::cmp::Ordering;
use std::fmt;

use laravel::time::Timestamp;
use laravel::time::civil;
use laravel::time::tz::TimeZone;

use crate::enums::Weekday;
use crate::error::OpeningHoursError;
use crate::support::php;

/// The furthest epoch day any computation reaches (about ±2.7 million years): far past every
/// real date, close enough to zero that day × 86 400 never overflows.
pub(crate) const EPOCH_DAY_LIMIT: i64 = 1_000_000_000;

/// A timezone-free calendar date. Arithmetic is pure integer day counting, so no DST transition
/// can ever shift it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LocalDate {
    year: i64,
    month: i64,
    day: i64,
}

/// PHP's `checkdate()`: a real day in a year 1–32767.
pub(crate) fn checkdate(month: i64, day: i64, year: i64) -> bool {
    (1..=32767).contains(&year) && (1..=12).contains(&month) && day >= 1 && day <= days_in_month(year, month)
}

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        2 if LocalDate::leap(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Splits `YYYY-MM-DD` (ASCII digits; one final newline allowed, as PHP's `$` does).
fn split_date(value: &str) -> Option<(i64, i64, i64)> {
    let bytes = php::without_final_newline(value).as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    Some((digits(&bytes[0..4])?, digits(&bytes[5..7])?, digits(&bytes[8..10])?))
}

/// Splits `MM-DD`.
fn split_month_day(value: &str) -> Option<(i64, i64)> {
    let bytes = php::without_final_newline(value).as_bytes();
    if bytes.len() != 5 || bytes[2] != b'-' {
        return None;
    }
    Some((digits(&bytes[0..2])?, digits(&bytes[3..5])?))
}

fn digits(bytes: &[u8]) -> Option<i64> {
    bytes.iter().try_fold(0_i64, |total, byte| {
        byte.is_ascii_digit().then(|| total * 10 + i64::from(byte - b'0'))
    })
}

/// Whether `value` has the `MM-DD` shape (any digits).
pub(crate) fn is_month_day_shape(value: &str) -> bool {
    split_month_day(value).is_some()
}

impl LocalDate {
    /// The date `year-month-day`.
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::InvalidDate`] when it isn't a real date (years 1–32767).
    pub fn new(year: i64, month: i64, day: i64) -> Result<Self, OpeningHoursError> {
        if !checkdate(month, day, year) {
            return Err(OpeningHoursError::InvalidDate {
                value: format!("{year:04}-{month:02}-{day:02}"),
            });
        }
        Ok(Self { year, month, day })
    }

    /// A date the caller knows is real (no `checkdate` range limit; used for day arithmetic).
    pub(crate) const fn unchecked(year: i64, month: i64, day: i64) -> Self {
        Self { year, month, day }
    }

    /// Parses a strict `Y-m-d`: a real date, years 1900–2200.
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::InvalidDate`] otherwise.
    pub fn parse(value: &str) -> Result<Self, OpeningHoursError> {
        match split_date(value) {
            Some((year, month, day)) if (1900..=2200).contains(&year) && checkdate(month, day, year) => {
                Ok(Self { year, month, day })
            }
            _ => Err(OpeningHoursError::InvalidDate {
                value: value.to_owned(),
            }),
        }
    }

    /// Whether `value` parses.
    #[must_use]
    pub fn is_valid(value: &str) -> bool {
        Self::parse(value).is_ok()
    }

    /// Today in `zone` (the testing clock when one is frozen).
    #[must_use]
    pub fn today(zone: &TimeZone) -> Self {
        Self::from_timestamp(crate::support::time::timestamp(crate::support::time::now()), zone)
    }

    /// The local date of `at` in `zone` (the PHP `fromDateTime`).
    #[must_use]
    pub fn from_timestamp(at: Timestamp, zone: &TimeZone) -> Self {
        Self::from_civil(at.to_zoned_datetime(zone.clone()).date())
    }

    /// The date of a jiff civil date.
    #[must_use]
    pub fn from_civil(date: civil::Date) -> Self {
        Self {
            year: i64::from(date.year()),
            month: i64::from(date.month()),
            day: i64::from(date.day()),
        }
    }

    /// The jiff civil date (`None` outside jiff's years −9999…9999).
    #[must_use]
    pub fn to_civil(self) -> Option<civil::Date> {
        civil::Date::new(
            i16::try_from(self.year).ok()?,
            i8::try_from(self.month).ok()?,
            i8::try_from(self.day).ok()?,
        )
        .ok()
    }

    /// The date `days` after 1970-01-01 (before, when negative). Days are clamped to about
    /// ±2.7 million years.
    #[must_use]
    pub fn from_epoch_day(days: i64) -> Self {
        let z = days.clamp(-EPOCH_DAY_LIMIT, EPOCH_DAY_LIMIT) + 719_468;
        let era = (if z >= 0 { z } else { z - 146_096 }) / 146_097;
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = doy - (153 * mp + 2) / 5 + 1;
        let month = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = yoe + era * 400 + i64::from(month <= 2);
        Self { year, month, day }
    }

    /// Days since 1970-01-01 (negative before).
    #[must_use]
    pub const fn to_epoch_day(self) -> i64 {
        let year = if self.month <= 2 { self.year - 1 } else { self.year };
        let era = (if year >= 0 { year } else { year - 399 }) / 400;
        let yoe = year - era * 400;
        let doy = (153 * (self.month + if self.month > 2 { -3 } else { 9 }) + 2) / 5 + self.day - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 719_468
    }

    /// The year.
    #[must_use]
    pub const fn year(self) -> i64 {
        self.year
    }

    /// The month, 1–12.
    #[must_use]
    pub const fn month(self) -> i64 {
        self.month
    }

    /// The day of the month.
    #[must_use]
    pub const fn day(self) -> i64 {
        self.day
    }

    /// `days` later (earlier when negative).
    #[must_use]
    pub fn add_days(self, days: i64) -> Self {
        if days == 0 {
            return self;
        }
        Self::from_epoch_day(self.to_epoch_day().saturating_add(days))
    }

    /// `days` earlier.
    #[must_use]
    pub fn sub_days(self, days: i64) -> Self {
        self.add_days(days.saturating_neg())
    }

    /// The weekday.
    #[must_use]
    pub fn weekday(self) -> Weekday {
        Weekday::from_iso((self.to_epoch_day() + 3).rem_euclid(7) + 1).unwrap_or(Weekday::Monday)
    }

    /// The year-agnostic month/day.
    #[must_use]
    pub const fn month_day(self) -> MonthDay {
        MonthDay {
            month: self.month,
            day: self.day,
        }
    }

    /// Signed number of days from this date to `other`.
    #[must_use]
    pub const fn diff_in_days(self, other: Self) -> i64 {
        other.to_epoch_day() - self.to_epoch_day()
    }

    /// Whether it is before `other`.
    #[must_use]
    pub fn is_before(self, other: Self) -> bool {
        self < other
    }

    /// Whether it is after `other`.
    #[must_use]
    pub fn is_after(self, other: Self) -> bool {
        self > other
    }

    /// Whether its year is a leap year.
    #[must_use]
    pub const fn is_leap_year(self) -> bool {
        Self::leap(self.year)
    }

    /// Whether `year` is a leap year.
    #[must_use]
    pub const fn leap(year: i64) -> bool {
        (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
    }

    /// `Y-m-d`.
    #[must_use]
    pub fn to_date_string(self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

impl PartialOrd for LocalDate {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for LocalDate {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.year, self.month, self.day).cmp(&(other.year, other.month, other.day))
    }
}

impl fmt::Display for LocalDate {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.to_date_string())
    }
}

impl std::str::FromStr for LocalDate {
    type Err = OpeningHoursError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::parse(value)
    }
}

impl From<civil::Date> for LocalDate {
    fn from(date: civil::Date) -> Self {
        Self::from_civil(date)
    }
}

/// A year-agnostic month/day (`12-25`). `02-29` is allowed: a yearly window starting on it
/// begins `03-01` in non-leap years, one ending on it ends `02-28`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MonthDay {
    month: i64,
    day: i64,
}

impl MonthDay {
    /// The month/day.
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::InvalidMonthDay`] when no leap year has it.
    pub fn new(month: i64, day: i64) -> Result<Self, OpeningHoursError> {
        if !checkdate(month, day, 2000) {
            return Err(OpeningHoursError::InvalidMonthDay {
                value: format!("{month:02}-{day:02}"),
            });
        }
        Ok(Self { month, day })
    }

    /// Parses `m-d` (`12-25`).
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::InvalidMonthDay`] otherwise.
    pub fn parse(value: &str) -> Result<Self, OpeningHoursError> {
        match split_month_day(value) {
            Some((month, day)) if checkdate(month, day, 2000) => Ok(Self { month, day }),
            _ => Err(OpeningHoursError::InvalidMonthDay {
                value: value.to_owned(),
            }),
        }
    }

    /// Whether `value` parses.
    #[must_use]
    pub fn is_valid(value: &str) -> bool {
        Self::parse(value).is_ok()
    }

    /// The month.
    #[must_use]
    pub const fn month(self) -> i64 {
        self.month
    }

    /// The day.
    #[must_use]
    pub const fn day(self) -> i64 {
        self.day
    }

    /// Whether `year` has it.
    #[must_use]
    pub fn exists_in(self, year: i64) -> bool {
        checkdate(self.month, self.day, year)
    }

    /// The concrete date in `year`, applying the Feb-29 rule for non-leap years.
    #[must_use]
    pub const fn to_date_in(self, year: i64, as_end: bool) -> LocalDate {
        if self.month == 2 && self.day == 29 && !LocalDate::leap(year) {
            return LocalDate {
                year,
                month: if as_end { 2 } else { 3 },
                day: if as_end { 28 } else { 1 },
            };
        }
        LocalDate {
            year,
            month: self.month,
            day: self.day,
        }
    }

    /// Day of year counted in a leap year (1..366).
    #[must_use]
    pub const fn day_of_leap_year(self) -> i64 {
        LocalDate {
            year: 2000,
            month: self.month,
            day: self.day,
        }
        .to_epoch_day()
            - LocalDate {
                year: 2000,
                month: 1,
                day: 1,
            }
            .to_epoch_day()
            + 1
    }

    /// `m-d`.
    #[must_use]
    pub fn to_month_day_string(self) -> String {
        format!("{:02}-{:02}", self.month, self.day)
    }
}

impl fmt::Display for MonthDay {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.to_month_day_string())
    }
}
