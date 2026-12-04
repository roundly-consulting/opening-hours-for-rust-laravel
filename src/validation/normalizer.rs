//! Merges overlapping and touching ranges (the lenient parse mode).

use std::collections::BTreeMap;

use serde_json::Value;

use crate::data::{CalendarData, ExceptionData, ScheduleData, WeekData};
use crate::engine::WEEK_MINUTES;
use crate::values::{END_OF_DAY, Time, TimeRange};

/// Merges overlapping and touching ranges per schedule week (across midnight and the week end)
/// and per exception. A merged range keeps a label, capacity or meta key only when every part
/// shares it.
pub struct RangeNormalizer;

struct Segment {
    start: i64,
    end: i64,
    parts: Vec<TimeRange>,
}

impl RangeNormalizer {
    /// The definition with every week and exception merged.
    #[must_use]
    pub fn normalize(data: &CalendarData) -> CalendarData {
        CalendarData {
            schedules: data
                .schedules
                .iter()
                .map(|schedule| ScheduleData {
                    week: Self::week(&schedule.week),
                    ..schedule.clone()
                })
                .collect(),
            exceptions: data
                .exceptions
                .iter()
                .map(|exception| ExceptionData {
                    ranges: Self::day(&exception.ranges),
                    ..exception.clone()
                })
                .collect(),
            ..data.clone()
        }
    }

    /// One week merged on the circular 10 080-minute week.
    #[must_use]
    pub fn week(week: &WeekData) -> WeekData {
        let mut segments: Vec<Segment> = Vec::new();
        for (iso, ranges) in week.ranges() {
            for range in ranges {
                let start = (iso - 1) * END_OF_DAY + range.start.minutes();
                segments.push(Segment {
                    start,
                    end: start + range.duration_minutes(),
                    parts: vec![range.clone()],
                });
            }
        }
        if segments.is_empty() {
            return week.clone();
        }
        segments.sort_by_key(|segment| segment.start);
        let mut merged = merge(segments);

        // Circular wrap: the last run may reach past Sunday midnight into the first.
        while merged.len() > 1 {
            let last = merged.len() - 1;
            if merged[last].end - WEEK_MINUTES < merged[0].start {
                break;
            }
            let first = merged.remove(0);
            let last = merged.len() - 1;
            merged[last].end = merged[last].end.max(first.end + WEEK_MINUTES);
            merged[last].parts.extend(first.parts);
        }

        let mut result: BTreeMap<i64, Vec<TimeRange>> = BTreeMap::new();
        for segment in &merged {
            let (label, capacity, meta) = shared(&segment.parts);
            if segment.end - segment.start >= WEEK_MINUTES {
                let all_day = TimeRange {
                    start: Time::midnight(),
                    end: Time::end_of_day(),
                    label,
                    capacity,
                    meta,
                };
                return WeekData::new((1..=7).map(|iso| (iso, vec![all_day.clone()])));
            }
            for (chunk_start, chunk_end) in split(segment.start, segment.end) {
                let day_start = chunk_start.div_euclid(END_OF_DAY) * END_OF_DAY;
                let iso = chunk_start.div_euclid(END_OF_DAY) % 7 + 1;
                let start_minute = chunk_start % END_OF_DAY;
                let end_minute = if chunk_end - day_start == END_OF_DAY {
                    END_OF_DAY
                } else {
                    (chunk_end - day_start) % END_OF_DAY
                };
                result.entry(iso).or_default().push(TimeRange {
                    start: Time::new(start_minute).unwrap_or(Time::midnight()),
                    end: Time::new(end_minute).unwrap_or(Time::end_of_day()),
                    label: label.clone(),
                    capacity,
                    meta: meta.clone(),
                });
            }
        }
        for ranges in result.values_mut() {
            ranges.sort_by_key(|range| range.start.minutes());
        }
        WeekData::new(result)
    }

    /// One day's ranges merged (an exception's).
    #[must_use]
    pub fn day(ranges: &[TimeRange]) -> Vec<TimeRange> {
        let mut segments: Vec<Segment> = ranges
            .iter()
            .map(|range| Segment {
                start: range.start.minutes(),
                end: range.end_offset_minutes(),
                parts: vec![range.clone()],
            })
            .collect();
        segments.sort_by_key(|segment| segment.start);
        let mut result = Vec::new();
        for segment in merge(segments) {
            let span = segment.end - segment.start;
            if span > END_OF_DAY || (span == END_OF_DAY && segment.start != 0) {
                result.extend(segment.parts);
                continue;
            }
            let (label, capacity, meta) = shared(&segment.parts);
            let end = if segment.end > END_OF_DAY {
                segment.end - END_OF_DAY
            } else {
                segment.end
            };
            result.push(TimeRange {
                start: Time::new(segment.start).unwrap_or(Time::midnight()),
                end: Time::new(end).unwrap_or(Time::end_of_day()),
                label,
                capacity,
                meta,
            });
        }
        result
    }
}

fn merge(segments: Vec<Segment>) -> Vec<Segment> {
    let mut merged: Vec<Segment> = Vec::new();
    for segment in segments {
        match merged.last_mut() {
            Some(last) if segment.start <= last.end => {
                last.end = last.end.max(segment.end);
                last.parts.extend(segment.parts);
            }
            _ => merged.push(segment),
        }
    }
    merged
}

fn split(start: i64, end: i64) -> Vec<(i64, i64)> {
    let wrap = |minute: i64| minute % WEEK_MINUTES;
    if end - start < END_OF_DAY || (end - start == END_OF_DAY && start % END_OF_DAY == 0) {
        return vec![(wrap(start), wrap(start) + (end - start))];
    }
    let mut chunks = Vec::new();
    let mut cursor = start;
    while cursor < end {
        let day_end = (cursor.div_euclid(END_OF_DAY) + 1) * END_OF_DAY;
        let chunk_end = day_end.min(end);
        chunks.push((wrap(cursor), wrap(cursor) + (chunk_end - cursor)));
        cursor = chunk_end;
    }
    chunks
}

fn shared(parts: &[TimeRange]) -> (Option<String>, Option<i64>, Option<Value>) {
    let Some(first) = parts.first() else {
        return (None, None, None);
    };
    let same_label = parts
        .iter()
        .all(|part| part.label.as_deref().unwrap_or_default() == first.label.as_deref().unwrap_or_default());
    let same_capacity = parts.iter().all(|part| part.capacity == first.capacity);
    let meta = if parts.len() == 1 {
        first.meta.clone()
    } else {
        shared_meta(parts)
    };
    (
        if same_label { first.label.clone() } else { None },
        if same_capacity { first.capacity } else { None },
        meta,
    )
}

/// The meta keys every part shares with an identical value (PHP's strict `===`).
fn shared_meta(parts: &[TimeRange]) -> Option<Value> {
    let entries = |meta: &Option<Value>| -> Vec<(String, Value)> {
        meta.as_ref()
            .and_then(crate::support::php::entries)
            .map_or_else(Vec::new, |entries| {
                entries
                    .into_iter()
                    .map(|(key, value)| (key.text(), value.clone()))
                    .collect()
            })
    };
    let mut kept = parts.first().map_or_else(Vec::new, |first| entries(&first.meta));
    for part in parts {
        let other = entries(&part.meta);
        // PHP's `===` on arrays also compares key order, which the encodings carry.
        #[allow(clippy::cmp_owned)]
        kept.retain(|(key, value)| {
            other
                .iter()
                .any(|(other_key, other_value)| other_key == key && other_value.to_string() == value.to_string())
        });
    }
    if kept.is_empty() {
        return None;
    }
    let object = Value::Object(kept.into_iter().collect());
    Some(crate::support::php::normalize(&object))
}
