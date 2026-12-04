//! Wall-clock times and ranges.

use std::fmt;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use crate::error::OpeningHoursError;
use crate::support::php;

/// The minutes of `24:00`, the end of a day.
pub const END_OF_DAY: i64 = 1440;

/// A wall-clock time of day with minute precision, `00:00` … `24:00`. `24:00` only ever means
/// "the end of the day" and is valid as a range end only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Time {
    minutes: i64,
}

impl Time {
    /// The time `minutes` past midnight (0–1440).
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::TimeOutOfRange`] outside 0–1440.
    pub const fn new(minutes: i64) -> Result<Self, OpeningHoursError> {
        if minutes < 0 || minutes > END_OF_DAY {
            return Err(OpeningHoursError::TimeOutOfRange { minutes });
        }
        Ok(Self { minutes })
    }

    /// Midnight, `00:00`.
    #[must_use]
    pub const fn midnight() -> Self {
        Self { minutes: 0 }
    }

    /// The end of the day, `24:00`.
    #[must_use]
    pub const fn end_of_day() -> Self {
        Self { minutes: END_OF_DAY }
    }

    /// Parses `HH:MM` (`00:00`–`23:59`) or `24:00`.
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::InvalidTimeFormat`] for anything else.
    pub fn parse(value: &str) -> Result<Self, OpeningHoursError> {
        Self::minutes_of(value)
            .map(|minutes| Self { minutes })
            .ok_or_else(|| OpeningHoursError::InvalidTimeFormat {
                value: value.to_owned(),
            })
    }

    /// Whether `value` parses.
    #[must_use]
    pub fn is_valid(value: &str) -> bool {
        Self::minutes_of(value).is_some()
    }

    fn minutes_of(value: &str) -> Option<i64> {
        if value == "24:00" {
            return Some(END_OF_DAY);
        }
        // PHP's `$` also matches before one final newline.
        let bytes = php::without_final_newline(value).as_bytes();
        let [h1, h2, b':', m1, m2] = *bytes else {
            return None;
        };
        let hours = match (h1, h2) {
            (b'0' | b'1', b'0'..=b'9') | (b'2', b'0'..=b'3') => i64::from(h1 - b'0') * 10 + i64::from(h2 - b'0'),
            _ => return None,
        };
        let minutes = match (m1, m2) {
            (b'0'..=b'5', b'0'..=b'9') => i64::from(m1 - b'0') * 10 + i64::from(m2 - b'0'),
            _ => return None,
        };
        Some(hours * 60 + minutes)
    }

    /// Minutes past midnight.
    #[must_use]
    pub const fn minutes(self) -> i64 {
        self.minutes
    }

    /// The hour (0–24).
    #[must_use]
    pub const fn hours(self) -> i64 {
        self.minutes / 60
    }

    /// The minute of the hour.
    #[must_use]
    pub const fn minute(self) -> i64 {
        self.minutes % 60
    }

    /// `HH:MM`.
    #[must_use]
    pub fn format(self) -> String {
        format!("{:02}:{:02}", self.hours(), self.minute())
    }

    /// Whether it is `24:00`.
    #[must_use]
    pub const fn is_midnight_end(self) -> bool {
        self.minutes == END_OF_DAY
    }
}

impl fmt::Display for Time {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.format())
    }
}

static SEPARATOR: LazyLock<Regex> = LazyLock::new(|| php::regex(r"\s*(?:-|–)\s*"));

/// A wall-clock opening range `HH:MM-HH:MM` with minute precision. An end at or before the
/// start makes the range overnight (it ends the next day); an end of `00:00` is read as `24:00`.
/// The range always belongs to the day it starts on.
#[derive(Debug, Clone, PartialEq)]
pub struct TimeRange {
    /// The start.
    pub start: Time,
    /// The end (`24:00` for an end given as `00:00`).
    pub end: Time,
    /// Its label.
    pub label: Option<String>,
    /// Its parallel capacity (1–1000).
    pub capacity: Option<i64>,
    /// Its metadata (a JSON object, or the PHP list it was given as).
    pub meta: Option<Value>,
}

impl TimeRange {
    /// A range from `start` to `end`.
    ///
    /// # Errors
    ///
    /// When it starts at `24:00`, is empty, or the capacity is outside 1–1000.
    pub fn new(
        start: Time,
        end: Time,
        label: Option<String>,
        capacity: Option<i64>,
        meta: Option<Value>,
    ) -> Result<Self, OpeningHoursError> {
        let text = format!("{}-{}", start.format(), end.format());
        if start.is_midnight_end() {
            return Err(OpeningHoursError::StartAt24 { value: text });
        }
        if start.minutes == end.minutes {
            return Err(OpeningHoursError::EmptyRange { value: text });
        }
        if let Some(capacity) = capacity
            && !(1..=1000).contains(&capacity)
        {
            return Err(OpeningHoursError::InvalidCapacity { capacity });
        }
        let end = if end.minutes == 0 { Time::end_of_day() } else { end };
        Ok(Self {
            start,
            end,
            label,
            capacity,
            meta,
        })
    }

    /// Parses `HH:MM-HH:MM` (an en dash works too, spaces around it are fine).
    ///
    /// # Errors
    ///
    /// When it isn't two valid times, or the range is invalid.
    pub fn parse(value: &str) -> Result<Self, OpeningHoursError> {
        let trimmed = php::trim(value);
        let parts: Vec<&str> = SEPARATOR.split(trimmed).collect();
        let [from, to] = parts.as_slice() else {
            return Err(OpeningHoursError::InvalidTimeRange {
                value: value.to_owned(),
            });
        };
        Self::new(Time::parse(from)?, Time::parse(to)?, None, None, None)
    }

    /// A range from minutes past midnight.
    ///
    /// # Errors
    ///
    /// When a time is outside 0–1440 or the range is invalid.
    pub fn from_minutes(start: i64, end: i64) -> Result<Self, OpeningHoursError> {
        Self::new(Time::new(start)?, Time::new(end)?, None, None, None)
    }

    /// `00:00-24:00`.
    #[must_use]
    pub const fn all_day() -> Self {
        Self {
            start: Time::midnight(),
            end: Time::end_of_day(),
            label: None,
            capacity: None,
            meta: None,
        }
    }

    /// The same range with a label.
    #[must_use]
    pub fn labelled(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// The same range with a capacity.
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::InvalidCapacity`] outside 1–1000.
    pub fn with_capacity(mut self, capacity: i64) -> Result<Self, OpeningHoursError> {
        if !(1..=1000).contains(&capacity) {
            return Err(OpeningHoursError::InvalidCapacity { capacity });
        }
        self.capacity = Some(capacity);
        Ok(self)
    }

    /// The same range with metadata.
    #[must_use]
    pub fn with_meta(mut self, meta: Value) -> Self {
        self.meta = Some(meta);
        self
    }

    /// Whether it ends the next day.
    #[must_use]
    pub const fn is_overnight(&self) -> bool {
        self.end.minutes < self.start.minutes
    }

    /// `00:00` to `24:00`.
    #[must_use]
    pub const fn is_all_day(&self) -> bool {
        self.start.minutes == 0 && self.end.is_midnight_end()
    }

    /// Wall-clock minutes (DST days are longer or shorter in real time).
    #[must_use]
    pub const fn duration_minutes(&self) -> i64 {
        if self.is_overnight() {
            END_OF_DAY - self.start.minutes + self.end.minutes
        } else {
            self.end.minutes - self.start.minutes
        }
    }

    /// The end measured from the start day's midnight (`> 1440` when overnight).
    #[must_use]
    pub const fn end_offset_minutes(&self) -> i64 {
        if self.is_overnight() {
            self.end.minutes + END_OF_DAY
        } else {
            self.end.minutes
        }
    }

    /// `09:00–12:00`, with `separator` between the times.
    #[must_use]
    pub fn to_string_with(&self, separator: &str) -> String {
        format!("{}{separator}{}", self.start.format(), self.end.format())
    }

    /// Same times, label, capacity and meta.
    #[must_use]
    pub fn equals(&self, other: &Self) -> bool {
        self == other
    }

    /// `{from, to, label, capacity, meta?}`.
    #[must_use]
    pub fn to_json(&self, with_meta: bool) -> Value {
        let mut map = serde_json::Map::new();
        map.insert("from".to_owned(), Value::String(self.start.format()));
        map.insert("to".to_owned(), Value::String(self.end.format()));
        map.insert(
            "label".to_owned(),
            self.label.clone().map_or(Value::Null, Value::String),
        );
        map.insert("capacity".to_owned(), self.capacity.map_or(Value::Null, Value::from));
        if with_meta {
            map.insert("meta".to_owned(), self.meta.clone().unwrap_or(Value::Null));
        }
        Value::Object(map)
    }
}

impl fmt::Display for TimeRange {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.to_string_with("–"))
    }
}
