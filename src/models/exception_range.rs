use laravel::model::{BelongsTo, Changes, Draft, Faker, Hooks, IntoCreate, create, factory, model};
use laravel::time::Timestamp;
use serde_json::Value;

use crate::error::OpeningHoursError;
use crate::models::{ExceptionRule, guard_range, time_range};
use crate::values::{Time, TimeRange};

/// One range of an exception (`opening_hours_exception_ranges`). A value row; a direct write
/// refuses impossible minutes.
#[model(
    table = "opening_hours_exception_ranges",
    morph = "opening_hours_exception_range",
    hooks
)]
pub struct ExceptionRange {
    /// The key.
    pub id: i64,
    /// The exception rule.
    pub exception_rule_id: i64,
    /// Minutes from midnight, 0 … 1439.
    pub start_minute: i64,
    /// Minutes from midnight, 1 … 1440.
    pub end_minute: i64,
    /// Parallel bookings.
    pub capacity: Option<i64>,
    /// A label.
    pub label: Option<String>,
    /// Host data.
    pub meta: Option<Value>,
    /// The order within the exception.
    #[default]
    pub position: i64,
    /// Created.
    pub created_at: Option<Timestamp>,
    /// Updated.
    pub updated_at: Option<Timestamp>,

    /// The exception rule.
    #[belongs_to]
    pub exception_rule: BelongsTo<ExceptionRule>,
}

impl ExceptionRange {
    /// The range it stores.
    ///
    /// # Errors
    ///
    /// When the row no longer forms a valid range.
    pub fn to_time_range(&self) -> Result<TimeRange, OpeningHoursError> {
        time_range(
            self.start_minute,
            self.end_minute,
            self.label.as_ref(),
            self.capacity,
            self.meta.as_ref(),
        )
    }
}

impl Hooks for ExceptionRange {
    fn creating(range: &mut Draft<Self>) -> impl Future<Output = laravel::Result<()>> + Send {
        let start = range.get(Self::start_minute).copied().unwrap_or(-1);
        let end = range.get(Self::end_minute).copied().unwrap_or(-1);
        std::future::ready(guard_range(start, end, None).map_err(Into::into))
    }

    fn updating(&mut self, _changes: &Changes<Self>) -> impl Future<Output = laravel::Result<()>> + Send {
        std::future::ready(guard_range(self.start_minute, self.end_minute, None).map_err(Into::into))
    }
}

/// Builds exception ranges: 10:00–12:00 of a new exception.
#[factory(ExceptionRange)]
pub struct ExceptionRangeFactory;

impl ExceptionRangeFactory {
    fn definition(_fake: &mut Faker) -> impl IntoCreate<ExceptionRange> {
        create!(ExceptionRange {
            exception_rule: ExceptionRule::factory(),
            start_minute: 600,
            end_minute: 720,
        })
    }

    /// From `start` to `end`.
    #[must_use]
    pub fn between(self, start: Time, end: Time) -> Self {
        self.state(move |range, _| range.start_minute(start.minutes()).end_minute(end.minutes()))
    }
}
