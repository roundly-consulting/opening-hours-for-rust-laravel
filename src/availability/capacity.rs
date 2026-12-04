//! Free capacity over time: opening capacity minus busy weight, per segment.

use std::collections::BTreeMap;

use crate::availability::BusyPeriod;
use crate::engine::PeriodTimeline;

enum Change {
    Capacity(i64, i64),
    Usage(i64),
}

/// Segments `[starts[i], starts[i + 1])` with their open capacity and busy weight.
#[derive(Debug, Clone)]
pub(crate) struct CapacityTimeline {
    starts: Vec<i64>,
    capacity: Vec<i64>,
    usage: Vec<i64>,
    open: Vec<bool>,
}

impl CapacityTimeline {
    pub(crate) fn new(
        timeline: &PeriodTimeline,
        busy: &[BusyPeriod],
        from: i64,
        until: i64,
        default_capacity: i64,
    ) -> Self {
        let mut events: BTreeMap<i64, Vec<Change>> = BTreeMap::new();
        events.entry(from).or_default();
        events.entry(until).or_default();
        let first_day = timeline.clock.local_epoch_day(from).saturating_sub(1);
        let last_day = timeline.clock.local_epoch_day(until);
        for period in timeline.periods_between(first_day, last_day) {
            if period.end <= from || period.start >= until {
                continue;
            }
            let cap = period.range.capacity.unwrap_or(default_capacity);
            events
                .entry(period.start.max(from))
                .or_default()
                .push(Change::Capacity(1, cap));
            events
                .entry(period.end.min(until))
                .or_default()
                .push(Change::Capacity(-1, cap));
        }
        for item in busy {
            let start = item.start_second().max(from);
            let end = item.end_second().min(until);
            if end <= start {
                continue;
            }
            events.entry(start).or_default().push(Change::Usage(item.weight));
            events.entry(end).or_default().push(Change::Usage(-item.weight));
        }

        let mut timeline = Self {
            starts: Vec::with_capacity(events.len()),
            capacity: Vec::with_capacity(events.len()),
            usage: Vec::with_capacity(events.len()),
            open: Vec::with_capacity(events.len()),
        };
        let mut open_caps: BTreeMap<i64, i64> = BTreeMap::new();
        let mut usage: i64 = 0;
        for (instant, changes) in events {
            for change in changes {
                match change {
                    Change::Usage(weight) => usage = usage.saturating_add(weight),
                    Change::Capacity(sign, value) => {
                        let count = open_caps.entry(value).or_insert(0);
                        *count += sign;
                        if *count == 0 {
                            open_caps.remove(&value);
                        }
                    }
                }
            }
            timeline.starts.push(instant);
            timeline.open.push(!open_caps.is_empty());
            timeline
                .capacity
                .push(open_caps.keys().next_back().copied().unwrap_or(0));
            timeline.usage.push(usage);
        }
        timeline
    }

    /// The least free capacity over `[from, until)` (0 when the window has no segment);
    /// `closed_capacity` stands in for the capacity of closed segments.
    pub(crate) fn min_remaining(&self, from: i64, until: i64, closed_capacity: Option<i64>) -> i64 {
        let mut min = i64::MAX;
        let mut i = self.segment_at(from);
        while i < self.starts.len() && self.starts[i] < until {
            let capacity = match closed_capacity {
                Some(closed) if !self.open[i] => closed,
                _ => self.capacity[i],
            };
            min = min.min(capacity.saturating_sub(self.usage[i]));
            i += 1;
        }
        if min == i64::MAX { 0 } else { min }
    }

    /// The open capacity at `instant`.
    pub(crate) fn capacity_at(&self, instant: i64) -> i64 {
        self.capacity.get(self.segment_at(instant)).copied().unwrap_or(0)
    }

    /// Open stretches with at least `weight` free, merged where they touch.
    pub(crate) fn free_stretches(&self, weight: i64) -> Vec<(i64, i64)> {
        let mut stretches: Vec<(i64, i64)> = Vec::new();
        for i in 0..self.starts.len().saturating_sub(1) {
            if !self.open[i] || weight > self.capacity[i].saturating_sub(self.usage[i]) {
                continue;
            }
            let (start, end) = (self.starts[i], self.starts[i + 1]);
            match stretches.last_mut() {
                Some(last) if last.1 == start => last.1 = end,
                _ => stretches.push((start, end)),
            }
        }
        stretches
    }

    fn segment_at(&self, instant: i64) -> usize {
        let mut low = 0;
        let mut high = self.starts.len().saturating_sub(1);
        while low < high {
            let mid = (low + high).div_ceil(2);
            if self.starts[mid] <= instant {
                low = mid;
            } else {
                high = mid - 1;
            }
        }
        low
    }
}
