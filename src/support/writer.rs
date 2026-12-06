//! What the write actions share (the PHP `CalendarWriter` and `WriteChecks`): the checks a write
//! runs before it touches a row, window ⇄ column mapping, bulk range inserts and transactions.
//! The fake runs the same checks, so it refuses exactly what production refuses.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};

use laravel::db;
use laravel::model::row;
use laravel::time::civil::Date;
use regex::Regex;

use crate::config::OpeningHoursConfig;
use crate::data::{CalendarData, ExceptionData, ScheduleData};
use crate::enums::{Recurrence, ViolationCode};
use crate::error::OpeningHoursError;
use crate::models::{Calendar, ExceptionRange, ScheduleRange};
use crate::support::php;
use crate::validation::{DefinitionValidator, Violation, ViolationList};
use crate::values::{DateWindow, LocalDate, TimeRange};

static KEY_PATTERN: LazyLock<Regex> = LazyLock::new(|| php::regex(r"^[a-z0-9][a-z0-9_-]{0,63}$"));

/// A package error as a framework error, unwrapping a framework error the package wrapped.
pub(crate) fn framework(error: OpeningHoursError) -> laravel::Error {
    match error {
        OpeningHoursError::Framework(inner) => inner,
        other => laravel::Error::from(other),
    }
}

/// Runs `work` in a transaction on the default connection.
pub(crate) async fn transaction<T>(
    work: impl AsyncFnOnce() -> Result<T, OpeningHoursError>,
) -> Result<T, OpeningHoursError> {
    db::transaction(async move |_tx| work().await.map_err(framework))
        .await
        .map_err(OpeningHoursError::lift)
}

/// Whether the current task runs inside a database transaction (nothing read there may be
/// cached: a rollback hands the same revision out again).
pub(crate) async fn in_transaction() -> bool {
    // `after_commit` runs its callback at once outside a transaction, and only on commit inside
    // one: whether it ran tells which.
    let ran = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&ran);
    let registered = db::after_commit(move || async move {
        flag.store(true, Ordering::Relaxed);
        Ok(())
    })
    .await;
    registered.is_err() || !ran.load(Ordering::Relaxed)
}

/// A well-formed calendar key and a valid definition.
pub(crate) fn check_sync(data: &CalendarData, key: &str) -> Result<(), OpeningHoursError> {
    if !KEY_PATTERN.is_match(key) {
        return Err(OpeningHoursError::violation(
            Violation::new(ViolationCode::InvalidCalendarKey, "key").with("value", key),
        ));
    }
    check_definition(data)
}

/// A new or restored calendar must fit under `limits.calendars` for its owner.
pub(crate) async fn check_calendar_limit(owner_type: &str, owner_id: crate::HostKey) -> Result<(), OpeningHoursError> {
    let limit = OpeningHoursConfig::current().limits().calendars;
    let count = Calendar::query()
        .filter(Calendar::for_owner(owner_type, owner_id) & Calendar::kept())
        .count()
        .await?;
    if i64::try_from(count).unwrap_or(i64::MAX) >= limit {
        return Err(OpeningHoursError::violation(
            Violation::new(ViolationCode::LimitExceeded, "key").with("limit", limit),
        ));
    }
    Ok(())
}

/// `0` means "must not exist yet"; any other number must match the stored revision of a live
/// calendar. A new or soft-deleted calendar counts as fresh.
pub(crate) fn check_revision(expected: Option<i64>, fresh: bool, current: i64) -> Result<(), OpeningHoursError> {
    if let Some(expected) = expected {
        let stale = if expected == 0 {
            !fresh
        } else {
            fresh || current != expected
        };
        if stale {
            return Err(OpeningHoursError::Stale {
                expected,
                actual: if fresh { 0 } else { current },
            });
        }
    }
    Ok(())
}

/// The IDOR guard: an id in the payload must belong to this calendar.
pub(crate) fn check_ids(
    known: &[i64],
    ids: impl IntoIterator<Item = Option<i64>>,
    path: &str,
) -> Result<(), OpeningHoursError> {
    let violations: Vec<Violation> = ids
        .into_iter()
        .enumerate()
        .filter_map(|(index, id)| {
            let id = id?;
            (!known.contains(&id))
                .then(|| Violation::new(ViolationCode::UnknownId, format!("{path}.{index}.id")).with("id", id))
        })
        .collect();
    if violations.is_empty() {
        return Ok(());
    }
    Err(OpeningHoursError::InvalidOpeningHours {
        violations: ViolationList::new(violations),
    })
}

/// The ids of `schedules`.
pub(crate) fn schedule_ids(schedules: &[ScheduleData]) -> Vec<Option<i64>> {
    schedules.iter().map(|schedule| schedule.id).collect()
}

/// The ids of `exceptions`.
pub(crate) fn exception_ids(exceptions: &[ExceptionData]) -> Vec<Option<i64>> {
    exceptions.iter().map(|exception| exception.id).collect()
}

/// One more exception, validated against the whole current definition (overlaps, duplicates,
/// limits). An `id` on it is dropped: adding always creates a new rule.
pub(crate) fn check_exception(current: &CalendarData, data: ExceptionData) -> Result<ExceptionData, OpeningHoursError> {
    let mut data = data;
    data.id = None;
    let mut candidate = current.clone();
    candidate.revision = None;
    candidate.exceptions.push(data.clone());
    check_definition(&candidate)?;
    Ok(data)
}

fn check_definition(data: &CalendarData) -> Result<(), OpeningHoursError> {
    let violations = DefinitionValidator::validate(data, &OpeningHoursConfig::current().limits());
    if violations.is_empty() {
        return Ok(());
    }
    Err(OpeningHoursError::InvalidOpeningHours { violations })
}

/// A window as `(recurrence, from, until)` columns; yearly bounds use the leap year 2000.
pub(crate) fn window_columns(window: Option<&DateWindow>) -> (Recurrence, Option<Date>, Option<Date>) {
    match window {
        Some(DateWindow::Yearly(window)) => (
            Recurrence::Yearly,
            window.from.to_date_in(2000, false).to_civil(),
            window.until.to_date_in(2000, true).to_civil(),
        ),
        Some(DateWindow::Absolute(window)) => (
            Recurrence::None,
            window.from.and_then(LocalDate::to_civil),
            window.until.and_then(LocalDate::to_civil),
        ),
        None => (Recurrence::None, None, None),
    }
}

fn position(index: usize) -> i64 {
    i64::try_from(index).unwrap_or(i64::MAX)
}

/// Inserts a schedule's ranges, day by day in definition order.
pub(crate) async fn insert_schedule_ranges(
    schedule_id: i64,
    week: &crate::data::WeekData,
) -> Result<(), OpeningHoursError> {
    let now = laravel::time::Timestamp::from_second(crate::support::time::now()).ok();
    let rows: Vec<_> = week
        .ranges()
        .iter()
        .flat_map(|(weekday, ranges)| {
            ranges.iter().enumerate().map(move |(index, range)| {
                row!(ScheduleRange {
                    schedule_id: schedule_id,
                    weekday: *weekday,
                    start_minute: range.start.minutes(),
                    end_minute: range.end.minutes(),
                    capacity: range.capacity,
                    label: range.label.clone(),
                    meta: range.meta.clone(),
                    position: position(index),
                    created_at: now,
                    updated_at: now,
                })
            })
        })
        .collect();
    if !rows.is_empty() {
        ScheduleRange::insert(rows).await?;
    }
    Ok(())
}

/// Inserts an exception's ranges in order.
pub(crate) async fn insert_exception_ranges(rule_id: i64, ranges: &[TimeRange]) -> Result<(), OpeningHoursError> {
    let now = laravel::time::Timestamp::from_second(crate::support::time::now()).ok();
    let rows: Vec<_> = ranges
        .iter()
        .enumerate()
        .map(|(index, range)| {
            row!(ExceptionRange {
                exception_rule_id: rule_id,
                start_minute: range.start.minutes(),
                end_minute: range.end.minutes(),
                capacity: range.capacity,
                label: range.label.clone(),
                meta: range.meta.clone(),
                position: position(index),
                created_at: now,
                updated_at: now,
            })
        })
        .collect();
    if !rows.is_empty() {
        ExceptionRange::insert(rows).await?;
    }
    Ok(())
}

/// The owner's key, refusing an owner that was never saved (key below 1).
pub(crate) fn persisted(
    owner: &package_toolkit_for_rust_laravel::reference::ModelRef,
) -> Result<crate::HostKey, OpeningHoursError> {
    let id = crate::owner::owner_key(owner)?;
    if !crate::keys::is_persisted(&id) {
        return Err(OpeningHoursError::OwnerNotPersisted);
    }
    Ok(id)
}

/// The calendar row, locked for update (trashed included).
pub(crate) async fn lock(calendar_id: i64) -> Result<Calendar, OpeningHoursError> {
    Calendar::query()
        .filter(Calendar::id.eq(calendar_id))
        .lock_for_update()
        .first()
        .await?
        .ok_or_else(|| OpeningHoursError::CalendarNotFound {
            key: calendar_id.to_string(),
        })
}
