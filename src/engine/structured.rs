//! schema.org `OpeningHoursSpecification` items.

use crate::data::{ExceptionData, ScheduleData};
use crate::engine::Definition;
use crate::enums::{Recurrence, Weekday};
use crate::values::{AbsoluteWindow, DateWindow, LocalDate, StructuredData, TimeRange};

type Item = Vec<(String, String)>;

fn pair(key: &str, value: impl Into<String>) -> (String, String) {
    (key.to_owned(), value.into())
}

/// Builds the structured data of the schedule in effect on `as_of` plus the one-off exceptions
/// of the next `upcoming_days` days.
#[must_use]
pub fn build(definition: &Definition, as_of: LocalDate, upcoming_days: i64) -> StructuredData {
    let mut items: Vec<Item> = Vec::new();
    if let Some(schedule) = definition.schedule_for(as_of) {
        let validity = validity(schedule, as_of);
        for weekday in Weekday::ordered(None) {
            for range in schedule.week.day(weekday) {
                let mut item = vec![
                    pair("@type", "OpeningHoursSpecification"),
                    pair("dayOfWeek", format!("https://schema.org/{}", ucfirst(weekday.as_str()))),
                ];
                item.extend(times(range));
                item.extend(validity.iter().cloned());
                items.push(item);
            }
        }
    }
    let horizon = as_of.add_days(upcoming_days);
    for exception in &definition.data.exceptions {
        if !upcoming(exception, as_of, horizon) {
            continue;
        }
        let (from, until) = exception.window.bounds();
        let validity = vec![
            pair("validFrom", from.unwrap_or_default()),
            pair("validThrough", until.unwrap_or_default()),
        ];
        if exception.is_closed() {
            let mut item = vec![
                pair("@type", "OpeningHoursSpecification"),
                pair("opens", "00:00"),
                pair("closes", "00:00"),
            ];
            item.extend(validity);
            items.push(item);
            continue;
        }
        for range in &exception.ranges {
            let mut item = vec![pair("@type", "OpeningHoursSpecification")];
            item.extend(times(range));
            item.extend(validity.iter().cloned());
            items.push(item);
        }
    }
    StructuredData { items }
}

fn ucfirst(value: &str) -> String {
    let mut chars = value.chars();
    chars
        .next()
        .map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
}

fn times(range: &TimeRange) -> Item {
    vec![
        pair("opens", range.start.format()),
        pair(
            "closes",
            if range.end.is_midnight_end() {
                "23:59".to_owned()
            } else {
                range.end.format()
            },
        ),
    ]
}

fn upcoming(exception: &ExceptionData, from: LocalDate, until: LocalDate) -> bool {
    if exception.recurrence() != Recurrence::None {
        return false;
    }
    exception.window.overlaps(&DateWindow::Absolute(AbsoluteWindow {
        from: Some(from),
        until: Some(until),
    }))
}

fn validity(schedule: &ScheduleData, as_of: LocalDate) -> Item {
    if schedule.is_base() {
        return Vec::new();
    }
    match schedule.window {
        Some(DateWindow::Absolute(window)) => [("validFrom", window.from), ("validThrough", window.until)]
            .into_iter()
            .filter_map(|(key, date)| date.map(|date| pair(key, date.to_date_string())))
            .collect(),
        Some(DateWindow::Yearly(window)) => {
            let year = as_of.year();
            let wraps = window.wraps();
            let mut start = window.from.to_date_in(year, false);
            let mut end = window.until.to_date_in(if wraps { year + 1 } else { year }, true);
            if wraps && !as_of.is_after(window.until.to_date_in(year, true)) {
                start = window.from.to_date_in(year - 1, false);
                end = window.until.to_date_in(year, true);
            } else if as_of.is_after(end) {
                start = window.from.to_date_in(year + 1, false);
                end = window.until.to_date_in(if wraps { year + 2 } else { year + 1 }, true);
            }
            vec![
                pair("validFrom", start.to_date_string()),
                pair("validThrough", end.to_date_string()),
            ]
        }
        None => Vec::new(),
    }
}
