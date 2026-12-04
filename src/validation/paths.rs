//! Maps positions in a `CalendarData` back to paths in the input it came from, so semantic
//! violations point at what the caller actually sent.

use std::collections::HashMap;

use crate::data::CalendarData;
use crate::enums::Weekday;

#[derive(Debug, Clone, Default)]
pub(crate) struct Paths {
    pub(crate) schedules: HashMap<usize, String>,
    /// (schedule, iso weekday, position) → range path.
    pub(crate) schedule_ranges: HashMap<(usize, i64, usize), String>,
    /// (schedule, iso weekday) → day path.
    pub(crate) schedule_days: HashMap<(usize, i64), String>,
    pub(crate) exceptions: HashMap<usize, String>,
    /// (exception, position) → range path.
    pub(crate) exception_ranges: HashMap<(usize, usize), String>,
    /// schedule → week path.
    pub(crate) weeks: HashMap<usize, String>,
    /// Ranges were merged and no longer line up with the input: name the day (or an
    /// exception's ranges) instead of a range or its field.
    pub(crate) by_day: bool,
}

impl Paths {
    pub(crate) fn canonical(data: &CalendarData) -> Self {
        let mut paths = Self::default();
        for (i, schedule) in data.schedules.iter().enumerate() {
            paths.schedules.insert(i, format!("schedules.{i}"));
            for (iso, ranges) in schedule.week.ranges() {
                let day = Weekday::from_iso(*iso).map_or("", Weekday::as_str);
                paths
                    .schedule_days
                    .insert((i, *iso), format!("schedules.{i}.week.{day}"));
                for k in 0..ranges.len() {
                    paths
                        .schedule_ranges
                        .insert((i, *iso, k), format!("schedules.{i}.week.{day}.{k}"));
                }
            }
        }
        for (i, exception) in data.exceptions.iter().enumerate() {
            paths.exceptions.insert(i, format!("exceptions.{i}"));
            for k in 0..exception.ranges.len() {
                paths
                    .exception_ranges
                    .insert((i, k), format!("exceptions.{i}.ranges.{k}"));
            }
        }
        paths
    }

    pub(crate) fn schedule(&self, index: usize) -> String {
        self.schedules
            .get(&index)
            .cloned()
            .unwrap_or_else(|| format!("schedules.{index}"))
    }

    pub(crate) fn schedule_day(&self, index: usize, day: Weekday) -> String {
        if let Some(path) = self.schedule_days.get(&(index, day.iso())) {
            return path.clone();
        }
        let week = self
            .weeks
            .get(&index)
            .cloned()
            .unwrap_or_else(|| format!("{}.week", self.schedule(index)));
        format!("{week}.{}", day.as_str())
    }

    pub(crate) fn schedule_range(&self, index: usize, day: Weekday, position: usize) -> String {
        if self.by_day {
            return self.schedule_day(index, day);
        }
        self.schedule_ranges
            .get(&(index, day.iso(), position))
            .cloned()
            .unwrap_or_else(|| format!("{}.{position}", self.schedule_day(index, day)))
    }

    pub(crate) fn exception(&self, index: usize) -> String {
        self.exceptions
            .get(&index)
            .cloned()
            .unwrap_or_else(|| format!("exceptions.{index}"))
    }

    pub(crate) fn exception_range(&self, index: usize, position: usize) -> String {
        if self.by_day {
            return format!("{}.ranges", self.exception(index));
        }
        self.exception_ranges
            .get(&(index, position))
            .cloned()
            .unwrap_or_else(|| format!("{}.ranges.{position}", self.exception(index)))
    }

    /// A field of one range (`label`, `meta`), or just the range's day when ranges were merged.
    pub(crate) fn range_field(&self, range: &str, field: &str) -> String {
        if self.by_day {
            range.to_owned()
        } else {
            format!("{range}.{field}")
        }
    }
}
