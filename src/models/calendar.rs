use laravel::db::Condition;
use laravel::model::{Faker, IntoCreate, create, factory, model};
use laravel::time::Timestamp;
use serde_json::Value;

use crate::data::CalendarData;
use crate::error::OpeningHoursError;
use crate::models::{ExceptionRule, Schedule};

/// One named opening-hours calendar of an owner (`opening_hours_calendars`). Soft-deleted: a
/// trashed calendar comes back on the next sync.
#[model(table = "opening_hours_calendars", morph = "opening_hours_calendar")]
pub struct Calendar {
    /// The key.
    pub id: i64,
    /// The owner's morph type.
    pub owner_type: String,
    /// The owner's key.
    pub owner_id: i64,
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
    pub fn for_owner(owner_type: &str, owner_id: i64) -> Condition {
        Self::owner_type.eq(owner_type) & Self::owner_id.eq(owner_id)
    }

    /// Whether it is trashed.
    #[must_use]
    pub const fn trashed(&self) -> bool {
        self.deleted_at.is_some()
    }

    /// The stored definition, read from its live rows (the engine's input).
    ///
    /// # Errors
    ///
    /// A database error, or a row that no longer forms a valid range.
    pub async fn to_data(&self) -> Result<CalendarData, OpeningHoursError> {
        let mut schedules = Vec::new();
        for schedule in Schedule::query()
            .filter(Schedule::calendar_id.eq(self.id) & Schedule::deleted_at.is_null())
            .order_by(Schedule::position)
            .order_by(Schedule::id)
            .get()
            .await?
        {
            schedules.push(schedule.to_data().await?);
        }
        let mut exceptions = Vec::new();
        for rule in ExceptionRule::query()
            .filter(ExceptionRule::calendar_id.eq(self.id) & ExceptionRule::deleted_at.is_null())
            .order_by(ExceptionRule::position)
            .order_by(ExceptionRule::id)
            .get()
            .await?
        {
            exceptions.push(rule.to_data().await?);
        }
        Ok(CalendarData {
            timezone: self.timezone.clone(),
            label: self.label.clone(),
            schedules,
            exceptions,
            meta: self.meta.clone(),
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
            owner_id: fake.number(1_i64..=1_000_000),
            key: "default",
        })
    }
}
