//! The JSON shapes a host API returns (the PHP `Http\Resources`), with the PHP twin's keys and
//! order. Instants are ISO-8601 with offset; only `weekday_label` and `text` are translated.
//! What the PHP resources read from config (`expose_meta`, `week_mode`) and the app locale
//! comes in through [`ResourceOptions`], which defaults to the configured values.

use laravel::time::Timestamp;
use serde_json::{Map, Value, json};

use crate::availability::Slot;
use crate::config::OpeningHoursConfig;
use crate::data::CalendarData;
use crate::enums::WeekMode;
use crate::error::OpeningHoursError;
use crate::helper::api;
use crate::models::Calendar;
use crate::opening_hours::OpeningHours;
use crate::support::lang;
use crate::support::time::{self, iso};
use crate::values::DayHours;

/// What a resource renders with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceOptions {
    /// Include `meta` (`OPENING_HOURS_API_EXPOSE_META`).
    pub expose_meta: bool,
    /// The status resource's week (`OPENING_HOURS_API_WEEK_MODE`).
    pub week_mode: WeekMode,
    /// The locale of `weekday_label` and `text` (`None` = the current one).
    pub locale: Option<String>,
}

impl ResourceOptions {
    /// The configured options, in the current locale.
    #[must_use]
    pub fn current() -> Self {
        let config = OpeningHoursConfig::current();
        Self {
            expose_meta: config.api_expose_meta.0,
            week_mode: config.api_week_mode.0,
            locale: None,
        }
    }

    /// In `locale`.
    #[must_use]
    pub fn locale(mut self, locale: &str) -> Self {
        self.locale = Some(locale.to_owned());
        self
    }

    fn resolved_locale(&self) -> String {
        lang::locale_or_current(self.locale.as_deref())
    }
}

impl Default for ResourceOptions {
    fn default() -> Self {
        Self::current()
    }
}

/// The status shape: open now?, the current period, next open/close, today, a week and
/// upcoming exceptions.
#[derive(Debug, Clone)]
pub struct OpeningStatusResource<'a> {
    hours: &'a OpeningHours,
    at: Option<Timestamp>,
    options: ResourceOptions,
}

impl<'a> OpeningStatusResource<'a> {
    /// The status of `hours`, now, with the configured options.
    #[must_use]
    pub fn new(hours: &'a OpeningHours) -> Self {
        Self {
            hours,
            at: None,
            options: ResourceOptions::current(),
        }
    }

    /// Evaluated at `at` instead of now.
    #[must_use]
    pub const fn at(mut self, at: Option<Timestamp>) -> Self {
        self.at = at;
        self
    }

    /// With other options.
    #[must_use]
    pub fn options(mut self, options: ResourceOptions) -> Self {
        self.options = options;
        self
    }

    /// `{timezone, at, is_open, current_period, next_open, next_close, today, week,
    /// upcoming_exceptions}`.
    ///
    /// # Errors
    ///
    /// Never in practice: the spans it asks for stay within `max_query_days`.
    pub fn to_json(&self) -> Result<Value, OpeningHoursError> {
        let hours = self.hours;
        let at = self.at.unwrap_or_else(|| time::timestamp(time::now()));
        let zoned = hours.instant(at.as_second());
        let locale = self.options.resolved_locale();
        let with_meta = self.options.expose_meta;
        let date = hours.local_date(at);
        let today = hours.for_date(date);
        // A fixed seven days, not a caller-chosen span: max_query_days does not apply.
        let week: Vec<DayHours> = match self.options.week_mode {
            WeekMode::CalendarWeek => hours.for_week_of(date),
            WeekMode::Upcoming => (0..7).map(|offset| hours.for_date(date.add_days(offset))).collect(),
        };
        let settings = hours.settings();
        // Never ask for more days than max_query_days allows: the status would fail.
        let ahead = settings
            .upcoming_exceptions_days
            .min(settings.max_query_days.saturating_sub(1));
        let upcoming = hours.exceptions_between(date, date.add_days(ahead))?;
        let day_json = |day: &DayHours| day.to_json(with_meta, Some(&locale));
        Ok(json!({
            "timezone": crate::support::timezone::name(hours.timezone()),
            "at": iso(&zoned),
            "is_open": hours.is_open_at(at),
            "current_period": hours.current_period(Some(at)).map(|period| period.to_json()),
            "next_open": hours.next_open(Some(at), None).map(|instant| iso(&instant)),
            "next_close": hours.next_close(Some(at), None).map(|instant| iso(&instant)),
            "today": day_json(&today),
            "week": week.iter().map(day_json).collect::<Vec<_>>(),
            "upcoming_exceptions": upcoming.iter().map(|day| json!({
                "date": day.date.map(crate::values::LocalDate::to_date_string),
                "closed": day.is_closed(),
                "label": day.label,
                "ranges": day.ranges.iter().map(|range| range.to_json(with_meta)).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
        }))
    }
}

/// The definition shape: the canonical input plus `id`, `key`, `revision` and `updated_at`.
/// `CalendarData::from_json` accepts it back unchanged, so a client can edit and resubmit it
/// (echoing `revision` for optimistic writes). `meta` only with `expose_meta`.
#[derive(Debug, Clone)]
pub struct CalendarResource;

impl CalendarResource {
    /// A stored calendar.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn stored(calendar: &Calendar, options: &ResourceOptions) -> Result<Value, OpeningHoursError> {
        let data = api().await?.definition_data(calendar).await?;
        // A direct header edit rolls the stored revision, not the value in hand (PHP's model
        // carries the bump): render the stored header, so an echoed revision isn't stale.
        let stored = Calendar::query().find(calendar.id).await?;
        let header = stored.as_ref().unwrap_or(calendar);
        Ok(render(
            json!(header.id),
            json!(header.key),
            json!(header.revision),
            header.updated_at.map_or(Value::Null, |at| {
                json!(iso(&time::zoned(at.as_second(), &laravel::time::tz::TimeZone::UTC)))
            }),
            &data,
            options,
        ))
    }

    /// An in-memory definition (`id`, `key` and `updated_at` are `null`).
    #[must_use]
    pub fn of(data: &CalendarData, options: &ResourceOptions) -> Value {
        render(
            Value::Null,
            Value::Null,
            json!(data.revision),
            Value::Null,
            data,
            options,
        )
    }
}

fn render(
    id: Value,
    key: Value,
    revision: Value,
    updated_at: Value,
    data: &CalendarData,
    options: &ResourceOptions,
) -> Value {
    let mut map = Map::new();
    map.insert("id".to_owned(), id);
    map.insert("key".to_owned(), key);
    map.insert("revision".to_owned(), revision);
    map.insert("updated_at".to_owned(), updated_at);
    if let Value::Object(body) = data.to_json(options.expose_meta) {
        for (name, value) in body {
            map.insert(name, value);
        }
    }
    Value::Object(map)
}

/// One day's hours: `{date, weekday, weekday_label, closed, all_day, source, label, ranges,
/// text}`.
#[must_use]
pub fn day_hours_resource(day: &DayHours, options: &ResourceOptions) -> Value {
    day.to_json(options.expose_meta, Some(&options.resolved_locale()))
}

/// `{start, end, available, remaining_capacity, reason}`.
#[must_use]
pub fn slot_resource(slot: &Slot) -> Value {
    slot.to_json()
}
