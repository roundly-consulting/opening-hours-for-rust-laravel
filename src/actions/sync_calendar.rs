//! Writes a whole definition.

use laravel::db;
use laravel::model::{create, update};
use package_toolkit_for_rust_laravel::reference::ModelRef;

use crate::data::{CalendarData, ExceptionData, ScheduleData};
use crate::error::OpeningHoursError;
use crate::events::OpeningHoursUpdated;
use crate::models::{Calendar, ExceptionRange, ExceptionRule, Schedule, ScheduleRange};
use crate::support::{guard, time, writer};

/// Writes a whole definition to an owner's calendar in one transaction: validate →
/// create-or-restore the header → lock → optimistic revision check → upsert schedules and
/// exceptions by id (ids must belong to this calendar) → soft-delete what is gone → replace
/// ranges → exactly one revision bump and one `OpeningHoursUpdated` after commit.
#[derive(Debug, Clone, Copy, Default)]
pub struct SyncCalendar;

impl SyncCalendar {
    /// The written calendar header.
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::OwnerNotPersisted`], [`OpeningHoursError::InvalidOpeningHours`] (an
    /// invalid key or definition, the calendar limit, a foreign id),
    /// [`OpeningHoursError::Stale`] when `expected_revision` no longer matches, or a database
    /// error.
    pub async fn execute(
        self,
        owner: &ModelRef,
        data: &CalendarData,
        key: &str,
        expected_revision: Option<i64>,
    ) -> Result<Calendar, OpeningHoursError> {
        let owner_id = writer::persisted(owner)?;
        writer::check_sync(data, key)?;
        let owner_type = owner.kind.clone();
        let calendar = Box::pin(guard::suppress(writer::transaction(async || {
            write(&owner_type, owner_id, data, key, expected_revision).await
        })))
        .await?;
        OpeningHoursUpdated {
            calendar_id: calendar.id,
            owner_type: calendar.owner_type.clone(),
            owner_id: calendar.owner_id,
            calendar_key: calendar.key.clone(),
            revision: calendar.revision,
        }
        .dispatch()
        .await?;
        Ok(calendar)
    }
}

async fn find(owner_type: &str, owner_id: crate::HostKey, key: &str) -> Result<Option<Calendar>, OpeningHoursError> {
    Ok(Calendar::query()
        .filter(Calendar::for_owner(owner_type, owner_id) & Calendar::key.eq(key))
        .first()
        .await?)
}

async fn write(
    owner_type: &str,
    owner_id: crate::HostKey,
    data: &CalendarData,
    key: &str,
    expected_revision: Option<i64>,
) -> Result<Calendar, OpeningHoursError> {
    let existing = find(owner_type, owner_id, key).await?;
    // A restore brings a calendar back to life: it counts like a new one.
    if existing.as_ref().is_none_or(Calendar::trashed) {
        writer::check_calendar_limit(owner_type, owner_id).await?;
    }
    let (id, is_new) = match &existing {
        Some(calendar) => (calendar.id, false),
        None => create_or_first(owner_type, owner_id, key).await?,
    };
    let mut calendar = writer::lock(id).await?;
    writer::check_revision(expected_revision, is_new || calendar.trashed(), calendar.revision)?;
    if calendar.trashed() {
        update!(calendar { deleted_at: None }).await?;
    }
    sync_schedules(calendar.id, &data.schedules).await?;
    sync_exceptions(calendar.id, &data.exceptions).await?;
    update!(calendar {
        timezone: data.timezone.clone(),
        label: data.label.clone(),
        meta: data.meta.clone(),
    })
    .await?;
    Calendar::query()
        .filter(Calendar::id.eq(calendar.id))
        .increment(Calendar::revision, 1)
        .await?;
    writer::lock(calendar.id).await
}

type Boxed<T> = std::pin::Pin<Box<dyn Future<Output = T> + Send>>;

/// Creates the header, or reads the one a concurrent writer created first (inside a
/// savepoint, so the refused insert doesn't abort the transaction on PostgreSQL).
// Boxed: the nested transaction's future is `Send` only for concrete lifetimes, which the API's
// `async_trait` futures can't name.
fn create_or_first(
    owner_type: &str,
    owner_id: crate::HostKey,
    key: &str,
) -> Boxed<Result<(i64, bool), OpeningHoursError>> {
    let (owner_type, key) = (owner_type.to_owned(), key.to_owned());
    Box::pin(async move { create_or_first_unboxed(&owner_type, owner_id, &key).await })
}

async fn create_or_first_unboxed(
    owner_type: &str,
    owner_id: crate::HostKey,
    key: &str,
) -> Result<(i64, bool), OpeningHoursError> {
    let (kind, name) = (owner_type.to_owned(), key.to_owned());
    let created = db::transaction(async move |_tx| {
        create!(Calendar {
            owner_type: kind,
            owner_id: owner_id,
            key: name,
            revision: 0_i64,
        })
        .await
    })
    .await;
    match created {
        Ok(calendar) => Ok((calendar.id, true)),
        Err(error) if db::is_unique_violation(&error) => match find(owner_type, owner_id, key).await? {
            Some(calendar) => Ok((calendar.id, false)),
            None => Err(OpeningHoursError::lift(error)),
        },
        Err(error) => Err(OpeningHoursError::lift(error)),
    }
}

async fn sync_schedules(calendar_id: i64, schedules: &[ScheduleData]) -> Result<(), OpeningHoursError> {
    let existing = Schedule::query()
        .filter(Schedule::calendar_id.eq(calendar_id))
        .get()
        .await?;
    let known: Vec<i64> = existing.iter().map(|schedule| schedule.id).collect();
    writer::check_ids(&known, writer::schedule_ids(schedules), "schedules")?;
    let mut kept = Vec::with_capacity(schedules.len());
    for (position, schedule) in schedules.iter().enumerate() {
        let window = if schedule.is_base() {
            None
        } else {
            schedule.window.as_ref()
        };
        let (recurrence, from, until) = writer::window_columns(window);
        let position = i64::try_from(position).unwrap_or(i64::MAX);
        let model = schedule
            .id
            .and_then(|id| existing.iter().find(|row| row.id == id).cloned());
        let id = match model {
            None => {
                create!(Schedule {
                    calendar_id: calendar_id,
                    label: schedule.label.clone(),
                    priority: schedule.priority,
                    recurrence: recurrence,
                    effective_from: from,
                    effective_until: until,
                    position: position,
                    meta: schedule.meta.clone(),
                })
                .await?
                .id
            }
            Some(mut model) => {
                update!(model {
                    label: schedule.label.clone(),
                    priority: schedule.priority,
                    recurrence: recurrence,
                    effective_from: from,
                    effective_until: until,
                    position: position,
                    meta: schedule.meta.clone(),
                    deleted_at: None,
                })
                .await?;
                ScheduleRange::query()
                    .filter(ScheduleRange::schedule_id.eq(model.id))
                    .delete()
                    .await?;
                model.id
            }
        };
        writer::insert_schedule_ranges(id, &schedule.week).await?;
        kept.push(id);
    }
    let gone = Schedule::query()
        .filter(Schedule::calendar_id.eq(calendar_id) & Schedule::kept() & Schedule::id.is_not_in(kept))
        .get()
        .await?;
    let now = time::timestamp(time::now());
    for mut schedule in gone {
        update!(schedule { deleted_at: Some(now) }).await?;
    }
    Ok(())
}

async fn sync_exceptions(calendar_id: i64, exceptions: &[ExceptionData]) -> Result<(), OpeningHoursError> {
    let existing = ExceptionRule::query()
        .filter(ExceptionRule::calendar_id.eq(calendar_id))
        .get()
        .await?;
    let known: Vec<i64> = existing.iter().map(|rule| rule.id).collect();
    writer::check_ids(&known, writer::exception_ids(exceptions), "exceptions")?;
    let mut kept = Vec::with_capacity(exceptions.len());
    for (position, exception) in exceptions.iter().enumerate() {
        let (recurrence, from, until) = writer::window_columns(Some(&exception.window));
        let (Some(starts_on), Some(ends_on)) = (from, until) else {
            continue;
        };
        let position = i64::try_from(position).unwrap_or(i64::MAX);
        let model = exception
            .id
            .and_then(|id| existing.iter().find(|row| row.id == id).cloned());
        let id = match model {
            None => {
                create!(ExceptionRule {
                    calendar_id: calendar_id,
                    recurrence: recurrence,
                    starts_on: starts_on,
                    ends_on: ends_on,
                    label: exception.label.clone(),
                    position: position,
                    meta: exception.meta.clone(),
                })
                .await?
                .id
            }
            Some(mut model) => {
                update!(model {
                    recurrence: recurrence,
                    starts_on: starts_on,
                    ends_on: ends_on,
                    label: exception.label.clone(),
                    position: position,
                    meta: exception.meta.clone(),
                    deleted_at: None,
                })
                .await?;
                ExceptionRange::query()
                    .filter(ExceptionRange::exception_rule_id.eq(model.id))
                    .delete()
                    .await?;
                model.id
            }
        };
        writer::insert_exception_ranges(id, &exception.ranges).await?;
        kept.push(id);
    }
    let gone = ExceptionRule::query()
        .filter(ExceptionRule::calendar_id.eq(calendar_id) & ExceptionRule::kept() & ExceptionRule::id.is_not_in(kept))
        .get()
        .await?;
    let now = time::timestamp(time::now());
    for mut rule in gone {
        update!(rule { deleted_at: Some(now) }).await?;
    }
    Ok(())
}
