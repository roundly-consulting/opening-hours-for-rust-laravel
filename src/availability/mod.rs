//! Bookable slots and availability checks: opening hours, capacity, buffers, notice and horizon,
//! minus what is already booked.

mod capacity;
mod grid;
mod providers;
mod table;

use std::collections::BTreeMap;
use std::sync::Arc;

use laravel::time::{Timestamp, ZonedDateTime};
use serde_json::{Map, Value};

pub use providers::{
    ArrayBusyPeriodProvider, BusyPeriodProvider, ClosureBusyPeriodProvider, CompositeBusyPeriodProvider,
    NullBusyPeriodProvider,
};
pub use table::TableBusyPeriodProvider;

use crate::enums::UnavailableReason;
use crate::error::OpeningHoursError;
use crate::opening_hours::OpeningHours;
use crate::support::time::{self as clock_time, iso};
use crate::values::{LocalDate, Period};

use capacity::CapacityTimeline;

/// Something already booked: `[start, end)` taking `weight` units of capacity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BusyPeriod {
    /// The start.
    pub start: Timestamp,
    /// The end (excluded).
    pub end: Timestamp,
    /// The capacity it takes (at least 1).
    pub weight: i64,
    /// The caller's reference (a booking id), reported back on a conflict.
    pub reference: Option<String>,
}

impl BusyPeriod {
    /// A busy period of weight 1.
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::EmptyBusyPeriod`] when it doesn't end after it starts.
    pub fn new(start: Timestamp, end: Timestamp) -> Result<Self, OpeningHoursError> {
        Self::make(start, end, 1, None)
    }

    /// A busy period.
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::EmptyBusyPeriod`] when it doesn't end after it starts,
    /// [`OpeningHoursError::InvalidBusyWeight`] for a weight below 1.
    pub fn make(
        start: Timestamp,
        end: Timestamp,
        weight: i64,
        reference: Option<String>,
    ) -> Result<Self, OpeningHoursError> {
        if end.as_second() <= start.as_second() {
            return Err(OpeningHoursError::EmptyBusyPeriod);
        }
        if weight < 1 {
            return Err(OpeningHoursError::InvalidBusyWeight { weight });
        }
        Ok(Self {
            start,
            end,
            weight,
            reference,
        })
    }

    /// Whether it overlaps `[start, end)` (Unix seconds).
    #[must_use]
    pub fn overlaps(&self, start: i64, end: i64) -> bool {
        self.start_second() < end && self.end_second() > start
    }

    pub(crate) fn start_second(&self) -> i64 {
        self.start.as_second()
    }

    pub(crate) fn end_second(&self) -> i64 {
        self.end.as_second()
    }
}

/// The verdict of [`Availability::check`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvailabilityResult {
    /// Bookable.
    pub available: bool,
    /// Why not, when not.
    pub reason: Option<UnavailableReason>,
    /// The first booking in the way, when busy.
    pub conflict: Option<BusyPeriod>,
    /// Capacity left over the requested time.
    pub remaining_capacity: i64,
}

impl AvailabilityResult {
    fn ok(remaining_capacity: i64) -> Self {
        Self {
            available: true,
            reason: None,
            conflict: None,
            remaining_capacity,
        }
    }

    fn unavailable(reason: UnavailableReason, conflict: Option<BusyPeriod>, remaining_capacity: i64) -> Self {
        Self {
            available: false,
            reason: Some(reason),
            conflict,
            remaining_capacity,
        }
    }

    /// The translated reason, in `locale` or the current one.
    #[must_use]
    pub fn message(&self, locale: Option<&str>) -> Option<String> {
        self.reason.map(|reason| reason.message(locale))
    }
}

/// One candidate slot.
#[derive(Debug, Clone, PartialEq)]
pub struct Slot {
    /// The start.
    pub start: ZonedDateTime,
    /// The end.
    pub end: ZonedDateTime,
    /// Bookable.
    pub available: bool,
    /// Capacity left over the slot.
    pub remaining_capacity: i64,
    /// Why not, when not.
    pub reason: Option<UnavailableReason>,
}

impl Slot {
    /// `{start, end, available, remaining_capacity, reason}`.
    #[must_use]
    pub fn to_json(&self) -> Value {
        let mut map = Map::new();
        map.insert("start".to_owned(), Value::String(iso(&self.start)));
        map.insert("end".to_owned(), Value::String(iso(&self.end)));
        map.insert("available".to_owned(), Value::Bool(self.available));
        map.insert("remaining_capacity".to_owned(), Value::from(self.remaining_capacity));
        map.insert(
            "reason".to_owned(),
            self.reason
                .map_or(Value::Null, |reason| Value::String(reason.as_str().to_owned())),
        );
        Value::Object(map)
    }

    /// The slot's local date (`Y-m-d`) in its timezone.
    #[must_use]
    pub fn date(&self) -> String {
        self.start.strftime("%Y-%m-%d").to_string()
    }
}

/// The PHP twin's `SlotCollection` helpers on the slots a query returns.
///
/// ```ignore
/// use opening_hours_for_rust_laravel::availability::SlotCollection;
///
/// let slots = hours.availability().slots(from, to).duration(30)?.get().await?;
/// for (date, day) in slots.available().group_by_date() {
///     println!("{date}: {} free", day.len());
/// }
/// ```
pub trait SlotCollection {
    /// The bookable slots, in order.
    fn available(&self) -> Vec<Slot>;

    /// The slots grouped by their local date (`Y-m-d`, in the slots' timezone), in date order.
    fn group_by_date(&self) -> BTreeMap<String, Vec<Slot>>;
}

impl SlotCollection for [Slot] {
    fn available(&self) -> Vec<Slot> {
        self.iter().filter(|slot| slot.available).cloned().collect()
    }

    fn group_by_date(&self) -> BTreeMap<String, Vec<Slot>> {
        let mut groups: BTreeMap<String, Vec<Slot>> = BTreeMap::new();
        for slot in self {
            groups.entry(slot.date()).or_default().push(slot.clone());
        }
        groups
    }
}

/// Where a slot or free-period search starts or ends: a local date (its midnight; the next
/// midnight as an end) or an instant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bound {
    /// A local date in the calendar's timezone.
    Date(LocalDate),
    /// An instant.
    Instant(Timestamp),
}

impl From<LocalDate> for Bound {
    fn from(date: LocalDate) -> Self {
        Self::Date(date)
    }
}

impl From<Timestamp> for Bound {
    fn from(instant: Timestamp) -> Self {
        Self::Instant(instant)
    }
}

impl From<&ZonedDateTime> for Bound {
    fn from(instant: &ZonedDateTime) -> Self {
        Self::Instant(instant.timestamp())
    }
}

/// Availability over one calendar: immutable, every setter returns a configured copy.
#[derive(Clone)]
pub struct Availability {
    hours: OpeningHours,
    provider: Arc<dyn BusyPeriodProvider>,
    capacity: Option<i64>,
    before: i64,
    after: i64,
    within_opening_hours: bool,
    min_notice: i64,
    horizon_days: Option<i64>,
    at: Option<i64>,
}

impl std::fmt::Debug for Availability {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Availability")
            .field("capacity", &self.capacity)
            .field("before", &self.before)
            .field("after", &self.after)
            .field("within_opening_hours", &self.within_opening_hours)
            .field("min_notice", &self.min_notice)
            .field("horizon_days", &self.horizon_days)
            .finish_non_exhaustive()
    }
}

fn at_least(setting: &str, value: i64, min: i64) -> Result<(), OpeningHoursError> {
    if value < min {
        return Err(OpeningHoursError::SettingOutOfRange {
            setting: setting.to_owned(),
            value,
            min,
            max: None,
        });
    }
    Ok(())
}

fn minutes(value: i64) -> i64 {
    value.saturating_mul(60)
}

impl Availability {
    /// Availability over `hours`, nothing booked.
    #[must_use]
    pub fn new(hours: OpeningHours) -> Self {
        Self {
            hours,
            provider: Arc::new(NullBusyPeriodProvider),
            capacity: None,
            before: 0,
            after: 0,
            within_opening_hours: true,
            min_notice: 0,
            horizon_days: None,
            at: None,
        }
    }

    /// What is already booked.
    #[must_use]
    pub fn with_busy_periods(mut self, provider: impl BusyPeriodProvider + 'static) -> Self {
        self.provider = Arc::new(provider);
        self
    }

    /// What is already booked, as a list.
    #[must_use]
    pub fn with_busy_list(self, periods: impl IntoIterator<Item = BusyPeriod>) -> Self {
        self.with_busy_periods(ArrayBusyPeriodProvider::new(periods))
    }

    /// Parallel bookings a range without its own capacity takes (default 1).
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::SettingOutOfRange`] below 1.
    pub fn capacity(mut self, capacity: i64) -> Result<Self, OpeningHoursError> {
        at_least("capacity", capacity, 1)?;
        self.capacity = Some(capacity);
        Ok(self)
    }

    /// Minutes blocked before and after each booking; with `within_opening_hours` the buffers
    /// must fall inside opening hours too.
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::SettingOutOfRange`] for a negative buffer.
    pub fn buffers(mut self, before: i64, after: i64, within_opening_hours: bool) -> Result<Self, OpeningHoursError> {
        at_least("before", before, 0)?;
        at_least("after", after, 0)?;
        self.before = before;
        self.after = after;
        self.within_opening_hours = within_opening_hours;
        Ok(self)
    }

    /// Minutes of notice a booking needs.
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::SettingOutOfRange`] when negative.
    pub fn min_notice(mut self, minutes: i64) -> Result<Self, OpeningHoursError> {
        at_least("minNotice", minutes, 0)?;
        self.min_notice = minutes;
        Ok(self)
    }

    /// How many days ahead a booking may start (`None` = no limit).
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::SettingOutOfRange`] when negative.
    pub fn horizon(mut self, days: Option<i64>) -> Result<Self, OpeningHoursError> {
        if let Some(days) = days {
            at_least("horizon", days, 0)?;
        }
        self.horizon_days = days;
        Ok(self)
    }

    /// Evaluate as if now were `at`.
    #[must_use]
    pub fn at(mut self, at: Timestamp) -> Self {
        self.at = Some(at.as_second());
        self
    }

    /// Whether `[start, end)` can take a booking of `weight`, and why not.
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::SettingOutOfRange`] for a weight below 1,
    /// [`OpeningHoursError::QueryRangeTooLarge`] for a span past `max_query_days`, or what the
    /// busy-period provider fails with.
    pub async fn check(
        &self,
        start: Timestamp,
        end: Timestamp,
        weight: i64,
    ) -> Result<AvailabilityResult, OpeningHoursError> {
        at_least("weight", weight, 1)?;
        let (from, until) = (start.as_second(), end.as_second());
        let now = self.now();
        if until <= from {
            return Ok(AvailabilityResult::unavailable(
                UnavailableReason::InvalidRange,
                None,
                0,
            ));
        }
        if from < now {
            return Ok(AvailabilityResult::unavailable(UnavailableReason::InPast, None, 0));
        }
        if from < now.saturating_add(minutes(self.min_notice)) {
            return Ok(AvailabilityResult::unavailable(UnavailableReason::TooSoon, None, 0));
        }
        if let Some(horizon_end) = self.horizon_end(now)
            && from > horizon_end
        {
            return Ok(AvailabilityResult::unavailable(UnavailableReason::TooFar, None, 0));
        }
        self.guard_occupancy(until.saturating_sub(from).saturating_add(59) / 60)?;
        let occupied_from = from.saturating_sub(minutes(self.before));
        let occupied_until = until.saturating_add(minutes(self.after));
        let (hours_from, hours_until) = if self.within_opening_hours {
            (occupied_from, occupied_until)
        } else {
            (from, until)
        };
        if !self.hours.open_during_seconds(hours_from, hours_until)? {
            return Ok(AvailabilityResult::unavailable(UnavailableReason::Closed, None, 0));
        }
        let busy = self.busy(occupied_from, occupied_until).await?;
        let remaining = self.remaining(
            &self.capacity_timeline(&busy, occupied_from, occupied_until),
            from,
            until,
        );
        if remaining < weight {
            let conflict = busy
                .iter()
                .find(|period| period.overlaps(occupied_from, occupied_until))
                .cloned();
            return Ok(AvailabilityResult::unavailable(
                UnavailableReason::Busy,
                conflict,
                remaining.max(0),
            ));
        }
        Ok(AvailabilityResult::ok(remaining))
    }

    /// Whether `[start, end)` can take a booking of `weight`.
    ///
    /// # Errors
    ///
    /// As [`check`](Self::check).
    pub async fn is_available(&self, start: Timestamp, end: Timestamp, weight: i64) -> Result<bool, OpeningHoursError> {
        Ok(self.check(start, end, weight).await?.available)
    }

    /// A slot query over `from` … `to` (dates are whole local days).
    #[must_use]
    pub fn slots(&self, from: impl Into<Bound>, to: impl Into<Bound>) -> SlotQuery {
        SlotQuery {
            availability: self.clone(),
            from: self.start_bound(from.into()),
            until: self.end_bound(to.into()),
            duration: None,
            step: None,
            align_to: None,
            anchor: 0,
            weight: 1,
            include_unavailable: false,
            limit: None,
        }
    }

    /// The first bookable slot of `duration` minutes after `after` (now), on a `step`-minute
    /// grid (the duration), within the search window and the horizon.
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::SettingOutOfRange`] for a duration, step or weight below 1, or what
    /// the busy-period provider fails with.
    pub async fn next_available_slot(
        &self,
        duration: i64,
        after: Option<Timestamp>,
        step: Option<i64>,
        weight: i64,
    ) -> Result<Option<Slot>, OpeningHoursError> {
        at_least("duration", duration, 1)?;
        at_least("weight", weight, 1)?;
        if let Some(step) = step {
            at_least("step", step, 1)?;
        }
        let step = step.unwrap_or(duration);
        let mut resume = None;
        let clock = &self.hours.timeline().clock;
        let settings = self.hours.settings();
        // Nothing before now is bookable: never spend the search window there.
        let start = after.map_or(i64::MIN, Timestamp::as_second).max(self.now());
        let limit = self
            .horizon_days
            .map_or(settings.search_days, |days| days.min(settings.search_days));
        let end = self.hours.timeline().forward_edge(start, limit);
        let chunk_days = 7.min(settings.max_query_days);
        let mut chunk_start = start;
        while chunk_start < end {
            // Break at local midnight where possible; a DST-long week or day is cut by real
            // time instead, so the chunk never exceeds max_query_days.
            let chunk_end = clock
                .boundary_at(clock.local_epoch_day(chunk_start).saturating_add(chunk_days), 0)
                .min(chunk_start.saturating_add(chunk_days * 86_400))
                .min(end);
            let slots = self
                .scan(
                    ScanRequest {
                        from: chunk_start,
                        until: chunk_end,
                        duration,
                        step,
                        align_to: step,
                        anchor: 0,
                        weight,
                        include_unavailable: false,
                        limit: 1,
                    },
                    &mut resume,
                )
                .await?;
            if let Some(slot) = slots.into_iter().next() {
                return Ok(Some(slot));
            }
            if chunk_end <= chunk_start {
                break;
            }
            chunk_start = chunk_end;
        }
        Ok(None)
    }

    /// The stretches within `from` … `to` with at least `weight` free.
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::SettingOutOfRange`] for a weight below 1,
    /// [`OpeningHoursError::QueryRangeTooLarge`] past `max_query_days`, or what the busy-period
    /// provider fails with.
    pub async fn free_periods(
        &self,
        from: impl Into<Bound>,
        to: impl Into<Bound>,
        weight: i64,
    ) -> Result<Vec<Period>, OpeningHoursError> {
        at_least("weight", weight, 1)?;
        let start = self.start_bound(from.into());
        let end = self.end_bound(to.into());
        self.guard_span(start, end)?;
        let busy = self.busy(start, end).await?;
        Ok(self
            .capacity_timeline(&busy, start, end)
            .free_stretches(weight)
            .into_iter()
            .map(|(start, end)| Period {
                start: self.hours.instant(start),
                end: self.hours.instant(end),
            })
            .collect())
    }

    async fn scan(&self, request: ScanRequest, resume: &mut Option<i64>) -> Result<Vec<Slot>, OpeningHoursError> {
        let ScanRequest {
            from,
            until,
            duration,
            step,
            align_to,
            anchor,
            weight,
            include_unavailable,
            limit,
        } = request;
        let carried = resume.take();
        self.guard_span(from, until)?;
        self.guard_occupancy(duration)?;
        let now = self.now();
        let start_min = from.max(now.saturating_add(minutes(self.min_notice)));
        let start_max = self.horizon_end(now).unwrap_or(i64::MAX);
        let last_start = until.min(if start_max == i64::MAX {
            until
        } else {
            start_max.saturating_add(1)
        });
        let mut slots = Vec::new();
        if last_start <= start_min {
            return Ok(slots);
        }
        let before_in = if self.within_opening_hours {
            minutes(self.before)
        } else {
            0
        };
        let after_in = if self.within_opening_hours {
            minutes(self.after)
        } else {
            0
        };
        let body = minutes(duration);
        let window_from = start_min.saturating_sub(minutes(self.before)).saturating_sub(86_400);
        let window_until = last_start
            .saturating_add(minutes(duration.saturating_add(self.after)))
            .saturating_add(86_400);
        let busy = self.busy(window_from, window_until).await?;
        let capacity = self.capacity_timeline(&busy, window_from, window_until);
        let clock = &self.hours.timeline().clock;
        // Start before the first start by the before-buffer: a run is read only from shortly
        // before the scan start, and a clipped run start would push every slot later.
        let scan_from = start_min.saturating_sub(before_in);
        // Reach past the last start by the slot body and after-buffer: a run cut at the scan
        // edge would otherwise reject slots that end days later (rentals).
        let days = last_start
            .saturating_sub(scan_from)
            .saturating_add(minutes(duration.saturating_add(self.after)))
            .saturating_add(86_399)
            / 86_400
            + 1;
        let mut next_resume = None;
        self.hours.timeline().forward(scan_from, days, |run| {
            if run.start >= last_start {
                return true;
            }
            // Only the run open at `from` continues the sequence the previous window left off.
            let mut candidate = match carried {
                Some(carried) if run.start < from && run.end > from => carried,
                _ => grid::ceil(
                    run.start.saturating_add(before_in).max(start_min),
                    align_to,
                    anchor,
                    clock,
                ),
            };
            while candidate < until
                && candidate <= start_max
                && candidate.saturating_add(body).saturating_add(after_in) <= run.end
            {
                let remaining = self.remaining(&capacity, candidate, candidate.saturating_add(body));
                let available = remaining >= weight;
                if available || include_unavailable {
                    slots.push(Slot {
                        start: self.hours.instant(candidate),
                        end: self.hours.instant(candidate.saturating_add(body)),
                        available,
                        remaining_capacity: remaining.max(0),
                        reason: (!available).then_some(UnavailableReason::Busy),
                    });
                    if i64::try_from(slots.len()).unwrap_or(i64::MAX) >= limit {
                        return true;
                    }
                }
                candidate = grid::ceil(candidate.saturating_add(minutes(step)), align_to, anchor, clock);
            }
            next_resume = (candidate >= until).then_some(candidate);
            false
        });
        *resume = next_resume;
        Ok(slots)
    }

    pub(crate) async fn generate(&self, query: &SlotQuery) -> Result<Vec<Slot>, OpeningHoursError> {
        let Some(duration) = query.duration else {
            return Err(OpeningHoursError::MissingDuration);
        };
        let step = query.step.unwrap_or(duration);
        let limit = query.limit.unwrap_or(self.hours.settings().limits.slots);
        self.scan(
            ScanRequest {
                from: query.from,
                until: query.until,
                duration,
                step,
                align_to: query.align_to.unwrap_or(step),
                anchor: query.anchor,
                weight: query.weight,
                include_unavailable: query.include_unavailable,
                limit,
            },
            &mut None,
        )
        .await
    }

    fn now(&self) -> i64 {
        self.at.unwrap_or_else(clock_time::now)
    }

    fn horizon_end(&self, now: i64) -> Option<i64> {
        self.horizon_days
            .map(|days| self.hours.timeline().clock.add_days(now, days))
    }

    async fn busy(&self, from: i64, until: i64) -> Result<Vec<BusyPeriod>, OpeningHoursError> {
        let limit = self.hours.settings().limits.busy_periods;
        let mut periods = Vec::new();
        for period in self
            .provider
            .busy_periods_between(clock_time::timestamp(from), clock_time::timestamp(until))
            .await?
        {
            if !period.overlaps(from, until) {
                continue;
            }
            periods.push(period);
            if i64::try_from(periods.len()).unwrap_or(i64::MAX) > limit {
                return Err(OpeningHoursError::TooManyBusyPeriods { limit });
            }
        }
        periods.sort_by_key(BusyPeriod::start_second);
        Ok(periods)
    }

    fn remaining(&self, capacity: &CapacityTimeline, from: i64, until: i64) -> i64 {
        let occupied_from = from.saturating_sub(minutes(self.before));
        let occupied_until = until.saturating_add(minutes(self.after));
        if self.within_opening_hours {
            return capacity.min_remaining(occupied_from, occupied_until, None);
        }
        let mut remaining = capacity.min_remaining(from, until, None);
        if occupied_from < from {
            remaining = remaining.min(capacity.min_remaining(occupied_from, from, Some(capacity.capacity_at(from))));
        }
        if occupied_until > until {
            remaining = remaining.min(capacity.min_remaining(
                until,
                occupied_until,
                Some(capacity.capacity_at(until.saturating_sub(1))),
            ));
        }
        remaining
    }

    fn capacity_timeline(&self, busy: &[BusyPeriod], from: i64, until: i64) -> CapacityTimeline {
        CapacityTimeline::new(self.hours.timeline(), busy, from, until, self.capacity.unwrap_or(1))
    }

    fn start_bound(&self, bound: Bound) -> i64 {
        match bound {
            Bound::Instant(instant) => instant.as_second(),
            Bound::Date(date) => self.hours.timeline().clock.boundary(date, 0),
        }
    }

    fn end_bound(&self, bound: Bound) -> i64 {
        match bound {
            Bound::Instant(instant) => instant.as_second(),
            Bound::Date(date) => self.hours.timeline().clock.boundary(date.add_days(1), 0),
        }
    }

    fn guard_span(&self, from: i64, until: i64) -> Result<(), OpeningHoursError> {
        self.hours.guard_days(crate::opening_hours::span_days(from, until))
    }

    fn guard_occupancy(&self, body_minutes: i64) -> Result<(), OpeningHoursError> {
        let mut days: i64 = 0;
        let mut remainder: i64 = 0;
        for value in [self.before, body_minutes, self.after] {
            days = days.saturating_add(value / 1440);
            remainder = remainder.saturating_add(value % 1440);
        }
        self.hours
            .guard_days(days.saturating_add(remainder.saturating_add(1439) / 1440))
    }
}

struct ScanRequest {
    from: i64,
    until: i64,
    duration: i64,
    step: i64,
    align_to: i64,
    anchor: i64,
    weight: i64,
    include_unavailable: bool,
    limit: i64,
}

/// A slot search: set a duration, then [`get`](Self::get) or [`first`](Self::first).
#[derive(Debug, Clone)]
pub struct SlotQuery {
    availability: Availability,
    from: i64,
    until: i64,
    duration: Option<i64>,
    step: Option<i64>,
    align_to: Option<i64>,
    anchor: i64,
    weight: i64,
    include_unavailable: bool,
    limit: Option<i64>,
}

impl SlotQuery {
    /// Slot length in minutes (required).
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::SettingOutOfRange`] below 1.
    pub fn duration(mut self, minutes: i64) -> Result<Self, OpeningHoursError> {
        at_least("duration", minutes, 1)?;
        self.duration = Some(minutes);
        Ok(self)
    }

    /// Minutes between slot starts (the duration when `None`).
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::SettingOutOfRange`] below 1.
    pub fn step(mut self, minutes: Option<i64>) -> Result<Self, OpeningHoursError> {
        if let Some(minutes) = minutes {
            at_least("step", minutes, 1)?;
        }
        self.step = minutes;
        Ok(self)
    }

    /// Wall-clock grid slots start on (the step when `None`), offset by `anchor` minutes.
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::SettingOutOfRange`] for a grid below 1 or a negative anchor.
    pub fn align_to(mut self, minutes: Option<i64>, anchor: i64) -> Result<Self, OpeningHoursError> {
        if let Some(minutes) = minutes {
            at_least("alignTo", minutes, 1)?;
        }
        at_least("anchor", anchor, 0)?;
        self.align_to = minutes;
        self.anchor = anchor;
        Ok(self)
    }

    /// Capacity a booking takes (default 1).
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::SettingOutOfRange`] below 1.
    pub fn weight(mut self, weight: i64) -> Result<Self, OpeningHoursError> {
        at_least("weight", weight, 1)?;
        self.weight = weight;
        Ok(self)
    }

    /// List busy slots too.
    #[must_use]
    pub const fn include_unavailable(mut self, include: bool) -> Self {
        self.include_unavailable = include;
        self
    }

    /// At most `limit` slots (1 … `limits.slots`).
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::SettingOutOfRange`] outside that range.
    pub fn limit(mut self, limit: i64) -> Result<Self, OpeningHoursError> {
        let max = self.availability.hours.settings().limits.slots;
        if limit < 1 || limit > max {
            return Err(OpeningHoursError::SettingOutOfRange {
                setting: "limit".to_owned(),
                value: limit,
                min: 1,
                max: Some(max),
            });
        }
        self.limit = Some(limit);
        Ok(self)
    }

    /// The slots.
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::MissingDuration`] without a duration,
    /// [`OpeningHoursError::QueryRangeTooLarge`] past `max_query_days`, or what the busy-period
    /// provider fails with.
    pub async fn get(&self) -> Result<Vec<Slot>, OpeningHoursError> {
        self.availability.generate(self).await
    }

    /// The first slot.
    ///
    /// # Errors
    ///
    /// As [`get`](Self::get).
    pub async fn first(&self) -> Result<Option<Slot>, OpeningHoursError> {
        let mut query = self.clone();
        query.limit = Some(1);
        Ok(query.get().await?.into_iter().next())
    }
}
