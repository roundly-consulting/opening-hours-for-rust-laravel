use laravel::db::Condition;
use laravel::model::{BelongsTo, Changes, Draft, Faker, Hooks, IntoCreate, create, factory, model};
use laravel::time::Timestamp;
use laravel::time::civil::{Date, date};
use serde_json::Value;

use crate::data::ExceptionData;
use crate::enums::Recurrence;
use crate::error::OpeningHoursError;
use crate::models::{Calendar, ExceptionRange, civil};
use crate::values::{AbsoluteWindow, DateWindow, LocalDate, MonthDay, YearlyWindow};

/// A stored exception (`opening_hours_exception_rules`): closed or custom hours on a date, a
/// span, or every year (yearly rules use the year 2000). Soft-deleted.
#[model(
    table = "opening_hours_exception_rules",
    morph = "opening_hours_exception_rule",
    hooks
)]
pub struct ExceptionRule {
    /// The key.
    pub id: i64,
    /// The calendar.
    pub calendar_id: i64,
    /// One-off or yearly.
    #[default]
    pub recurrence: Recurrence,
    /// The first day.
    pub starts_on: Date,
    /// The last day (a yearly one may precede the first: it wraps the year end).
    pub ends_on: Date,
    /// A label.
    pub label: Option<String>,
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

impl ExceptionRule {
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

    /// The window it applies on.
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::InvertedWindow`] for a one-off rule that ends before it starts.
    pub fn window(&self) -> Result<DateWindow, OpeningHoursError> {
        let from = LocalDate::from_civil(self.starts_on);
        let until = LocalDate::from_civil(self.ends_on);
        if self.recurrence == Recurrence::Yearly {
            return Ok(DateWindow::Yearly(YearlyWindow::new(
                from.month_day(),
                until.month_day(),
            )));
        }
        Ok(DateWindow::Absolute(AbsoluteWindow::new(Some(from), Some(until))?))
    }

    /// The exception with its ranges, as the engine reads it.
    ///
    /// # Errors
    ///
    /// A database error, or a stored row that no longer forms a valid range or window.
    pub async fn to_data(&self) -> Result<ExceptionData, OpeningHoursError> {
        let ranges = ExceptionRange::query()
            .filter(ExceptionRange::exception_rule_id.eq(self.id))
            .order_by(ExceptionRange::position)
            .order_by(ExceptionRange::id)
            .get()
            .await?;
        self.data_with(ranges.iter())
    }

    /// The exception with `ranges`, its own rows read already (in position, id order).
    pub(crate) fn data_with<'a>(
        &self,
        ranges: impl Iterator<Item = &'a ExceptionRange>,
    ) -> Result<ExceptionData, OpeningHoursError> {
        let ranges = ranges
            .map(ExceptionRange::to_time_range)
            .collect::<Result<Vec<_>, _>>()?;
        let mut data = ExceptionData::new(self.window()?, ranges);
        data.label.clone_from(&self.label);
        data.meta = self.meta.as_ref().map(crate::support::php::normalize);
        data.id = Some(self.id);
        Ok(data)
    }
}

fn guard_window(recurrence: Recurrence, starts_on: Date, ends_on: Date) -> Result<(), OpeningHoursError> {
    if recurrence == Recurrence::None && ends_on < starts_on {
        return Err(OpeningHoursError::InvertedWindow {
            from: LocalDate::from_civil(starts_on).to_date_string(),
            until: LocalDate::from_civil(ends_on).to_date_string(),
        });
    }
    Ok(())
}

impl Hooks for ExceptionRule {
    fn creating(rule: &mut Draft<Self>) -> impl Future<Output = laravel::Result<()>> + Send {
        let recurrence = rule.get(Self::recurrence).copied().unwrap_or(Recurrence::None);
        let result = match (rule.get(Self::starts_on).copied(), rule.get(Self::ends_on).copied()) {
            (Some(starts_on), Some(ends_on)) => guard_window(recurrence, starts_on, ends_on),
            _ => Ok(()),
        };
        std::future::ready(result.map_err(Into::into))
    }

    fn updating(&mut self, _changes: &Changes<Self>) -> impl Future<Output = laravel::Result<()>> + Send {
        std::future::ready(guard_window(self.recurrence, self.starts_on, self.ends_on).map_err(Into::into))
    }
}

/// Builds exception rules: closed on 2026-12-24 in a new calendar.
#[factory(ExceptionRule)]
pub struct ExceptionRuleFactory;

impl ExceptionRuleFactory {
    fn definition(_fake: &mut Faker) -> impl IntoCreate<ExceptionRule> {
        create!(ExceptionRule {
            calendar: Calendar::factory(),
            starts_on: date(2026, 12, 24),
            ends_on: date(2026, 12, 24),
        })
    }

    /// Closed: no ranges (the default).
    #[must_use]
    pub const fn closed(self) -> Self {
        self
    }

    /// On `from` … `until` (`from` alone when `None`).
    #[must_use]
    pub fn on(self, from: LocalDate, until: Option<LocalDate>) -> Self {
        let (from, until) = (civil(from), civil(until.unwrap_or(from)));
        self.state(move |rule, _| rule.recurrence(Recurrence::None).starts_on(from).ends_on(until))
    }

    /// Every year `from` … `until` (`from` alone when `None`), stored in the year 2000.
    #[must_use]
    pub fn yearly(self, from: MonthDay, until: Option<MonthDay>) -> Self {
        let starts = civil(from.to_date_in(2000, false));
        let ends = civil(until.unwrap_or(from).to_date_in(2000, true));
        self.state(move |rule, _| rule.recurrence(Recurrence::Yearly).starts_on(starts).ends_on(ends))
    }
}
