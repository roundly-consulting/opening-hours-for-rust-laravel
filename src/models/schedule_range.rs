use laravel::model::{BelongsTo, Changes, Draft, Faker, Hooks, IntoCreate, create, factory, model};
use laravel::time::Timestamp;
use serde_json::Value;

use crate::enums::Weekday;
use crate::error::OpeningHoursError;
use crate::models::{Schedule, guard_range, time_range};
use crate::values::{Time, TimeRange};

/// One range of a weekly schedule (`opening_hours_schedule_ranges`). A value row, replaced
/// wholesale on sync. A direct write refuses impossible minutes and weekdays.
#[model(
    table = "opening_hours_schedule_ranges",
    morph = "opening_hours_schedule_range",
    hooks
)]
pub struct ScheduleRange {
    /// The key.
    pub id: i64,
    /// The schedule.
    pub schedule_id: i64,
    /// ISO weekday, 1 (Monday) … 7.
    pub weekday: i64,
    /// Minutes from midnight, 0 … 1439.
    pub start_minute: i64,
    /// Minutes from midnight, 1 … 1440; at or before the start means overnight.
    pub end_minute: i64,
    /// Parallel bookings.
    pub capacity: Option<i64>,
    /// A label.
    pub label: Option<String>,
    /// Host data.
    pub meta: Option<Value>,
    /// The order within its day.
    #[default]
    pub position: i64,
    /// Created.
    pub created_at: Option<Timestamp>,
    /// Updated.
    pub updated_at: Option<Timestamp>,

    /// The schedule.
    #[belongs_to]
    pub schedule: BelongsTo<Schedule>,
}

impl ScheduleRange {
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

impl Hooks for ScheduleRange {
    fn creating(range: &mut Draft<Self>) -> impl Future<Output = laravel::Result<()>> + Send {
        let start = range.get(Self::start_minute).copied().unwrap_or(-1);
        let end = range.get(Self::end_minute).copied().unwrap_or(-1);
        let weekday = range.get(Self::weekday).copied().unwrap_or(0);
        std::future::ready(guard_range(start, end, Some(weekday)).map_err(Into::into))
    }

    fn updating(&mut self, _changes: &Changes<Self>) -> impl Future<Output = laravel::Result<()>> + Send {
        std::future::ready(guard_range(self.start_minute, self.end_minute, Some(self.weekday)).map_err(Into::into))
    }
}

/// Builds schedule ranges: Monday 09:00–17:00 of a new schedule.
#[factory(ScheduleRange)]
pub struct ScheduleRangeFactory;

impl ScheduleRangeFactory {
    fn definition(_fake: &mut Faker) -> impl IntoCreate<ScheduleRange> {
        create!(ScheduleRange {
            schedule: Schedule::factory(),
            weekday: 1,
            start_minute: 540,
            end_minute: 1020,
        })
    }

    /// On `weekday`.
    #[must_use]
    pub fn on(self, weekday: Weekday) -> Self {
        self.state(move |range, _| range.weekday(weekday.iso()))
    }

    /// From `start` to `end`.
    #[must_use]
    pub fn between(self, start: Time, end: Time) -> Self {
        self.state(move |range, _| range.start_minute(start.minutes()).end_minute(end.minutes()))
    }
}
