//! A week template on the circular 10 080-minute week.

use crate::data::WeekData;
use crate::enums::Weekday;
use crate::values::{END_OF_DAY, TimeRange};

/// Minutes in a week.
pub const WEEK_MINUTES: i64 = 10_080;

/// Coverage questions about a week template: how much it covers, whether every day is open
/// all day, which ranges overlap.
pub struct WeekCoverage;

impl WeekCoverage {
    /// `(start, end, weekday, index)` segments; a range wrapping past Sunday midnight is split.
    #[must_use]
    pub fn segments(week: &WeekData) -> Vec<(i64, i64, Weekday, usize)> {
        let mut segments = Vec::new();
        for weekday in Weekday::ordered(None) {
            for (index, range) in week.day(weekday).iter().enumerate() {
                let start = (weekday.iso() - 1) * END_OF_DAY + range.start.minutes();
                let end = start + range.duration_minutes();
                if end > WEEK_MINUTES {
                    segments.push((start, WEEK_MINUTES, weekday, index));
                    segments.push((0, end - WEEK_MINUTES, weekday, index));
                } else {
                    segments.push((start, end, weekday, index));
                }
            }
        }
        segments
    }

    /// The minutes of the week covered by some range.
    #[must_use]
    pub fn covered_minutes(week: &WeekData) -> i64 {
        let mut segments = Self::segments(week);
        segments.sort_by_key(|segment| segment.0);
        let mut covered = 0;
        let mut run: Option<(i64, i64)> = None;
        for (start, end, _, _) in segments {
            match run {
                Some((run_start, run_end)) if start <= run_end => run = Some((run_start, run_end.max(end))),
                Some((run_start, run_end)) => {
                    covered += run_end - run_start;
                    run = Some((start, end));
                }
                None => run = Some((start, end)),
            }
        }
        if let Some((run_start, run_end)) = run {
            covered += run_end - run_start;
        }
        covered
    }

    /// Open around the clock, every minute of the week.
    #[must_use]
    pub fn covers_whole_week(week: &WeekData) -> bool {
        Self::covered_minutes(week) >= WEEK_MINUTES
    }

    /// Every day is open `00:00`–`24:00` by its own ranges (an overnight spill doesn't count).
    #[must_use]
    pub fn covers_every_day_on_its_own(week: &WeekData) -> bool {
        Weekday::ordered(None).into_iter().all(|weekday| {
            let mut ranges: Vec<&TimeRange> = week.day(weekday).iter().collect();
            ranges.sort_by_key(|range| range.start.minutes());
            let mut reached = 0;
            for range in ranges {
                if range.start.minutes() > reached {
                    break;
                }
                let end = if range.is_overnight() {
                    END_OF_DAY
                } else {
                    range.end.minutes()
                };
                reached = reached.max(end);
            }
            reached >= END_OF_DAY
        })
    }

    /// Overlapping pairs `((weekday, index), (weekday, index))`, the earlier one first.
    #[must_use]
    pub fn overlaps(week: &WeekData) -> Vec<((Weekday, usize), (Weekday, usize))> {
        let segments = Self::segments(week);
        let mut pairs = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for (i, a) in segments.iter().enumerate() {
            for b in segments.iter().skip(i + 1) {
                let (a_start, a_end, a_day, a_index) = *a;
                let (b_start, b_end, b_day, b_index) = *b;
                if a_day == b_day && a_index == b_index {
                    continue;
                }
                if a_start < b_end && b_start < a_end {
                    let (mut first, mut second) = ((a_day, a_index), (b_day, b_index));
                    if (b_day.iso(), b_index) < (a_day.iso(), a_index) {
                        std::mem::swap(&mut first, &mut second);
                    }
                    if seen.insert((first.0.iso(), first.1, second.0.iso(), second.1)) {
                        pairs.push((first, second));
                    }
                }
            }
        }
        pairs
    }
}
