//! Deletes a calendar.

use laravel::model::update;

use crate::error::OpeningHoursError;
use crate::events::OpeningHoursDeleted;
use crate::models::{Calendar, Interval};
use crate::support::{time, writer};

/// Soft-deletes a calendar (restorable by the next sync) or removes it for good (the database
/// cascades its schedules, exceptions and ranges). A soft delete also drops the calendar's
/// materialized intervals, so the interval conditions never match it.
#[derive(Debug, Clone, Copy, Default)]
pub struct DeleteCalendar;

impl DeleteCalendar {
    /// Whether it was deleted.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn execute(self, calendar: &Calendar, force: bool) -> Result<bool, OpeningHoursError> {
        let row = calendar.clone();
        let deleted = writer::transaction(async move || {
            let mut row = row;
            Interval::query()
                .filter(Interval::calendar_id.eq(row.id))
                .delete()
                .await?;
            if force {
                row.delete().await?;
            } else {
                update!(row {
                    deleted_at: Some(time::timestamp(time::now()))
                })
                .await?;
            }
            Ok(true)
        })
        .await?;
        if deleted {
            OpeningHoursDeleted {
                calendar_id: calendar.id,
                owner_type: calendar.owner_type.clone(),
                owner_id: calendar.owner_id,
                calendar_key: calendar.key.clone(),
                forced: force,
            }
            .dispatch()
            .await?;
        }
        Ok(deleted)
    }
}
