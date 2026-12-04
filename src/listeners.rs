//! The package's listeners: the revision bump of direct row edits (the PHP
//! `BumpsCalendarRevision` trait and the calendar's `updated` hook), the memo, the
//! materialization queue and the owner delete cascade.

use laravel::event::{Dispatcher, Event};
use laravel::model::{Created, Deleted, Updated};

use crate::actions::BumpRevision;
use crate::config::OpeningHoursConfig;
use crate::events::{OpeningHoursDeleted, OpeningHoursUpdated};
use crate::helper::api;
use crate::jobs::MaterializeIntervalsJob;
use crate::models::{Calendar, ExceptionRange, ExceptionRule, Schedule, ScheduleRange};
use crate::owner::{HasOpeningHours, OpeningHoursOwner};
use crate::support::{guard, memo};

/// Bumps a calendar's revision for a direct edit, unless an action is writing.
async fn bump(calendar_id: Option<i64>) -> laravel::Result<()> {
    if guard::suppressed() {
        return Ok(());
    }
    if let Some(calendar_id) = calendar_id {
        BumpRevision.execute(calendar_id).await?;
    }
    Ok(())
}

async fn via_schedule(schedule_id: i64) -> laravel::Result<Option<i64>> {
    Schedule::query()
        .filter(Schedule::id.eq(schedule_id))
        .value::<_, i64>(Schedule::calendar_id)
        .await
}

async fn via_rule(rule_id: i64) -> laravel::Result<Option<i64>> {
    ExceptionRule::query()
        .filter(ExceptionRule::id.eq(rule_id))
        .value::<_, i64>(ExceptionRule::calendar_id)
        .await
}

/// Registers the revision bumps of direct edits to definition rows (saved, deleted, restored),
/// and of the calendar header's `timezone`, `label` and `meta`.
pub(crate) fn listen_for_direct_edits(events: &mut Dispatcher) {
    events
        .listen_at_dispatch(async |event: Event<Created<Schedule>>| bump(Some(event.model.calendar_id)).await)
        .listen_at_dispatch(async |event: Event<Updated<Schedule>>| bump(Some(event.model.calendar_id)).await)
        .listen_at_dispatch(async |event: Event<Deleted<Schedule>>| bump(Some(event.model.calendar_id)).await)
        .listen_at_dispatch(async |event: Event<Created<ExceptionRule>>| bump(Some(event.model.calendar_id)).await)
        .listen_at_dispatch(async |event: Event<Updated<ExceptionRule>>| bump(Some(event.model.calendar_id)).await)
        .listen_at_dispatch(async |event: Event<Deleted<ExceptionRule>>| bump(Some(event.model.calendar_id)).await)
        .listen_at_dispatch(async |event: Event<Created<ScheduleRange>>| {
            bump(via_schedule(event.model.schedule_id).await?).await
        })
        .listen_at_dispatch(async |event: Event<Updated<ScheduleRange>>| {
            bump(via_schedule(event.model.schedule_id).await?).await
        })
        .listen_at_dispatch(async |event: Event<Deleted<ScheduleRange>>| {
            bump(via_schedule(event.model.schedule_id).await?).await
        })
        .listen_at_dispatch(async |event: Event<Created<ExceptionRange>>| {
            bump(via_rule(event.model.exception_rule_id).await?).await
        })
        .listen_at_dispatch(async |event: Event<Updated<ExceptionRange>>| {
            bump(via_rule(event.model.exception_rule_id).await?).await
        })
        .listen_at_dispatch(async |event: Event<Deleted<ExceptionRange>>| {
            bump(via_rule(event.model.exception_rule_id).await?).await
        })
        .listen_at_dispatch(async |event: Event<Updated<Calendar>>| {
            let changes = &event.changes;
            if changes.has(Calendar::timezone) || changes.has(Calendar::label) || changes.has(Calendar::meta) {
                bump(Some(event.model.id)).await?;
            }
            Ok(())
        });
}

/// Drops a changed calendar's memo entries, and queues its re-materialization.
pub(crate) fn listen_for_changes(events: &mut Dispatcher) {
    events
        .listen(async |event: Event<OpeningHoursUpdated>| -> laravel::Result<()> {
            memo::memo().await.forget(event.calendar_id);
            if OpeningHoursConfig::current().materialize.0 {
                MaterializeIntervalsJob::dispatch_for(event.calendar_id).await?;
            }
            Ok(())
        })
        .listen(async |event: Event<OpeningHoursDeleted>| -> laravel::Result<()> {
            memo::memo().await.forget(event.calendar_id);
            Ok(())
        });
}

/// A permanently deleted owner takes its calendars along (`OPENING_HOURS_DELETE_WITH_OWNER`); a
/// soft delete is an update, so it keeps them.
pub(crate) fn listen_for_owner<M: HasOpeningHours>(events: &mut Dispatcher) {
    events.listen_at_dispatch(async |event: Event<Deleted<M>>| -> laravel::Result<()> {
        if !OpeningHoursConfig::current().delete_with_owner.0 {
            return Ok(());
        }
        let owner = event.model.owner_reference();
        let id = crate::owner::owner_key(&owner)?;
        let keys = Calendar::query()
            .filter(Calendar::for_owner(&owner.kind, id))
            .pluck::<_, String>(Calendar::key)
            .await?;
        let api = api().await?;
        for key in keys {
            api.delete(&owner, Some(&key), true).await?;
        }
        Ok(())
    });
}
