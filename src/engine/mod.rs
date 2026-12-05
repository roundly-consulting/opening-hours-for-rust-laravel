//! The engine: compiled definitions, wall-clock conversion and the period timeline.

mod coverage;
mod definition;
pub(crate) mod structured;
mod timeline;
mod wall_clock;

pub use coverage::{WEEK_MINUTES, WeekCoverage};
pub use definition::{DayPlan, DayResolver, Definition};
pub use timeline::{MAX_SCAN_DAYS, MEMO_SIZE, PeriodTimeline, RawPeriod, Run};
pub use wall_clock::WallClock;
