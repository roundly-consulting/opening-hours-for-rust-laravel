//! The slot grid: wall-clock lines every `grid` minutes from an anchor, per local day.

use crate::engine::WallClock;
use crate::values::END_OF_DAY;

const PASSES: usize = 12;

/// The first grid line at or after `instant`: lines lie `grid` minutes apart on the local wall
/// clock, offset by `anchor`, restarting each local midnight. `i64::MAX` when no day has one.
pub(crate) fn ceil(instant: i64, grid: i64, anchor: i64, clock: &WallClock) -> i64 {
    let grid = grid.max(1);
    let first = anchor % grid;
    // Every line of the day lies past midnight: there is no grid line on any day.
    if first >= END_OF_DAY {
        return i64::MAX;
    }
    let mut instant = instant;
    for _ in 0..PASSES {
        let minute = clock.local_minute(instant);
        let remainder = (minute - first).rem_euclid(grid);
        let seconds = instant.rem_euclid(60);
        if remainder == 0 && seconds == 0 {
            return instant;
        }
        let step = grid - remainder;
        let mut next = instant.saturating_sub(seconds).saturating_add(step.saturating_mul(60));
        if minute.saturating_add(step) >= END_OF_DAY {
            // The day has no further line: the grid restarts at the next local midnight (unless
            // a fall-back hour repeats wall times, and so a line, before it).
            next = next.min(clock.boundary_at(clock.local_epoch_day(instant).saturating_add(1), 0));
        }
        // Wall minutes advance one per real minute only until the next transition.
        if let Some(transition) = clock.next_transition_after(instant)
            && transition < next
        {
            next = transition;
        }
        instant = next;
    }
    instant
}
