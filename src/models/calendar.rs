use std::collections::HashMap;

use laravel::db::Condition;
use laravel::model::{Faker, IntoCreate, create, factory, model};
use laravel::time::Timestamp;
use serde_json::Value;

use crate::data::CalendarData;
use crate::error::OpeningHoursError;
use crate::models::{ExceptionRange, ExceptionRule, Schedule, ScheduleRange};
use crate::owner::HasOpeningHours;

/// One named opening-hours calendar of an owner (`opening_hours_calendars`). Soft-deleted: a
/// trashed calendar comes back on the next sync.
#[model(table = "opening_hours_calendars", morph = "opening_hours_calendar")]
pub struct Calendar {
    /// The key.
    pub id: i64,
    /// The owner's morph type.
    pub owner_type: String,
    /// The owner's key.
    pub owner_id: crate::HostKey,
    /// The calendar key (`default`, `delivery`, …).
    pub key: String,
    /// A label.
    pub label: Option<String>,
    /// The IANA timezone; `None` defers to the owner, then the config, then UTC.
    pub timezone: Option<String>,
    /// Rolls on every change; caches are keyed by it.
    #[default]
    pub revision: i64,
    /// Host data.
    pub meta: Option<Value>,
    /// Created.
    pub created_at: Option<Timestamp>,
    /// Updated.
    pub updated_at: Option<Timestamp>,
    /// Trashed.
    pub deleted_at: Option<Timestamp>,
}

impl Calendar {
    /// Rows not trashed.
    #[must_use]
    pub fn kept() -> Condition {
        Self::deleted_at.is_null()
    }

    /// The calendars of the owner `{owner_type, owner_id}`.
    #[must_use]
    pub fn for_owner(owner_type: &str, owner_id: crate::HostKey) -> Condition {
        Self::owner_type.eq(owner_type) & Self::owner_id.eq(owner_id)
    }

    /// Whether it is trashed.
    #[must_use]
    pub const fn trashed(&self) -> bool {
        self.deleted_at.is_some()
    }

    /// The stored definition, read from its live rows (the engine's input) in four queries:
    /// the schedules, their ranges, the exception rules and their ranges (PHP's `loadMissing`).
    ///
    /// # Errors
    ///
    /// A database error, or a row that no longer forms a valid range.
    pub async fn to_data(&self) -> Result<CalendarData, OpeningHoursError> {
        let schedule_rows = Schedule::query()
            .filter(Schedule::calendar_id.eq(self.id) & Schedule::deleted_at.is_null())
            .order_by(Schedule::position)
            .order_by(Schedule::id)
            .get()
            .await?;
        let schedule_ranges = if schedule_rows.is_empty() {
            Vec::new()
        } else {
            ScheduleRange::query()
                .filter(ScheduleRange::schedule_id.is_in(schedule_rows.iter().map(|row| row.id)))
                .order_by(ScheduleRange::weekday)
                .order_by(ScheduleRange::position)
                .order_by(ScheduleRange::id)
                .get()
                .await?
        };
        let mut by_schedule: HashMap<i64, Vec<&ScheduleRange>> = HashMap::new();
        for range in &schedule_ranges {
            by_schedule.entry(range.schedule_id).or_default().push(range);
        }
        let schedules = schedule_rows
            .iter()
            .map(|schedule| schedule.data_with(by_schedule.remove(&schedule.id).unwrap_or_default().into_iter()))
            .collect::<Result<Vec<_>, _>>()?;

        let rules = ExceptionRule::query()
            .filter(ExceptionRule::calendar_id.eq(self.id) & ExceptionRule::deleted_at.is_null())
            .order_by(ExceptionRule::position)
            .order_by(ExceptionRule::id)
            .get()
            .await?;
        let exception_ranges = if rules.is_empty() {
            Vec::new()
        } else {
            ExceptionRange::query()
                .filter(ExceptionRange::exception_rule_id.is_in(rules.iter().map(|rule| rule.id)))
                .order_by(ExceptionRange::position)
                .order_by(ExceptionRange::id)
                .get()
                .await?
        };
        let mut by_rule: HashMap<i64, Vec<&ExceptionRange>> = HashMap::new();
        for range in &exception_ranges {
            by_rule.entry(range.exception_rule_id).or_default().push(range);
        }
        let exceptions = rules
            .iter()
            .map(|rule| rule.data_with(by_rule.remove(&rule.id).unwrap_or_default().into_iter()))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(CalendarData {
            timezone: self.timezone.clone(),
            label: self.label.clone(),
            schedules,
            exceptions,
            meta: self.meta.as_ref().map(crate::support::php::normalize),
            revision: Some(self.revision),
        })
    }
}

/// Builds calendars: the `default` calendar of a random `owner`.
#[factory(Calendar)]
pub struct CalendarFactory;

impl CalendarFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<Calendar> {
        create!(Calendar {
            owner_type: "owner",
            owner_id: crate::keys::fake(fake),
            key: "default",
        })
    }

    /// Owned by `owner` (the PHP `forOwner`).
    #[must_use]
    pub fn for_owner<M: HasOpeningHours>(self, owner: &M) -> Self {
        let (kind, id) = (M::META.morph.to_owned(), *M::META.key.get(owner));
        self.state(move |calendar, _| calendar.owner_type(kind.clone()).owner_id(id))
    }

    /// In `timezone` (`None` defers to the owner, then the config).
    #[must_use]
    pub fn timezone(self, timezone: Option<&str>) -> Self {
        let timezone = timezone.map(str::to_owned);
        self.state(move |calendar, _| calendar.timezone(timezone.clone()))
    }

    /// Under the calendar key `key`.
    #[must_use]
    pub fn key(self, key: &str) -> Self {
        let key = key.to_owned();
        self.state(move |calendar, _| calendar.key(key.clone()))
    }
}
