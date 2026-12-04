//! How the PHP twin reads untrusted input: a JSON document decoded into PHP arrays. Objects and
//! lists are both arrays, numeric string keys become integers, an empty object is an empty list,
//! and a value's "string" form is PHP's. These helpers reproduce exactly what the twin's parser
//! sees, so both reject the same payloads with the same paths and parameters.

use std::fmt;

use regex::Regex;
use serde_json::{Map, Value};

/// A PHP array key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Key {
    Int(i64),
    Str(String),
}

impl Key {
    /// A JSON object key as PHP stores it: a canonical decimal integer becomes an integer.
    pub(crate) fn of(key: &str) -> Self {
        let canonical = match key.as_bytes() {
            [b'0'] => true,
            [b'-', b'1'..=b'9', rest @ ..] | [b'1'..=b'9', rest @ ..] => rest.iter().all(u8::is_ascii_digit),
            _ => false,
        };
        match key.parse::<i64>() {
            Ok(int) if canonical => Self::Int(int),
            _ => Self::Str(key.to_owned()),
        }
    }

    /// The key's string form.
    pub(crate) fn text(&self) -> String {
        match self {
            Self::Int(int) => int.to_string(),
            Self::Str(text) => text.clone(),
        }
    }

    pub(crate) fn is(&self, name: &str) -> bool {
        matches!(self, Self::Str(text) if text == name)
    }
}

impl fmt::Display for Key {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.text())
    }
}

/// Whether the value is a PHP array (a JSON object or list).
pub(crate) const fn is_array(value: &Value) -> bool {
    matches!(value, Value::Object(_) | Value::Array(_))
}

/// The entries of a PHP array, in order (`None` for anything else). Duplicate keys keep the
/// position of the first and the value of the last, as PHP's decoder does.
pub(crate) fn entries(value: &Value) -> Option<Vec<(Key, &Value)>> {
    match value {
        Value::Array(list) => Some(
            list.iter()
                .enumerate()
                .map(|(index, item)| (Key::Int(i64::try_from(index).unwrap_or(i64::MAX)), item))
                .collect(),
        ),
        Value::Object(map) => {
            let mut entries: Vec<(Key, &Value)> = Vec::with_capacity(map.len());
            for (key, item) in map {
                let key = Key::of(key);
                if let Some(entry) = entries.iter_mut().find(|(existing, _)| *existing == key) {
                    entry.1 = item;
                } else {
                    entries.push((key, item));
                }
            }
            Some(entries)
        }
        _ => None,
    }
}

/// `$array[$key]` (`None` when absent or the value isn't an array).
pub(crate) fn get<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    let wanted = Key::of(key);
    entries(value)?
        .into_iter()
        .find(|(entry, _)| *entry == wanted)
        .map(|(_, item)| item)
}

/// `$array[$key] ?? null`, as an optional value (null counts as absent).
pub(crate) fn field<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    get(value, key).filter(|item| !item.is_null())
}

/// `isset($array[$key])`.
pub(crate) fn isset(value: &Value, key: &str) -> bool {
    field(value, key).is_some()
}

/// `count($array)`.
pub(crate) fn count(value: &Value) -> usize {
    entries(value).map_or(0, |entries| entries.len())
}

/// The integer PHP's decoder produced, if the value is one (a JSON integer that fits).
pub(crate) fn int(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number.as_i64(),
        _ => None,
    }
}

/// `is_scalar($value)`.
pub(crate) const fn is_scalar(value: &Value) -> bool {
    matches!(value, Value::Bool(_) | Value::Number(_) | Value::String(_))
}

/// `(string) $value` of a scalar.
pub(crate) fn string_of(value: &Value) -> String {
    match value {
        Value::Bool(true) => "1".to_owned(),
        Value::String(text) => text.clone(),
        Value::Number(number) => number.as_i64().map_or_else(
            || number.as_f64().map_or_else(|| number.to_string(), float_string),
            |int| int.to_string(),
        ),
        _ => String::new(),
    }
}

fn float_string(float: f64) -> String {
    if float.is_finite() && float.fract() == 0.0 && float.abs() < 1e15 {
        format!("{float:.0}")
    } else {
        float.to_string()
    }
}

/// `is_scalar($value) ? (string) $value : get_debug_type($value)`.
pub(crate) fn describe(value: &Value) -> String {
    if is_scalar(value) {
        return string_of(value);
    }
    match value {
        Value::Null => "null".to_owned(),
        _ => "array".to_owned(),
    }
}

/// The value as PHP would hold it after decoding: an object with the keys `0 … n−1` in order is
/// a list (and `{}` an empty list), everywhere inside it.
pub(crate) fn normalize(value: &Value) -> Value {
    match value {
        Value::Array(list) => Value::Array(list.iter().map(normalize).collect()),
        Value::Object(_) => {
            let entries = entries(value).unwrap_or_default();
            let sequential = entries
                .iter()
                .enumerate()
                .all(|(index, (key, _))| *key == Key::Int(i64::try_from(index).unwrap_or(-1)));
            if sequential {
                Value::Array(entries.into_iter().map(|(_, item)| normalize(item)).collect())
            } else {
                let mut map = Map::new();
                for (key, item) in entries {
                    map.insert(key.text(), normalize(item));
                }
                Value::Object(map)
            }
        }
        other => other.clone(),
    }
}

/// The byte length of PHP's `json_encode($value)` with default flags: slashes and every
/// non-ASCII character escaped.
pub(crate) fn json_length(value: &Value) -> usize {
    match value {
        Value::Null | Value::Bool(true) => 4,
        Value::Bool(false) => 5,
        Value::Number(number) => number.to_string().len(),
        Value::String(text) => string_length(text),
        Value::Array(list) => 2 + list.iter().map(json_length).sum::<usize>() + list.len().saturating_sub(1),
        Value::Object(map) => {
            2 + map
                .iter()
                .map(|(key, item)| string_length(key) + 1 + json_length(item))
                .sum::<usize>()
                + map.len().saturating_sub(1)
        }
    }
}

fn string_length(text: &str) -> usize {
    2 + text
        .chars()
        .map(|character| match character {
            '"' | '\\' | '/' | '\u{8}' | '\u{c}' | '\n' | '\r' | '\t' => 2,
            character if u32::from(character) < 0x20 => 6,
            character if character.is_ascii() => 1,
            character => 6 * character.len_utf16(),
        })
        .sum::<usize>()
}

/// PHP's `trim()`: spaces, tabs, newlines, carriage returns, NUL and vertical tabs.
pub(crate) fn trim(value: &str) -> &str {
    value.trim_matches([' ', '\t', '\n', '\r', '\0', '\u{b}'])
}

/// The value without one final `\n`: PHP's `$` matches before it.
pub(crate) fn without_final_newline(value: &str) -> &str {
    value.strip_suffix('\n').unwrap_or(value)
}

/// `mb_strlen()`: characters, not bytes.
pub(crate) fn characters(value: &str) -> usize {
    value.chars().count()
}

/// A regex the package's code spells out.
///
/// # Panics
///
/// On an invalid pattern: a bug in the package, caught by its tests.
pub(crate) fn regex(pattern: &str) -> Regex {
    match Regex::new(pattern) {
        Ok(regex) => regex,
        Err(error) => panic!("invalid package regex [{pattern}]: {error}"),
    }
}
