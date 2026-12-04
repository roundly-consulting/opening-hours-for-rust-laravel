//! Concrete periods of instants.

use laravel::time::{Timestamp, ZonedDateTime};
use serde::Serialize;

use crate::enums::DaySource;
use crate::support::time::iso;

/// A concrete half-open interval of instants `[start, end)`.
#[derive(Debug, Clone, PartialEq)]
pub struct Period {
    /// The start.
    pub start: ZonedDateTime,
    /// The end (excluded).
    pub end: ZonedDateTime,
}

impl Period {
    /// Its length in seconds.
    #[must_use]
    pub fn duration_seconds(&self) -> i64 {
        self.end.timestamp().as_second() - self.start.timestamp().as_second()
    }

    /// Whether `instant` falls inside.
    #[must_use]
    pub fn contains(&self, instant: Timestamp) -> bool {
        instant >= self.start.timestamp() && instant < self.end.timestamp()
    }

    /// Whether the two share an instant.
    #[must_use]
    pub fn overlaps(&self, other: &Self) -> bool {
        self.start.timestamp() < other.end.timestamp() && other.start.timestamp() < self.end.timestamp()
    }

    /// `{start, end}` with ISO-8601 offsets.
    #[must_use]
    pub fn to_json(&self) -> PeriodJson {
        PeriodJson {
            start: iso(&self.start),
            end: iso(&self.end),
        }
    }
}

/// The wire shape of a [`Period`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PeriodJson {
    /// ISO-8601 start.
    pub start: String,
    /// ISO-8601 end.
    pub end: String,
}

/// A concrete opening period. When `starts_before_scan` / `ends_after_scan` is set, the period
/// continues past the search window and the reported edge is the window edge, not a real
/// opening or closing.
#[derive(Debug, Clone, PartialEq)]
pub struct OpeningPeriod {
    /// The start.
    pub start: ZonedDateTime,
    /// The end (excluded).
    pub end: ZonedDateTime,
    /// The label every merged range shares.
    pub label: Option<String>,
    /// Where its hours came from.
    pub source: DaySource,
    /// The capacity every merged range shares.
    pub capacity: Option<i64>,
    /// It began before the search window.
    pub starts_before_scan: bool,
    /// It continues after the search window.
    pub ends_after_scan: bool,
}

impl OpeningPeriod {
    /// Its length in seconds.
    #[must_use]
    pub fn duration_seconds(&self) -> i64 {
        self.end.timestamp().as_second() - self.start.timestamp().as_second()
    }

    /// Whether `instant` falls inside.
    #[must_use]
    pub fn contains(&self, instant: Timestamp) -> bool {
        instant >= self.start.timestamp() && instant < self.end.timestamp()
    }

    /// The plain period.
    #[must_use]
    pub fn to_period(&self) -> Period {
        Period {
            start: self.start.clone(),
            end: self.end.clone(),
        }
    }

    /// `{start, end, label, start_unbounded, end_unbounded}`.
    #[must_use]
    pub fn to_json(&self) -> OpeningPeriodJson {
        OpeningPeriodJson {
            start: iso(&self.start),
            end: iso(&self.end),
            label: self.label.clone(),
            start_unbounded: self.starts_before_scan,
            end_unbounded: self.ends_after_scan,
        }
    }
}

/// The wire shape of an [`OpeningPeriod`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OpeningPeriodJson {
    /// ISO-8601 start.
    pub start: String,
    /// ISO-8601 end.
    pub end: String,
    /// The shared label.
    pub label: Option<String>,
    /// It began before the search window.
    pub start_unbounded: bool,
    /// It continues after the search window.
    pub end_unbounded: bool,
}
