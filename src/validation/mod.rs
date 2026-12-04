//! Parsing and validating untrusted definitions: every problem with its exact input path, a
//! stable code and a translated message.

mod normalizer;
mod parser;
mod path_label;
mod paths;
mod validator;
mod week_array;

use std::fmt;

use serde::Serialize;
use serde::ser::SerializeMap;
use serde_json::{Map, Value};

pub use normalizer::RangeNormalizer;
pub use parser::CalendarParser;
pub use path_label::PathLabel;
pub(crate) use paths::Paths;
pub use validator::DefinitionValidator;
pub use week_array::WeekArrayParser;

use crate::config::Limits;
use crate::data::CalendarData;
use crate::enums::ViolationCode;
use crate::error::OpeningHoursError;
use crate::support::lang;

/// A violation parameter: PHP scalars are integers or strings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Param {
    /// An integer.
    Int(i64),
    /// A string.
    Text(String),
}

impl fmt::Display for Param {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Int(int) => write!(formatter, "{int}"),
            Self::Text(text) => formatter.write_str(text),
        }
    }
}

impl From<i64> for Param {
    fn from(value: i64) -> Self {
        Self::Int(value)
    }
}

impl From<&str> for Param {
    fn from(value: &str) -> Self {
        Self::Text(value.to_owned())
    }
}

impl From<String> for Param {
    fn from(value: String) -> Self {
        Self::Text(value)
    }
}

/// One problem in an opening-hours definition, located by a dot path into the input
/// (`schedules.0.week.monday.1`). Messages name the location the way an editor sees it
/// ("Schedule 1, Monday, range 2"); see [`PathLabel`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Violation {
    /// The stable code.
    pub code: ViolationCode,
    /// Where it is.
    pub path: String,
    /// The message parameters, in order.
    pub params: Vec<(String, Param)>,
}

impl Violation {
    /// A violation without parameters.
    #[must_use]
    pub fn new(code: ViolationCode, path: impl Into<String>) -> Self {
        Self {
            code,
            path: path.into(),
            params: Vec::new(),
        }
    }

    /// The same violation with one more parameter.
    #[must_use]
    pub fn with(mut self, name: &str, value: impl Into<Param>) -> Self {
        self.params.push((name.to_owned(), value.into()));
        self
    }

    /// A parameter's value.
    #[must_use]
    pub fn param(&self, name: &str) -> Option<&Param> {
        self.params.iter().find(|(key, _)| key == name).map(|(_, value)| value)
    }

    /// The translated message, in `locale` or the current one. `subject` replaces the path's
    /// label, e.g. with a form field's display name when the path is relative to one value.
    #[must_use]
    pub fn message(&self, locale: Option<&str>, subject: Option<&str>) -> String {
        let mut params: Vec<(String, String)> = self
            .params
            .iter()
            .map(|(key, value)| {
                let value = if key == "other" {
                    PathLabel::label(&value.to_string(), locale)
                } else {
                    value.to_string()
                };
                (key.clone(), value)
            })
            .collect();
        let path = subject.map_or_else(|| PathLabel::label(&self.path, locale), str::to_owned);
        params.retain(|(key, _)| key != "path");
        params.push(("path".to_owned(), path));
        let replace: Vec<(&str, &str)> = params
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str()))
            .collect();
        lang::line(&format!("validation.{}", self.code.as_str()), &replace, locale)
    }

    /// The same violation at another path.
    #[must_use]
    pub fn with_path(&self, path: impl Into<String>) -> Self {
        Self {
            code: self.code,
            path: path.into(),
            params: self.params.clone(),
        }
    }

    /// `{code, path, params}`.
    #[must_use]
    pub fn to_json(&self) -> Value {
        let mut map = Map::new();
        map.insert("code".to_owned(), Value::String(self.code.as_str().to_owned()));
        map.insert("path".to_owned(), Value::String(self.path.clone()));
        map.insert("params".to_owned(), params_json(&self.params));
        Value::Object(map)
    }
}

/// PHP encodes an empty parameter array as `[]`.
fn params_json(params: &[(String, Param)]) -> Value {
    if params.is_empty() {
        return Value::Array(Vec::new());
    }
    Value::Object(
        params
            .iter()
            .map(|(key, value)| {
                let value = match value {
                    Param::Int(int) => Value::from(*int),
                    Param::Text(text) => Value::String(text.clone()),
                };
                (key.clone(), value)
            })
            .collect(),
    )
}

impl Serialize for Violation {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(3))?;
        map.serialize_entry("code", self.code.as_str())?;
        map.serialize_entry("path", &self.path)?;
        map.serialize_entry("params", &params_json(&self.params))?;
        map.end()
    }
}

/// Every violation found in a definition, in discovery order.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct ViolationList(Vec<Violation>);

impl ViolationList {
    /// The list.
    #[must_use]
    pub const fn new(violations: Vec<Violation>) -> Self {
        Self(violations)
    }

    /// No violation.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// How many.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.0.len()
    }

    /// The first.
    #[must_use]
    pub fn first(&self) -> Option<&Violation> {
        self.0.first()
    }

    /// Every violation.
    #[must_use]
    pub fn all(&self) -> &[Violation] {
        &self.0
    }

    /// Whether any has `code`.
    #[must_use]
    pub fn has(&self, code: ViolationCode) -> bool {
        self.0.iter().any(|violation| violation.code == code)
    }

    /// Both lists, this one first.
    #[must_use]
    pub fn merge(mut self, other: Self) -> Self {
        self.0.extend(other.0);
        self
    }

    /// Translated messages keyed by `{prefix}.{path}` (`opening_hours` for the root), like
    /// Laravel's `MessageBag`: keys in first-seen order, each message once per key.
    #[must_use]
    pub fn to_messages(&self, prefix: &str, locale: Option<&str>) -> Map<String, Value> {
        let mut bag: Map<String, Value> = Map::new();
        for violation in &self.0 {
            let joined = format!("{prefix}.{}", violation.path);
            let key = joined.trim_matches('.');
            let key = if key.is_empty() { "opening_hours" } else { key };
            let message = Value::String(violation.message(locale, None));
            let entry = bag.entry(key.to_owned()).or_insert_with(|| Value::Array(Vec::new()));
            if let Value::Array(messages) = entry
                && !messages.contains(&message)
            {
                messages.push(message);
            }
        }
        bag
    }
}

impl IntoIterator for ViolationList {
    type Item = Violation;
    type IntoIter = std::vec::IntoIter<Violation>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

impl ViolationList {
    /// The violations, in order.
    pub fn iter(&self) -> std::slice::Iter<'_, Violation> {
        self.0.iter()
    }
}

impl<'a> IntoIterator for &'a ViolationList {
    type Item = &'a Violation;
    type IntoIter = std::slice::Iter<'a, Violation>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

/// How lenient parsing is, and the limits a definition must meet (by default the configured
/// ones, the PHP twin's defaults outside an application).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParseOptions {
    /// Merge overlapping ranges instead of rejecting them.
    pub merge_overlapping: bool,
    /// A timezone must be given.
    pub require_timezone: bool,
    /// The configured limits (`OPENING_HOURS_LIMIT_*`).
    pub limits: Limits,
}

impl Default for ParseOptions {
    fn default() -> Self {
        Self {
            merge_overlapping: false,
            require_timezone: false,
            limits: crate::config::Settings::current().limits,
        }
    }
}

impl ParseOptions {
    /// Merge overlapping ranges.
    #[must_use]
    pub const fn merging(mut self) -> Self {
        self.merge_overlapping = true;
        self
    }

    /// Require a timezone.
    #[must_use]
    pub const fn requiring_timezone(mut self) -> Self {
        self.require_timezone = true;
        self
    }

    /// With these limits.
    #[must_use]
    pub const fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = limits;
        self
    }
}

/// The outcome of a parse: the definition (`None` when structurally unusable) and every
/// violation found.
#[derive(Debug, Clone, PartialEq)]
pub struct ParseResult {
    /// The definition.
    pub data: Option<CalendarData>,
    /// Every violation.
    pub violations: ViolationList,
}

impl ParseResult {
    /// A definition and no violation.
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        self.data.is_some() && self.violations.is_empty()
    }

    /// The definition.
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::InvalidOpeningHours`] with every violation.
    pub fn data_or_fail(self) -> Result<CalendarData, OpeningHoursError> {
        match self.data {
            Some(data) if self.violations.is_empty() => Ok(data),
            _ => Err(OpeningHoursError::InvalidOpeningHours {
                violations: self.violations,
            }),
        }
    }
}
