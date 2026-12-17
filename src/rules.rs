//! Request validation (the PHP `ValidOpeningHours` / `ValidTimeRange` rules).
//!
//! [`ValidOpeningHours`] and [`ValidTimeRange`] plug into `#[validate(...)]`. A Laravel Rust rule
//! rejects only its own field, with one message, so the rule objects report the first violation
//! on the field; [`valid_opening_hours`] and [`valid_time_range`] return every message, keyed the
//! way PHP's message bag keys them (`opening_hours.schedules.0.week.monday.1`).

use laravel::validation::{Field, InputValue, RuleError, ValidationRule};
use serde_json::{Map, Value};

use crate::enums::ViolationCode;
use crate::validation::{CalendarParser, ParseOptions, PathLabel, Violation};

/// Every violation of an opening-hours payload under its nested key
/// (`opening_hours.schedules.0.week.monday.1`), with a message that names the spot the way an
/// editor sees it. `display_name` names the attribute in a message about the payload as a whole
/// (defaults to `attribute`). Empty when it is valid.
#[must_use]
pub fn valid_opening_hours(
    attribute: &str,
    value: &Value,
    options: &ParseOptions,
    display_name: Option<&str>,
    locale: Option<&str>,
) -> Map<String, Value> {
    let mut bag = Map::new();
    if !value.is_object() && !value.is_array() {
        let subject = capitalize(display_name.unwrap_or(attribute));
        let message = Violation::new(ViolationCode::InvalidStructure, "").message(locale, Some(&subject));
        bag.insert(attribute.to_owned(), Value::Array(vec![Value::String(message)]));
        return bag;
    }
    for violation in CalendarParser::parse(value, options).violations {
        let key = if violation.path.is_empty() {
            attribute.to_owned()
        } else {
            format!("{attribute}.{}", violation.path)
        };
        let message = Value::String(violation.message(locale, None));
        let entry = bag.entry(key).or_insert_with(|| Value::Array(Vec::new()));
        if let Value::Array(messages) = entry
            && !messages.contains(&message)
        {
            messages.push(message);
        }
    }
    bag
}

/// The messages for one range (`"HH:MM-HH:MM"` or `{from, to, label?, capacity?}`), naming the
/// form field (`Lunch (end time): …`). Empty when it is valid.
#[must_use]
pub fn valid_time_range(
    attribute: &str,
    value: &Value,
    display_name: Option<&str>,
    locale: Option<&str>,
) -> Vec<String> {
    let name = capitalize(display_name.unwrap_or(attribute));
    let (_, violations) = CalendarParser::parse_range(value, attribute, &ParseOptions::default());
    violations
        .all()
        .iter()
        .map(|violation| {
            let relative = violation
                .path
                .get(attribute.len()..)
                .unwrap_or_default()
                .trim_start_matches('.');
            violation.message(locale, Some(&PathLabel::for_range(&name, relative, locale)))
        })
        .collect()
}

/// The PHP `ValidOpeningHours` rule, for `#[validate(...)]`:
///
/// ```ignore
/// #[laravel::input]
/// #[validate(anyone)]
/// pub struct SaveHours {
///     #[validate(required, ValidOpeningHours::new().merging())]
///     opening_hours: serde_json::Value,
/// }
/// ```
///
/// An invalid payload fails the field with its first violation's message (`Schedule 1, Monday,
/// range 2: …`); a value that isn't an object or a list fails with `invalid_structure`, naming the
/// field by its label.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ValidOpeningHours {
    merge_overlapping: bool,
    require_timezone: bool,
}

impl ValidOpeningHours {
    /// The rule with PHP's defaults: overlaps rejected, timezone optional.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            merge_overlapping: false,
            require_timezone: false,
        }
    }

    /// Merge overlapping ranges instead of rejecting them (PHP's `mergeOverlapping: true`).
    #[must_use]
    pub const fn merging(mut self) -> Self {
        self.merge_overlapping = true;
        self
    }

    /// A timezone must be given (PHP's `requireTimezone: true`).
    #[must_use]
    pub const fn requiring_timezone(mut self) -> Self {
        self.require_timezone = true;
        self
    }

    fn options(self) -> ParseOptions {
        ParseOptions {
            merge_overlapping: self.merge_overlapping,
            require_timezone: self.require_timezone,
            ..ParseOptions::default()
        }
    }

    /// The messages for `value` under `attribute`, as [`valid_opening_hours`] gives them.
    #[must_use]
    pub fn messages(&self, attribute: &str, value: &Value, locale: Option<&str>) -> Map<String, Value> {
        valid_opening_hours(attribute, value, &self.options(), None, locale)
    }
}

impl ValidationRule for ValidOpeningHours {
    #[allow(clippy::unused_async_trait_impl)] // The trait is async; the check does no I/O.
    async fn validate(&self, field: &Field<'_>) -> Result<(), RuleError> {
        let Some(value) = field.value else {
            return Ok(());
        };
        let options = self.options();
        let label = field.label();
        let bag = valid_opening_hours(field.name, &to_json(value), &options, Some(&label), None);
        match first_message(&bag) {
            Some(message) => Err(RuleError::invalid(message)),
            None => Ok(()),
        }
    }
}

/// The PHP `ValidTimeRange` rule, for `#[validate(...)]`: one range, `"HH:MM-HH:MM"` or
/// `{from, to, label?, capacity?}`. An invalid range fails the field with its first message,
/// naming the field by its label (`Lunch (end time): …`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ValidTimeRange;

impl ValidationRule for ValidTimeRange {
    #[allow(clippy::unused_async_trait_impl)] // The trait is async; the check does no I/O.
    async fn validate(&self, field: &Field<'_>) -> Result<(), RuleError> {
        let Some(value) = field.value else {
            return Ok(());
        };
        let label = field.label();
        match valid_time_range(field.name, &to_json(value), Some(&label), None)
            .into_iter()
            .next()
        {
            Some(message) => Err(RuleError::invalid(message)),
            None => Ok(()),
        }
    }
}

/// The first message of a bag, in key order of insertion.
fn first_message(bag: &Map<String, Value>) -> Option<String> {
    bag.values()
        .filter_map(Value::as_array)
        .flatten()
        .find_map(|message| message.as_str().map(str::to_owned))
}

/// The request input as JSON (`null` for a file).
fn to_json(value: &InputValue) -> Value {
    if let Some(flag) = value.as_bool() {
        Value::Bool(flag)
    } else if let Some(number) = value.as_number() {
        number
            .as_i64()
            .map(Value::from)
            .or_else(|| number.as_f64().map(Value::from))
            .unwrap_or(Value::Null)
    } else if let Some(text) = value.as_str() {
        Value::String(text.to_owned())
    } else if let Some(items) = value.as_array() {
        Value::Array(items.iter().map(to_json).collect())
    } else if let Some(object) = value.as_object() {
        Value::Object(
            object
                .iter()
                .map(|(key, value)| (key.clone(), to_json(value)))
                .collect(),
        )
    } else {
        Value::Null
    }
}

/// PHP's `ucfirst`.
fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
}
