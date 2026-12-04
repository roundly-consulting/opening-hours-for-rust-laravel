//! Request validation (the PHP `ValidOpeningHours` / `ValidTimeRange` rules). Laravel Rust has
//! no rule objects to plug into a validator, so these return the messages the PHP rules add,
//! keyed the way PHP's message bag keys them.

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

/// PHP's `ucfirst`.
fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
}
