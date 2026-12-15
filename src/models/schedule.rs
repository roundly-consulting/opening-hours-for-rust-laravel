use laravel::db::Condition;
use laravel::model::{BelongsTo, Faker, IntoCreate, create, factory, model};
use laravel::time::Timestamp;
use laravel::time::civil::Date;
use serde_json::Value;

use crate::data::{ScheduleData, WeekData};
use crate::enums::Recurrence;
use crate::error::OpeningHoursError;
use crate::models::{Calendar, ScheduleRange, civil};
use crate::values::{AbsoluteWindow, DateWindow, LocalDate, YearlyWindow};

/// A weekly schedule of a calendar (`opening_hours_schedules`); without a window it is the base
/// schedule. Soft-deleted.
#[model(table = "opening_hours_schedules", morph = "opening_hours_schedule")]
pub struct Schedule {
    /// The key.
    pub id: i64,
    /// The calendar.
    pub calendar_id: i64,
    /// A label.
    pub label: Option<String>,
    /// Higher wins among windowed schedules (−1000 … 1000).
    #[default]
    pub priority: i64,
    /// Whether the window repeats every year.
    #[default]
    pub recurrence: Recurrence,
    /// The window start (yearly windows use the year 2000).
    pub effective_from: Option<Date>,
    /// The window end.
    pub effective_until: Option<Date>,
    /// The order in the definition.
    #[default]
    pub position: i64,
    /// Host data.
    pub meta: Option<Value>,
    /// Created.
    pub created_at: Option<Timestamp>,
    /// Updated.
    pub updated_at: Option<Timestamp>,
    /// Trashed.
    pub deleted_at: Option<Timestamp>,

    /// The calendar.
    #[belongs_to]
    pub calendar: BelongsTo<Calendar>,
}

impl Schedule {
    /// Rows not trashed.
    #[must_use]
    pub fn kept() -> Condition {
        Self::deleted_at.is_null()
    }

    /// Whether it is trashed.
    #[must_use]
    pub const fn trashed(&self) -> bool {
        self.deleted_at.is_some()
    }

    /// The validity window, or `None` for the base schedule.
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::InvertedWindow`] for a stored window that ends before it starts.
    pub fn window(&self) -> Result<Option<DateWindow>, OpeningHoursError> {
        let from = self.effective_from.map(LocalDate::from_civil);
        let until = self.effective_until.map(LocalDate::from_civil);
        if self.recurrence == Recurrence::Yearly
            && let (Some(from), Some(until)) = (from, until)
        {
            return Ok(Some(DateWindow::Yearly(YearlyWindow::new(
                from.month_day(),
                until.month_day(),
            ))));
        }
        if from.is_none() && until.is_none() {
            return Ok(None);
        }
        Ok(Some(DateWindow::Absolute(AbsoluteWindow::new(from, until)?)))
    }

    /// The schedule with its ranges, as the engine reads it.
    ///
    /// # Errors
    ///
    /// A database error, or a stored row that no longer forms a valid range.
    pub async fn to_data(&self) -> Result<ScheduleData, OpeningHoursError> {
        let ranges = ScheduleRange::query()
            .filter(ScheduleRange::schedule_id.eq(self.id))
            .order_by(ScheduleRange::weekday)
            .order_by(ScheduleRange::position)
            .order_by(ScheduleRange::id)
            .get()
            .await?;
        self.data_with(ranges.iter())
    }

    /// The schedule with `ranges`, its own rows read already (in weekday, position, id order).
    pub(crate) fn data_with<'a>(
        &self,
        ranges: impl Iterator<Item = &'a ScheduleRange>,
    ) -> Result<ScheduleData, OpeningHoursError> {
        let mut week: Vec<(i64, Vec<crate::values::TimeRange>)> = Vec::new();
        for range in ranges {
            let time_range = range.to_time_range()?;
            match week.iter_mut().find(|(day, _)| *day == range.weekday) {
                Some((_, ranges)) => ranges.push(time_range),
                None => week.push((range.weekday, vec![time_range])),
            }
        }
        let mut data = ScheduleData::new(WeekData::new(week));
        data.window = self.window()?;
        data.priority = self.priority;
        data.label.clone_from(&self.label);
        data.meta = self.meta.as_ref().map(crate::support::php::normalize);
        data.id = Some(self.id);
        Ok(data)
    }
}

/// Builds schedules: an empty base schedule of a new calendar.
#[factory(Schedule)]
pub struct ScheduleFactory;

impl ScheduleFactory {
    fn definition(_fake: &mut Faker) -> impl IntoCreate<Schedule> {
        create!(Schedule {
            calendar: Calendar::factory(),
        })
    }

    /// The base schedule: no window.
    #[must_use]
    pub fn base(self) -> Self {
        self.state(|schedule, _| {
            schedule
                .recurrence(Recurrence::None)
                .effective_from(None::<Date>)
                .effective_until(None::<Date>)
        })
    }

    /// Valid within `window` (a yearly window is stored in the year 2000), at `priority`.
    #[must_use]
    pub fn seasonal(self, window: DateWindow, priority: i64) -> Self {
        let (recurrence, from, until) = match window {
            DateWindow::Yearly(window) => (
                Recurrence::Yearly,
                Some(window.from.to_date_in(2000, false)),
                Some(window.until.to_date_in(2000, true)),
            ),
            DateWindow::Absolute(window) => (Recurrence::None, window.from, window.until),
        };
        self.state(move |schedule, _| {
            schedule
                .recurrence(recurrence)
                .effective_from(from.map(civil))
                .effective_until(until.map(civil))
                .priority(priority)
        })
    }
}
