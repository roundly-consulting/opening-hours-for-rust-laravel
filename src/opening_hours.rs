//! The query object: every question about one calendar's opening hours.

use std::sync::{Arc, OnceLock};

use laravel::time::tz::TimeZone;
use laravel::time::{SignedDuration, Timestamp, ZonedDateTime};

use crate::actions::{AddOpenDays, AddOpenTime};
use crate::availability::Availability;
use crate::config::Settings;
use crate::data::{CalendarData, ExceptionData};
use crate::dynamic::DynamicExceptionProvider;
use crate::engine::{DayResolver, Definition, PeriodTimeline, Run, WallClock, WeekCoverage, structured};
use crate::enums::{DaySource, Weekday};
use crate::error::OpeningHoursError;
use crate::support::{time, timezone};
use crate::values::{DayHours, LocalDate, OpeningPeriod, StructuredData, TimeRange, WeekHours};

/// One calendar's opening hours, evaluated in its timezone with exact DST handling: is it open,
/// when does it open or close next, what are the hours of a date, a week, a span.
///
/// Instants go in as [`Timestamp`]s (or `None` for now, which honours test time travel) and come
/// out as [`ZonedDateTime`] values in the output timezone (the calendar's, unless changed with
/// [`with_output_timezone`](Self::with_output_timezone)).
#[derive(Clone)]
pub struct OpeningHours {
    definition: Arc<Definition>,
    timezone: TimeZone,
    output_timezone: TimeZone,
    providers: Vec<Arc<dyn DynamicExceptionProvider>>,
    timeline: Arc<PeriodTimeline>,
    settings: Settings,
    always_open: Arc<OnceLock<bool>>,
}

impl std::fmt::Debug for OpeningHours {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("OpeningHours")
            .field("timezone", &timezone::name(&self.timezone))
            .field("output_timezone", &timezone::name(&self.output_timezone))
            .field("definition", &self.definition.data)
            .finish_non_exhaustive()
    }
}

impl OpeningHours {
    /// The hours of `data`, in `timezone`, else the definition's, else the configured one, else
    /// UTC; with the configured settings (the PHP twin's defaults outside an application).
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::InvalidTimezone`] for a name that isn't an IANA identifier.
    pub fn make(data: CalendarData, timezone: Option<&str>) -> Result<Self, OpeningHoursError> {
        Self::make_with(data, timezone, Settings::current())
    }

    /// [`make`](Self::make) with explicit settings (the manager passes the configured ones).
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::InvalidTimezone`] for a name that isn't an IANA identifier.
    pub fn make_with(
        data: CalendarData,
        timezone: Option<&str>,
        settings: Settings,
    ) -> Result<Self, OpeningHoursError> {
        let zone = timezone::resolve(&[timezone, data.timezone.as_deref()], settings.timezone.as_deref())?;
        Ok(Self::from_definition(
            Arc::new(Definition::compile(data)),
            zone,
            Vec::new(),
            settings,
        ))
    }

    /// Never open.
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::InvalidTimezone`] for a name that isn't an IANA identifier.
    pub fn empty(timezone: Option<&str>) -> Result<Self, OpeningHoursError> {
        Self::make(CalendarData::default(), timezone)
    }

    /// The hours of a compiled definition.
    #[must_use]
    pub fn from_definition(
        definition: Arc<Definition>,
        timezone: TimeZone,
        providers: Vec<Arc<dyn DynamicExceptionProvider>>,
        settings: Settings,
    ) -> Self {
        let timeline = Arc::new(PeriodTimeline::new(
            WallClock::of(&timezone),
            DayResolver {
                definition: Arc::clone(&definition),
                providers: providers.clone(),
            },
        ));
        Self {
            definition,
            output_timezone: timezone.clone(),
            timezone,
            providers,
            timeline,
            settings,
            always_open: Arc::new(OnceLock::new()),
        }
    }

    // ───────────────────────────── Context ─────────────────────────────

    /// The calendar's timezone.
    #[must_use]
    pub const fn timezone(&self) -> &TimeZone {
        &self.timezone
    }

    /// The timezone results are reported in.
    #[must_use]
    pub const fn output_timezone(&self) -> &TimeZone {
        &self.output_timezone
    }

    /// The same hours, reporting instants in `timezone` (evaluation stays in the calendar's).
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::InvalidTimezone`] for a name that isn't an IANA identifier.
    pub fn with_output_timezone(&self, timezone: &str) -> Result<Self, OpeningHoursError> {
        let mut hours = self.clone();
        hours.output_timezone = timezone::get(timezone)?;
        Ok(hours)
    }

    /// The same hours with more dynamic exception providers (checked after one-off exceptions,
    /// before yearly ones, in order).
    #[must_use]
    pub fn with_dynamic_exceptions(
        &self,
        providers: impl IntoIterator<Item = Arc<dyn DynamicExceptionProvider>>,
    ) -> Self {
        let mut all = self.providers.clone();
        all.extend(providers);
        Self {
            definition: Arc::clone(&self.definition),
            timezone: self.timezone.clone(),
            output_timezone: self.output_timezone.clone(),
            timeline: Arc::new(PeriodTimeline::new(
                Arc::clone(&self.timeline.clock),
                DayResolver {
                    definition: Arc::clone(&self.definition),
                    providers: all.clone(),
                },
            )),
            providers: all,
            settings: self.settings.clone(),
            always_open: Arc::new(OnceLock::new()),
        }
    }

    /// The same hours with other settings.
    #[must_use]
    pub fn with_settings(mut self, settings: Settings) -> Self {
        self.settings = settings;
        self
    }

    /// The settings.
    #[must_use]
    pub const fn settings(&self) -> &Settings {
        &self.settings
    }

    /// The definition.
    #[must_use]
    pub fn definition(&self) -> &CalendarData {
        &self.definition.data
    }

    /// The stored revision the definition was read at.
    #[must_use]
    pub fn revision(&self) -> Option<i64> {
        self.definition.data.revision
    }

    /// The timeline the queries run on.
    #[must_use]
    pub fn timeline(&self) -> &PeriodTimeline {
        &self.timeline
    }

    /// The compiled definition.
    #[must_use]
    pub fn compiled(&self) -> &Definition {
        &self.definition
    }

    // ─────────────────────────── Point in time ───────────────────────────

    /// Open now.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.timeline.is_open_at(time::now())
    }

    /// Closed now.
    #[must_use]
    pub fn is_closed(&self) -> bool {
        !self.is_open()
    }

    /// Open at `at`.
    #[must_use]
    pub fn is_open_at(&self, at: Timestamp) -> bool {
        self.timeline.is_open_at(at.as_second())
    }

    /// Closed at `at`.
    #[must_use]
    pub fn is_closed_at(&self, at: Timestamp) -> bool {
        !self.is_open_at(at)
    }

    /// The whole opening period containing `at` (now when `None`), merged across midnight and
    /// touching ranges.
    #[must_use]
    pub fn current_period(&self, at: Option<Timestamp>) -> Option<OpeningPeriod> {
        let instant = at.map_or_else(time::now, Timestamp::as_second);
        let limit = self.settings.search_days;
        let mut run = self.timeline.first_forward(instant, limit)?;
        if run.start > instant {
            return None;
        }
        if run.start < instant
            && let Some(earlier) = self.timeline.first_backward(instant, limit)
        {
            // The backward scan saw the run from its real start, the forward one only from the
            // day before the instant: take the start and its source from the former, and keep a
            // label or capacity only where both halves agree on it.
            run.start = earlier.start;
            run.starts_before_scan = earlier.starts_before_scan;
            run.source = earlier.source;
            if run.label != earlier.label {
                run.label = None;
            }
            if run.capacity != earlier.capacity {
                run.capacity = None;
            }
        }
        Some(self.period(&run))
    }

    /// The defined range containing `at` (now when `None`).
    #[must_use]
    pub fn current_range(&self, at: Option<Timestamp>) -> Option<TimeRange> {
        self.timeline
            .raw_period_at(at.map_or_else(time::now, Timestamp::as_second))
            .map(|period| period.range)
    }

    // ───────────────────────────── Navigation ─────────────────────────────

    /// The next opening after `after` (now when `None`) within `search_days` (the configured
    /// search window when `None`).
    #[must_use]
    pub fn next_open(&self, after: Option<Timestamp>, search_days: Option<i64>) -> Option<ZonedDateTime> {
        self.next_period(after, search_days).map(|period| period.start)
    }

    /// The next closing after `after`; `None` when always open or not within the window.
    #[must_use]
    pub fn next_close(&self, after: Option<Timestamp>, search_days: Option<i64>) -> Option<ZonedDateTime> {
        if self.is_always_open() {
            return None;
        }
        let instant = after.map_or_else(time::now, Timestamp::as_second);
        let limit = search_days.unwrap_or(self.settings.search_days);
        let run = self.timeline.first_forward(instant, limit)?;
        if run.ends_after_scan || run.start >= self.timeline.forward_edge(instant, limit) {
            return None;
        }
        Some(self.instant(run.end))
    }

    /// The latest opening before `before`; `None` when the period began before the window.
    #[must_use]
    pub fn previous_open(&self, before: Option<Timestamp>, search_days: Option<i64>) -> Option<ZonedDateTime> {
        let instant = before.map_or_else(time::now, Timestamp::as_second);
        let run = self
            .timeline
            .first_backward(instant, search_days.unwrap_or(self.settings.search_days))?;
        (!run.starts_before_scan).then(|| self.instant(run.start))
    }

    /// The latest closing before `before`; `None` when always open or not within the window.
    #[must_use]
    pub fn previous_close(&self, before: Option<Timestamp>, search_days: Option<i64>) -> Option<ZonedDateTime> {
        if self.is_always_open() {
            return None;
        }
        let instant = before.map_or_else(time::now, Timestamp::as_second);
        let mut found = None;
        self.timeline
            .backward(instant, search_days.unwrap_or(self.settings.search_days), |run| {
                if run.end < instant {
                    found = Some(run.end);
                    return true;
                }
                false
            });
        found.map(|end| self.instant(end))
    }

    /// The next opening period starting after `after`.
    #[must_use]
    pub fn next_period(&self, after: Option<Timestamp>, search_days: Option<i64>) -> Option<OpeningPeriod> {
        let instant = after.map_or_else(time::now, Timestamp::as_second);
        let limit = search_days.unwrap_or(self.settings.search_days);
        let edge = self.timeline.forward_edge(instant, limit);
        let mut found: Option<Run> = None;
        self.timeline.forward(instant, limit, |run| {
            if run.start >= edge {
                return true;
            }
            if run.start > instant {
                found = Some(run);
                return true;
            }
            false
        });
        found.map(|run| self.period(&run))
    }

    // ──────────────────────────── Arithmetic ────────────────────────────

    /// The same local time of day `days` open days after `from`.
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::OpenTimeNotFound`] when there aren't enough open days within the
    /// search window.
    pub fn add_open_days(&self, from: Timestamp, days: i64) -> Result<ZonedDateTime, OpeningHoursError> {
        AddOpenDays.execute(self, from, days)
    }

    /// The instant `duration` of open time after `from`.
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::OpenTimeNotFound`] when there isn't enough open time within the
    /// search window.
    pub fn add_open_time(&self, from: Timestamp, duration: SignedDuration) -> Result<ZonedDateTime, OpeningHoursError> {
        AddOpenTime.execute(self, from, duration)
    }

    // ─────────────────────────────── Days ───────────────────────────────

    /// The regular schedule (in effect on `as_of`, today when `None`) opens on `weekday`.
    #[must_use]
    pub fn is_open_on(&self, weekday: Weekday, as_of: Option<Timestamp>) -> bool {
        self.for_weekday(weekday, as_of).is_open()
    }

    /// The regular schedule is closed on `weekday`.
    #[must_use]
    pub fn is_closed_on(&self, weekday: Weekday, as_of: Option<Timestamp>) -> bool {
        !self.is_open_on(weekday, as_of)
    }

    /// Open at some point on `date` (exceptions included).
    #[must_use]
    pub fn is_open_on_date(&self, date: LocalDate) -> bool {
        self.for_date(date).is_open()
    }

    /// Closed all day on `date`.
    #[must_use]
    pub fn is_closed_on_date(&self, date: LocalDate) -> bool {
        !self.is_open_on_date(date)
    }

    /// The hours of `date`, exceptions included.
    #[must_use]
    pub fn for_date(&self, date: LocalDate) -> DayHours {
        let plan = self.timeline.plan(date.to_epoch_day());
        DayHours {
            date: Some(date),
            weekday: date.weekday(),
            ranges: plan.ranges.clone(),
            source: plan.source,
            label: plan.label.clone(),
            meta: plan.meta.clone(),
        }
    }

    /// The regular hours of `weekday`, from the schedule in effect on `as_of` (today when
    /// `None`).
    #[must_use]
    pub fn for_weekday(&self, weekday: Weekday, as_of: Option<Timestamp>) -> DayHours {
        match self.definition.schedule_for(self.as_of_date(as_of)) {
            None => DayHours {
                date: None,
                weekday,
                ranges: Vec::new(),
                source: DaySource::None,
                label: None,
                meta: None,
            },
            Some(schedule) => DayHours {
                date: None,
                weekday,
                ranges: schedule.week.day(weekday).to_vec(),
                source: DaySource::Schedule,
                label: schedule.label.clone(),
                meta: schedule.meta.clone(),
            },
        }
    }

    /// The regular week (in effect on `as_of`), from the configured first day.
    #[must_use]
    pub fn for_week(&self, as_of: Option<Timestamp>) -> WeekHours {
        WeekHours {
            days: Weekday::ordered(Some(self.settings.first_day_of_week))
                .into_iter()
                .map(|weekday| self.for_weekday(weekday, as_of))
                .collect(),
        }
    }

    /// The seven dates of the week containing `date`, from the configured first day.
    #[must_use]
    pub fn for_week_of(&self, date: LocalDate) -> Vec<DayHours> {
        let offset = (date.weekday().iso() - self.settings.first_day_of_week.iso() + 7) % 7;
        let start = date.sub_days(offset);
        (0..7).map(|i| self.for_date(start.add_days(i))).collect()
    }

    /// The hours of every date `from` … `to`.
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::QueryRangeTooLarge`] beyond `max_query_days`.
    pub fn for_period(&self, from: LocalDate, to: LocalDate) -> Result<Vec<DayHours>, OpeningHoursError> {
        let count = from.diff_in_days(to).saturating_add(1);
        self.guard_days(count)?;
        Ok((0..count).map(|i| self.for_date(from.add_days(i))).collect())
    }

    // ─────────────────────────────── Spans ───────────────────────────────

    /// The opening periods within `[start, end)`, clipped to it.
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::QueryRangeTooLarge`] beyond `max_query_days`.
    pub fn opening_periods_between(
        &self,
        start: Timestamp,
        end: Timestamp,
    ) -> Result<Vec<OpeningPeriod>, OpeningHoursError> {
        let (from, until) = (start.as_second(), end.as_second());
        if until <= from {
            return Ok(Vec::new());
        }
        let limit = self.guard_span(from, until)?;
        let mut periods = Vec::new();
        self.timeline.forward(from, limit, |run| {
            if run.start >= until {
                return true;
            }
            periods.push(OpeningPeriod {
                start: self.instant(run.start.max(from)),
                end: self.instant(run.end.min(until)),
                label: run.label,
                source: run.source,
                capacity: run.capacity,
                starts_before_scan: false,
                ends_after_scan: false,
            });
            false
        });
        Ok(periods)
    }

    /// Open for all of `[start, end)`.
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::QueryRangeTooLarge`] beyond `max_query_days`.
    pub fn is_open_during(&self, start: Timestamp, end: Timestamp) -> Result<bool, OpeningHoursError> {
        self.open_during_seconds(start.as_second(), end.as_second())
    }

    pub(crate) fn open_during_seconds(&self, from: i64, until: i64) -> Result<bool, OpeningHoursError> {
        if until <= from {
            return Ok(false);
        }
        let limit = self.guard_span(from, until)?;
        Ok(self
            .timeline
            .first_forward(from, limit)
            .is_some_and(|run| run.start <= from && (run.end >= until || run.ends_after_scan)))
    }

    /// Closed for all of `[start, end)`.
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::QueryRangeTooLarge`] beyond `max_query_days`.
    pub fn is_closed_during(&self, start: Timestamp, end: Timestamp) -> Result<bool, OpeningHoursError> {
        let (from, until) = (start.as_second(), end.as_second());
        if until <= from {
            return Ok(true);
        }
        let limit = self.guard_span(from, until)?;
        Ok(self
            .timeline
            .first_forward(from, limit)
            .is_none_or(|run| run.start >= until))
    }

    /// Open seconds within `[start, end)`.
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::QueryRangeTooLarge`] beyond `max_query_days`.
    pub fn open_seconds_between(&self, start: Timestamp, end: Timestamp) -> Result<i64, OpeningHoursError> {
        Ok(self
            .opening_periods_between(start, end)?
            .iter()
            .map(OpeningPeriod::duration_seconds)
            .fold(0_i64, i64::saturating_add))
    }

    /// Closed seconds within `[start, end)`.
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::QueryRangeTooLarge`] beyond `max_query_days`.
    pub fn closed_seconds_between(&self, start: Timestamp, end: Timestamp) -> Result<i64, OpeningHoursError> {
        let span = end.as_second().saturating_sub(start.as_second()).max(0);
        Ok(span - self.open_seconds_between(start, end)?)
    }

    /// Open time within `[start, end)`.
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::QueryRangeTooLarge`] beyond `max_query_days`.
    pub fn open_duration_between(&self, start: Timestamp, end: Timestamp) -> Result<SignedDuration, OpeningHoursError> {
        Ok(SignedDuration::from_secs(self.open_seconds_between(start, end)?))
    }

    // ───────────────────────────── Summaries ─────────────────────────────

    /// Weekdays the regular schedule (in effect on `as_of`) is closed, Monday first.
    #[must_use]
    pub fn regular_closing_days(&self, as_of: Option<Timestamp>) -> Vec<Weekday> {
        Weekday::ordered(None)
            .into_iter()
            .filter(|weekday| self.is_closed_on(*weekday, as_of))
            .collect()
    }

    /// Dates an exception closes, `from` (today) … `to` (a year ahead, within
    /// `max_query_days`).
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::QueryRangeTooLarge`] beyond `max_query_days`.
    pub fn exceptional_closing_dates(
        &self,
        from: Option<LocalDate>,
        to: Option<LocalDate>,
    ) -> Result<Vec<LocalDate>, OpeningHoursError> {
        let start = from.unwrap_or_else(|| self.today());
        let end = to.unwrap_or_else(|| start.add_days(365.min(self.settings.max_query_days - 1)));
        Ok(self
            .exceptions_between(start, end)?
            .into_iter()
            .filter(DayHours::is_closed)
            .map(|day| day.date.unwrap_or(start))
            .collect())
    }

    /// The dates `from` … `to` whose hours come from an exception (stored or dynamic).
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::QueryRangeTooLarge`] beyond `max_query_days`.
    pub fn exceptions_between(&self, from: LocalDate, to: LocalDate) -> Result<Vec<DayHours>, OpeningHoursError> {
        Ok(self
            .for_period(from, to)?
            .into_iter()
            .filter(|day| matches!(day.source, DaySource::Exception | DaySource::Dynamic))
            .collect())
    }

    /// Open around the clock, every day, with nothing that could close it.
    #[must_use]
    pub fn is_always_open(&self) -> bool {
        *self.always_open.get_or_init(|| {
            if !self.providers.is_empty()
                || self.definition.has_exceptions()
                || self.definition.data.base_schedule().is_none()
            {
                return false;
            }
            let hands_over = self.definition.schedules.len() > 1;
            self.definition.schedules.iter().all(|schedule| {
                if hands_over {
                    WeekCoverage::covers_every_day_on_its_own(&schedule.week)
                } else {
                    WeekCoverage::covers_whole_week(&schedule.week)
                }
            })
        })
    }

    /// Never open: no schedule has hours and every exception closes.
    #[must_use]
    pub fn is_always_closed(&self) -> bool {
        self.providers.is_empty()
            && self
                .definition
                .data
                .schedules
                .iter()
                .all(|schedule| schedule.week.is_empty())
            && self.definition.data.exceptions.iter().all(ExceptionData::is_closed)
    }

    /// schema.org `OpeningHoursSpecification` items for the schedule in effect on `as_of`
    /// (today) and the upcoming one-off exceptions.
    #[must_use]
    pub fn to_structured_data(&self, as_of: Option<Timestamp>) -> StructuredData {
        structured::build(
            &self.definition,
            self.as_of_date(as_of),
            self.settings.upcoming_exceptions_days,
        )
    }

    /// Bookable slots and availability checks on these hours.
    #[must_use]
    pub fn availability(&self) -> Availability {
        Availability::new(self.clone())
    }

    // ───────────────────────────── Internals ─────────────────────────────

    /// `timestamp` in the output timezone.
    #[must_use]
    pub fn instant(&self, timestamp: i64) -> ZonedDateTime {
        time::zoned(timestamp, &self.output_timezone)
    }

    /// The local date at `at`, in the calendar's timezone.
    #[must_use]
    pub fn local_date(&self, at: Timestamp) -> LocalDate {
        self.timeline.clock.local_date(at.as_second())
    }

    /// Today, in the calendar's timezone.
    #[must_use]
    pub fn today(&self) -> LocalDate {
        self.timeline.clock.local_date(time::now())
    }

    /// Fails beyond `max_query_days`.
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::QueryRangeTooLarge`].
    pub fn guard_days(&self, days: i64) -> Result<(), OpeningHoursError> {
        let max = self.settings.max_query_days;
        if days > max {
            return Err(OpeningHoursError::QueryRangeTooLarge {
                requested_days: days,
                max_days: max,
            });
        }
        Ok(())
    }

    pub(crate) fn guard_span(&self, from: i64, until: i64) -> Result<i64, OpeningHoursError> {
        let days = span_days(from, until);
        self.guard_days(days)?;
        Ok(days + 1)
    }

    fn as_of_date(&self, as_of: Option<Timestamp>) -> LocalDate {
        as_of.map_or_else(|| self.today(), |at| self.local_date(at))
    }

    fn period(&self, run: &Run) -> OpeningPeriod {
        OpeningPeriod {
            start: self.instant(run.start),
            end: self.instant(run.end),
            label: run.label.clone(),
            source: run.source,
            capacity: run.capacity,
            starts_before_scan: run.starts_before_scan,
            ends_after_scan: run.ends_after_scan,
        }
    }
}

/// Whole days `[from, until)` spans, rounded up.
pub(crate) fn span_days(from: i64, until: i64) -> i64 {
    until.saturating_sub(from).max(0).saturating_add(86_399) / 86_400
}
