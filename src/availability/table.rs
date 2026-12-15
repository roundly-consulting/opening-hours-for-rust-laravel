//! Busy periods read from a database table.

use std::sync::LazyLock;

use laravel::db::sqlx::AssertSqlSafe;
use laravel::db::{AnyRow, Builder, Decode, Driver, Expr, FromRow, Value, any, col};
use laravel::time::Timestamp;
use laravel::time::civil::DateTime;
use laravel::time::tz::TimeZone;
use laravel_database::db::BuilderInternals;
use package_toolkit_for_rust_laravel::async_trait;
use regex::Regex;

use crate::availability::{BusyPeriod, BusyPeriodProvider};
use crate::engine::WallClock;
use crate::error::OpeningHoursError;
use crate::support::{php, time, timezone};
use crate::values::LocalDate;

const SLACK_HOURS: i64 = 3;

static IDENTIFIER: LazyLock<Regex> =
    LazyLock::new(|| php::regex(r"^[A-Za-z_][A-Za-z0-9_]*(\.[A-Za-z_][A-Za-z0-9_]*)?$"));
static OFFSET_SUFFIX: LazyLock<Regex> = LazyLock::new(|| php::regex(r"(Z|[+-][0-9]{2}(:?[0-9]{2})?)$"));
static TIME_THEN_OFFSET: LazyLock<Regex> =
    LazyLock::new(|| php::regex(r"[0-9]{2}:[0-9]{2}(:[0-9]{2}(\.[0-9]+)?)?(Z|[+-])"));
static WALL: LazyLock<Regex> =
    LazyLock::new(|| php::regex(r"^([0-9]{4}-[0-9]{2}-[0-9]{2})[ T]([0-9]{2}):([0-9]{2})(?::([0-9]{2}))?"));

/// Reads bookings from a table query (the PHP twin's Eloquent provider): a start column, an end
/// column (or a duration in minutes for rows without an end) and an optional weight column.
/// Wall-clock columns are read in `stored_in` (UTC by default); columns that carry an offset
/// are instants.
#[derive(Debug, Clone)]
pub struct TableBusyPeriodProvider {
    query: Builder,
    start_column: String,
    end_column: String,
    duration_column: Option<String>,
    weight_column: Option<String>,
    default_duration: i64,
    max_null_end_minutes: Option<i64>,
    stored_in: TimeZone,
}

fn identifier(column: &str) -> Result<String, OpeningHoursError> {
    if !IDENTIFIER.is_match(column) {
        return Err(OpeningHoursError::InvalidIdentifier {
            identifier: column.to_owned(),
        });
    }
    Ok(column.to_owned())
}

impl TableBusyPeriodProvider {
    /// Bookings from `query` (`db::table("bookings").filter(…)`), with `starts_at`/`ends_at`.
    #[must_use]
    pub fn new(query: Builder) -> Self {
        Self {
            query,
            start_column: "starts_at".to_owned(),
            end_column: "ends_at".to_owned(),
            duration_column: None,
            weight_column: None,
            default_duration: 0,
            max_null_end_minutes: None,
            stored_in: TimeZone::UTC,
        }
    }

    /// The start and end columns.
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::InvalidIdentifier`] for a name that isn't `[table.]column`.
    pub fn columns(mut self, start: &str, end: &str) -> Result<Self, OpeningHoursError> {
        self.start_column = identifier(start)?;
        self.end_column = identifier(end)?;
        Ok(self)
    }

    /// The minutes column used for rows without an end.
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::InvalidIdentifier`] for a name that isn't `[table.]column`.
    pub fn duration_column(mut self, column: Option<&str>) -> Result<Self, OpeningHoursError> {
        self.duration_column = column.map(identifier).transpose()?;
        Ok(self)
    }

    /// The weight column (weight 1 without one).
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::InvalidIdentifier`] for a name that isn't `[table.]column`.
    pub fn weight_column(mut self, column: Option<&str>) -> Result<Self, OpeningHoursError> {
        self.weight_column = column.map(identifier).transpose()?;
        Ok(self)
    }

    /// Minutes a row without an end (and without a duration) lasts.
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::InvalidBusyDuration`] below 1.
    pub fn default_duration(mut self, minutes: i64) -> Result<Self, OpeningHoursError> {
        if minutes < 1 {
            return Err(OpeningHoursError::InvalidBusyDuration { minutes });
        }
        self.default_duration = minutes;
        Ok(self)
    }

    /// The longest a row without an end may last (spares the `MAX(duration)` lookup).
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::InvalidBusyDuration`] below 1.
    pub fn max_null_end_minutes(mut self, minutes: i64) -> Result<Self, OpeningHoursError> {
        if minutes < 1 {
            return Err(OpeningHoursError::InvalidBusyDuration { minutes });
        }
        self.max_null_end_minutes = Some(minutes);
        Ok(self)
    }

    /// The timezone wall-clock columns are stored in.
    ///
    /// # Errors
    ///
    /// [`OpeningHoursError::InvalidTimezone`] for a name that isn't an IANA identifier.
    pub fn stored_in(mut self, zone: &str) -> Result<Self, OpeningHoursError> {
        self.stored_in = timezone::get(zone)?;
        Ok(self)
    }

    /// The wall clock of `instant` in the storage zone, bound as a date-time.
    fn binding(&self, instant: i64) -> DateTime {
        time::zoned(instant, &self.stored_in).datetime()
    }

    /// `column` as the window compares it. SQLite compares the stored text, and a civil
    /// date-time (`YYYY-MM-DD HH:MM:SS`) and a `Timestamp` (`YYYY-MM-DDTHH:MM:SS+00:00`) don't sort
    /// against each other within one date: `datetime()` reads both as `YYYY-MM-DD HH:MM:SS`.
    fn compared(column: &str, sqlite: bool) -> Expr {
        if !sqlite {
            return col(column);
        }
        // The column passed the identifier check: quoting each part is safe.
        let quoted = column
            .split('.')
            .map(|part| format!("\"{part}\""))
            .collect::<Vec<_>>()
            .join(".");
        laravel::db::expr(laravel::db::raw!(AssertSqlSafe(format!("datetime({quoted})"))))
    }

    /// The bound for `instant`: its wall clock in the storage zone, on SQLite as
    /// `YYYY-MM-DD HH:MM:SS` text to compare with [`compared`](Self::compared).
    fn bound(&self, instant: i64, sqlite: bool) -> Value<'static> {
        let wall = self.binding(instant);
        if sqlite {
            wall.strftime("%Y-%m-%d %H:%M:%S").to_string().into()
        } else {
            wall.into()
        }
    }

    /// Whether the query runs on SQLite.
    fn on_sqlite(&self) -> bool {
        matches!(self.query.driver(), Ok(Driver::Sqlite))
    }

    async fn null_end_lookback(&self, end: i64) -> Result<i64, OpeningHoursError> {
        if let Some(minutes) = self.max_null_end_minutes {
            return Ok(minutes);
        }
        let Some(duration_column) = &self.duration_column else {
            return Ok(self.default_duration);
        };
        let sqlite = self.on_sqlite();
        let longest: Option<Numeric> = self
            .query
            .clone()
            .filter(col(self.end_column.as_str()).is_null())
            .filter(
                Self::compared(&self.start_column, sqlite)
                    .lt(self.bound(end.saturating_add(SLACK_HOURS * 3600), sqlite)),
            )
            .max::<Numeric>(duration_column.as_str())
            .await?;
        Ok(self
            .default_duration
            .max(longest.and_then(|value| value.0).unwrap_or(0)))
    }
}

#[async_trait]
impl BusyPeriodProvider for TableBusyPeriodProvider {
    async fn busy_periods_between(
        &self,
        start: Timestamp,
        end: Timestamp,
    ) -> Result<Vec<BusyPeriod>, OpeningHoursError> {
        let (start, end) = (start.as_second(), end.as_second());
        let limit = crate::config::OpeningHoursConfig::current().limits().busy_periods;
        // Wall-clock bindings are ambiguous around DST changes; widen the SQL window by a few
        // hours and re-check every row precisely below.
        let lookback = start
            .saturating_sub(self.null_end_lookback(end).await?.saturating_mul(60))
            .saturating_sub(SLACK_HOURS * 3600);
        let sqlite = self.on_sqlite();
        // Aliased, so a row reads the same with or without the optional columns.
        let mut columns = vec![
            col(self.start_column.as_str()).alias(START),
            col(self.end_column.as_str()).alias(END),
        ];
        columns.extend(
            self.duration_column
                .as_deref()
                .map(|column| col(column).alias(DURATION)),
        );
        columns.extend(self.weight_column.as_deref().map(|column| col(column).alias(WEIGHT)));
        let rows: Vec<Row> = self
            .query
            .clone()
            .select(columns)
            .filter(
                Self::compared(&self.start_column, sqlite)
                    .lt(self.bound(end.saturating_add(SLACK_HOURS * 3600), sqlite)),
            )
            .filter(any(vec![
                Self::compared(&self.end_column, sqlite)
                    .gt(self.bound(start.saturating_sub(SLACK_HOURS * 3600), sqlite)),
                col(self.end_column.as_str()).is_null()
                    & Self::compared(&self.start_column, sqlite).gt(self.bound(lookback, sqlite)),
            ]))
            .limit(u64::try_from(limit.saturating_add(1)).unwrap_or(u64::MAX))
            .get()
            .await?;
        if i64::try_from(rows.len()).unwrap_or(i64::MAX) > limit {
            return Err(OpeningHoursError::TooManyBusyPeriods { limit });
        }
        let clock = WallClock::of(&self.stored_in);
        let mut periods = Vec::new();
        for row in rows {
            let Some(from) = row.start.as_ref().and_then(|moment| moment.instant(&clock)) else {
                continue;
            };
            let until = row
                .end
                .as_ref()
                .and_then(|moment| moment.instant(&clock))
                .unwrap_or_else(|| {
                    let minutes = row.duration.and_then(|value| value.0).unwrap_or(self.default_duration);
                    from.saturating_add(minutes.saturating_mul(60))
                });
            if until <= from || from >= end || until <= start {
                continue;
            }
            let weight = row.weight.and_then(|value| value.0).unwrap_or(1).max(1);
            periods.push(BusyPeriod::make(
                time::timestamp(from),
                time::timestamp(until),
                weight,
                None,
            )?);
        }
        Ok(periods)
    }
}

struct Row {
    start: Option<Moment>,
    end: Option<Moment>,
    duration: Option<Numeric>,
    weight: Option<Numeric>,
}

const START: &str = "oh_busy_start";
const END: &str = "oh_busy_end";
const DURATION: &str = "oh_busy_duration";
const WEIGHT: &str = "oh_busy_weight";

impl FromRow for Row {
    fn from_row(row: &AnyRow) -> laravel::Result<Self> {
        let names = row.column_names();
        let has = |name: &str| names.contains(&name);
        Ok(Self {
            start: row.try_get(START)?,
            end: row.try_get(END)?,
            duration: if has(DURATION) { row.try_get(DURATION)? } else { None },
            weight: if has(WEIGHT) { row.try_get(WEIGHT)? } else { None },
        })
    }
}

/// A date-time column as the driver returns it.
enum Moment {
    None,
    Instant(i64),
    Wall(String),
}

impl Moment {
    fn instant(&self, clock: &WallClock) -> Option<i64> {
        match self {
            Self::None => None,
            Self::Instant(instant) => Some(*instant),
            Self::Wall(value) => wall_instant(value, clock),
        }
    }
}

/// A stored value: one that carries its own offset (timestamptz text) is an instant, a wall
/// time is read on the storage zone's clock.
fn wall_instant(value: &str, clock: &WallClock) -> Option<i64> {
    if value.is_empty() {
        return None;
    }
    if OFFSET_SUFFIX.is_match(value) && TIME_THEN_OFFSET.is_match(value) {
        return parse_offset_instant(value);
    }
    let captures = WALL.captures(value)?;
    // A stored value: any real date (PHP's `checkdate`), not the 1900–2200 window input dates
    // are held to, so an open-ended booking (`9999-12-31`) still counts.
    let mut parts = captures.get(1)?.as_str().split('-').map(str::parse::<i64>);
    let (year, month, day) = (parts.next()?.ok()?, parts.next()?.ok()?, parts.next()?.ok()?);
    let date = LocalDate::new(year, month, day).ok()?;
    let hours: i64 = captures.get(2)?.as_str().parse().ok()?;
    let minutes: i64 = captures.get(3)?.as_str().parse().ok()?;
    let seconds: i64 = captures.get(4).map_or(Some(0), |m| m.as_str().parse().ok())?;
    Some(clock.boundary(date, hours * 60 + minutes).saturating_add(seconds))
}

fn parse_offset_instant(value: &str) -> Option<i64> {
    let normalised = value.replacen(' ', "T", 1);
    let normalised = if normalised.ends_with('Z') {
        normalised
    } else {
        // `+02` → `+02:00`, `+0200` → `+02:00`.
        let split = normalised.rfind(['+', '-'])?;
        let (body, offset) = normalised.split_at(split);
        let digits: String = offset[1..].chars().filter(char::is_ascii_digit).collect();
        let offset = match digits.len() {
            2 => format!("{}{digits}:00", &offset[..1]),
            4 => format!("{}{}:{}", &offset[..1], &digits[..2], &digits[2..]),
            _ => return None,
        };
        format!("{body}{offset}")
    };
    normalised.parse::<Timestamp>().ok().map(Timestamp::as_second)
}

impl Decode for Moment {
    fn decode(row: &AnyRow, index: usize) -> laravel::Result<Self> {
        if let Ok(text) = String::decode(row, index) {
            return Ok(Self::Wall(text));
        }
        // A native date-time column reads as the wall time PHP's driver returns as text. The
        // framework decodes a PostgreSQL `timestamptz` the same way (as its UTC wall time), so
        // such a column is exact only with `stored_in("UTC")`, the default.
        if let Ok(wall) = DateTime::decode(row, index) {
            return Ok(Self::Wall(wall.strftime("%Y-%m-%d %H:%M:%S").to_string()));
        }
        if let Ok(instant) = Timestamp::decode(row, index) {
            return Ok(Self::Instant(instant.as_second()));
        }
        Ok(Self::None)
    }
}

/// A numeric column (PHP's `is_numeric` then `(int)`).
struct Numeric(Option<i64>);

impl Decode for Numeric {
    fn decode(row: &AnyRow, index: usize) -> laravel::Result<Self> {
        if let Ok(int) = i64::decode(row, index) {
            return Ok(Self(Some(int)));
        }
        if let Ok(float) = f64::decode(row, index) {
            #[allow(clippy::cast_possible_truncation)] // PHP's (int) cast truncates too.
            return Ok(Self(float.is_finite().then(|| float.trunc() as i64)));
        }
        if let Ok(text) = String::decode(row, index) {
            let text = text.trim();
            if let Ok(int) = text.parse::<i64>() {
                return Ok(Self(Some(int)));
            }
            #[allow(clippy::cast_possible_truncation)] // PHP's (int) cast truncates too.
            return Ok(Self(
                text.parse::<f64>()
                    .ok()
                    .filter(|f| f.is_finite())
                    .map(|f| f.trunc() as i64),
            ));
        }
        Ok(Self(None))
    }
}
