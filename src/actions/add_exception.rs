//! Adds one exception.

use laravel::model::create;
use package_toolkit_for_rust_laravel::reference::ModelRef;

use crate::actions::BumpRevision;
use crate::data::ExceptionData;
use crate::enums::ViolationCode;
use crate::error::OpeningHoursError;
use crate::models::{Calendar, ExceptionRule};
use crate::support::{guard, writer};
use crate::validation::Violation;

/// Adds one exception to a calendar, validated against the whole current definition under a
/// row lock, with a single revision bump. Unlike a builder `save()`, it never replaces the rest
/// of the definition, so a concurrent edit can neither be clobbered by it nor make it stale. An
/// `id` on the data is ignored: this always creates a new rule.
#[derive(Debug, Clone, Copy, Default)]
pub struct AddException {
    bump_revision: BumpRevision,
}

impl AddException {
    /// The stored rule.
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::CalendarNotFound`] for a trashed calendar,
    /// [`OpeningHoursError::InvalidOpeningHours`] when the exception doesn't fit the definition,
    /// or a database error.
    pub async fn execute(self, calendar: &Calendar, data: ExceptionData) -> Result<ExceptionRule, OpeningHoursError> {
        let calendar_id = calendar.id;
        Box::pin(guard::suppress(writer::transaction(async move || {
            let locked = writer::lock(calendar_id).await?;
            if locked.trashed() {
                return Err(OpeningHoursError::CalendarNotFound { key: locked.key });
            }
            let current = locked.to_data().await?;
            let data = writer::check_exception(&current, data)?;
            let (recurrence, from, until) = writer::window_columns(Some(&data.window));
            let (Some(starts_on), Some(ends_on)) = (from, until) else {
                return Err(OpeningHoursError::violation(Violation::new(
                    ViolationCode::InvalidStructure,
                    "window",
                )));
            };
            let rule = create!(ExceptionRule {
                calendar_id: locked.id,
                recurrence: recurrence,
                starts_on: starts_on,
                ends_on: ends_on,
                label: data.label.clone(),
                meta: data.meta.clone(),
                position: i64::try_from(current.exceptions.len()).unwrap_or(i64::MAX),
            })
            .await?;
            writer::insert_exception_ranges(rule.id, &data.ranges).await?;
            self.bump_revision.execute(locked.id).await?;
            Ok(rule)
        })))
        .await
    }

    /// The owner's live calendar `key`.
    pub(crate) async fn live(owner: &ModelRef, key: &str) -> Result<Calendar, OpeningHoursError> {
        let owner_id = crate::owner::owner_key(owner)?;
        Calendar::query()
            .filter(Calendar::for_owner(&owner.kind, owner_id) & Calendar::key.eq(key) & Calendar::kept())
            .first()
            .await?
            .ok_or_else(|| OpeningHoursError::CalendarNotFound { key: key.to_owned() })
    }
}
