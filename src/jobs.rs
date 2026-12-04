//! The queued rebuild of one calendar's materialized intervals.

use laravel::cache;
use laravel::queue::{Queueable, job};
use laravel::time::ToSpan;

use crate::config::OpeningHoursConfig;
use crate::error::OpeningHoursError;

/// Rebuilds one calendar's materialized intervals over the configured horizon. Unique per
/// calendar (at most one queued at a time), and carries only the id.
#[derive(Debug, Queueable)]
pub struct MaterializeIntervalsJob {
    /// The calendar.
    pub calendar_id: i64,
}

fn unique_key(calendar_id: i64) -> String {
    format!("opening-hours:materialize-job:{calendar_id}")
}

impl MaterializeIntervalsJob {
    /// Queues the rebuild unless one is already pending: `false` when it was.
    pub(crate) async fn dispatch_for(calendar_id: i64) -> Result<bool, OpeningHoursError> {
        if !cache::add(&unique_key(calendar_id), true, 1.hours()).await? {
            return Ok(false);
        }
        let config = OpeningHoursConfig::current();
        let pending = Self { calendar_id }.dispatch();
        let pending = match config.queue_connection.get() {
            Some(connection) => pending.on_connection(connection),
            None => pending,
        };
        let pending = match config.queue.get() {
            Some(queue) => pending.on_queue(queue),
            None => pending,
        };
        pending.await?;
        Ok(true)
    }
}

#[job(name = "opening-hours.materialize-intervals")]
impl MaterializeIntervalsJob {
    async fn handle(self) -> laravel::Result<()> {
        let result = crate::manager::rebuild(self.calendar_id).await;
        cache::forget(&unique_key(self.calendar_id)).await?;
        result?;
        Ok(())
    }
}
