//! Fluent builders: [`ScheduleBuilder`] for one weekly schedule, [`CalendarBuilder`] for a whole
//! calendar. Attached to an owner (`edit()`), a calendar builder starts from the current
//! definition and [`save`](CalendarBuilder::save) writes it back optimistically.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::data::{CalendarData, ExceptionData, ScheduleData, WeekData};
use crate::enums::{ViolationCode, Weekday};
use crate::error::OpeningHoursError;
use crate::helper::api;
use crate::opening_hours::OpeningHours;
use crate::owner::OwnerSnapshot;
use crate::validation::{DefinitionValidator, RangeNormalizer, Violation, ViolationList};
use crate::values::{AbsoluteWindow, DateWindow, LocalDate, MonthDay, TimeRange, YearlyWindow};

/// A fluent weekly schedule. Day setters replace that day's ranges.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ScheduleBuilder {
    ranges: BTreeMap<i64, Vec<TimeRange>>,
    window: Option<DateWindow>,
    from: Option<LocalDate>,
    until: Option<LocalDate>,
    priority: i64,
    label: Option<String>,
    meta: Option<Value>,
    id: Option<i64>,
}

impl ScheduleBuilder {
    /// An empty schedule.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A builder seeded with `schedule`.
    #[must_use]
    pub fn from_data(schedule: &ScheduleData) -> Self {
        let mut builder = Self {
            ranges: schedule.week.ranges().clone(),
            priority: schedule.priority,
            label: schedule.label.clone(),
            meta: schedule.meta.clone(),
            id: schedule.id,
            ..Self::default()
        };
        let window = if schedule.is_base() { None } else { schedule.window };
        // A dated window is kept as its bounds, so changing one keeps the other.
        match window {
            Some(DateWindow::Absolute(window)) => {
                builder.from = window.from;
                builder.until = window.until;
            }
            other => builder.window = other,
        }
        builder
    }

    /// The stored schedule's id (kept on save).
    #[must_use]
    pub const fn id(mut self, id: Option<i64>) -> Self {
        self.id = id;
        self
    }

    /// A label.
    #[must_use]
    pub fn label(mut self, label: Option<&str>) -> Self {
        self.label = label.map(str::to_owned);
        self
    }

    /// Host data.
    #[must_use]
    pub fn meta(mut self, meta: Option<Value>) -> Self {
        self.meta = meta;
        self
    }

    /// Higher wins among overlapping windowed schedules.
    #[must_use]
    pub const fn priority(mut self, priority: i64) -> Self {
        self.priority = priority;
        self
    }

    /// In effect `from` … `until`.
    #[must_use]
    pub const fn between(mut self, from: LocalDate, until: LocalDate) -> Self {
        self.window = None;
        self.from = Some(from);
        self.until = Some(until);
        self
    }

    /// In effect from `date`.
    #[must_use]
    pub const fn from(mut self, date: LocalDate) -> Self {
        self.window = None;
        self.from = Some(date);
        self
    }

    /// In effect until `date`.
    #[must_use]
    pub const fn until(mut self, date: LocalDate) -> Self {
        self.window = None;
        self.until = Some(date);
        self
    }

    /// Every year `from` … `until` (`m-d`; may wrap the year end).
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::InvalidMonthDay`] for a value that isn't `m-d`.
    pub fn yearly(mut self, from: &str, until: &str) -> Result<Self, OpeningHoursError> {
        self.from = None;
        self.until = None;
        self.window = Some(DateWindow::Yearly(YearlyWindow::new(
            MonthDay::parse(from)?,
            MonthDay::parse(until)?,
        )));
        Ok(self)
    }

    /// Monday's ranges (`"09:00-17:00"`).
    ///
    /// # Errors
    ///
    /// When a range doesn't parse.
    pub fn monday(self, ranges: &[&str]) -> Result<Self, OpeningHoursError> {
        self.days(&[Weekday::Monday], ranges)
    }

    /// Tuesday's ranges.
    ///
    /// # Errors
    ///
    /// When a range doesn't parse.
    pub fn tuesday(self, ranges: &[&str]) -> Result<Self, OpeningHoursError> {
        self.days(&[Weekday::Tuesday], ranges)
    }

    /// Wednesday's ranges.
    ///
    /// # Errors
    ///
    /// When a range doesn't parse.
    pub fn wednesday(self, ranges: &[&str]) -> Result<Self, OpeningHoursError> {
        self.days(&[Weekday::Wednesday], ranges)
    }

    /// Thursday's ranges.
    ///
    /// # Errors
    ///
    /// When a range doesn't parse.
    pub fn thursday(self, ranges: &[&str]) -> Result<Self, OpeningHoursError> {
        self.days(&[Weekday::Thursday], ranges)
    }

    /// Friday's ranges.
    ///
    /// # Errors
    ///
    /// When a range doesn't parse.
    pub fn friday(self, ranges: &[&str]) -> Result<Self, OpeningHoursError> {
        self.days(&[Weekday::Friday], ranges)
    }

    /// Saturday's ranges.
    ///
    /// # Errors
    ///
    /// When a range doesn't parse.
    pub fn saturday(self, ranges: &[&str]) -> Result<Self, OpeningHoursError> {
        self.days(&[Weekday::Saturday], ranges)
    }

    /// Sunday's ranges.
    ///
    /// # Errors
    ///
    /// When a range doesn't parse.
    pub fn sunday(self, ranges: &[&str]) -> Result<Self, OpeningHoursError> {
        self.days(&[Weekday::Sunday], ranges)
    }

    /// Monday to Friday.
    ///
    /// # Errors
    ///
    /// When a range doesn't parse.
    pub fn weekdays(self, ranges: &[&str]) -> Result<Self, OpeningHoursError> {
        self.days(
            &[
                Weekday::Monday,
                Weekday::Tuesday,
                Weekday::Wednesday,
                Weekday::Thursday,
                Weekday::Friday,
            ],
            ranges,
        )
    }

    /// Saturday and Sunday.
    ///
    /// # Errors
    ///
    /// When a range doesn't parse.
    pub fn weekend(self, ranges: &[&str]) -> Result<Self, OpeningHoursError> {
        self.days(&[Weekday::Saturday, Weekday::Sunday], ranges)
    }

    /// Every day.
    ///
    /// # Errors
    ///
    /// When a range doesn't parse.
    pub fn every_day(self, ranges: &[&str]) -> Result<Self, OpeningHoursError> {
        self.days(&Weekday::ordered(None), ranges)
    }

    /// The same ranges on each of `days`.
    ///
    /// # Errors
    ///
    /// When a range doesn't parse.
    pub fn days(self, days: &[Weekday], ranges: &[&str]) -> Result<Self, OpeningHoursError> {
        let parsed = ranges
            .iter()
            .map(|range| TimeRange::parse(range))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(self.day_ranges(days, &parsed))
    }

    /// The same parsed ranges on each of `days`.
    #[must_use]
    pub fn day_ranges(mut self, days: &[Weekday], ranges: &[TimeRange]) -> Self {
        for day in days {
            self.ranges.insert(day.iso(), ranges.to_vec());
        }
        self
    }

    /// Closed on `days`.
    #[must_use]
    pub fn closed_on(mut self, days: &[Weekday]) -> Self {
        for day in days {
            self.ranges.remove(&day.iso());
        }
        self
    }

    /// Open around the clock on `days`.
    #[must_use]
    pub fn open_24_hours(self, days: &[Weekday]) -> Self {
        self.day_ranges(days, &[TimeRange::all_day()])
    }

    /// No window: the base schedule.
    #[must_use]
    pub const fn without_window(mut self) -> Self {
        self.window = None;
        self.from = None;
        self.until = None;
        self
    }

    /// The schedule.
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::InvertedWindow`] for dated bounds that end before they start.
    pub fn to_data(&self) -> Result<ScheduleData, OpeningHoursError> {
        let window = match &self.window {
            Some(window) => Some(*window),
            None if self.from.is_some() || self.until.is_some() => {
                Some(DateWindow::Absolute(AbsoluteWindow::new(self.from, self.until)?))
            }
            None => None,
        };
        let mut data = ScheduleData::new(WeekData::new(self.ranges.clone()));
        data.window = window;
        data.priority = self.priority;
        data.label.clone_from(&self.label);
        data.meta.clone_from(&self.meta);
        data.id = self.id;
        Ok(data)
    }
}

/// Where an attached builder saves.
#[derive(Debug, Clone)]
struct Attachment {
    owner: OwnerSnapshot,
    calendar: Option<String>,
}

/// A fluent editor for a whole calendar. Detached ([`new`](Self::new)),
/// [`build`](Self::build) gives an in-memory [`OpeningHours`]; attached (the API's `edit()`),
/// [`save`](Self::save) writes it back and refuses a concurrent change in between
/// ([`OpeningHoursError::Stale`]) unless told to ignore it.
#[derive(Debug, Clone, Default)]
pub struct CalendarBuilder {
    timezone: Option<String>,
    label: Option<String>,
    meta: Option<Value>,
    schedules: Vec<ScheduleData>,
    exceptions: Vec<ExceptionData>,
    merge_overlapping: bool,
    expected_revision: Option<i64>,
    ignore_concurrent_changes: bool,
    attachment: Option<Attachment>,
}

impl CalendarBuilder {
    /// An empty calendar.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A builder seeded with `data`.
    #[must_use]
    pub fn from_data(data: &CalendarData) -> Self {
        Self {
            timezone: data.timezone.clone(),
            label: data.label.clone(),
            meta: data.meta.clone(),
            schedules: data.schedules.clone(),
            exceptions: data.exceptions.clone(),
            ..Self::default()
        }
    }

    /// A builder wired to a stored calendar, at the revision it was loaded at.
    pub(crate) fn attached(
        current: Option<&CalendarData>,
        loaded_revision: i64,
        owner: OwnerSnapshot,
        calendar: Option<&str>,
    ) -> Self {
        let mut builder = current.map_or_else(Self::default, Self::from_data);
        builder.expected_revision = Some(loaded_revision);
        builder.attachment = Some(Attachment {
            owner,
            calendar: calendar.map(str::to_owned),
        });
        builder
    }

    /// The timezone.
    #[must_use]
    pub fn timezone(mut self, timezone: Option<&str>) -> Self {
        self.timezone = timezone.map(str::to_owned);
        self
    }

    /// A label.
    #[must_use]
    pub fn label(mut self, label: Option<&str>) -> Self {
        self.label = label.map(str::to_owned);
        self
    }

    /// Host data.
    #[must_use]
    pub fn meta(mut self, meta: Option<Value>) -> Self {
        self.meta = meta;
        self
    }

    /// Edits (or creates) the base schedule, the one without a window: `edit` gets a builder
    /// seeded with the current one, so it changes only what it touches.
    ///
    /// # Errors
    ///
    /// What `edit` fails with.
    pub fn base_schedule(
        self,
        edit: impl FnOnce(ScheduleBuilder) -> Result<ScheduleBuilder, OpeningHoursError>,
    ) -> Result<Self, OpeningHoursError> {
        let index = self.schedules.iter().position(ScheduleData::is_base);
        let seed = index
            .and_then(|index| self.schedules.get(index))
            .map_or_else(ScheduleBuilder::new, ScheduleBuilder::from_data);
        let schedule = edit(seed)?.without_window().to_data()?;
        Ok(self.base_schedule_data(schedule, index))
    }

    /// Replaces the base schedule whole.
    #[must_use]
    pub fn base_schedule_with(self, schedule: ScheduleData) -> Self {
        let index = self.schedules.iter().position(ScheduleData::is_base);
        self.base_schedule_data(schedule, index)
    }

    fn base_schedule_data(mut self, schedule: ScheduleData, index: Option<usize>) -> Self {
        match index.and_then(|index| self.schedules.get_mut(index)) {
            Some(slot) => *slot = schedule,
            None => self.schedules.push(schedule),
        }
        self
    }

    /// Adds a (usually seasonal) schedule built by `build`.
    ///
    /// # Errors
    ///
    /// What `build` fails with.
    pub fn schedule(
        mut self,
        build: impl FnOnce(ScheduleBuilder) -> Result<ScheduleBuilder, OpeningHoursError>,
    ) -> Result<Self, OpeningHoursError> {
        self.schedules.push(build(ScheduleBuilder::new())?.to_data()?);
        Ok(self)
    }

    /// Adds a schedule.
    #[must_use]
    pub fn schedule_with(mut self, schedule: ScheduleData) -> Self {
        self.schedules.push(schedule);
        self
    }

    /// Removes the stored schedule `id`.
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::InvalidOpeningHours`] (`unknown_id`) when there is none.
    pub fn remove_schedule(mut self, id: i64) -> Result<Self, OpeningHoursError> {
        let before = self.schedules.len();
        self.schedules.retain(|schedule| schedule.id != Some(id));
        if self.schedules.len() == before {
            return Err(unknown("schedules", id));
        }
        Ok(self)
    }

    /// No schedule.
    #[must_use]
    pub fn without_schedules(mut self) -> Self {
        self.schedules.clear();
        self
    }

    /// Custom hours on a date or date span (`Y-m-d`), or every year (`m-d`, or `yearly`), with
    /// optional `meta`. No ranges means closed.
    ///
    /// # Errors
    ///
    /// When a date, month/day or range doesn't parse, or the span is inverted.
    pub fn exception(
        mut self,
        from: &str,
        until: Option<&str>,
        ranges: &[&str],
        label: Option<&str>,
        yearly: bool,
        meta: Option<Value>,
    ) -> Result<Self, OpeningHoursError> {
        self.exceptions.push(crate::handle::with_meta(
            ExceptionData::make(from, until, ranges, label, yearly)?,
            meta,
        ));
        Ok(self)
    }

    /// Adds an exception.
    #[must_use]
    pub fn exception_with(mut self, exception: ExceptionData) -> Self {
        self.exceptions.push(exception);
        self
    }

    /// Closed on a date, a date span or every year, with optional `meta`.
    ///
    /// # Errors
    ///
    /// When a date or month/day doesn't parse, or the span is inverted.
    pub fn closed(
        self,
        from: &str,
        until: Option<&str>,
        label: Option<&str>,
        yearly: bool,
        meta: Option<Value>,
    ) -> Result<Self, OpeningHoursError> {
        self.exception(from, until, &[], label, yearly, meta)
    }

    /// Closed every year `from` … `until` (`m-d`), with optional `meta`.
    ///
    /// # Errors
    ///
    /// When a month/day doesn't parse.
    pub fn closed_yearly(
        self,
        from: &str,
        until: Option<&str>,
        label: Option<&str>,
        meta: Option<Value>,
    ) -> Result<Self, OpeningHoursError> {
        self.exception(from, until, &[], label, true, meta)
    }

    /// Removes the stored exception `id`.
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::InvalidOpeningHours`] (`unknown_id`) when there is none.
    pub fn remove_exception(mut self, id: i64) -> Result<Self, OpeningHoursError> {
        let before = self.exceptions.len();
        self.exceptions.retain(|exception| exception.id != Some(id));
        if self.exceptions.len() == before {
            return Err(unknown("exceptions", id));
        }
        Ok(self)
    }

    /// No exception.
    #[must_use]
    pub fn without_exceptions(mut self) -> Self {
        self.exceptions.clear();
        self
    }

    /// Merge overlapping ranges instead of rejecting them.
    #[must_use]
    pub const fn merge_overlapping(mut self, merge: bool) -> Self {
        self.merge_overlapping = merge;
        self
    }

    /// Save only if the calendar is still at `revision` (one an HTTP client echoed back).
    #[must_use]
    pub const fn expect_revision(mut self, revision: i64) -> Self {
        self.expected_revision = Some(revision);
        self.ignore_concurrent_changes = false;
        self
    }

    /// Last writer wins: skip the optimistic revision check.
    #[must_use]
    pub const fn ignore_concurrent_changes(mut self) -> Self {
        self.ignore_concurrent_changes = true;
        self
    }

    /// The definition (merged when asked).
    #[must_use]
    pub fn to_data(&self) -> CalendarData {
        let data = CalendarData {
            timezone: self.timezone.clone(),
            label: self.label.clone(),
            schedules: self.schedules.clone(),
            exceptions: self.exceptions.clone(),
            meta: self.meta.clone(),
            revision: None,
        };
        if self.merge_overlapping {
            RangeNormalizer::normalize(&data)
        } else {
            data
        }
    }

    /// Every violation of the definition.
    #[must_use]
    pub fn violations(&self) -> ViolationList {
        DefinitionValidator::validate(&self.to_data(), &crate::config::Settings::current().limits)
    }

    /// An in-memory [`OpeningHours`] (no database).
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::InvalidOpeningHours`] with every violation, or an invalid timezone.
    pub fn build(&self) -> Result<OpeningHours, OpeningHoursError> {
        OpeningHours::make(self.valid_data()?, None)
    }

    /// Validates and writes the definition back to the owner's calendar (detached: builds it).
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::InvalidOpeningHours`], [`OpeningHoursError::Stale`] after a
    /// concurrent change, or a database error.
    pub async fn save(&self) -> Result<OpeningHours, OpeningHoursError> {
        let Some(attachment) = &self.attachment else {
            return self.build();
        };
        let data = self.valid_data()?;
        let expected = if self.ignore_concurrent_changes {
            None
        } else {
            self.expected_revision
        };
        api()
            .await?
            .sync(&attachment.owner, data, attachment.calendar.as_deref(), expected)
            .await
    }

    fn valid_data(&self) -> Result<CalendarData, OpeningHoursError> {
        let data = self.to_data();
        let violations = DefinitionValidator::validate(&data, &crate::config::Settings::current().limits);
        if !violations.is_empty() {
            return Err(OpeningHoursError::InvalidOpeningHours { violations });
        }
        Ok(data)
    }
}

fn unknown(path: &str, id: i64) -> OpeningHoursError {
    OpeningHoursError::violation(Violation::new(ViolationCode::UnknownId, path).with("id", id))
}
