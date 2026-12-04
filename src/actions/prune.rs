//! Housekeeping.

use std::collections::BTreeSet;

use laravel::model::update;
use laravel::time::civil::Date;

use crate::actions::BumpRevision;
use crate::data::PruneResult;
use crate::enums::Recurrence;
use crate::error::OpeningHoursError;
use crate::models::{Calendar, ExceptionRule, Schedule};
use crate::support::{guard, time};
use crate::values::LocalDate;

/// Rows per batch.
const CHUNK: u64 = 500;

/// Soft-deletes one-off exceptions that ended more than N days ago and purges soft-deleted rows
/// older than M days. Batched by id; each affected live calendar gets exactly one revision bump.
#[derive(Debug, Clone, Copy, Default)]
pub struct Prune {
    bump_revision: BumpRevision,
}

impl Prune {
    /// What was (or with `dry_run`, would be) pruned; `None` skips a step.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn execute(
        self,
        exceptions_after_days: Option<i64>,
        trashed_after_days: Option<i64>,
        dry_run: bool,
    ) -> Result<PruneResult, OpeningHoursError> {
        guard::suppress(async move {
            let exceptions_pruned = match exceptions_after_days {
                Some(days) => self.prune_exceptions(days, dry_run).await?,
                None => 0,
            };
            let rows_purged = match trashed_after_days {
                Some(days) => purge_trashed(days, dry_run).await?,
                None => 0,
            };
            Ok(PruneResult {
                exceptions_pruned,
                rows_purged,
            })
        })
        .await
    }

    async fn prune_exceptions(self, days: i64, dry_run: bool) -> Result<i64, OpeningHoursError> {
        // One indexed comparison against today's date in the westernmost zone (UTC−12): a date
        // that has not ended there yet may still be in effect for some calendar.
        let today = time::now().saturating_sub(43_200).div_euclid(86_400);
        let cutoff = cutoff_date(today.saturating_sub(days.max(0)));
        let condition = || {
            ExceptionRule::recurrence.eq(Recurrence::None) & ExceptionRule::ends_on.lt(cutoff) & ExceptionRule::kept()
        };
        if dry_run {
            return Ok(count(ExceptionRule::query().filter(condition()).count().await?));
        }
        let mut pruned = 0_i64;
        let mut calendars = BTreeSet::new();
        let mut after = 0_i64;
        loop {
            let batch = ExceptionRule::query()
                .filter(condition() & ExceptionRule::id.gt(after))
                .order_by(ExceptionRule::id)
                .limit(CHUNK)
                .get()
                .await?;
            if batch.is_empty() {
                break;
            }
            for mut rule in batch {
                after = rule.id;
                calendars.insert(rule.calendar_id);
                update!(rule {
                    deleted_at: Some(time::timestamp(time::now()))
                })
                .await?;
                pruned = pruned.saturating_add(1);
            }
        }
        for calendar_id in calendars {
            self.bump_revision.execute(calendar_id).await?;
        }
        Ok(pruned)
    }
}

fn cutoff_date(epoch_day: i64) -> Date {
    LocalDate::from_epoch_day(epoch_day).to_civil().unwrap_or(Date::MIN)
}

fn count(rows: u64) -> i64 {
    i64::try_from(rows).unwrap_or(i64::MAX)
}

/// Purges the soft-deleted rows of one model older than `cutoff`, in batches.
macro_rules! purge {
    ($model:ident, $cutoff:expr, $dry_run:expr) => {{
        let condition = || $model::deleted_at.is_not_null() & $model::deleted_at.lt($cutoff);
        if $dry_run {
            count($model::query().filter(condition()).count().await?)
        } else {
            let mut purged = 0_i64;
            loop {
                let batch = $model::query()
                    .filter(condition())
                    .order_by($model::id)
                    .limit(CHUNK)
                    .get()
                    .await?;
                if batch.is_empty() {
                    break;
                }
                for model in batch {
                    model.delete().await?;
                    purged = purged.saturating_add(1);
                }
            }
            purged
        }
    }};
}

async fn purge_trashed(days: i64, dry_run: bool) -> Result<i64, OpeningHoursError> {
    let cutoff = time::timestamp(time::now().saturating_sub(days.max(0).saturating_mul(86_400)));
    let rules = purge!(ExceptionRule, cutoff, dry_run);
    let schedules = purge!(Schedule, cutoff, dry_run);
    let calendars = purge!(Calendar, cutoff, dry_run);
    Ok(rules.saturating_add(schedules).saturating_add(calendars))
}
