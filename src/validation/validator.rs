//! Semantic validation of a parsed definition.

use std::collections::{BTreeMap, HashSet};

use crate::config::Limits;
use crate::data::{CalendarData, ExceptionData};
use crate::engine::WeekCoverage;
use crate::enums::{ViolationCode, Weekday};
use crate::support::{php, timezone};
use crate::validation::{Param, Paths, Violation, ViolationList};
use crate::values::{DateWindow, LocalDate, TimeRange};

/// Checks what a parsed definition means: overlapping ranges, duplicate base schedules,
/// ambiguous windows and exceptions, limits, label and meta sizes, unique ids.
pub struct DefinitionValidator<'a> {
    paths: &'a Paths,
    limits: &'a Limits,
    violations: Vec<Violation>,
}

impl DefinitionValidator<'_> {
    /// Every violation in `data`, with canonical paths.
    #[must_use]
    pub fn validate(data: &CalendarData, limits: &Limits) -> ViolationList {
        DefinitionValidator::validate_with(data, &Paths::canonical(data), limits)
    }

    pub(crate) fn validate_with(data: &CalendarData, paths: &Paths, limits: &Limits) -> ViolationList {
        let mut validator = DefinitionValidator {
            paths,
            limits,
            violations: Vec::new(),
        };
        validator.run(data);
        ViolationList::new(validator.violations)
    }

    /// The label and meta limits of one range.
    #[must_use]
    pub fn validate_range(range: &TimeRange, path: &str, limits: &Limits) -> ViolationList {
        let paths = Paths::default();
        let mut validator = DefinitionValidator {
            paths: &paths,
            limits,
            violations: Vec::new(),
        };
        validator.range_fields(range, path);
        ViolationList::new(validator.violations)
    }

    fn run(&mut self, data: &CalendarData) {
        if let Some(name) = &data.timezone
            && !timezone::is_valid(name)
        {
            self.violate(
                ViolationCode::InvalidTimezone,
                "timezone",
                vec![("value", name.as_str().into())],
            );
        }
        self.label(data.label.as_deref(), "label");
        self.meta(data.meta.as_ref(), "meta");
        if count(data.schedules.len()) > self.limits.schedules {
            self.violate(
                ViolationCode::LimitExceeded,
                "schedules",
                vec![("limit", self.limits.schedules.into())],
            );
        }
        if count(data.exceptions.len()) > self.limits.exceptions {
            self.violate(
                ViolationCode::LimitExceeded,
                "exceptions",
                vec![("limit", self.limits.exceptions.into())],
            );
        }
        self.schedules(data);
        self.exceptions(data);
        let schedule_ids: Vec<Option<i64>> = data.schedules.iter().map(|schedule| schedule.id).collect();
        self.unique_ids(&schedule_ids, true);
        let exception_ids: Vec<Option<i64>> = data.exceptions.iter().map(|exception| exception.id).collect();
        self.unique_ids(&exception_ids, false);
    }

    fn unique_ids(&mut self, ids: &[Option<i64>], schedules: bool) {
        let mut seen = HashSet::new();
        for (i, id) in ids.iter().enumerate() {
            let Some(id) = id else { continue };
            if !seen.insert(*id) {
                let path = if schedules {
                    self.paths.schedule(i)
                } else {
                    self.paths.exception(i)
                };
                self.violate(
                    ViolationCode::DuplicateId,
                    &format!("{path}.id"),
                    vec![("id", (*id).into())],
                );
            }
        }
    }

    fn schedules(&mut self, data: &CalendarData) {
        let mut base_seen = false;
        for (i, schedule) in data.schedules.iter().enumerate() {
            let path = self.paths.schedule(i);
            self.label(schedule.label.as_deref(), &format!("{path}.label"));
            self.meta(schedule.meta.as_ref(), &format!("{path}.meta"));
            self.window_dates(schedule.window.as_ref(), &format!("{path}.window."));
            if !(-1000..=1000).contains(&schedule.priority) {
                self.violate(
                    ViolationCode::InvalidPriority,
                    &format!("{path}.priority"),
                    vec![("min", (-1000).into()), ("max", 1000.into())],
                );
            }
            for weekday in Weekday::ordered(None) {
                let ranges = schedule.week.day(weekday);
                if count(ranges.len()) > self.limits.ranges_per_day {
                    let day = self.paths.schedule_day(i, weekday);
                    self.violate(
                        ViolationCode::LimitExceeded,
                        &day,
                        vec![("limit", self.limits.ranges_per_day.into())],
                    );
                }
                for (k, range) in ranges.iter().enumerate() {
                    let range_path = self.paths.schedule_range(i, weekday, k);
                    self.range_fields(range, &range_path);
                }
            }
            for ((day_a, index_a), (day_b, index_b)) in WeekCoverage::overlaps(&schedule.week) {
                let (Some(range_a), Some(range_b)) = (
                    schedule.week.day(day_a).get(index_a),
                    schedule.week.day(day_b).get(index_b),
                ) else {
                    continue;
                };
                let path_b = self.paths.schedule_range(i, day_b, index_b);
                let path_a = self.paths.schedule_range(i, day_a, index_a);
                self.violate(
                    ViolationCode::Overlap,
                    &path_b,
                    vec![
                        ("value", range_b.to_string_with("–").into()),
                        ("other", path_a.into()),
                        ("other_value", range_a.to_string_with("–").into()),
                    ],
                );
            }
            if schedule.is_base() {
                if base_seen {
                    self.violate(ViolationCode::DuplicateBaseSchedule, &path, Vec::new());
                }
                base_seen = true;
                continue;
            }
            for (j, other) in data.schedules.iter().enumerate().take(i) {
                if other.is_base() || other.priority != schedule.priority {
                    continue;
                }
                let (Some(window), Some(other_window)) = (&schedule.window, &other.window) else {
                    continue;
                };
                if window.overlaps(other_window) {
                    let other_path = self.paths.schedule(j);
                    self.violate(
                        ViolationCode::AmbiguousScheduleWindow,
                        &path,
                        vec![("other", other_path.into())],
                    );
                }
            }
        }
    }

    fn exceptions(&mut self, data: &CalendarData) {
        let mut buckets: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (i, exception) in data.exceptions.iter().enumerate() {
            let path = self.paths.exception(i);
            self.label(exception.label.as_deref(), &format!("{path}.label"));
            self.meta(exception.meta.as_ref(), &format!("{path}.meta"));
            if count(exception.ranges.len()) > self.limits.ranges_per_day {
                self.violate(
                    ViolationCode::LimitExceeded,
                    &format!("{path}.ranges"),
                    vec![("limit", self.limits.ranges_per_day.into())],
                );
            }
            for (k, range) in exception.ranges.iter().enumerate() {
                let range_path = self.paths.exception_range(i, k);
                self.range_fields(range, &range_path);
            }
            self.exception_overlaps(exception, i);
            self.window_dates(Some(&exception.window), &format!("{path}."));
            // Exceptions apply to real dates: an open bound is only valid on a schedule window.
            if let DateWindow::Absolute(window) = &exception.window
                && (window.from.is_none() || window.until.is_none())
            {
                self.violate(ViolationCode::InvalidStructure, &path, Vec::new());
                continue;
            }
            let key = format!(
                "{}:{}",
                exception.recurrence().as_str(),
                exception.window.span_days().unwrap_or_default()
            );
            for j in buckets.get(&key).cloned().unwrap_or_default() {
                let Some(other) = data.exceptions.get(j) else { continue };
                let params = vec![
                    ("when", Param::from(when(&exception.window))),
                    ("other", Param::from(self.paths.exception(j))),
                ];
                if exception.window == other.window {
                    self.violate(ViolationCode::DuplicateException, &path, params);
                } else if exception.window.overlaps(&other.window) {
                    self.violate(ViolationCode::AmbiguousException, &path, params);
                }
            }
            buckets.entry(key).or_default().push(i);
        }
    }

    fn exception_overlaps(&mut self, exception: &ExceptionData, index: usize) {
        let ranges = &exception.ranges;
        for a in 0..ranges.len() {
            for b in (a + 1)..ranges.len() {
                if ranges[a].start.minutes() < ranges[b].end_offset_minutes()
                    && ranges[b].start.minutes() < ranges[a].end_offset_minutes()
                {
                    let path_b = self.paths.exception_range(index, b);
                    let path_a = self.paths.exception_range(index, a);
                    self.violate(
                        ViolationCode::Overlap,
                        &path_b,
                        vec![
                            ("value", ranges[b].to_string_with("–").into()),
                            ("other", path_a.into()),
                            ("other_value", ranges[a].to_string_with("–").into()),
                        ],
                    );
                }
            }
        }
    }

    fn window_dates(&mut self, window: Option<&DateWindow>, prefix: &str) {
        let Some(DateWindow::Absolute(window)) = window else {
            return;
        };
        for (bound, date) in [("from", window.from), ("until", window.until)] {
            if let Some(date) = date
                && !LocalDate::is_valid(&date.to_date_string())
            {
                self.violate(
                    ViolationCode::InvalidDate,
                    &format!("{prefix}{bound}"),
                    vec![("value", date.to_date_string().into())],
                );
            }
        }
    }

    fn range_fields(&mut self, range: &TimeRange, path: &str) {
        self.label(range.label.as_deref(), &self.paths.range_field(path, "label"));
        self.meta(range.meta.as_ref(), &self.paths.range_field(path, "meta"));
    }

    fn label(&mut self, label: Option<&str>, path: &str) {
        if let Some(label) = label
            && count(php::characters(label)) > self.limits.label_length
        {
            self.violate(
                ViolationCode::LabelTooLong,
                path,
                vec![("max", self.limits.label_length.into())],
            );
        }
    }

    fn meta(&mut self, meta: Option<&serde_json::Value>, path: &str) {
        // PHP's `?array`: a string, number or boolean can't be stored, nor read back from the cache.
        if meta.is_some_and(|meta| !php::is_array(meta)) {
            self.violate(ViolationCode::InvalidStructure, path, Vec::new());
            return;
        }
        if let Some(meta) = meta
            && count(php::json_length(meta)) > self.limits.meta_bytes
        {
            self.violate(
                ViolationCode::MetaTooLarge,
                path,
                vec![("max", self.limits.meta_bytes.into())],
            );
        }
    }

    fn violate(&mut self, code: ViolationCode, path: &str, params: Vec<(&str, Param)>) {
        let mut violation = Violation::new(code, path);
        for (name, value) in params {
            violation = violation.with(name, value);
        }
        self.violations.push(violation);
    }
}

fn count(length: usize) -> i64 {
    i64::try_from(length).unwrap_or(i64::MAX)
}

/// `12-24` or `12-24 – 12-26`.
fn when(window: &DateWindow) -> String {
    let (from, until) = window.bounds();
    let from = from.unwrap_or_default();
    match until {
        Some(until) if until != from => format!("{from} – {until}"),
        _ => from,
    }
}
