//! The opt-in materialized-interval layer: evaluating a stored calendar the way its owner sees
//! it, the horizon, and queueing the rebuild.

use crate::config::OpeningHoursConfig;
use crate::error::OpeningHoursError;
use crate::helper::api;
use crate::models::Calendar;
use crate::opening_hours::OpeningHours;
use crate::owner::owners;
use crate::values::LocalDate;

/// The calendar evaluated like its owner sees it: through the owner's hooks when its type is
/// registered (soft-deleted owners included), else on its own.
pub(crate) async fn hours_for(calendar: &Calendar) -> Result<OpeningHours, OpeningHoursError> {
    if let Some(owner) = owners()
        .await
        .load(&calendar.owner_type, calendar.owner_id, true)
        .await?
    {
        return api().await?.hours(&owner, Some(&calendar.key)).await;
    }
    OpeningHours::make(calendar.to_data().await?, calendar.timezone.as_deref())
}

/// `today − days_behind … today + days_ahead`, in calendar-local days.
pub(crate) fn window(hours: &OpeningHours) -> (LocalDate, LocalDate) {
    let config = OpeningHoursConfig::current();
    let today = hours.today();
    (
        today.sub_days(config.materialize_days_behind.get()),
        today.add_days(config.materialize_days_ahead.get()),
    )
}
