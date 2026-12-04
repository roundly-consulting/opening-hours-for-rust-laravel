//! The weekday-keyed "week array" format, translated to the canonical shape.

use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Map, Value};

use crate::enums::{ViolationCode, Weekday};
use crate::support::php::{self, Key};
use crate::validation::{CalendarParser, Param, ParseOptions, ParseResult, Violation, ViolationList};

use super::parser::RANGE_STRING;

static EXCEPTION_SPAN: LazyLock<Regex> = LazyLock::new(|| php::regex(r"(?i)[ \t\n\x0B\x0C\r]+to[ \t\n\x0B\x0C\r]+"));
static RANGE_FIELD: LazyLock<Regex> = LazyLock::new(|| php::regex(r"(\.[0-9]+)\.(from|to)$"));

/// Parses the popular weekday-keyed format:
/// `{"monday": ["09:00-12:00", {"hours": "13:00-18:00", "data": "…"}], "exceptions":
/// {"2026-12-24": [], "12-25": {"data": "Christmas"}, "2026-12-27 to 2026-12-30": […]},
/// "timezone": "…"}`. `filters` is rejected, `overflow` ignored. Violations point at the
/// week-array keys.
pub struct WeekArrayParser;

impl WeekArrayParser {
    /// Parses and validates `input`.
    #[must_use]
    pub fn parse(input: &Value, options: &ParseOptions) -> ParseResult {
        let Some(entries) = php::entries(input) else {
            return CalendarParser::parse(input, options);
        };
        let mut violations: Vec<Violation> = Vec::new();
        let mut week = Map::new();
        let mut exceptions: Vec<Value> = Vec::new();
        let mut timezone: Option<Value> = None;
        let mut path_map: Vec<(String, String)> = Vec::new();

        for (key, value) in entries {
            let key = key.text();
            match key.as_str() {
                "filters" => {
                    violations.push(
                        Violation::new(ViolationCode::UnsupportedWeekArrayFeature, "filters")
                            .with("feature", "filters"),
                    );
                }
                "overflow" => {}
                "timezone" => timezone = Some(value.clone()),
                "exceptions" => {
                    let Some(items) = php::entries(value) else {
                        violations.push(Violation::new(ViolationCode::InvalidStructure, "exceptions"));
                        continue;
                    };
                    for (when, item) in items {
                        let index = exceptions.len();
                        exceptions.push(exception(&when.text(), item));
                        path_map.push((format!("exceptions.{index}"), format!("exceptions.{when}")));
                    }
                }
                _ => {
                    if Weekday::from_key(&key).is_none() {
                        violations
                            .push(Violation::new(ViolationCode::UnknownWeekday, &key).with("value", key.as_str()));
                        continue;
                    }
                    let (ranges, _) = day(value, true);
                    // PHP keys the canonical week by the same (int-normalised) key.
                    week.insert(Key::of(&key).text(), Value::Array(ranges));
                    path_map.push((format!("week.{key}"), key.clone()));
                }
            }
        }

        let mut canonical = Map::new();
        canonical.insert("week".to_owned(), Value::Object(week));
        canonical.insert("exceptions".to_owned(), Value::Array(exceptions));
        if let Some(timezone) = timezone {
            canonical.insert("timezone".to_owned(), timezone);
        }
        let result = CalendarParser::parse(&Value::Object(canonical), options);
        let mapped = result.violations.into_iter().map(|violation| {
            let params = violation
                .params
                .iter()
                .map(|(name, value)| {
                    // An overlap names its counterpart by path too: point it at the week-array key.
                    if name == "other" {
                        (
                            name.clone(),
                            Param::Text(week_array_path(&value.to_string(), &path_map)),
                        )
                    } else {
                        (name.clone(), value.clone())
                    }
                })
                .collect();
            Violation {
                code: violation.code,
                path: week_array_path(&violation.path, &path_map),
                params,
            }
        });
        violations.extend(mapped);
        ParseResult {
            data: result.data,
            violations: ViolationList::new(violations),
        }
    }
}

/// `[ranges, data]` of one day (or exception) value.
fn day(value: &Value, inherit: bool) -> (Vec<Value>, Option<Value>) {
    if !php::is_array(value) {
        return (
            vec![if value.is_string() {
                range(value, None)
            } else {
                value.clone()
            }],
            None,
        );
    }
    let data = php::field(value, "data").cloned();
    let range_data = if inherit { data.clone() } else { None };
    if let Some(hours) = php::get(value, "hours") {
        let list: Vec<&Value> = match php::entries(hours) {
            Some(entries) => entries.into_iter().map(|(_, item)| item).collect(),
            None => vec![hours],
        };
        return (
            list.into_iter().map(|item| range(item, range_data.as_ref())).collect(),
            data,
        );
    }
    let ranges = php::entries(value)
        .unwrap_or_default()
        .into_iter()
        .filter(|(key, _)| !key.is("data"))
        .map(|(_, item)| range(item, range_data.as_ref()))
        .collect();
    (ranges, data)
}

fn range(value: &Value, day_data: Option<&Value>) -> Value {
    let mut data = day_data.cloned();
    let mut value = value;
    if php::is_array(value)
        && let Some(hours) = php::get(value, "hours")
    {
        data = php::field(value, "data").cloned().or(data);
        value = hours;
    }
    let Value::String(text) = value else {
        return value.clone();
    };
    let Some(captures) = RANGE_STRING.captures(text) else {
        return value.clone();
    };
    let mut map = Map::new();
    map.insert(
        "from".to_owned(),
        Value::String(captures.get(1).map_or("", |m| m.as_str()).to_owned()),
    );
    map.insert(
        "to".to_owned(),
        Value::String(captures.get(2).map_or("", |m| m.as_str()).to_owned()),
    );
    map.insert(
        "label".to_owned(),
        data.clone().filter(Value::is_string).unwrap_or(Value::Null),
    );
    map.insert("meta".to_owned(), data.filter(php::is_array).unwrap_or(Value::Null));
    Value::Object(map)
}

fn exception(when: &str, value: &Value) -> Value {
    let parts: Vec<&str> = EXCEPTION_SPAN.split(php::trim(when)).collect();
    let mut map = Map::new();
    if let [from, until] = parts.as_slice() {
        map.insert("from".to_owned(), Value::String((*from).to_owned()));
        map.insert("until".to_owned(), Value::String((*until).to_owned()));
    } else {
        map.insert("date".to_owned(), Value::String(when.to_owned()));
    }
    let (ranges, data) = day(value, false);
    map.insert("ranges".to_owned(), Value::Array(ranges));
    map.insert(
        "label".to_owned(),
        data.clone().filter(Value::is_string).unwrap_or(Value::Null),
    );
    map.insert("meta".to_owned(), data.filter(php::is_array).unwrap_or(Value::Null));
    Value::Object(map)
}

fn week_array_path(path: &str, path_map: &[(String, String)]) -> String {
    for (canonical, prefix) in path_map {
        if path == canonical || path.starts_with(&format!("{canonical}.")) {
            let mut rest = &path[canonical.len()..];
            if canonical.starts_with("exceptions.") && rest.starts_with(".ranges") {
                rest = &rest[".ranges".len()..];
            }
            // Week-array ranges are strings; point at the range, not the synthesised from/to
            // (only after a range index: an exception span's `from` is a real bound).
            return format!("{prefix}{}", RANGE_FIELD.replace(rest, "$1"));
        }
    }
    path.to_owned()
}
