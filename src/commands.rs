//! The `opening-hours:*` console commands, with the PHP twin's names, arguments, options and
//! output lines.

use laravel::console::{Console, command};
use laravel::time::Timestamp;
use laravel::time::civil;
use laravel::time::tz::TimeZone;

use crate::config::OpeningHoursConfig;
use crate::error::OpeningHoursError;
use crate::helper::api;
use crate::jobs::MaterializeIntervalsJob;
use crate::models::Calendar;
use crate::owner::{OwnerSnapshot, owners};
use crate::support::time;
use crate::values::LocalDate;

/// The largest `--*-after-days` the prune command takes.
const MAX_DAYS: i64 = 36_500;

/// Calendars per batch of the materialize command.
const BATCH: u64 = 200;

/// Shows the opening hours and current status of an owner.
#[command("opening-hours:show")]
pub async fn show(
    /// The owner's morph name.
    owner: String,
    /// The owner's key.
    id: String,
    /// Calendar key (default: the configured default calendar).
    #[arg(long)]
    calendar: Option<String>,
    /// First date, Y-m-d (default: today).
    #[arg(long)]
    date: Option<String>,
    /// Number of days.
    #[arg(long, default_value = "7")]
    days: String,
    /// ISO instant to evaluate the status at.
    #[arg(long)]
    at: Option<String>,
    console: &mut Console,
) -> laravel::Result<u8> {
    let owner = match load_owner(&owner, &id).await {
        Ok(owner) => owner,
        Err(error @ (OpeningHoursError::NotAnOwner { .. } | OpeningHoursError::OwnerNotFound { .. })) => {
            console.error(error.to_string());
            return Ok(1);
        }
        Err(error) => return Err(error.into()),
    };
    let calendar = calendar.filter(|calendar| !calendar.is_empty());
    let hours = api().await?.hours(&owner, calendar.as_deref()).await?;
    let at = match at.as_deref() {
        Some(value) => parse_instant(value)?,
        None => time::timestamp(time::now()),
    };
    let zone = crate::support::timezone::name(hours.timezone());
    if hours.is_open_at(at) {
        let until = hours.next_close(Some(at), None).map_or_else(String::new, |close| {
            format!(" until {}", close.strftime("%Y-%m-%d %H:%M"))
        });
        console.info(format!("Open{until} ({zone})"));
    } else {
        let opens = hours.next_open(Some(at), None).map_or_else(String::new, |open| {
            format!(", opens {}", open.strftime("%Y-%m-%d %H:%M"))
        });
        console.warn(format!("Closed{opens} ({zone})"));
    }
    let start = match date.as_deref() {
        Some(value) => LocalDate::parse(value)?,
        None => hours.local_date(at),
    };
    let max = hours.settings().max_query_days;
    let days = days.trim().parse::<i64>().unwrap_or(0).clamp(1, max.max(1));
    let rows: Vec<[String; 5]> = hours
        .for_period(start, start.add_days(days - 1))?
        .iter()
        .map(|day| {
            [
                day.date.map_or_else(String::new, LocalDate::to_date_string),
                day.weekday.translated(None, false),
                day.source.as_str().to_owned(),
                day.label.clone().unwrap_or_default(),
                day.to_text(),
            ]
        })
        .collect();
    console.table(["Date", "Weekday", "Source", "Label", "Hours"], rows);
    Ok(0)
}

async fn load_owner(owner: &str, id: &str) -> Result<OwnerSnapshot, OpeningHoursError> {
    let registry = owners().await;
    if !registry.knows(owner) {
        return Err(OpeningHoursError::NotAnOwner {
            owner: owner.to_owned(),
        });
    }
    let not_found = || OpeningHoursError::OwnerNotFound {
        owner: owner.to_owned(),
        id: id.to_owned(),
    };
    let key = crate::keys::parse(&package_toolkit_for_rust_laravel::reference::RefKey::String(
        id.to_owned(),
    ))
    .ok_or_else(not_found)?;
    registry.load(owner, key, false).await?.ok_or_else(not_found)
}

/// An instant with an offset (`2026-09-26T12:00:00+02:00`), else a wall time or date in the app
/// timezone (`APP_TIMEZONE`, else UTC), as PHP's `CarbonImmutable::parse` reads it.
fn parse_instant(value: &str) -> Result<Timestamp, OpeningHoursError> {
    if let Ok(instant) = value.parse::<Timestamp>() {
        return Ok(instant);
    }
    let zone = crate::config::OpeningHoursConfig::current()
        .app_timezone
        .get()
        .and_then(|name| crate::support::timezone::get(name).ok())
        .unwrap_or(TimeZone::UTC);
    let wall = value
        .parse::<civil::DateTime>()
        .or_else(|_| value.parse::<civil::Date>().map(|date| date.at(0, 0, 0, 0)));
    wall.ok()
        .and_then(|wall| wall.to_zoned_datetime(zone).ok())
        .map(|zoned| zoned.timestamp())
        .ok_or_else(|| OpeningHoursError::InvalidDate {
            value: value.to_owned(),
        })
}

/// A `--*-after-days` value: absent falls back to config; anything but 0–36500 is refused.
fn days(option: &str, value: Option<&str>) -> Result<Option<i64>, String> {
    let Some(value) = value.filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    let days = if value.bytes().all(|byte| byte.is_ascii_digit()) {
        value.parse::<i64>().unwrap_or(-1)
    } else {
        -1
    };
    if !(0..=MAX_DAYS).contains(&days) {
        return Err(format!("--{option} must be a whole number of days (0–{MAX_DAYS})."));
    }
    Ok(Some(days))
}

/// Prunes past exceptions and purges old soft-deleted opening-hours rows.
#[command("opening-hours:prune")]
pub async fn prune(
    /// Soft-delete one-off exceptions that ended more than N days ago.
    #[arg(long)]
    exceptions_after_days: Option<String>,
    /// Permanently remove rows soft-deleted more than N days ago.
    #[arg(long)]
    trashed_after_days: Option<String>,
    /// Only report what would be pruned.
    #[arg(long)]
    dry_run: bool,
    console: &mut Console,
) -> laravel::Result<u8> {
    let config = OpeningHoursConfig::current();
    let parsed = days("exceptions-after-days", exceptions_after_days.as_deref())
        .and_then(|exceptions| Ok((exceptions, days("trashed-after-days", trashed_after_days.as_deref())?)));
    let (exceptions, trashed) = match parsed {
        Ok((exceptions, trashed)) => (
            exceptions.or(config.prune_exceptions_after_days.0),
            trashed.or(config.prune_trashed_after_days.0),
        ),
        Err(message) => {
            console.error(message);
            return Ok(1);
        }
    };
    if exceptions.is_none() && trashed.is_none() {
        console.info(
            "Nothing to prune: set OPENING_HOURS_PRUNE_EXCEPTIONS_AFTER_DAYS / OPENING_HOURS_PRUNE_TRASHED_AFTER_DAYS or pass --exceptions-after-days / --trashed-after-days.",
        );
        return Ok(0);
    }
    let result = api().await?.prune(exceptions, trashed, dry_run).await?;
    let verb = if dry_run { "Would prune" } else { "Pruned" };
    console.info(format!(
        "{verb} {} past exception(s) and {} soft-deleted row(s).",
        result.exceptions_pruned, result.rows_purged
    ));
    Ok(0)
}

/// Materializes opening-hours intervals for the SQL "open at" conditions.
#[command("opening-hours:materialize")]
pub async fn materialize(
    /// Calendar ids (default: every live calendar).
    #[arg(long)]
    calendar: Vec<i64>,
    /// Run inline instead of queueing a job per calendar.
    #[arg(long)]
    sync: bool,
    console: &mut Console,
) -> laravel::Result<u8> {
    if !OpeningHoursConfig::current().materialize.0 {
        console.warn("Materialization is disabled; set OPENING_HOURS_MATERIALIZE=true.");
        return Ok(0);
    }
    let api = api().await?;
    let mut count = 0_u64;
    let mut after = 0_i64;
    loop {
        let filter = if calendar.is_empty() {
            Calendar::kept() & Calendar::id.gt(after)
        } else {
            Calendar::id.is_in(calendar.clone()) & Calendar::id.gt(after)
        };
        let batch = Calendar::query()
            .filter(filter)
            .order_by(Calendar::id)
            .limit(BATCH)
            .get()
            .await?;
        if batch.is_empty() {
            break;
        }
        for header in batch {
            after = header.id;
            if sync {
                api.materialize(header.id).await?;
            } else {
                MaterializeIntervalsJob::dispatch_for(header.id).await?;
            }
            count += 1;
        }
    }
    console.info(format!(
        "{} {count} calendar(s).",
        if sync { "Materialized" } else { "Queued" }
    ));
    Ok(0)
}
