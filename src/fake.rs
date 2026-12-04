//! A recording test double for the API (the PHP `OpeningHoursFake`).

use std::sync::Mutex;

use laravel::time::{SignedDuration, Timestamp, ZonedDateTime};
use package_toolkit_for_rust_laravel::async_trait;
use package_toolkit_for_rust_laravel::reference::ModelRef;

use crate::builders::CalendarBuilder;
use crate::contract::OpeningHoursApi;
use crate::data::{CalendarData, ExceptionData, PruneResult};
use crate::error::OpeningHoursError;
use crate::manager::{OpeningHoursManager, deletable, header, key_of};
use crate::models::{Calendar, ExceptionRule, Schedule};
use crate::opening_hours::OpeningHours;
use crate::owner::{OpeningHoursOwner, owner_key};
use crate::support::{timezone, writer};

/// Which write a [`RecordedWrite`] was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteOperation {
    /// `sync()`, a builder `save()`, `set_opening_hours()`.
    Sync,
    /// `delete()`.
    Delete,
    /// `refresh()`.
    Refresh,
    /// `exceptions().add()` / `closed()` / `open()`.
    Add,
    /// `exceptions().remove()`.
    Remove,
}

/// What a recorded write carried.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum WritePayload {
    /// The definition synced.
    Definition(Box<CalendarData>),
    /// The exception added.
    Exception(Box<ExceptionData>),
    /// The rule removed.
    RuleId(i64),
    /// Whether a delete was forced.
    Forced(bool),
    /// Nothing (`refresh`).
    None,
}

/// One write the fake intercepted.
#[derive(Debug, Clone, PartialEq)]
pub struct RecordedWrite {
    /// Which.
    pub operation: WriteOperation,
    /// The owner.
    pub owner: ModelRef,
    /// The calendar key.
    pub calendar: String,
    /// What it carried.
    pub payload: WritePayload,
}

impl RecordedWrite {
    fn is_for(&self, operation: WriteOperation, owner: &ModelRef, calendar: &str) -> bool {
        self.operation == operation && self.calendar == calendar && &self.owner == owner
    }
}

/// The fake: every write (`sync()`, `edit()…save()`, `delete()`, `refresh()`,
/// `exceptions()…add/closed/open/remove()` and the owner trait's writes) runs the same checks
/// as the real manager against the database as it is (owner, calendar key, definition, limits,
/// ids, revision, missing calendar) and is recorded but never persisted, so no events fire and
/// no intervals are materialized. A write the real manager would skip (`false`, nothing to
/// delete, refresh or remove) returns the same and is not recorded. Reads still go to the
/// database; `prune()` reports what it would remove and `materialize()` stores nothing.
///
/// ```ignore
/// let fake = Arc::new(OpeningHoursFake::default());
/// app.swap_as(fake.clone() as Arc<dyn OpeningHoursApi>);
/// // …
/// fake.assert_synced(&shop, None);
/// ```
#[derive(Debug, Default)]
pub struct OpeningHoursFake {
    writes: Mutex<Vec<RecordedWrite>>,
}

impl OpeningHoursFake {
    fn record(
        &self,
        operation: WriteOperation,
        owner: &dyn OpeningHoursOwner,
        calendar: Option<&str>,
        payload: WritePayload,
    ) {
        if let Ok(mut writes) = self.writes.lock() {
            writes.push(RecordedWrite {
                operation,
                owner: owner.owner_reference(),
                calendar: key_of(calendar),
                payload,
            });
        }
    }

    /// Every recorded write, in order.
    #[must_use]
    pub fn writes(&self) -> Vec<RecordedWrite> {
        self.writes.lock().map_or_else(|_| Vec::new(), |writes| writes.clone())
    }

    fn matching(
        &self,
        operation: WriteOperation,
        owner: &dyn OpeningHoursOwner,
        calendar: Option<&str>,
        check: impl Fn(&WritePayload) -> bool,
    ) -> usize {
        let (owner, key) = (owner.owner_reference(), key_of(calendar));
        self.writes()
            .iter()
            .filter(|write| write.is_for(operation, &owner, &key) && check(&write.payload))
            .count()
    }

    fn count(&self, operation: WriteOperation) -> usize {
        self.writes()
            .iter()
            .filter(|write| write.operation == operation)
            .count()
    }

    fn assert_none(&self, operation: WriteOperation, message: &str) {
        let count = self.count(operation);
        assert!(count == 0, "{message}, but {count} were recorded.");
    }

    /// Asserts the calendar was synced (and, with `check`, with a matching definition).
    ///
    /// # Panics
    ///
    /// When it wasn't.
    pub fn assert_synced_with(
        &self,
        owner: &dyn OpeningHoursOwner,
        calendar: Option<&str>,
        check: impl Fn(&CalendarData) -> bool,
    ) {
        let found = self.matching(
            WriteOperation::Sync,
            owner,
            calendar,
            |payload| matches!(payload, WritePayload::Definition(data) if check(data)),
        );
        assert!(
            found > 0,
            "Expected opening hours of the [{}] calendar to be synced, but they were not.",
            key_of(calendar)
        );
    }

    /// Asserts the calendar was synced.
    ///
    /// # Panics
    ///
    /// When it wasn't.
    pub fn assert_synced(&self, owner: &dyn OpeningHoursOwner, calendar: Option<&str>) {
        self.assert_synced_with(owner, calendar, |_| true);
    }

    /// Asserts nothing was synced.
    ///
    /// # Panics
    ///
    /// When something was.
    pub fn assert_nothing_synced(&self) {
        self.assert_none(WriteOperation::Sync, "Expected no opening hours to be synced");
    }

    /// Asserts the calendar was deleted (with `force`, only a delete of that kind counts).
    ///
    /// # Panics
    ///
    /// When it wasn't.
    pub fn assert_deleted(&self, owner: &dyn OpeningHoursOwner, calendar: Option<&str>, force: Option<bool>) {
        let found = self.matching(WriteOperation::Delete, owner, calendar, |payload| {
            force.is_none_or(|force| payload == &WritePayload::Forced(force))
        });
        assert!(
            found > 0,
            "Expected the [{}] calendar to be deleted, but it was not.",
            key_of(calendar)
        );
    }

    /// Asserts no calendar was deleted.
    ///
    /// # Panics
    ///
    /// When one was.
    pub fn assert_nothing_deleted(&self) {
        self.assert_none(WriteOperation::Delete, "Expected no calendar to be deleted");
    }

    /// Asserts the calendar was refreshed.
    ///
    /// # Panics
    ///
    /// When it wasn't.
    pub fn assert_refreshed(&self, owner: &dyn OpeningHoursOwner, calendar: Option<&str>) {
        let found = self.matching(WriteOperation::Refresh, owner, calendar, |_| true);
        assert!(
            found > 0,
            "Expected the [{}] calendar to be refreshed, but it was not.",
            key_of(calendar)
        );
    }

    /// Asserts no calendar was refreshed.
    ///
    /// # Panics
    ///
    /// When one was.
    pub fn assert_nothing_refreshed(&self) {
        self.assert_none(WriteOperation::Refresh, "Expected no calendar to be refreshed");
    }

    /// Asserts an exception was added (and, with `check`, a matching one).
    ///
    /// # Panics
    ///
    /// When none was.
    pub fn assert_exception_added_with(
        &self,
        owner: &dyn OpeningHoursOwner,
        calendar: Option<&str>,
        check: impl Fn(&ExceptionData) -> bool,
    ) {
        let found = self.matching(
            WriteOperation::Add,
            owner,
            calendar,
            |payload| matches!(payload, WritePayload::Exception(data) if check(data)),
        );
        assert!(
            found > 0,
            "Expected an exception to be added to the [{}] calendar, but none was.",
            key_of(calendar)
        );
    }

    /// Asserts an exception was added.
    ///
    /// # Panics
    ///
    /// When none was.
    pub fn assert_exception_added(&self, owner: &dyn OpeningHoursOwner, calendar: Option<&str>) {
        self.assert_exception_added_with(owner, calendar, |_| true);
    }

    /// Asserts no exception was added.
    ///
    /// # Panics
    ///
    /// When one was.
    pub fn assert_no_exceptions_added(&self) {
        self.assert_none(WriteOperation::Add, "Expected no exception to be added");
    }

    /// Asserts an exception (`rule_id`, or any) was removed.
    ///
    /// # Panics
    ///
    /// When none was.
    pub fn assert_exception_removed(
        &self,
        owner: &dyn OpeningHoursOwner,
        rule_id: Option<i64>,
        calendar: Option<&str>,
    ) {
        let found = self.matching(WriteOperation::Remove, owner, calendar, |payload| {
            rule_id.is_none_or(|id| payload == &WritePayload::RuleId(id))
        });
        assert!(
            found > 0,
            "Expected an exception to be removed from the [{}] calendar, but none was.",
            key_of(calendar)
        );
    }

    /// Asserts no exception was removed.
    ///
    /// # Panics
    ///
    /// When one was.
    pub fn assert_no_exceptions_removed(&self) {
        self.assert_none(WriteOperation::Remove, "Expected no exception to be removed");
    }

    /// Asserts nothing was written.
    ///
    /// # Panics
    ///
    /// When something was.
    pub fn assert_nothing_written(&self) {
        let count = self.writes().len();
        assert!(
            count == 0,
            "Expected no opening-hours writes, but {count} were recorded."
        );
    }
}

#[async_trait]
impl OpeningHoursApi for OpeningHoursFake {
    async fn hours(
        &self,
        owner: &dyn OpeningHoursOwner,
        calendar: Option<&str>,
    ) -> Result<OpeningHours, OpeningHoursError> {
        OpeningHoursManager.hours(owner, calendar).await
    }

    async fn add_open_days(
        &self,
        owner: &dyn OpeningHoursOwner,
        from: Timestamp,
        days: i64,
        calendar: Option<&str>,
    ) -> Result<ZonedDateTime, OpeningHoursError> {
        OpeningHoursManager.add_open_days(owner, from, days, calendar).await
    }

    async fn add_open_time(
        &self,
        owner: &dyn OpeningHoursOwner,
        from: Timestamp,
        duration: SignedDuration,
        calendar: Option<&str>,
    ) -> Result<ZonedDateTime, OpeningHoursError> {
        OpeningHoursManager.add_open_time(owner, from, duration, calendar).await
    }

    async fn calendar(
        &self,
        owner: &dyn OpeningHoursOwner,
        calendar: Option<&str>,
    ) -> Result<Option<Calendar>, OpeningHoursError> {
        OpeningHoursManager.calendar(owner, calendar).await
    }

    async fn has(&self, owner: &dyn OpeningHoursOwner, calendar: Option<&str>) -> Result<bool, OpeningHoursError> {
        OpeningHoursManager.has(owner, calendar).await
    }

    async fn edit(
        &self,
        owner: &dyn OpeningHoursOwner,
        calendar: Option<&str>,
    ) -> Result<CalendarBuilder, OpeningHoursError> {
        OpeningHoursManager.edit(owner, calendar).await
    }

    async fn sync(
        &self,
        owner: &dyn OpeningHoursOwner,
        data: CalendarData,
        calendar: Option<&str>,
        expected_revision: Option<i64>,
    ) -> Result<OpeningHours, OpeningHoursError> {
        let key = key_of(calendar);
        let reference = owner.owner_reference();
        let owner_id = writer::persisted(&reference)?;
        writer::check_sync(&data, &key)?;
        let existing = Calendar::query()
            .filter(Calendar::for_owner(&reference.kind, owner_id) & Calendar::key.eq(key.as_str()))
            .first()
            .await?;
        let fresh = existing.as_ref().is_none_or(Calendar::trashed);
        if fresh {
            writer::check_calendar_limit(&reference.kind, owner_id).await?;
        }
        writer::check_revision(
            expected_revision,
            fresh,
            existing.as_ref().map_or(0, |calendar| calendar.revision),
        )?;
        let (schedules, rules) = match &existing {
            Some(calendar) => (
                Schedule::query()
                    .filter(Schedule::calendar_id.eq(calendar.id))
                    .pluck::<_, i64>(Schedule::id)
                    .await?,
                ExceptionRule::query()
                    .filter(ExceptionRule::calendar_id.eq(calendar.id))
                    .pluck::<_, i64>(ExceptionRule::id)
                    .await?,
            ),
            None => (Vec::new(), Vec::new()),
        };
        writer::check_ids(&schedules, writer::schedule_ids(&data.schedules), "schedules")?;
        writer::check_ids(&rules, writer::exception_ids(&data.exceptions), "exceptions")?;
        self.record(
            WriteOperation::Sync,
            owner,
            calendar,
            WritePayload::Definition(Box::new(data.clone())),
        );
        let zone = timezone::name(&timezone::resolve(
            &[data.timezone.as_deref(), owner.owner_timezone().as_deref()],
            crate::config::Settings::current().timezone.as_deref(),
        )?);
        Ok(OpeningHours::make(data, Some(&zone))?.with_dynamic_exceptions(owner.owner_dynamic_exceptions()))
    }

    async fn delete(
        &self,
        owner: &dyn OpeningHoursOwner,
        calendar: Option<&str>,
        force: bool,
    ) -> Result<bool, OpeningHoursError> {
        if deletable(owner, &key_of(calendar), force).await?.is_none() {
            return Ok(false);
        }
        self.record(WriteOperation::Delete, owner, calendar, WritePayload::Forced(force));
        Ok(true)
    }

    async fn refresh(&self, owner: &dyn OpeningHoursOwner, calendar: Option<&str>) -> Result<(), OpeningHoursError> {
        if header(owner, &key_of(calendar)).await?.is_some() {
            self.record(WriteOperation::Refresh, owner, calendar, WritePayload::None);
        }
        Ok(())
    }

    async fn definition_data(&self, calendar: &Calendar) -> Result<CalendarData, OpeningHoursError> {
        OpeningHoursManager.definition_data(calendar).await
    }

    /// An unsaved rule shaped like the one the real write would create (id `0`).
    async fn add_exception(
        &self,
        owner: &dyn OpeningHoursOwner,
        data: ExceptionData,
        calendar: Option<&str>,
    ) -> Result<ExceptionRule, OpeningHoursError> {
        let live = live(owner, calendar).await?;
        let checked = writer::check_exception(&live.to_data().await?, data.clone())?;
        self.record(
            WriteOperation::Add,
            owner,
            calendar,
            WritePayload::Exception(Box::new(data)),
        );
        let (recurrence, from, until) = writer::window_columns(Some(&checked.window));
        let current = live.to_data().await?;
        let (Some(starts_on), Some(ends_on)) = (from, until) else {
            return Err(OpeningHoursError::CalendarNotFound { key: live.key });
        };
        let rule = ExceptionRule {
            id: 0,
            calendar_id: live.id,
            recurrence,
            starts_on,
            ends_on,
            label: checked.label,
            position: i64::try_from(current.exceptions.len()).unwrap_or(i64::MAX),
            meta: checked.meta,
            created_at: None,
            updated_at: None,
            deleted_at: None,
            calendar: laravel::model::BelongsTo::default(),
            __connection: laravel::model::__Connection::default(),
        };
        Ok(rule)
    }

    async fn remove_exception(
        &self,
        owner: &dyn OpeningHoursOwner,
        rule_id: i64,
        calendar: Option<&str>,
    ) -> Result<bool, OpeningHoursError> {
        let live = live(owner, calendar).await?;
        let exists = ExceptionRule::query()
            .filter(ExceptionRule::calendar_id.eq(live.id) & ExceptionRule::id.eq(rule_id) & ExceptionRule::kept())
            .count()
            .await?
            > 0;
        if !exists {
            return Ok(false);
        }
        self.record(WriteOperation::Remove, owner, calendar, WritePayload::RuleId(rule_id));
        Ok(true)
    }

    async fn prune(
        &self,
        exceptions_after_days: Option<i64>,
        trashed_after_days: Option<i64>,
        _dry_run: bool,
    ) -> Result<PruneResult, OpeningHoursError> {
        // Counts what a prune would remove; the fake persists nothing.
        OpeningHoursManager
            .prune(exceptions_after_days, trashed_after_days, true)
            .await
    }

    async fn materialize(&self, _calendar_id: i64) -> Result<u64, OpeningHoursError> {
        // The fake persists nothing, so no interval is stored.
        Ok(0)
    }

    async fn flush_memo(&self) {
        OpeningHoursManager.flush_memo().await;
    }
}

async fn live(owner: &dyn OpeningHoursOwner, calendar: Option<&str>) -> Result<Calendar, OpeningHoursError> {
    let key = key_of(calendar);
    let reference = owner.owner_reference();
    let _ = owner_key(&reference)?;
    header(owner, &key)
        .await?
        .ok_or(OpeningHoursError::CalendarNotFound { key })
}
