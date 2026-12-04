//! The package's API: what the [`opening_hours()`](crate::opening_hours) helper resolves.

use laravel::time::{SignedDuration, Timestamp, ZonedDateTime};
use package_toolkit_for_rust_laravel::async_trait;
use serde_json::Value;

use crate::builders::CalendarBuilder;
use crate::data::{CalendarData, ExceptionData, PruneResult};
use crate::error::OpeningHoursError;
use crate::handle::CalendarExceptions;
use crate::models::{Calendar, ExceptionRule};
use crate::opening_hours::OpeningHours;
use crate::owner::{OpeningHoursOwner, OwnerSnapshot};
use crate::validation::{ParseOptions, ViolationList};

/// Everything the package offers an application: reading an owner's calendar, writing it
/// (whole, through a builder, or one exception at a time), and the housekeeping behind the
/// commands. Owners come in as [`OpeningHoursOwner`]s: every
/// [`HasOpeningHours`](crate::HasOpeningHours) model, or a bare `ModelRef`. `calendar: None`
/// is the configured default calendar.
#[async_trait]
pub trait OpeningHoursApi: Send + Sync {
    /// The owner's calendar as a query object (the PHP `for()`); never open when it has none.
    async fn hours(
        &self,
        owner: &dyn OpeningHoursOwner,
        calendar: Option<&str>,
    ) -> Result<OpeningHours, OpeningHoursError>;

    /// "N business days": the same local time on the n-th open date after `from`'s date.
    async fn add_open_days(
        &self,
        owner: &dyn OpeningHoursOwner,
        from: Timestamp,
        days: i64,
        calendar: Option<&str>,
    ) -> Result<ZonedDateTime, OpeningHoursError>;

    /// "N business hours": the instant `duration` of open time after `from`.
    async fn add_open_time(
        &self,
        owner: &dyn OpeningHoursOwner,
        from: Timestamp,
        duration: SignedDuration,
        calendar: Option<&str>,
    ) -> Result<ZonedDateTime, OpeningHoursError>;

    /// The live calendar header, or `None`.
    async fn calendar(
        &self,
        owner: &dyn OpeningHoursOwner,
        calendar: Option<&str>,
    ) -> Result<Option<Calendar>, OpeningHoursError>;

    /// Whether the owner has a live calendar.
    async fn has(&self, owner: &dyn OpeningHoursOwner, calendar: Option<&str>) -> Result<bool, OpeningHoursError>;

    /// A builder seeded with the current definition; its `save()` is optimistic against the
    /// revision loaded here.
    async fn edit(
        &self,
        owner: &dyn OpeningHoursOwner,
        calendar: Option<&str>,
    ) -> Result<CalendarBuilder, OpeningHoursError>;

    /// Replaces the calendar's whole definition (creating or restoring it). With
    /// `expected_revision`, refuses a calendar that moved on ([`OpeningHoursError::Stale`]); `0`
    /// means "must not exist yet".
    async fn sync(
        &self,
        owner: &dyn OpeningHoursOwner,
        data: CalendarData,
        calendar: Option<&str>,
        expected_revision: Option<i64>,
    ) -> Result<OpeningHours, OpeningHoursError>;

    /// [`sync`](Self::sync) of an untrusted payload (a request body), validated first.
    async fn sync_json(
        &self,
        owner: &dyn OpeningHoursOwner,
        payload: &Value,
        calendar: Option<&str>,
        expected_revision: Option<i64>,
    ) -> Result<OpeningHours, OpeningHoursError> {
        let data = CalendarData::from_json(payload, &ParseOptions::default())?;
        self.sync(owner, data, calendar, expected_revision).await
    }

    /// An in-memory calendar; no database involved.
    fn make(&self, data: CalendarData, timezone: Option<&str>) -> Result<OpeningHours, OpeningHoursError> {
        OpeningHours::make(data, timezone)
    }

    /// Soft-deletes the calendar (the next sync restores it), or with `force` removes it for
    /// good, a soft-deleted one included. `false` when there is none.
    async fn delete(
        &self,
        owner: &dyn OpeningHoursOwner,
        calendar: Option<&str>,
        force: bool,
    ) -> Result<bool, OpeningHoursError>;

    /// The exceptions of one calendar: race-safe single-exception writes.
    fn exceptions(&self, owner: &dyn OpeningHoursOwner, calendar: Option<&str>) -> CalendarExceptions {
        CalendarExceptions::new(OwnerSnapshot::of(owner), calendar)
    }

    /// Rolls the revision (after changing what the owner's timezone hook returns, or after raw
    /// SQL edits) so caches and materialized intervals follow.
    async fn refresh(&self, owner: &dyn OpeningHoursOwner, calendar: Option<&str>) -> Result<(), OpeningHoursError>;

    /// Every violation of an untrusted payload.
    fn validate(&self, payload: &Value, options: Option<ParseOptions>) -> ViolationList {
        crate::validation::CalendarParser::parse(payload, &options.unwrap_or_default()).violations
    }

    /// The stored definition of a calendar header, through the memo and the cache.
    async fn definition_data(&self, calendar: &Calendar) -> Result<CalendarData, OpeningHoursError>;

    /// Adds one exception to the owner's live calendar (the write path of
    /// [`CalendarExceptions::add`]).
    async fn add_exception(
        &self,
        owner: &dyn OpeningHoursOwner,
        data: ExceptionData,
        calendar: Option<&str>,
    ) -> Result<ExceptionRule, OpeningHoursError>;

    /// Soft-deletes one exception of the owner's live calendar; `false` when the id is unknown
    /// or belongs to another calendar.
    async fn remove_exception(
        &self,
        owner: &dyn OpeningHoursOwner,
        rule_id: i64,
        calendar: Option<&str>,
    ) -> Result<bool, OpeningHoursError>;

    /// Housekeeping (`opening-hours:prune`): soft-deletes one-off exceptions that ended more
    /// than `exceptions_after_days` ago and purges rows soft-deleted more than
    /// `trashed_after_days` ago; `None` skips a step.
    async fn prune(
        &self,
        exceptions_after_days: Option<i64>,
        trashed_after_days: Option<i64>,
        dry_run: bool,
    ) -> Result<PruneResult, OpeningHoursError>;

    /// Rebuilds one calendar's materialized intervals over the configured horizon, inline;
    /// the number stored.
    async fn materialize(&self, calendar_id: i64) -> Result<u64, OpeningHoursError>;

    /// Forgets the definitions memoized in this application.
    async fn flush_memo(&self);
}
