//! The exceptions of one owner's calendar.

use serde_json::Value;

use crate::data::ExceptionData;
use crate::error::OpeningHoursError;
use crate::helper::api;
use crate::models::ExceptionRule;
use crate::owner::OwnerSnapshot;

/// The exceptions of one owner's calendar (the API's `exceptions()`). Each write locks the
/// calendar row, validates the one exception against the whole current definition and bumps
/// the revision once: it never rewrites the rest, so a concurrent edit is neither clobbered nor
/// made stale.
///
/// Writes fail with [`OpeningHoursError::CalendarNotFound`] when the owner has no live calendar
/// under the key; [`remove`](Self::remove) refuses a rule of any other calendar.
#[derive(Debug, Clone)]
pub struct CalendarExceptions {
    owner: OwnerSnapshot,
    calendar: Option<String>,
}

impl CalendarExceptions {
    pub(crate) fn new(owner: OwnerSnapshot, calendar: Option<&str>) -> Self {
        Self {
            owner,
            calendar: calendar.map(str::to_owned),
        }
    }

    /// Adds an exception.
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::CalendarNotFound`], [`OpeningHoursError::InvalidOpeningHours`] when
    /// it doesn't fit the definition, or a database error.
    pub async fn add(&self, data: ExceptionData) -> Result<ExceptionRule, OpeningHoursError> {
        api()
            .await?
            .add_exception(&self.owner, data, self.calendar.as_deref())
            .await
    }

    /// Closed on a date, a date span (`Y-m-d`) or every year (`m-d`, or `yearly`), with optional
    /// `meta`.
    ///
    /// # Errors
    ///
    /// As [`add`](Self::add), and when a date doesn't parse.
    pub async fn closed(
        &self,
        from: &str,
        until: Option<&str>,
        label: Option<&str>,
        yearly: bool,
        meta: Option<Value>,
    ) -> Result<ExceptionRule, OpeningHoursError> {
        self.add(with_meta(ExceptionData::make(from, until, &[], label, yearly)?, meta))
            .await
    }

    /// Custom hours that replace the schedule on a date, a span or every year, with optional
    /// `meta`.
    ///
    /// # Errors
    ///
    /// As [`add`](Self::add), and when a date or range doesn't parse.
    pub async fn open(
        &self,
        from: &str,
        ranges: &[&str],
        until: Option<&str>,
        label: Option<&str>,
        yearly: bool,
        meta: Option<Value>,
    ) -> Result<ExceptionRule, OpeningHoursError> {
        self.add(with_meta(
            ExceptionData::make(from, until, ranges, label, yearly)?,
            meta,
        ))
        .await
    }

    /// Soft-deletes one exception of this calendar; `false` when the id is unknown or belongs
    /// to another calendar (nothing is touched).
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::CalendarNotFound`], or a database error.
    pub async fn remove(&self, rule_id: i64) -> Result<bool, OpeningHoursError> {
        api()
            .await?
            .remove_exception(&self.owner, rule_id, self.calendar.as_deref())
            .await
    }

    /// The stored exceptions (with their ids), in definition order; empty when the calendar
    /// doesn't exist.
    ///
    /// # Errors
    ///
    /// A database error.
    pub async fn all(&self) -> Result<Vec<ExceptionData>, OpeningHoursError> {
        let api = api().await?;
        match api.calendar(&self.owner, self.calendar.as_deref()).await? {
            Some(header) => Ok(api.definition_data(&header).await?.exceptions),
            None => Ok(Vec::new()),
        }
    }
}

/// `data` with `meta`, when given.
pub(crate) fn with_meta(data: ExceptionData, meta: Option<Value>) -> ExceptionData {
    match meta {
        Some(meta) => data.with_meta(meta),
        None => data,
    }
}
