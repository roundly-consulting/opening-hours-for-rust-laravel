//! Rolls a calendar's revision.

use crate::error::OpeningHoursError;
use crate::events::OpeningHoursUpdated;
use crate::models::Calendar;

/// Atomically increments a calendar's revision, which retires every cached definition of it,
/// and announces the change after commit (`OpeningHoursUpdated`). Hosts reach it through the
/// API's `refresh()`.
#[derive(Debug, Clone, Copy, Default)]
pub struct BumpRevision;

impl BumpRevision {
    /// The new revision; `0` when the calendar doesn't exist (trashed ones included).
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn execute(self, calendar_id: i64) -> Result<i64, OpeningHoursError> {
        Calendar::query()
            .filter(Calendar::id.eq(calendar_id))
            .increment(Calendar::revision, 1)
            .await?;
        let Some(calendar) = Calendar::query().find(calendar_id).await? else {
            return Ok(0);
        };
        OpeningHoursUpdated {
            calendar_id: calendar.id,
            owner_type: calendar.owner_type.clone(),
            owner_id: calendar.owner_id,
            calendar_key: calendar.key.clone(),
            revision: calendar.revision,
        }
        .dispatch()
        .await?;
        Ok(calendar.revision)
    }
}
