//! Exceptions computed per date rather than stored (moving holidays).

use crate::data::ExceptionData;
use crate::error::OpeningHoursError;
use crate::values::{AbsoluteWindow, DateWindow, LocalDate, TimeRange};

/// Supplies an exception for a date at query time (Easter Monday, the last Friday of a month,
/// …). Checked after one-off exceptions and before yearly ones.
pub trait DynamicExceptionProvider: Send + Sync {
    /// The exception on `date`, if any.
    fn exception_for(&self, date: LocalDate) -> Option<ExceptionData>;
}

/// Easter Sunday (Gregorian, the anonymous algorithm) of `year`.
// The algorithm's published letters, kept so it can be checked against the reference.
#[allow(clippy::many_single_char_names)]
#[must_use]
pub fn easter_sunday(year: i64) -> LocalDate {
    let a = year % 19;
    let b = year / 100;
    let c = year % 100;
    let d = b / 4;
    let e = b % 4;
    let f = (b + 8) / 25;
    let g = (b - f + 1) / 3;
    let h = (19 * a + b - d - g + 15) % 30;
    let i = c / 4;
    let k = c % 4;
    let l = (32 + 2 * e + 2 * i - h - k) % 7;
    let m = (a + 11 * h + 22 * l) / 451;
    let month = (h + l - 7 * m + 114) / 31;
    let day = (h + l - 7 * m + 114) % 31 + 1;
    LocalDate::unchecked(year, month, day)
}

/// A holiday a fixed number of days from Easter Sunday (`1` = Easter Monday, `-2` = Good
/// Friday, `39` = Ascension Day), with the given hours (closed when none).
#[derive(Debug, Clone, PartialEq)]
pub struct EasterOffsetProvider {
    offset_days: i64,
    label: Option<String>,
    ranges: Vec<TimeRange>,
}

impl EasterOffsetProvider {
    /// Closed `offset_days` from Easter Sunday.
    #[must_use]
    pub const fn new(offset_days: i64) -> Self {
        Self {
            offset_days,
            label: None,
            ranges: Vec::new(),
        }
    }

    /// The same provider with a label.
    #[must_use]
    pub fn labelled(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// The same provider with opening ranges (`"10:00-14:00"`).
    ///
    /// # Errors
    ///
    /// When a range doesn't parse.
    pub fn with_ranges(mut self, ranges: &[&str]) -> Result<Self, OpeningHoursError> {
        self.ranges = ranges
            .iter()
            .map(|range| TimeRange::parse(range))
            .collect::<Result<_, _>>()?;
        Ok(self)
    }
}

impl DynamicExceptionProvider for EasterOffsetProvider {
    fn exception_for(&self, date: LocalDate) -> Option<ExceptionData> {
        // A large offset moves the holiday into another year than its Easter's.
        let year = date.year().saturating_sub(self.offset_days / 365);
        for candidate in [year, year.saturating_add(1), year.saturating_sub(1)] {
            if easter_sunday(candidate).add_days(self.offset_days) == date {
                return Some(ExceptionData {
                    window: DateWindow::Absolute(AbsoluteWindow::single(date)),
                    ranges: self.ranges.clone(),
                    label: self.label.clone(),
                    meta: None,
                    id: None,
                });
            }
        }
        None
    }
}
