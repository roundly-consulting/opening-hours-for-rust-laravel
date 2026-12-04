//! The canonical (untrusted) JSON shape → [`CalendarData`], every structural problem with its
//! exact input path; then the semantic [`DefinitionValidator`].

use std::collections::BTreeMap;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use crate::data::{CalendarData, ExceptionData, ScheduleData, WeekData};
use crate::enums::{Recurrence, ViolationCode, Weekday};
use crate::support::php::{self, Key};
use crate::support::timezone;
use crate::validation::{
    DefinitionValidator, ParseOptions, ParseResult, Paths, RangeNormalizer, Violation, ViolationList,
};
use crate::values::{AbsoluteWindow, DateWindow, LocalDate, MonthDay, Time, TimeRange, YearlyWindow};

pub(crate) static RANGE_STRING: LazyLock<Regex> = LazyLock::new(|| php::regex(r"^\s*(\S+?)\s*(?:-|–)\s*(\S+)\s*$"));

#[derive(Clone, Copy, PartialEq, Eq)]
enum Bound {
    Absolute,
    Yearly,
}

/// Parses the canonical shape:
/// `{timezone?, label?, meta?, week?, schedules?: [{week, window?, priority?, label?, meta?, id?}],
/// exceptions?: [{date | from, until?, recurrence?, ranges?, label?, meta?, id?}]}`.
/// Nothing past this parser ever sees a JSON shape.
pub struct CalendarParser {
    options: ParseOptions,
    trusted: bool,
    violations: Vec<Violation>,
    paths: Paths,
}

impl CalendarParser {
    /// Parses and validates `input`.
    #[must_use]
    pub fn parse(input: &Value, options: &ParseOptions) -> ParseResult {
        Self::new(*options, false).run(input)
    }

    /// Parses a payload this package produced itself (the cache): structural checks only.
    #[must_use]
    pub fn parse_trusted(input: &Value) -> ParseResult {
        Self::new(ParseOptions::default(), true).run(input)
    }

    /// Parses one range — `"HH:MM-HH:MM"` or `{from, to, label?, capacity?, meta?}` — and checks
    /// it against the label and meta limits a save applies.
    #[must_use]
    pub fn parse_range(value: &Value, path: &str, options: &ParseOptions) -> (Option<TimeRange>, ViolationList) {
        let mut parser = Self::new(*options, false);
        let range = parser.range(value, path);
        let violations = ViolationList::new(std::mem::take(&mut parser.violations));
        match &range {
            None => (range, violations),
            Some(parsed) => {
                let extra = DefinitionValidator::validate_range(parsed, path, &options.limits);
                (range, violations.merge(extra))
            }
        }
    }

    fn new(options: ParseOptions, trusted: bool) -> Self {
        Self {
            options,
            trusted,
            violations: Vec::new(),
            paths: Paths::default(),
        }
    }

    fn run(mut self, input: &Value) -> ParseResult {
        if !php::is_array(input) {
            self.violate(ViolationCode::InvalidStructure, "", Vec::new());
            return ParseResult {
                data: None,
                violations: ViolationList::new(self.violations),
            };
        }
        let timezone = self.timezone(php::get(input, "timezone"));
        let label = self.optional_string(input, "label", "label");
        let meta = self.meta(input, "meta", "meta");
        let revision = php::field(input, "revision").and_then(php::int);

        let mut schedules: Vec<ScheduleData> = Vec::new();
        if let Some(week) = php::field(input, "week")
            && let Some(week) = self.week(week, "week", 0)
        {
            self.paths.schedules.insert(0, "week".to_owned());
            schedules.push(ScheduleData::new(week));
        }
        if let Some(raw) = php::field(input, "schedules") {
            let limit = self.options.limits.schedules;
            for (key, item) in self.list(raw, "schedules", limit) {
                let path = format!("schedules.{key}");
                if let Some(schedule) = self.schedule(item, &path, schedules.len()) {
                    self.paths.schedules.insert(schedules.len(), path);
                    schedules.push(schedule);
                }
            }
        }

        let mut exceptions: Vec<ExceptionData> = Vec::new();
        if let Some(raw) = php::field(input, "exceptions") {
            let limit = self.options.limits.exceptions;
            for (key, item) in self.list(raw, "exceptions", limit) {
                let path = format!("exceptions.{key}");
                if let Some(exception) = self.exception(item, &path, exceptions.len()) {
                    self.paths.exceptions.insert(exceptions.len(), path);
                    exceptions.push(exception);
                }
            }
        }

        let mut data = CalendarData {
            timezone,
            label,
            schedules,
            exceptions,
            meta,
            revision,
        };
        if self.options.merge_overlapping {
            data = RangeNormalizer::normalize(&data);
            // Merged ranges no longer line up with input positions; report on the day instead.
            self.paths.by_day = true;
        }

        let mut violations = ViolationList::new(std::mem::take(&mut self.violations));
        if !self.trusted {
            violations = violations.merge(DefinitionValidator::validate_with(
                &data,
                &self.paths,
                &self.options.limits,
            ));
        }
        ParseResult {
            data: Some(data),
            violations,
        }
    }

    fn timezone(&mut self, value: Option<&Value>) -> Option<String> {
        match value {
            None | Some(Value::Null) => {}
            Some(Value::String(name)) if name.is_empty() => {}
            Some(Value::String(name)) if timezone::is_valid(name) => return Some(name.clone()),
            Some(other) => {
                self.violate(
                    ViolationCode::InvalidTimezone,
                    "timezone",
                    vec![("value", php::describe(other).into())],
                );
                return None;
            }
        }
        if self.options.require_timezone {
            self.violate(ViolationCode::TimezoneRequired, "timezone", Vec::new());
        }
        None
    }

    fn list<'a>(&mut self, value: &'a Value, path: &str, limit: i64) -> Vec<(Key, &'a Value)> {
        let Some(entries) = php::entries(value) else {
            self.violate(ViolationCode::InvalidStructure, path, Vec::new());
            return Vec::new();
        };
        if i64::try_from(entries.len()).unwrap_or(i64::MAX) > limit {
            self.violate(ViolationCode::LimitExceeded, path, vec![("limit", limit.into())]);
            return Vec::new();
        }
        entries
    }

    fn schedule(&mut self, raw: &Value, path: &str, index: usize) -> Option<ScheduleData> {
        if !php::is_array(raw) {
            self.violate(ViolationCode::InvalidStructure, path, Vec::new());
            return None;
        }
        let before = self.violations.len();
        let id = self.id(raw, path);
        let label = self.optional_string(raw, "label", &format!("{path}.label"));
        let meta = self.meta(raw, "meta", &format!("{path}.meta"));
        let priority = self.priority(php::field(raw, "priority"), &format!("{path}.priority"));
        let (window_ok, window) = self.window(
            php::field(raw, "window"),
            &format!("{path}.window"),
            "from",
            "until",
            true,
        );
        let empty = Value::Array(Vec::new());
        let week = self.week(
            php::field(raw, "week").unwrap_or(&empty),
            &format!("{path}.week"),
            index,
        );

        let dropped = self.violations.len() > before && self.only_structural(before);
        let (true, Some(week), Some(priority), false) = (window_ok, week, priority, dropped) else {
            return None;
        };
        Some(ScheduleData {
            week,
            window,
            priority,
            label,
            meta,
            id,
        })
    }

    /// A schedule/exception whose own fields (not its ranges) failed is dropped rather than
    /// half-built, so it cannot cause misleading follow-up violations.
    fn only_structural(&self, before: usize) -> bool {
        self.violations.iter().skip(before).any(|violation| {
            violation.code == ViolationCode::InvalidStructure
                && !violation.path.contains(".week.")
                && !violation.path.contains(".ranges.")
        })
    }

    fn exception(&mut self, raw: &Value, path: &str, index: usize) -> Option<ExceptionData> {
        if !php::is_array(raw) {
            self.violate(ViolationCode::InvalidStructure, path, Vec::new());
            return None;
        }
        let has_date = php::isset(raw, "date");
        let has_range = php::isset(raw, "from") || php::isset(raw, "until");
        if has_date && has_range {
            self.violate(ViolationCode::InvalidStructure, &format!("{path}.date"), Vec::new());
            return None;
        }
        if !has_date && !php::isset(raw, "from") {
            let field = if has_range { "from" } else { "date" };
            self.violate(ViolationCode::InvalidStructure, &format!("{path}.{field}"), Vec::new());
            return None;
        }

        let before = self.violations.len();
        let id = self.id(raw, path);
        let label = self.optional_string(raw, "label", &format!("{path}.label"));
        let meta = self.meta(raw, "meta", &format!("{path}.meta"));

        let recurrence = php::field(raw, "recurrence");
        let (from, until, from_key, until_key) = if has_date {
            let date = php::field(raw, "date");
            (date, date, "date", "date")
        } else {
            let from = php::field(raw, "from");
            let until_set = php::isset(raw, "until");
            let until = if until_set { php::field(raw, "until") } else { from };
            (from, until, "from", if until_set { "until" } else { "from" })
        };
        let (window_ok, window) = self.window_parts(from, until, recurrence, path, from_key, until_key, false);

        let mut ranges: Vec<TimeRange> = Vec::new();
        let ranges_path = format!("{path}.ranges");
        match php::field(raw, "ranges") {
            None => {}
            Some(value) => match php::entries(value) {
                None => self.violate(ViolationCode::InvalidStructure, &ranges_path, Vec::new()),
                Some(entries) => {
                    let limit = self.options.limits.ranges_per_day;
                    if i64::try_from(entries.len()).unwrap_or(i64::MAX) > limit {
                        self.violate(
                            ViolationCode::LimitExceeded,
                            &ranges_path,
                            vec![("limit", limit.into())],
                        );
                    } else {
                        for (key, item) in entries {
                            let range_path = format!("{ranges_path}.{key}");
                            if let Some(range) = self.range(item, &range_path) {
                                self.paths.exception_ranges.insert((index, ranges.len()), range_path);
                                ranges.push(range);
                            }
                        }
                    }
                }
            },
        }

        let dropped = self.violations.len() > before && self.only_structural(before);
        let (true, Some(window), false) = (window_ok, window, dropped) else {
            return None;
        };
        Some(ExceptionData {
            window,
            ranges,
            label,
            meta,
            id,
        })
    }

    /// A schedule's `window`: `[ok, window]`, `None` meaning "no window".
    fn window(
        &mut self,
        raw: Option<&Value>,
        path: &str,
        from_key: &str,
        until_key: &str,
        allow_open: bool,
    ) -> (bool, Option<DateWindow>) {
        let Some(raw) = raw else {
            return (true, None);
        };
        if php::is_array(raw) && php::count(raw) == 0 {
            return (true, None);
        }
        if !php::is_array(raw) {
            self.violate(ViolationCode::InvalidStructure, path, Vec::new());
            return (false, None);
        }
        let from = php::field(raw, "from");
        let until = php::field(raw, "until");
        let recurrence = php::field(raw, "recurrence");
        self.window_parts(from, until, recurrence, path, from_key, until_key, allow_open)
    }

    #[allow(clippy::too_many_arguments)]
    fn window_parts(
        &mut self,
        from: Option<&Value>,
        until: Option<&Value>,
        recurrence_raw: Option<&Value>,
        path: &str,
        from_key: &str,
        until_key: &str,
        allow_open: bool,
    ) -> (bool, Option<DateWindow>) {
        let prefix = if path.is_empty() {
            String::new()
        } else {
            format!("{path}.")
        };

        let mut recurrence = None;
        if let Some(raw) = recurrence_raw {
            recurrence = raw.as_str().and_then(Recurrence::from_value);
            if recurrence.is_none() {
                self.violate(
                    ViolationCode::InvalidStructure,
                    &format!("{prefix}recurrence"),
                    Vec::new(),
                );
                return (false, None);
            }
        }

        if from.is_none() && until.is_none() {
            if recurrence == Some(Recurrence::Yearly) {
                self.violate(ViolationCode::YearlyWindowUnbounded, path, Vec::new());
                return (false, None);
            }
            return (true, None);
        }

        let from_kind = from.and_then(|value| self.bound_kind(value, &format!("{prefix}{from_key}")));
        let until_kind = match until {
            None => None,
            Some(value) if Some(value) == from && until_key == from_key => from_kind,
            Some(value) => self.bound_kind(value, &format!("{prefix}{until_key}")),
        };
        if (from.is_some() && from_kind.is_none()) || (until.is_some() && until_kind.is_none()) {
            return (false, None);
        }

        let mut kinds: Vec<Bound> = Vec::new();
        for kind in [from_kind, until_kind].into_iter().flatten() {
            if !kinds.contains(&kind) {
                kinds.push(kind);
            }
        }
        if kinds.len() > 1 {
            self.violate(ViolationCode::RecurrenceMismatch, path, Vec::new());
            return (false, None);
        }
        let inferred = if kinds.first() == Some(&Bound::Yearly) {
            Recurrence::Yearly
        } else {
            Recurrence::None
        };
        if recurrence.is_some_and(|given| given != inferred) {
            self.violate(
                ViolationCode::RecurrenceMismatch,
                &format!("{prefix}recurrence"),
                Vec::new(),
            );
            return (false, None);
        }

        let from_text = from.and_then(Value::as_str);
        let until_text = until.and_then(Value::as_str);
        if inferred == Recurrence::Yearly {
            let (Some(from), Some(until)) = (from_text, until_text) else {
                self.violate(ViolationCode::YearlyWindowUnbounded, path, Vec::new());
                return (false, None);
            };
            return match (MonthDay::parse(from), MonthDay::parse(until)) {
                (Ok(from), Ok(until)) => (true, Some(DateWindow::Yearly(YearlyWindow::new(from, until)))),
                _ => (false, None),
            };
        }

        if !allow_open && (from_text.is_none() || until_text.is_none()) {
            self.violate(ViolationCode::InvalidStructure, path, Vec::new());
            return (false, None);
        }
        let from_date = from_text.and_then(|text| LocalDate::parse(text).ok());
        let until_date = until_text.and_then(|text| LocalDate::parse(text).ok());
        if let (Some(start), Some(end)) = (from_date, until_date)
            && end < start
        {
            self.violate(
                ViolationCode::WindowInverted,
                path,
                vec![
                    ("from", from_text.unwrap_or_default().into()),
                    ("until", until_text.unwrap_or_default().into()),
                ],
            );
            return (false, None);
        }
        match AbsoluteWindow::new(from_date, until_date) {
            Ok(window) => (true, Some(DateWindow::Absolute(window))),
            Err(_) => (false, None),
        }
    }

    fn bound_kind(&mut self, value: &Value, path: &str) -> Option<Bound> {
        let Value::String(text) = value else {
            self.violate(
                ViolationCode::InvalidDate,
                path,
                vec![("value", php::describe(value).into())],
            );
            return None;
        };
        if crate::values::is_month_day_shape(text) {
            if !MonthDay::is_valid(text) {
                self.violate(
                    ViolationCode::InvalidMonthDay,
                    path,
                    vec![("value", text.as_str().into())],
                );
                return None;
            }
            return Some(Bound::Yearly);
        }
        if !LocalDate::is_valid(text) {
            self.violate(ViolationCode::InvalidDate, path, vec![("value", text.as_str().into())]);
            return None;
        }
        Some(Bound::Absolute)
    }

    fn week(&mut self, raw: &Value, path: &str, schedule_index: usize) -> Option<WeekData> {
        self.paths.weeks.insert(schedule_index, path.to_owned());
        let Some(entries) = php::entries(raw) else {
            self.violate(ViolationCode::InvalidStructure, path, Vec::new());
            return None;
        };
        let mut ranges: BTreeMap<i64, Vec<TimeRange>> = BTreeMap::new();
        for (key, day_raw) in entries {
            let day_path = format!("{path}.{key}");
            let weekday = match &key {
                Key::Int(iso) => Weekday::from_iso(*iso),
                Key::Str(text) => Weekday::from_key(text),
            };
            let Some(weekday) = weekday else {
                self.violate(
                    ViolationCode::UnknownWeekday,
                    &day_path,
                    vec![("value", key.text().into())],
                );
                continue;
            };
            let single;
            let day_raw = match day_raw {
                Value::Null => continue,
                Value::String(_) => {
                    single = Value::Array(vec![day_raw.clone()]);
                    &single
                }
                other => other,
            };
            let Some(items) = php::entries(day_raw) else {
                self.violate(ViolationCode::InvalidStructure, &day_path, Vec::new());
                continue;
            };
            let limit = self.options.limits.ranges_per_day;
            if i64::try_from(items.len()).unwrap_or(i64::MAX) > limit {
                self.violate(ViolationCode::LimitExceeded, &day_path, vec![("limit", limit.into())]);
                continue;
            }
            let iso = weekday.iso();
            self.paths.schedule_days.insert((schedule_index, iso), day_path.clone());
            for (k, range_raw) in items {
                let range_path = format!("{day_path}.{k}");
                if let Some(range) = self.range(range_raw, &range_path) {
                    let day = ranges.entry(iso).or_default();
                    self.paths
                        .schedule_ranges
                        .insert((schedule_index, iso, day.len()), range_path);
                    day.push(range);
                }
            }
        }
        Some(WeekData::new(ranges))
    }

    fn range(&mut self, raw: &Value, path: &str) -> Option<TimeRange> {
        let mut label = None;
        let mut capacity = None;
        let mut meta = None;
        let (from, to, from_path, to_path) = match raw {
            Value::String(text) => {
                let Some(captures) = RANGE_STRING.captures(text) else {
                    self.violate(ViolationCode::InvalidTime, path, vec![("value", text.as_str().into())]);
                    return None;
                };
                let from = captures.get(1).map_or("", |m| m.as_str()).to_owned();
                let to = captures.get(2).map_or("", |m| m.as_str()).to_owned();
                (from, to, path.to_owned(), path.to_owned())
            }
            Value::Object(_) | Value::Array(_) => {
                let from_path = format!("{path}.from");
                let to_path = format!("{path}.to");
                let (Some(Value::String(from)), Some(Value::String(to))) =
                    (php::field(raw, "from"), php::field(raw, "to"))
                else {
                    let from_is_string = matches!(php::field(raw, "from"), Some(Value::String(_)));
                    let target = if from_is_string { &to_path } else { &from_path };
                    self.violate(ViolationCode::InvalidStructure, target, Vec::new());
                    return None;
                };
                label = self.optional_string(raw, "label", &format!("{path}.label"));
                meta = self.meta(raw, "meta", &format!("{path}.meta"));
                if let Some(value) = php::field(raw, "capacity") {
                    match php::int(value) {
                        Some(int) if (1..=1000).contains(&int) => capacity = Some(int),
                        _ => {
                            self.violate(
                                ViolationCode::InvalidCapacity,
                                &format!("{path}.capacity"),
                                vec![("min", 1.into()), ("max", 1000.into())],
                            );
                            return None;
                        }
                    }
                }
                (from.clone(), to.clone(), from_path, to_path)
            }
            _ => {
                self.violate(ViolationCode::InvalidStructure, path, Vec::new());
                return None;
            }
        };

        let mut valid = true;
        for (value, value_path) in [(&from, &from_path), (&to, &to_path)] {
            // A string range is one value: report it once, not once per half.
            if !Time::is_valid(value) && (valid || from_path != to_path) {
                self.violate(
                    ViolationCode::InvalidTime,
                    value_path,
                    vec![("value", value.as_str().into())],
                );
                valid = false;
            }
        }
        if !valid {
            return None;
        }
        if from == "24:00" {
            self.violate(ViolationCode::StartAt24, &from_path, Vec::new());
            return None;
        }
        if from == to {
            self.violate(
                ViolationCode::EmptyRange,
                path,
                vec![("value", format!("{from}-{to}").into())],
            );
            return None;
        }
        let (Ok(start), Ok(end)) = (Time::parse(&from), Time::parse(&to)) else {
            return None;
        };
        TimeRange::new(start, end, label, capacity, meta).ok()
    }

    fn id(&mut self, raw: &Value, path: &str) -> Option<i64> {
        let value = php::field(raw, "id")?;
        match php::int(value) {
            Some(id) if id >= 1 => Some(id),
            _ => {
                self.violate(ViolationCode::InvalidStructure, &format!("{path}.id"), Vec::new());
                None
            }
        }
    }

    fn priority(&mut self, value: Option<&Value>, path: &str) -> Option<i64> {
        let Some(value) = value else {
            return Some(0);
        };
        match php::int(value) {
            Some(priority) if (-1000..=1000).contains(&priority) => Some(priority),
            _ => {
                self.violate(
                    ViolationCode::InvalidPriority,
                    path,
                    vec![("min", (-1000).into()), ("max", 1000.into())],
                );
                None
            }
        }
    }

    fn optional_string(&mut self, raw: &Value, key: &str, path: &str) -> Option<String> {
        match php::field(raw, key) {
            None => None,
            Some(Value::String(text)) => Some(text.clone()),
            Some(_) => {
                self.violate(ViolationCode::InvalidStructure, path, Vec::new());
                None
            }
        }
    }

    fn meta(&mut self, raw: &Value, key: &str, path: &str) -> Option<Value> {
        let value = php::field(raw, key)?;
        if !php::is_array(value) {
            self.violate(ViolationCode::InvalidStructure, path, Vec::new());
            return None;
        }
        Some(php::normalize(value))
    }

    fn violate(&mut self, code: ViolationCode, path: &str, params: Vec<(&str, crate::validation::Param)>) {
        let mut violation = Violation::new(code, path);
        for (name, value) in params {
            violation = violation.with(name, value);
        }
        self.violations.push(violation);
    }
}
