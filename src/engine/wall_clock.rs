//! Wall-clock ↔ instant conversion with the PHP twin's exact DST rules.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, PoisonError, RwLock};

use laravel::time::Timestamp;
use laravel::time::tz::TimeZone;

use crate::values::LocalDate;

const MARGIN: i64 = 3 * 86400;
const DAY: i64 = 86400;
/// Years cached per zone before the cache starts over (a far-flung query can't grow it forever).
const YEARS_CACHED: usize = 512;

static CLOCKS: LazyLock<RwLock<HashMap<String, Arc<WallClock>>>> = LazyLock::new(|| RwLock::new(HashMap::new()));

/// One year's `(start, offset)` pieces.
type Pieces = Arc<Vec<(i64, i64)>>;

/// Converts between local wall-clock times and Unix instants for one timezone, the way the PHP
/// twin's `WallClock` does: a wall time in a DST gap resolves to the instant the gap ends, an
/// ambiguous wall time (in the overlap) to its first occurrence.
#[derive(Debug)]
pub struct WallClock {
    timezone: TimeZone,
    /// `year → [(start, offset)]`: the offset at the scan start, then every transition.
    pieces: Mutex<HashMap<i64, Pieces>>,
}

impl WallClock {
    /// The (shared) clock of `timezone`, keyed by its name: the IANA name, `±HH:MM` for a fixed
    /// offset or the POSIX string. A zone without a name gets a clock of its own.
    #[must_use]
    pub fn of(timezone: &TimeZone) -> Arc<Self> {
        let Some(name) = crate::support::timezone::key(timezone) else {
            return Arc::new(Self {
                timezone: timezone.clone(),
                pieces: Mutex::new(HashMap::new()),
            });
        };
        if let Some(clock) = CLOCKS.read().unwrap_or_else(PoisonError::into_inner).get(&name) {
            return Arc::clone(clock);
        }
        let mut clocks = CLOCKS.write().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(clocks.entry(name).or_insert_with(|| {
            Arc::new(Self {
                timezone: timezone.clone(),
                pieces: Mutex::new(HashMap::new()),
            })
        }))
    }

    /// The timezone.
    #[must_use]
    pub const fn timezone(&self) -> &TimeZone {
        &self.timezone
    }

    /// The instant the wall clock shows `minute` (0–1440) on `date`.
    #[must_use]
    pub fn boundary(&self, date: LocalDate, minute: i64) -> i64 {
        self.boundary_at(date.to_epoch_day(), minute)
    }

    /// The instant the wall clock shows `minute` on the local day `epoch_day`: in a gap, the end
    /// of the gap; in an overlap, the first occurrence.
    #[must_use]
    pub fn boundary_at(&self, epoch_day: i64, minute: i64) -> i64 {
        let target = epoch_day.saturating_mul(DAY).saturating_add(minute.saturating_mul(60));
        let pieces = self.pieces_for(utc_year(target));
        for (i, (start, offset)) in pieces.iter().enumerate() {
            let next = pieces.get(i + 1).map(|piece| piece.0);
            if next.is_none_or(|next| next.saturating_add(*offset) > target) {
                return (*start).max(target.saturating_sub(*offset));
            }
        }
        target
    }

    /// The UTC offset in seconds at `instant`.
    #[must_use]
    pub fn offset_at(&self, instant: i64) -> i64 {
        let mut offset = 0;
        for (start, piece_offset) in self.pieces_for(utc_year(instant)).iter() {
            if *start > instant {
                break;
            }
            offset = *piece_offset;
        }
        offset
    }

    /// The first transition after `instant` (this year or the next), if any.
    #[must_use]
    pub fn next_transition_after(&self, instant: i64) -> Option<i64> {
        let year = utc_year(instant);
        for candidate in [year, year.saturating_add(1)] {
            // A year's first piece is the state at its scan start, not a transition.
            if let Some((start, _)) = self
                .pieces_for(candidate)
                .iter()
                .skip(1)
                .find(|(start, _)| *start > instant)
            {
                return Some(*start);
            }
        }
        None
    }

    /// The local day (days since 1970-01-01) at `instant`.
    #[must_use]
    pub fn local_epoch_day(&self, instant: i64) -> i64 {
        instant.saturating_add(self.offset_at(instant)).div_euclid(DAY)
    }

    /// The local date at `instant`.
    #[must_use]
    pub fn local_date(&self, instant: i64) -> LocalDate {
        LocalDate::from_epoch_day(self.local_epoch_day(instant))
    }

    /// Seconds since local midnight at `instant`.
    #[must_use]
    pub fn local_second_of_day(&self, instant: i64) -> i64 {
        instant.saturating_add(self.offset_at(instant)).rem_euclid(DAY)
    }

    /// Minutes since local midnight at `instant`.
    #[must_use]
    pub fn local_minute(&self, instant: i64) -> i64 {
        self.local_second_of_day(instant) / 60
    }

    /// The instant the wall clock shows `second` (of the day) on the local day `epoch_day`: the
    /// first occurrence of an ambiguous time; past a gap, as Carbon resolves it (the offset
    /// before the gap).
    #[must_use]
    pub fn wall_time(&self, epoch_day: i64, second: i64) -> i64 {
        let boundary = self.boundary_at(epoch_day, second / 60);
        let instant = boundary.saturating_add(second % 60);
        if self.local_epoch_day(instant) == epoch_day && self.local_second_of_day(instant) == second {
            return instant;
        }
        epoch_day
            .saturating_mul(DAY)
            .saturating_add(second)
            .saturating_sub(self.offset_at(boundary.saturating_sub(1)))
    }

    /// The same local time of day `days` later (Carbon's `addDays`).
    #[must_use]
    pub fn add_days(&self, instant: i64, days: i64) -> i64 {
        self.wall_time(
            self.local_epoch_day(instant).saturating_add(days),
            self.local_second_of_day(instant),
        )
    }

    fn pieces_for(&self, year: i64) -> Arc<Vec<(i64, i64)>> {
        let mut cache = self.pieces.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(pieces) = cache.get(&year) {
            return Arc::clone(pieces);
        }
        if cache.len() >= YEARS_CACHED {
            cache.clear();
        }
        let pieces = Arc::new(self.compute_pieces(year));
        cache.insert(year, Arc::clone(&pieces));
        pieces
    }

    fn compute_pieces(&self, year: i64) -> Vec<(i64, i64)> {
        let begin = year_start(year).saturating_sub(MARGIN);
        let end = year_start(year.saturating_add(1)).saturating_add(MARGIN);
        let Some(begin_ts) = to_timestamp(begin) else {
            // Outside the timezone database's range: the offset at its nearest edge, no transitions.
            let edge = if begin < 0 { Timestamp::MIN } else { Timestamp::MAX };
            return vec![(begin, i64::from(self.timezone.to_offset(edge).seconds()))];
        };
        let mut pieces = vec![(begin, i64::from(self.timezone.to_offset(begin_ts).seconds()))];
        for transition in self.timezone.following(begin_ts) {
            let start = transition.timestamp().as_second();
            if start > end {
                break;
            }
            pieces.push((start, i64::from(transition.offset().seconds())));
        }
        pieces
    }
}

/// The UTC year of `instant`.
fn utc_year(instant: i64) -> i64 {
    LocalDate::from_epoch_day(instant.div_euclid(DAY)).year()
}

fn year_start(year: i64) -> i64 {
    LocalDate::unchecked(year, 1, 1).to_epoch_day().saturating_mul(DAY)
}

fn to_timestamp(seconds: i64) -> Option<Timestamp> {
    Timestamp::from_second(seconds).ok()
}
