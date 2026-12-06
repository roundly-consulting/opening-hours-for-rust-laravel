use laravel::model::{BelongsTo, Faker, IntoCreate, create, factory, model};
use laravel::time::Timestamp;
use laravel::time::civil::{DateTime, date};

use crate::models::Calendar;

/// A materialized, coalesced opening period in UTC (`opening_hours_intervals`): derived data
/// rebuilt by `opening-hours:materialize`, so no soft deletes and no `updated_at`.
#[model(table = "opening_hours_intervals", morph = "opening_hours_interval")]
pub struct Interval {
    /// The key.
    pub id: i64,
    /// The calendar.
    pub calendar_id: i64,
    /// The owner's morph type.
    pub owner_type: String,
    /// The owner's key.
    pub owner_id: crate::HostKey,
    /// The calendar key.
    pub calendar_key: String,
    /// Opens (UTC wall time).
    pub opens_at: DateTime,
    /// Closes (UTC wall time).
    pub closes_at: DateTime,
    /// Created.
    pub created_at: Option<Timestamp>,

    /// The calendar.
    #[belongs_to]
    pub calendar: BelongsTo<Calendar>,
}

impl Interval {
    /// When it opens.
    #[must_use]
    pub fn opens(&self) -> Timestamp {
        utc(self.opens_at)
    }

    /// When it closes.
    #[must_use]
    pub fn closes(&self) -> Timestamp {
        utc(self.closes_at)
    }
}

fn utc(wall: DateTime) -> Timestamp {
    wall.to_zoned_datetime(laravel::time::tz::TimeZone::UTC)
        .map_or(Timestamp::UNIX_EPOCH, |zoned| zoned.timestamp())
}

/// Builds intervals: 2026-09-28 07:00–15:00 UTC of a new calendar.
#[factory(Interval)]
pub struct IntervalFactory;

impl IntervalFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<Interval> {
        create!(Interval {
            calendar: Calendar::factory(),
            owner_type: "owner",
            owner_id: crate::keys::fake(fake),
            calendar_key: "default",
            opens_at: date(2026, 9, 28).at(7, 0, 0, 0),
            closes_at: date(2026, 9, 28).at(15, 0, 0, 0),
        })
    }
}
