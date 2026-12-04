//! Human labels for violation paths: `schedules.0.week.monday.1.from` → "Schedule 1, Monday,
//! range 2 (start time)".

use crate::enums::Weekday;
use crate::support::lang;

const TOP_LEVEL: [&str; 9] = [
    "timezone",
    "label",
    "meta",
    "key",
    "revision",
    "filters",
    "week",
    "schedules",
    "exceptions",
];
const RANGE_FIELDS: [(&str, &str); 5] = [
    ("from", "start_time"),
    ("to", "end_time"),
    ("capacity", "capacity"),
    ("label", "label"),
    ("meta", "meta"),
];
const SCHEDULE_FIELDS: [(&str, &str); 5] = [
    ("id", "id"),
    ("label", "label"),
    ("meta", "meta"),
    ("priority", "priority"),
    ("week", "week"),
];
const WINDOW_FIELDS: [(&str, &str); 3] = [
    ("from", "valid_from"),
    ("until", "valid_until"),
    ("recurrence", "recurrence"),
];
const EXCEPTION_FIELDS: [(&str, &str); 8] = [
    ("id", "id"),
    ("label", "label"),
    ("meta", "meta"),
    ("date", "date"),
    ("from", "start_date"),
    ("until", "end_date"),
    ("recurrence", "recurrence"),
    ("ranges", "ranges"),
];

/// Turns a violation path into the words an editor would use. Unknown paths come back as given.
pub struct PathLabel<'a> {
    locale: Option<&'a str>,
    parts: Vec<String>,
}

fn is_digits(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit())
}

fn number(value: &str) -> String {
    value
        .parse::<i64>()
        .map_or_else(|_| value.to_owned(), |number| number.saturating_add(1).to_string())
}

impl<'a> PathLabel<'a> {
    /// The label of `path` (the path itself when it isn't one this package produces).
    #[must_use]
    pub fn label(path: &str, locale: Option<&'a str>) -> String {
        Self {
            locale,
            parts: Vec::new(),
        }
        .resolve(path)
        .unwrap_or_else(|| path.to_owned())
    }

    /// The label of a path inside one range value, named `subject` (a form field's name).
    #[must_use]
    pub fn for_range(subject: &str, path: &str, locale: Option<&'a str>) -> String {
        let segments: Vec<&str> = if path.is_empty() {
            Vec::new()
        } else {
            path.split('.').collect()
        };
        Self {
            locale,
            parts: vec![subject.to_owned()],
        }
        .field(&segments, &RANGE_FIELDS)
        .unwrap_or_else(|| subject.to_owned())
    }

    fn resolve(&mut self, path: &str) -> Option<String> {
        if path.is_empty() {
            return Some(self.line("root", &[]));
        }
        let segments: Vec<&str> = path.split('.').collect();
        let (head, rest) = segments.split_first()?;
        match *head {
            "week" => self.week(rest),
            "schedules" => self.schedule(rest),
            "exceptions" => self.exception(rest),
            // The week-array format keys days at the top level.
            _ if !rest.is_empty() => {
                if Weekday::from_key(head).is_none() {
                    None
                } else {
                    self.day(head, rest, "root")
                }
            }
            _ if TOP_LEVEL.contains(head) => Some(self.line(&format!("top.{head}"), &[])),
            // A lone unknown top-level key is the week-array format's unknown weekday.
            _ => self.day(head, &[], "root"),
        }
    }

    fn week(&mut self, segments: &[&str]) -> Option<String> {
        match segments.split_first() {
            None => Some(self.finish(Some("top.week"))),
            Some((day, rest)) => self.day(day, rest, "top.week"),
        }
    }

    fn day(&mut self, key: &str, segments: &[&str], parent: &str) -> Option<String> {
        let Some(weekday) = Weekday::from_key(key) else {
            // An unknown weekday: the message names it, the label names where it sits.
            return Some(if self.parts.is_empty() {
                self.line(parent, &[])
            } else {
                self.finish(Some("fields.week"))
            });
        };
        self.parts.push(weekday.translated(self.locale, false));
        match segments.split_first() {
            None => Some(self.finish(None)),
            Some((position, rest)) => self.range(position, rest),
        }
    }

    fn range(&mut self, position: &str, segments: &[&str]) -> Option<String> {
        if !is_digits(position) {
            return None;
        }
        let line = self.line("range", &[("number", &number(position))]);
        self.parts.push(line);
        self.field(segments, &RANGE_FIELDS)
    }

    fn schedule(&mut self, segments: &[&str]) -> Option<String> {
        let Some((index, rest)) = segments.split_first() else {
            return Some(self.line("top.schedules", &[]));
        };
        if !is_digits(index) {
            return None;
        }
        let line = self.line("schedule", &[("number", &number(index))]);
        self.parts.push(line);
        match rest.first() {
            Some(&"week") if rest.len() > 1 => self.day(rest[1], &rest[2..], "top.week"),
            Some(&"window") => {
                if rest.len() == 1 {
                    Some(self.finish(Some("fields.window")))
                } else {
                    self.field(&rest[1..], &WINDOW_FIELDS)
                }
            }
            _ => self.field(rest, &SCHEDULE_FIELDS),
        }
    }

    fn exception(&mut self, segments: &[&str]) -> Option<String> {
        let Some((key, rest)) = segments.split_first() else {
            return Some(self.line("top.exceptions", &[]));
        };
        // Canonical input is a list; the week-array format keys exceptions by date.
        let line = if is_digits(key) {
            self.line("exception", &[("number", &number(key))])
        } else {
            self.line("exception_on", &[("date", key)])
        };
        self.parts.push(line);
        match rest.first() {
            Some(&"ranges") if rest.len() > 1 => self.range(rest[1], &rest[2..]),
            Some(next) if is_digits(next) => self.range(next, &rest[1..]),
            _ => self.field(rest, &EXCEPTION_FIELDS),
        }
    }

    fn field(&mut self, segments: &[&str], fields: &[(&str, &str)]) -> Option<String> {
        let [segment] = segments else {
            return segments.is_empty().then(|| self.finish(None));
        };
        let (_, field) = fields.iter().find(|(key, _)| key == segment)?;
        Some(self.finish(Some(&format!("fields.{field}"))))
    }

    fn finish(&self, field: Option<&str>) -> String {
        let label = self.parts.join(", ");
        let Some(field) = field else {
            return label;
        };
        let field = self.line(field, &[]);
        if label.is_empty() {
            field
        } else {
            format!("{label} ({field})")
        }
    }

    fn line(&self, key: &str, replace: &[(&str, &str)]) -> String {
        lang::line(&format!("validation.labels.{key}"), replace, self.locale)
    }
}
