//! The hours of a day, a week and groups of weekdays, and schema.org structured data.

use serde_json::{Map, Value};

use crate::enums::{DaySource, Weekday};
use crate::support::lang;
use crate::values::{END_OF_DAY, LocalDate, Time, TimeRange};

/// The wall-clock hours of one day: a real date (`for_date()`) or a regular weekday
/// (`for_weekday()`, `date == None`). Ranges are as defined: an overnight range is listed on the
/// day it starts.
#[derive(Debug, Clone, PartialEq)]
pub struct DayHours {
    /// The date (`None` for a regular weekday).
    pub date: Option<LocalDate>,
    /// The weekday.
    pub weekday: Weekday,
    /// The ranges.
    pub ranges: Vec<TimeRange>,
    /// Where they came from.
    pub source: DaySource,
    /// The schedule's or exception's label.
    pub label: Option<String>,
    /// The schedule's or exception's metadata.
    pub meta: Option<Value>,
}

impl DayHours {
    /// Closed all day.
    #[must_use]
    pub const fn is_closed(&self) -> bool {
        self.ranges.is_empty()
    }

    /// Open at some point.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        !self.ranges.is_empty()
    }

    /// Open for the whole wall-clock day, `00:00` to `24:00`.
    #[must_use]
    pub fn is_open_all_day(&self) -> bool {
        let mut segments: Vec<(i64, i64)> = self
            .ranges
            .iter()
            .map(|range| {
                let end = if range.is_overnight() {
                    END_OF_DAY
                } else {
                    range.end.minutes()
                };
                (range.start.minutes(), end)
            })
            .collect();
        segments.sort_by_key(|segment| segment.0);
        let mut covered = 0;
        for (start, end) in segments {
            if start > covered {
                return false;
            }
            covered = covered.max(end);
        }
        covered >= END_OF_DAY
    }

    /// Wall-clock check; an overnight range counts only until midnight here (the spill belongs
    /// to the next day's view).
    #[must_use]
    pub fn is_open_at(&self, time: Time) -> bool {
        self.ranges.iter().any(|range| {
            let end = if range.is_overnight() {
                END_OF_DAY
            } else {
                range.end.minutes()
            };
            time.minutes() >= range.start.minutes() && time.minutes() < end
        })
    }

    /// The wall-clock minutes of every range.
    #[must_use]
    pub fn total_minutes(&self) -> i64 {
        self.ranges.iter().map(TimeRange::duration_minutes).sum()
    }

    /// `09:00–12:00, 13:00–17:00`. With `closed_text == None` a closed day reads the translated
    /// "Closed" and a single all-day range "Open 24 hours"; pass an explicit `closed_text` (even
    /// `""`) for literal output.
    #[must_use]
    pub fn text(
        &self,
        range_separator: &str,
        time_separator: &str,
        locale: Option<&str>,
        closed_text: Option<&str>,
    ) -> String {
        if self.is_closed() {
            return closed_text.map_or_else(|| lang::line("messages.closed", &[], locale), str::to_owned);
        }
        if closed_text.is_none() && self.ranges.len() == 1 && self.ranges[0].is_all_day() {
            return lang::line("messages.open_24_hours", &[], locale);
        }
        self.ranges
            .iter()
            .map(|range| range.to_string_with(time_separator))
            .collect::<Vec<_>>()
            .join(range_separator)
    }

    /// The default text: `09:00–12:00, 13:00–17:00` in the current locale.
    #[must_use]
    pub fn to_text(&self) -> String {
        self.text(", ", "–", None, None)
    }

    /// `{date, weekday, weekday_label, closed, all_day, source, label, ranges, text, meta?}`.
    #[must_use]
    pub fn to_json(&self, with_meta: bool, locale: Option<&str>) -> Value {
        let mut map = Map::new();
        map.insert(
            "date".to_owned(),
            self.date
                .map_or(Value::Null, |date| Value::String(date.to_date_string())),
        );
        map.insert("weekday".to_owned(), Value::String(self.weekday.as_str().to_owned()));
        map.insert(
            "weekday_label".to_owned(),
            Value::String(self.weekday.translated(locale, false)),
        );
        map.insert("closed".to_owned(), Value::Bool(self.is_closed()));
        map.insert("all_day".to_owned(), Value::Bool(self.is_open_all_day()));
        map.insert("source".to_owned(), Value::String(self.source.as_str().to_owned()));
        map.insert(
            "label".to_owned(),
            self.label.clone().map_or(Value::Null, Value::String),
        );
        map.insert(
            "ranges".to_owned(),
            Value::Array(self.ranges.iter().map(|range| range.to_json(with_meta)).collect()),
        );
        map.insert("text".to_owned(), Value::String(self.text(", ", "–", locale, None)));
        if with_meta {
            map.insert("meta".to_owned(), self.meta.clone().unwrap_or(Value::Null));
        }
        Value::Object(map)
    }
}

/// The regular hours of a week: seven [`DayHours`] ordered from the configured first day.
#[derive(Debug, Clone, PartialEq)]
pub struct WeekHours {
    /// Exactly one per weekday, in week order.
    pub days: Vec<DayHours>,
}

impl WeekHours {
    /// The hours of `weekday` (closed when missing).
    #[must_use]
    pub fn day(&self, weekday: Weekday) -> DayHours {
        self.days
            .iter()
            .find(|day| day.weekday == weekday)
            .cloned()
            .unwrap_or(DayHours {
                date: None,
                weekday,
                ranges: Vec::new(),
                source: DaySource::None,
                label: None,
                meta: None,
            })
    }

    /// Each weekday with its hours, in week order (the PHP `keyed()`: `monday` … `sunday` keys).
    #[must_use]
    pub fn keyed(&self) -> Vec<(Weekday, DayHours)> {
        self.days.iter().map(|day| (day.weekday, day.clone())).collect()
    }

    /// The same week, starting on `first`.
    #[must_use]
    pub fn starting_on(&self, first: Weekday) -> Self {
        Self {
            days: Weekday::ordered(Some(first))
                .into_iter()
                .map(|day| self.day(day))
                .collect(),
        }
    }

    /// Days with identical hours grouped together. `consecutive_only` groups only neighbouring
    /// days (`Mon–Wed`, `Thu`, `Fri–Sat`); otherwise every day with the same hours joins one
    /// group in first-seen order.
    #[must_use]
    pub fn grouped(&self, consecutive_only: bool) -> Vec<WeekdayGroup> {
        let mut signatures: Vec<String> = Vec::new();
        let mut groups: Vec<WeekdayGroup> = Vec::new();
        for day in &self.days {
            let signature = day
                .ranges
                .iter()
                .map(|range| range.to_string_with("-"))
                .collect::<Vec<_>>()
                .join(",");
            let target = if consecutive_only {
                (signatures.last() == Some(&signature)).then(|| signatures.len() - 1)
            } else {
                signatures.iter().position(|existing| *existing == signature)
            };
            if let Some(group) = target.and_then(|index| groups.get_mut(index)) {
                group.days.push(day.weekday);
            } else {
                signatures.push(signature);
                groups.push(WeekdayGroup {
                    days: vec![day.weekday],
                    ranges: day.ranges.clone(),
                });
            }
        }
        groups
    }

    /// `{monday: DayHours, …}` in week order.
    #[must_use]
    pub fn to_json(&self, with_meta: bool, locale: Option<&str>) -> Value {
        let mut map = Map::new();
        for day in &self.days {
            map.insert(day.weekday.as_str().to_owned(), day.to_json(with_meta, locale));
        }
        Value::Object(map)
    }
}

/// Weekdays sharing identical hours: `Mon–Fri 08:00–17:00`.
#[derive(Debug, Clone, PartialEq)]
pub struct WeekdayGroup {
    /// The weekdays.
    pub days: Vec<Weekday>,
    /// Their ranges.
    pub ranges: Vec<TimeRange>,
}

impl WeekdayGroup {
    /// Closed on these days.
    #[must_use]
    pub const fn is_closed(&self) -> bool {
        self.ranges.is_empty()
    }

    /// `Mon–Fri` for a consecutive run, `Mon, Wed` otherwise.
    #[must_use]
    pub fn label(&self, locale: Option<&str>) -> String {
        let names: Vec<String> = self.days.iter().map(|day| day.translated(locale, true)).collect();
        if self.days.len() < 2 {
            return names.concat();
        }
        let consecutive = self.days.windows(2).all(|pair| pair[0].next() == pair[1]);
        if consecutive {
            let separator = lang::line("messages.range_separator", &[], locale);
            return format!(
                "{}{separator}{}",
                names.first().map_or("", String::as_str),
                names.last().map_or("", String::as_str)
            );
        }
        names.join(", ")
    }

    /// The hours as text.
    #[must_use]
    pub fn hours_text(&self, locale: Option<&str>) -> String {
        DayHours {
            date: None,
            weekday: self.days.first().copied().unwrap_or(Weekday::Monday),
            ranges: self.ranges.clone(),
            source: DaySource::Schedule,
            label: None,
            meta: None,
        }
        .text(", ", "–", locale, None)
    }

    /// `{days, label, ranges, text}`.
    #[must_use]
    pub fn to_json(&self, locale: Option<&str>) -> Value {
        let mut map = Map::new();
        map.insert(
            "days".to_owned(),
            Value::Array(
                self.days
                    .iter()
                    .map(|day| Value::String(day.as_str().to_owned()))
                    .collect(),
            ),
        );
        map.insert("label".to_owned(), Value::String(self.label(locale)));
        map.insert(
            "ranges".to_owned(),
            Value::Array(self.ranges.iter().map(|range| range.to_json(false)).collect()),
        );
        map.insert("text".to_owned(), Value::String(self.hours_text(locale)));
        Value::Object(map)
    }
}

/// schema.org `OpeningHoursSpecification` items, ready for JSON-LD.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StructuredData {
    /// The items, each an ordered `{key: value}` list.
    pub items: Vec<Vec<(String, String)>>,
}

impl StructuredData {
    /// The items as JSON.
    #[must_use]
    pub fn to_value(&self) -> Value {
        Value::Array(
            self.items
                .iter()
                .map(|item| {
                    Value::Object(
                        item.iter()
                            .map(|(key, value)| (key.clone(), Value::String(value.clone())))
                            .collect(),
                    )
                })
                .collect(),
        )
    }

    /// The compact JSON document (slashes and Unicode unescaped).
    #[must_use]
    pub fn to_json(&self) -> String {
        self.to_value().to_string()
    }
}
