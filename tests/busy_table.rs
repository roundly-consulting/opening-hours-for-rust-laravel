//! Bookings read from a host table (the PHP `EloquentBusyPeriodProviderTest`).

// Integer owner keys; `tests/string_keys.rs` covers the `uuid-keys` / `ulid-keys` builds.
#![cfg(not(any(feature = "uuid-keys", feature = "ulid-keys")))]

mod common;

use common::{at, create, create_with, data};
use laravel::db::{self, Values, col};
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use laravel::time::civil::DateTime;
use opening_hours_for_rust_laravel::OpeningHours;
use opening_hours_for_rust_laravel::availability::{BusyPeriodProvider, TableBusyPeriodProvider};
use opening_hours_for_rust_laravel::{OpeningHoursError, iso};
use serde_json::json;

fn wall(value: &str) -> DateTime {
    value.parse().unwrap_or_else(|error| panic!("{value}: {error}"))
}

async fn book(
    starts: &str,
    ends: Option<&str>,
    minutes: Option<i64>,
    seats: Option<i64>,
    status: &str,
) -> laravel::Result<()> {
    let values = Values::new()
        .set("starts_at", wall(starts))
        .set("ends_at", ends.map(wall))
        .set("duration_minutes", minutes)
        .set("seats", seats)
        .set("status", status);
    db::table("test_bookings").insert(values).await?;
    Ok(())
}

fn bookings() -> TableBusyPeriodProvider {
    TableBusyPeriodProvider::new(db::table("test_bookings").filter(col("status").ne("cancelled")))
}

fn instant(value: &str) -> Timestamp {
    value.parse().unwrap_or_else(|error| panic!("{value}: {error}"))
}

async fn busy(provider: &TableBusyPeriodProvider, from: &str, to: &str) -> laravel::Result<Vec<(String, String, i64)>> {
    let hours = OpeningHours::make(data(&json!({})), Some("UTC"))?;
    let hm = |stamp: Timestamp| iso(&hours.instant(stamp.as_second()))[11..16].to_owned();
    Ok(provider
        .busy_periods_between(instant(from), instant(to))
        .await?
        .into_iter()
        .map(|period| (hm(period.start), hm(period.end), period.weight))
        .collect())
}

fn row(start: &str, end: &str, weight: i64) -> (String, String, i64) {
    (start.to_owned(), end.to_owned(), weight)
}

#[laravel::test(app = create)]
async fn it_reads_overlapping_rows_applying_durations_to_open_ended_ones(_app: Application) -> laravel::Result<()> {
    book(
        "2026-09-28 08:00:00",
        Some("2026-09-28 09:00:00"),
        None,
        None,
        "confirmed",
    )
    .await?;
    book(
        "2026-09-28 09:30:00",
        Some("2026-09-28 10:30:00"),
        None,
        Some(2),
        "confirmed",
    )
    .await?;
    book("2026-09-28 11:00:00", None, Some(45), None, "confirmed").await?;
    book("2026-09-28 07:40:00", None, None, None, "confirmed").await?;
    book(
        "2026-09-28 09:45:00",
        Some("2026-09-28 10:00:00"),
        None,
        None,
        "cancelled",
    )
    .await?;
    book(
        "2026-09-28 13:00:00",
        Some("2026-09-28 14:00:00"),
        None,
        None,
        "confirmed",
    )
    .await?;
    let provider = bookings()
        .duration_column(Some("duration_minutes"))?
        .default_duration(30)?
        .weight_column(Some("seats"))?
        .max_null_end_minutes(60)?;
    let mut periods = busy(&provider, "2026-09-28T08:00:00Z", "2026-09-28T12:00:00Z").await?;
    periods.sort();
    assert_eq!(
        periods,
        [
            row("07:40", "08:10", 1),
            row("08:00", "09:00", 1),
            row("09:30", "10:30", 2),
            row("11:00", "11:45", 1)
        ]
    );
    Ok(())
}

#[laravel::test(app = create)]
async fn wall_times_read_in_the_stored_zone_first_occurrence_on_fall_back(_app: Application) -> laravel::Result<()> {
    // 02:30 local occurs twice on 2026-10-25 in Bratislava; the first is 00:30 UTC.
    book(
        "2026-10-25 02:30:00",
        Some("2026-10-25 03:30:00"),
        None,
        None,
        "confirmed",
    )
    .await?;
    let provider = TableBusyPeriodProvider::new(db::table("test_bookings"))
        .columns("starts_at", "test_bookings.ends_at")?
        .stored_in("Europe/Bratislava")?;
    assert_eq!(
        busy(&provider, "2026-10-25T00:00:00Z", "2026-10-25T01:00:00Z").await?,
        [row("00:30", "02:30", 1)]
    );
    let late = provider
        .busy_periods_between(at("2026-10-25 04:00"), at("2026-10-25 05:00"))
        .await?;
    assert_eq!(
        late,
        [] as [opening_hours_for_rust_laravel::availability::BusyPeriod; 0]
    );
    Ok(())
}

#[laravel::test(app = create)]
async fn it_feeds_availability_directly(_app: Application) -> laravel::Result<()> {
    book(
        "2026-09-28 08:00:00",
        Some("2026-09-28 09:00:00"),
        None,
        None,
        "confirmed",
    )
    .await?;
    let hours = OpeningHours::make(
        data(&json!({"week": {"monday": ["09:00-17:00"]}})),
        Some("Europe/Bratislava"),
    )?;
    let availability = hours
        .availability()
        .at(at("2026-09-27 12:00"))
        .with_busy_periods(bookings());
    assert!(
        !availability
            .is_available(at("2026-09-28 10:00"), at("2026-09-28 10:30"), 1)
            .await?
    );
    assert!(
        availability
            .is_available(at("2026-09-28 11:00"), at("2026-09-28 11:30"), 1)
            .await?
    );
    Ok(())
}

#[test]
fn it_rejects_unsafe_identifiers_bad_durations_and_bad_timezones() {
    let provider = || TableBusyPeriodProvider::new(db::table("test_bookings"));
    assert!(matches!(
        provider().columns("starts_at; drop table x", "ends_at"),
        Err(OpeningHoursError::InvalidIdentifier { .. })
    ));
    assert!(provider().duration_column(Some("a-b")).is_err());
    assert!(provider().weight_column(Some("1abc")).is_err());
    assert!(provider().default_duration(0).is_err());
    assert!(provider().max_null_end_minutes(0).is_err());
    assert!(matches!(
        provider().stored_in("+02:00"),
        Err(OpeningHoursError::InvalidTimezone { .. })
    ));
}

fn create_with_one_busy_period() -> Application {
    create_with(&[("OPENING_HOURS_LIMIT_BUSY_PERIODS", "1")])
}

#[laravel::test(app = create_with_one_busy_period)]
async fn it_caps_the_number_of_rows_read(_app: Application) -> laravel::Result<()> {
    book(
        "2026-09-28 08:00:00",
        Some("2026-09-28 09:00:00"),
        None,
        None,
        "confirmed",
    )
    .await?;
    book(
        "2026-09-28 09:00:00",
        Some("2026-09-28 10:00:00"),
        None,
        None,
        "confirmed",
    )
    .await?;
    let provider = bookings().weight_column(None)?.duration_column(None)?;
    let result = provider
        .busy_periods_between(instant("2026-09-28T00:00:00Z"), instant("2026-09-29T00:00:00Z"))
        .await;
    assert!(matches!(
        result,
        Err(OpeningHoursError::TooManyBusyPeriods { limit: 1 })
    ));
    Ok(())
}

fn create_in_bratislava() -> Application {
    create_with(&[("OPENING_HOURS_TIMEZONE", "Europe/Bratislava")])
}

#[laravel::test(app = create_in_bratislava)]
async fn raw_values_read_in_utc_not_the_calendar_fallback_zone(_app: Application) -> laravel::Result<()> {
    book(
        "2026-09-28 08:00:00",
        Some("2026-09-28 09:00:00"),
        None,
        None,
        "confirmed",
    )
    .await?;
    let provider = TableBusyPeriodProvider::new(db::table("test_bookings"));
    assert_eq!(
        busy(&provider, "2026-09-28T00:00:00Z", "2026-09-29T00:00:00Z").await?,
        [row("08:00", "09:00", 1)]
    );
    Ok(())
}

#[laravel::test(app = create)]
async fn null_end_rows_longer_than_the_default_are_found(_app: Application) -> laravel::Result<()> {
    // An 8-hour open-ended rental started 6 hours before the queried window.
    book("2026-09-30 06:00:00", None, Some(480), None, "confirmed").await?;
    book("2026-09-29 20:00:00", None, Some(60), None, "confirmed").await?;
    let provider = bookings()
        .duration_column(Some("duration_minutes"))?
        .default_duration(30)?;
    assert_eq!(
        busy(&provider, "2026-09-30T12:00:00Z", "2026-09-30T12:30:00Z").await?,
        [row("06:00", "14:00", 1)]
    );
    assert_eq!(
        busy(
            &provider.clone().max_null_end_minutes(480)?,
            "2026-09-30T12:00:00Z",
            "2026-09-30T12:30:00Z"
        )
        .await?,
        [row("06:00", "14:00", 1)]
    );
    assert_eq!(
        busy(
            &provider.max_null_end_minutes(60)?,
            "2026-09-30T12:00:00Z",
            "2026-09-30T12:30:00Z"
        )
        .await?,
        [] as [(std::string::String, std::string::String, i64); 0]
    );
    Ok(())
}

#[laravel::test(app = create)]
async fn the_lookback_follows_the_default_duration_without_a_duration_column(_app: Application) -> laravel::Result<()> {
    book("2026-09-30 10:00:00", None, Some(480), None, "confirmed").await?;
    let provider = bookings().default_duration(300)?;
    assert_eq!(
        busy(&provider, "2026-09-30T14:00:00Z", "2026-09-30T14:30:00Z").await?,
        [row("10:00", "15:00", 1)]
    );
    Ok(())
}

/// Rows written as `Timestamp`s (`YYYY-MM-DDTHH:MM:SS+00:00` on SQLite) and as civil date-times
/// (`YYYY-MM-DD HH:MM:SS`) are both read, also on the bound's own UTC date: a booked slot is
/// never reported free.
#[laravel::test(app = create)]
async fn rows_stored_as_timestamps_or_date_times_are_both_read(_app: Application) -> laravel::Result<()> {
    db::table("appointments")
        .insert(
            Values::new()
                .set("starts_at", instant("2026-10-12T10:00:00Z"))
                .set("ends_at", instant("2026-10-12T10:30:00Z")),
        )
        .await?;
    db::table("appointments")
        .insert(
            Values::new()
                .set("starts_at", wall("2026-10-12 11:00:00"))
                .set("ends_at", wall("2026-10-12 11:30:00")),
        )
        .await?;
    let provider = TableBusyPeriodProvider::new(db::table("appointments")).max_null_end_minutes(60)?;
    assert_eq!(
        busy(&provider, "2026-10-12T10:00:00Z", "2026-10-12T10:30:00Z").await?,
        [row("10:00", "10:30", 1)]
    );
    assert_eq!(
        busy(&provider, "2026-10-12T11:00:00Z", "2026-10-12T11:30:00Z").await?,
        [row("11:00", "11:30", 1)]
    );
    let open = TableBusyPeriodProvider::new(db::table("appointments")).default_duration(30)?;
    db::table("appointments")
        .insert(Values::new().set("starts_at", instant("2026-10-12T15:00:00Z")))
        .await?;
    assert_eq!(
        busy(&open, "2026-10-12T15:00:00Z", "2026-10-12T15:10:00Z").await?,
        [row("15:00", "15:30", 1)]
    );
    Ok(())
}
