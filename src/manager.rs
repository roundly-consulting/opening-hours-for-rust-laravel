//! The API's implementation (the PHP `OpeningHoursManager`): thin methods over the actions.
//! Reads go header → memo `calendar:revision` → definition cache → database.

use std::sync::Arc;

use laravel::time::{SignedDuration, Timestamp, ZonedDateTime};
use package_toolkit_for_rust_laravel::async_trait;

use crate::actions::{
    AddException, AddOpenDays, AddOpenTime, BumpRevision, DeleteCalendar, MaterializeIntervals, Prune, RemoveException,
    SyncCalendar,
};
use crate::builders::CalendarBuilder;
use crate::config::{OpeningHoursConfig, Settings};
use crate::contract::OpeningHoursApi;
use crate::data::{CalendarData, ExceptionData, PruneResult};
use crate::engine::Definition;
use crate::error::OpeningHoursError;
use crate::models::{Calendar, ExceptionRule};
use crate::opening_hours::OpeningHours;
use crate::owner::{OpeningHoursOwner, OwnerSnapshot, owner_key};
use crate::support::{cache, materialize, memo, timezone, writer};

/// The manager behind [`opening_hours()`](crate::opening_hours).
#[derive(Debug, Clone, Copy, Default)]
pub struct OpeningHoursManager;

/// The configured calendar key when `calendar` is `None`.
pub(crate) fn key_of(calendar: Option<&str>) -> String {
    calendar.map_or_else(
        || OpeningHoursConfig::current().default_calendar().to_owned(),
        str::to_owned,
    )
}

/// The owner's live calendar `key`, by one indexed read; `None` for an owner never saved.
pub(crate) async fn header(owner: &dyn OpeningHoursOwner, key: &str) -> Result<Option<Calendar>, OpeningHoursError> {
    let reference = owner.owner_reference();
    let Ok(id) = owner_key(&reference) else {
        return Ok(None);
    };
    if !crate::keys::is_persisted(&id) {
        return Ok(None);
    }
    Ok(Calendar::query()
        .filter(Calendar::for_owner(&reference.kind, id) & Calendar::key.eq(key) & Calendar::kept())
        .first()
        .await?)
}

/// The header `delete()` removes: a live one, or with `force` a soft-deleted one too.
pub(crate) async fn deletable(
    owner: &dyn OpeningHoursOwner,
    key: &str,
    force: bool,
) -> Result<Option<Calendar>, OpeningHoursError> {
    let reference = owner.owner_reference();
    let Ok(id) = owner_key(&reference) else {
        return Ok(None);
    };
    let condition = Calendar::for_owner(&reference.kind, id) & Calendar::key.eq(key);
    let condition = if force { condition } else { condition & Calendar::kept() };
    Ok(Calendar::query().filter(condition).first().await?)
}

/// A stored definition, compiled, through the memo and the cache.
pub(crate) async fn definition(calendar: &Calendar) -> Result<Arc<Definition>, OpeningHoursError> {
    let memo = memo::memo().await;
    if let Some(definition) = memo.get(calendar.id, calendar.revision) {
        return Ok(definition);
    }
    // A revision read inside an open transaction is not committed: a rollback hands it out
    // again, so nothing read there may outlive the transaction.
    let committed = !writer::in_transaction().await;
    let data = if let Some(data) = cache::get(calendar.id, calendar.revision).await {
        data
    } else {
        let data = calendar.to_data().await?;
        if committed {
            cache::put(calendar.id, calendar.revision, &data).await;
        }
        data
    };
    let definition = Arc::new(Definition::compile(data.with_revision(Some(calendar.revision))));
    if committed {
        memo.put(calendar.id, calendar.revision, Arc::clone(&definition));
    }
    Ok(definition)
}

/// The query object of a stored calendar, evaluated with the owner's hooks.
pub(crate) async fn build(
    calendar: &Calendar,
    owner: &dyn OpeningHoursOwner,
) -> Result<OpeningHours, OpeningHoursError> {
    let settings = Settings::current();
    let zone = timezone::resolve(
        &[calendar.timezone.as_deref(), owner.owner_timezone().as_deref()],
        settings.timezone.as_deref(),
    )?;
    Ok(OpeningHours::from_definition(
        definition(calendar).await?,
        zone,
        owner.owner_dynamic_exceptions(),
        settings,
    ))
}

/// Never open, in the owner's timezone, with its providers.
pub(crate) fn empty(owner: &dyn OpeningHoursOwner) -> Result<OpeningHours, OpeningHoursError> {
    let hours = OpeningHours::empty(owner.owner_timezone().as_deref())?;
    Ok(hours.with_dynamic_exceptions(owner.owner_dynamic_exceptions()))
}

#[async_trait]
impl OpeningHoursApi for OpeningHoursManager {
    async fn hours(
        &self,
        owner: &dyn OpeningHoursOwner,
        calendar: Option<&str>,
    ) -> Result<OpeningHours, OpeningHoursError> {
        match header(owner, &key_of(calendar)).await? {
            Some(header) => build(&header, owner).await,
            None => empty(owner),
        }
    }

    async fn add_open_days(
        &self,
        owner: &dyn OpeningHoursOwner,
        from: Timestamp,
        days: i64,
        calendar: Option<&str>,
    ) -> Result<ZonedDateTime, OpeningHoursError> {
        AddOpenDays.execute(&self.hours(owner, calendar).await?, from, days)
    }

    async fn add_open_time(
        &self,
        owner: &dyn OpeningHoursOwner,
        from: Timestamp,
        duration: SignedDuration,
        calendar: Option<&str>,
    ) -> Result<ZonedDateTime, OpeningHoursError> {
        AddOpenTime.execute(&self.hours(owner, calendar).await?, from, duration)
    }

    async fn calendar(
        &self,
        owner: &dyn OpeningHoursOwner,
        calendar: Option<&str>,
    ) -> Result<Option<Calendar>, OpeningHoursError> {
        header(owner, &key_of(calendar)).await
    }

    async fn has(&self, owner: &dyn OpeningHoursOwner, calendar: Option<&str>) -> Result<bool, OpeningHoursError> {
        Ok(self.calendar(owner, calendar).await?.is_some())
    }

    async fn edit(
        &self,
        owner: &dyn OpeningHoursOwner,
        calendar: Option<&str>,
    ) -> Result<CalendarBuilder, OpeningHoursError> {
        let header = self.calendar(owner, calendar).await?;
        let current = match &header {
            Some(header) => Some(self.definition_data(header).await?),
            None => None,
        };
        Ok(CalendarBuilder::attached(
            current.as_ref(),
            header.as_ref().map_or(0, |header| header.revision),
            OwnerSnapshot::of(owner),
            calendar,
        ))
    }

    async fn sync(
        &self,
        owner: &dyn OpeningHoursOwner,
        data: CalendarData,
        calendar: Option<&str>,
        expected_revision: Option<i64>,
    ) -> Result<OpeningHours, OpeningHoursError> {
        let header =
            Box::pin(SyncCalendar.execute(&owner.owner_reference(), &data, &key_of(calendar), expected_revision))
                .await?;
        build(&header, owner).await
    }

    async fn delete(
        &self,
        owner: &dyn OpeningHoursOwner,
        calendar: Option<&str>,
        force: bool,
    ) -> Result<bool, OpeningHoursError> {
        match deletable(owner, &key_of(calendar), force).await? {
            Some(header) => DeleteCalendar.execute(&header, force).await,
            None => Ok(false),
        }
    }

    async fn refresh(&self, owner: &dyn OpeningHoursOwner, calendar: Option<&str>) -> Result<(), OpeningHoursError> {
        if let Some(header) = self.calendar(owner, calendar).await? {
            BumpRevision.execute(header.id).await?;
        }
        Ok(())
    }

    async fn definition_data(&self, calendar: &Calendar) -> Result<CalendarData, OpeningHoursError> {
        // A model edit rolls the stored revision but can't reach the value in hand: read the
        // header again so the memo and the cache are asked for the current revision.
        let stored = Calendar::query().find(calendar.id).await?;
        Ok(definition(stored.as_ref().unwrap_or(calendar)).await?.data.clone())
    }

    async fn add_exception(
        &self,
        owner: &dyn OpeningHoursOwner,
        data: ExceptionData,
        calendar: Option<&str>,
    ) -> Result<ExceptionRule, OpeningHoursError> {
        let live = AddException::live(&owner.owner_reference(), &key_of(calendar)).await?;
        Box::pin(AddException::default().execute(&live, data)).await
    }

    async fn remove_exception(
        &self,
        owner: &dyn OpeningHoursOwner,
        rule_id: i64,
        calendar: Option<&str>,
    ) -> Result<bool, OpeningHoursError> {
        let live = AddException::live(&owner.owner_reference(), &key_of(calendar)).await?;
        RemoveException::default().execute(&live, rule_id).await
    }

    async fn prune(
        &self,
        exceptions_after_days: Option<i64>,
        trashed_after_days: Option<i64>,
        dry_run: bool,
    ) -> Result<PruneResult, OpeningHoursError> {
        Prune::default()
            .execute(exceptions_after_days, trashed_after_days, dry_run)
            .await
    }

    async fn materialize(&self, calendar_id: i64) -> Result<u64, OpeningHoursError> {
        rebuild(calendar_id).await
    }

    async fn flush_memo(&self) {
        memo::memo().await.flush();
    }
}

/// Passes before a rebuild gives up chasing a calendar that keeps changing.
const MAX_PASSES: usize = 5;

/// Rebuilds one calendar's intervals until the state it started from is still current: a change
/// committed while the queued job runs can't queue another (the unique lock is held), so the
/// intervals would otherwise stay stale until the next roll.
pub(crate) async fn rebuild(calendar_id: i64) -> Result<u64, OpeningHoursError> {
    let mut stored = 0;
    for _ in 0..MAX_PASSES {
        let Some(calendar) = Calendar::query().find(calendar_id).await? else {
            return Ok(stored);
        };
        let hours = materialize::hours_for(&calendar).await?;
        let (from, to) = materialize::window(&hours);
        stored = MaterializeIntervals.execute(&calendar, &hours, from, to).await?;
        let current = Calendar::query().find(calendar_id).await?;
        let settled = current
            .is_none_or(|current| current.revision == calendar.revision && current.trashed() == calendar.trashed());
        if settled {
            break;
        }
    }
    Ok(stored)
}
