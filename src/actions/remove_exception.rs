//! Removes one exception.

use laravel::model::update;

use crate::actions::BumpRevision;
use crate::error::OpeningHoursError;
use crate::models::{Calendar, ExceptionRule};
use crate::support::{guard, time, writer};

/// Soft-deletes one exception of THIS calendar (an id of another calendar is simply not
/// found), with a single revision bump.
#[derive(Debug, Clone, Copy, Default)]
pub struct RemoveException {
    bump_revision: BumpRevision,
}

impl RemoveException {
    /// Whether a rule was removed.
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::CalendarNotFound`] for a trashed calendar, or a database error.
    pub async fn execute(self, calendar: &Calendar, rule_id: i64) -> Result<bool, OpeningHoursError> {
        let calendar_id = calendar.id;
        Box::pin(guard::suppress(writer::transaction(async move || {
            let locked = writer::lock(calendar_id).await?;
            if locked.trashed() {
                return Err(OpeningHoursError::CalendarNotFound { key: locked.key });
            }
            let rule = ExceptionRule::query()
                .filter(
                    ExceptionRule::calendar_id.eq(locked.id) & ExceptionRule::id.eq(rule_id) & ExceptionRule::kept(),
                )
                .first()
                .await?;
            let Some(mut rule) = rule else {
                return Ok(false);
            };
            update!(rule {
                deleted_at: Some(time::timestamp(time::now()))
            })
            .await?;
            self.bump_revision.execute(locked.id).await?;
            Ok(true)
        })))
        .await
    }
}
