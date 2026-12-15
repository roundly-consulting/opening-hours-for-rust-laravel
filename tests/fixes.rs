//! Regressions from the wave-5a bug hunt, each failing on the code before its fix.

// Integer owner keys; `tests/string_keys.rs` covers the `uuid-keys` / `ulid-keys` builds.
#![cfg(not(any(feature = "uuid-keys", feature = "ulid-keys")))]

mod common;

use std::sync::{Arc, Mutex};
use std::time::Instant;

use common::{Clinic, clinic, create, data};
use laravel::cache;
use laravel::db::{self, Values, col};
use laravel::model::update;
use laravel::testing::prelude::*;
use laravel::time::civil::DateTime;
use laravel::time::tz::{Offset, TimeZone};
use laravel::time::{SignedDuration, Timestamp};
use opening_hours_for_rust_laravel::availability::{BusyPeriod, SlotCollection, TableBusyPeriodProvider};
use opening_hours_for_rust_laravel::builders::CalendarBuilder;
use opening_hours_for_rust_laravel::engine::{Definition, WallClock};
use opening_hours_for_rust_laravel::models::{Calendar, ExceptionRange, ExceptionRule, Schedule, ScheduleRange};
use opening_hours_for_rust_laravel::resources::OpeningStatusResource;
use opening_hours_for_rust_laravel::values::{AbsoluteWindow, DateWindow, LocalDate, MonthDay, Time, YearlyWindow};
use opening_hours_for_rust_laravel::{
    HasOpeningHours, OpeningHours, Recurrence, Settings, Weekday, iso, opening_hours, timezone,
};
use serde_json::{Value, json};

fn instant(value: &str) -> Timestamp {
    value.parse().unwrap_or_else(|error| panic!("{value}: {error}"))
}

// ─────────────────────────── A9: fixed-offset zones ───────────────────────────

#[test]
fn a_fixed_offset_zone_gets_its_own_clock() {
    let plus_two = TimeZone::fixed(Offset::constant(2));
    let fixed = WallClock::of(&plus_two);
    let utc = WallClock::of(&TimeZone::UTC);
    assert!(!Arc::ptr_eq(&fixed, &utc));
    assert_eq!(fixed.offset_at(0), 7200);
    assert_eq!(utc.offset_at(0), 0);
    assert_eq!(WallClock::of(&TimeZone::UTC).offset_at(0), 0);

    let hours = OpeningHours::from_definition(
        Arc::new(Definition::compile(data(&json!({"week": {"monday": ["09:00-10:00"]}})))),
        plus_two.clone(),
        Vec::new(),
        Settings::default(),
    );
    // Monday 2026-09-28 09:30 at +02:00 is 07:30 UTC.
    assert!(hours.is_open_at(instant("2026-09-28T07:30:00Z")));
    assert!(!hours.is_open_at(instant("2026-09-28T09:30:00Z")));
    assert_eq!(timezone::name(&plus_two), "+02:00");
    let status = OpeningStatusResource::new(&hours)
        .at(Some(instant("2026-09-28T07:30:00Z")))
        .to_json()
        .unwrap();
    assert_eq!(status["timezone"], "+02:00");
}

// ─────────────────────────── A10: search window ───────────────────────────

#[test]
fn a_huge_search_window_is_capped() {
    let empty = OpeningHours::empty(Some("UTC")).unwrap();
    let started = Instant::now();
    let epoch = Some(Timestamp::UNIX_EPOCH);
    assert!(empty.next_open(epoch, Some(i64::MAX)).is_none());
    assert!(empty.next_close(epoch, Some(i64::MAX)).is_none());
    assert!(empty.previous_open(epoch, Some(i64::MAX)).is_none());
    assert!(empty.previous_close(epoch, Some(i64::MAX)).is_none());
    assert!(empty.next_period(epoch, Some(1_000_000_000)).is_none());
    assert!(started.elapsed().as_secs() < 30, "took {:?}", started.elapsed());

    // Past the cap is out of reach, as past a configured window.
    let far = OpeningHours::make(
        data(&json!({"exceptions": [{"date": "2040-01-01", "ranges": ["09:00-17:00"]}]})),
        Some("UTC"),
    )
    .unwrap();
    assert!(
        far.next_open(Some(instant("2026-01-01T00:00:00Z")), Some(i64::MAX))
            .is_none()
    );
    let next = far
        .next_open(Some(instant("2036-01-01T00:00:00Z")), Some(i64::MAX))
        .unwrap();
    assert_eq!(&iso(&next)[..16], "2040-01-01T09:00");
}

// ─────────────────────────── A32: add_open_time ───────────────────────────

#[test]
fn the_most_negative_duration_returns_the_start() {
    let hours = OpeningHours::make(data(&json!({"week": {"monday": ["09:00-17:00"]}})), Some("UTC")).unwrap();
    let from = instant("2026-09-28T10:00:00Z");
    let result = hours.add_open_time(from, SignedDuration::MIN).unwrap();
    assert_eq!(result.timestamp(), from);
}

// ─────────────────────────── A11: busy table range ───────────────────────────

async fn book(starts: &str, ends: &str) -> laravel::Result<()> {
    let wall = |value: &str| -> DateTime { value.parse().unwrap_or_else(|error| panic!("{value}: {error}")) };
    let values = Values::new()
        .set("starts_at", wall(starts))
        .set("ends_at", Some(wall(ends)))
        .set("duration_minutes", None::<i64>)
        .set("seats", None::<i64>)
        .set("status", "confirmed");
    db::table("test_bookings").insert(values).await?;
    Ok(())
}

#[laravel::test(app = create)]
async fn a_booking_stored_outside_the_input_range_stays_busy(_app: Application) -> laravel::Result<()> {
    book("2026-01-01 00:00:00", "9999-12-31 23:59:59").await?;
    book("1000-01-01 00:00:00", "2026-07-01 00:00:00").await?;
    let hours = OpeningHours::make(
        data(&json!({"week": {
            "monday": ["00:00-24:00"], "tuesday": ["00:00-24:00"], "wednesday": ["00:00-24:00"],
            "thursday": ["00:00-24:00"], "friday": ["00:00-24:00"], "saturday": ["00:00-24:00"],
            "sunday": ["00:00-24:00"]
        }})),
        Some("UTC"),
    )?;
    let availability = hours
        .availability()
        .at(instant("2026-05-01T12:00:00Z"))
        .with_busy_periods(TableBusyPeriodProvider::new(
            db::table("test_bookings").filter(col("status").ne("cancelled")),
        ));
    assert!(
        !availability
            .is_available(instant("2026-06-01T10:00:00Z"), instant("2026-06-01T11:00:00Z"), 1)
            .await?
    );
    assert!(
        !availability
            .is_available(instant("2026-08-01T10:00:00Z"), instant("2026-08-01T11:00:00Z"), 1)
            .await?
    );
    Ok(())
}

// ─────────────────────────── B3: one read, few queries ───────────────────────────

#[laravel::test(app = create)]
async fn a_definition_reads_its_ranges_in_few_queries(_app: Application) -> laravel::Result<()> {
    let clinic = clinic().await?;
    clinic
        .set_opening_hours(
            data(&json!({
                "schedules": [
                    {"week": {"monday": ["09:00-12:00", "13:00-17:00"], "tuesday": ["09:00-17:00"]}},
                    {"window": {"from": "2026-07-01", "until": "2026-08-31"}, "priority": 1, "week": {"friday": ["10:00-14:00"]}},
                    {"window": {"from": "12-01", "until": "12-31"}, "priority": 2, "week": {"saturday": ["10:00-12:00"]}}
                ],
                "exceptions": [
                    {"date": "2026-12-24", "ranges": ["09:00-12:00"]},
                    {"date": "2026-12-25"},
                    {"date": "01-01", "ranges": ["10:00-11:00", "12:00-13:00"]}
                ]
            })),
            None,
            None,
        )
        .await?;
    let calendar: Calendar = clinic.opening_hours_calendar(None).await?.expect("a calendar");
    let count = Arc::new(Mutex::new(0_usize));
    let counter = Arc::clone(&count);
    db::listen(move |query| {
        if query.sql.to_ascii_lowercase().starts_with("select") {
            *counter.lock().unwrap() += 1;
        }
    });
    let read = calendar.to_data().await?;
    let queries = *count.lock().unwrap();
    assert_eq!(read.schedules.len(), 3);
    assert_eq!(read.exceptions.len(), 3);
    assert_eq!(read.schedules[0].week.day(Weekday::Monday).len(), 2);
    assert_eq!(read.exceptions[2].ranges.len(), 2);
    assert!(queries <= 4, "{queries} queries");
    Ok(())
}

// ─────────────────────────── B4: a header edit in hand ───────────────────────────

#[laravel::test(app = create)]
async fn a_header_edit_reaches_the_definition_of_the_value_in_hand(_app: Application) -> laravel::Result<()> {
    let clinic: Clinic = clinic().await?;
    clinic
        .set_opening_hours(data(&json!({"week": {"monday": ["09:00-10:00"]}})), None, None)
        .await?;
    let mut calendar: Calendar = clinic.opening_hours_calendar(None).await?.expect("a calendar");
    let api = opening_hours().await?;
    assert_eq!(api.definition_data(&calendar).await?.timezone, None);
    update!(calendar {
        timezone: Some("Europe/Vienna".to_owned())
    })
    .await?;
    // The listener rolled the stored revision; the value in hand still holds the old one.
    assert_eq!(calendar.revision, 1);
    assert_eq!(
        api.definition_data(&calendar).await?.timezone.as_deref(),
        Some("Europe/Vienna")
    );
    assert_eq!(api.definition_data(&calendar).await?.revision, Some(2));
    Ok(())
}

// ─────────────────────────── B5: discarded payloads are logged ───────────────────────────

#[derive(Clone, Default)]
struct Lines(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Lines {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[laravel::test(app = create)]
async fn a_discarded_cached_definition_is_logged(_app: Application) -> laravel::Result<()> {
    let clinic: Clinic = clinic().await?;
    clinic
        .set_opening_hours(data(&json!({"week": {"monday": ["09:00-10:00"]}})), None, None)
        .await?;
    let calendar: Calendar = clinic.opening_hours_calendar(None).await?.expect("a calendar");
    let key = format!("opening-hours:{}:{}:v1", calendar.id, calendar.revision);
    cache::put(&key, &json!("garbage"), laravel::time::ToSpan::hours(1)).await?;
    opening_hours().await?.flush_memo().await;

    let lines = Lines::default();
    let writer = lines.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(move || writer.clone())
        .with_ansi(false)
        .with_max_level(tracing::Level::DEBUG)
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);
    clinic.opening_hours(None).await?;
    let text = String::from_utf8_lossy(&lines.0.lock().unwrap()).into_owned();
    assert!(text.contains("discarded an unreadable cached definition"), "{text}");
    assert!(text.contains(&key), "{text}");
    let healed: Option<Value> = cache::get(&key).await?;
    assert!(healed.is_some_and(|payload| payload.is_object()));
    Ok(())
}

// ─────────────────────────── PHP features the port lacked ───────────────────────────

#[laravel::test(app = create)]
async fn the_factories_have_the_php_states(_app: Application) -> laravel::Result<()> {
    let owner: Clinic = clinic().await?;
    let calendar = Calendar::factory()
        .for_owner(&owner)
        .timezone(Some("Europe/Bratislava"))
        .key("delivery")
        .create()
        .await?;
    assert_eq!((calendar.owner_type.as_str(), calendar.owner_id), ("clinic", owner.id));
    assert_eq!(calendar.timezone.as_deref(), Some("Europe/Bratislava"));
    assert_eq!(calendar.key, "delivery");

    let summer = DateWindow::Yearly(YearlyWindow::new(MonthDay::new(7, 1)?, MonthDay::new(2, 29)?));
    let seasonal = Schedule::factory().seasonal(summer, 5).create().await?;
    assert_eq!(seasonal.recurrence, Recurrence::Yearly);
    assert_eq!(seasonal.priority, 5);
    assert_eq!(seasonal.window()?, Some(summer));
    assert_eq!(
        seasonal.effective_until.map(|date| date.to_string()).as_deref(),
        Some("2000-02-29")
    );
    let absolute = DateWindow::Absolute(AbsoluteWindow::new(Some(LocalDate::new(2026, 7, 1)?), None)?);
    let dated = Schedule::factory().seasonal(absolute, 1).create().await?;
    assert_eq!(dated.window()?, Some(absolute));
    let base = Schedule::factory().seasonal(absolute, 3).base().create().await?;
    assert_eq!(base.window()?, None);
    assert_eq!(base.priority, 3);

    let range = ScheduleRange::factory()
        .on(Weekday::Saturday)
        .between(Time::parse("10:00")?, Time::parse("24:00")?)
        .create()
        .await?;
    assert_eq!((range.weekday, range.start_minute, range.end_minute), (6, 600, 1440));

    let rule = ExceptionRule::factory()
        .on(LocalDate::new(2026, 12, 24)?, Some(LocalDate::new(2026, 12, 26)?))
        .closed()
        .create()
        .await?;
    assert_eq!(
        rule.window()?.bounds(),
        (Some("2026-12-24".to_owned()), Some("2026-12-26".to_owned()))
    );
    let single = ExceptionRule::factory()
        .on(LocalDate::new(2026, 10, 17)?, None)
        .create()
        .await?;
    assert_eq!(
        single.window()?.bounds(),
        (Some("2026-10-17".to_owned()), Some("2026-10-17".to_owned()))
    );
    let yearly = ExceptionRule::factory()
        .yearly(MonthDay::new(12, 24)?, Some(MonthDay::new(12, 26)?))
        .create()
        .await?;
    assert_eq!(yearly.recurrence, Recurrence::Yearly);
    assert_eq!(
        yearly.window()?.bounds(),
        (Some("12-24".to_owned()), Some("12-26".to_owned()))
    );
    let leap = ExceptionRule::factory()
        .yearly(MonthDay::new(2, 29)?, None)
        .create()
        .await?;
    assert_eq!(
        leap.window()?.bounds(),
        (Some("02-29".to_owned()), Some("02-29".to_owned()))
    );

    let short = ExceptionRange::factory()
        .between(Time::parse("08:30")?, Time::parse("09:15")?)
        .create()
        .await?;
    assert_eq!((short.start_minute, short.end_minute), (510, 555));
    Ok(())
}

#[laravel::test(app = create)]
async fn slots_filter_and_group_like_the_php_collection(_app: Application) -> laravel::Result<()> {
    let hours = OpeningHours::make(
        data(&json!({"week": {"monday": ["09:00-11:00"], "tuesday": ["09:00-10:00"]}})),
        Some("Europe/Bratislava"),
    )?;
    let slots = hours
        .availability()
        .at(instant("2026-09-27T00:00:00Z"))
        .with_busy_list(vec![BusyPeriod::new(
            instant("2026-09-28T07:00:00Z"),
            instant("2026-09-28T08:00:00Z"),
        )?])
        .slots(LocalDate::new(2026, 9, 28)?, LocalDate::new(2026, 9, 29)?)
        .duration(60)?
        .include_unavailable(true)
        .get()
        .await?;
    assert_eq!(slots.len(), 3);
    let available = slots.available();
    assert_eq!(available.len(), 2);
    assert!(available.iter().all(|slot| slot.available));
    let grouped = slots.group_by_date();
    assert_eq!(
        grouped.keys().cloned().collect::<Vec<_>>(),
        ["2026-09-28", "2026-09-29"]
    );
    assert_eq!(grouped["2026-09-28"].len(), 2);
    assert_eq!(grouped["2026-09-29"].len(), 1);
    assert!(available.group_by_date()["2026-09-28"][0].available);
    Ok(())
}

#[laravel::test(app = create)]
async fn exceptions_take_meta_like_the_php_twin(_app: Application) -> laravel::Result<()> {
    let clinic: Clinic = clinic().await?;
    clinic
        .set_opening_hours(data(&json!({"week": {"monday": ["09:00-10:00"]}})), None, None)
        .await?;
    let exceptions = opening_hours().await?.exceptions(&clinic, None);
    let notice = json!({"notice": "Back on the 27th"});
    let closed = exceptions
        .closed("2026-12-24", None, Some("Eve"), false, Some(notice.clone()))
        .await?;
    assert_eq!(closed.meta, Some(notice.clone()));
    let open = exceptions
        .open(
            "2026-12-31",
            &["09:00-12:00"],
            None,
            None,
            false,
            Some(json!({"short": true})),
        )
        .await?;
    assert_eq!(open.meta, Some(json!({"short": true})));
    let stored = exceptions.all().await?;
    assert_eq!(stored[0].meta, Some(notice.clone()));

    let built = CalendarBuilder::new()
        .exception("2026-10-17", None, &["10:00-12:00"], None, false, Some(json!({"a": 1})))?
        .closed("2026-12-25", None, None, false, Some(json!({"b": 2})))?
        .closed_yearly("01-01", None, None, Some(json!({"c": 3})))?
        .to_data();
    let metas: Vec<_> = built
        .exceptions
        .iter()
        .map(|exception| exception.meta.clone())
        .collect();
    assert_eq!(
        metas,
        [Some(json!({"a": 1})), Some(json!({"b": 2})), Some(json!({"c": 3}))]
    );
    Ok(())
}

#[laravel::test(app = create)]
async fn a_date_is_read_in_a_zone_like_the_php_twin(app: Application) -> laravel::Result<()> {
    app.travel_to(instant("2026-09-27T23:30:00Z"));
    let bratislava = TimeZone::get("Europe/Bratislava")?;
    assert_eq!(LocalDate::today(&bratislava), LocalDate::new(2026, 9, 28)?);
    assert_eq!(LocalDate::today(&TimeZone::UTC), LocalDate::new(2026, 9, 27)?);
    let new_york = TimeZone::get("America/New_York")?;
    assert_eq!(
        LocalDate::from_timestamp(instant("2026-09-28T02:00:00Z"), &new_york),
        LocalDate::new(2026, 9, 27)?
    );
    // The same day a stored calendar in that zone calls today.
    let clinic: Clinic = clinic().await?;
    clinic
        .set_opening_hours(data(&json!({"timezone": "Europe/Bratislava", "week": {}})), None, None)
        .await?;
    assert_eq!(clinic.opening_hours(None).await?.today(), LocalDate::today(&bratislava));
    Ok(())
}

#[test]
fn a_week_is_keyed_by_weekday_in_week_order() {
    let hours = OpeningHours::make(data(&json!({"week": {"monday": ["09:00-10:00"]}})), Some("UTC")).unwrap();
    let week = hours.for_week(None).starting_on(Weekday::Sunday);
    let keyed = week.keyed();
    assert_eq!(keyed.len(), 7);
    assert_eq!(keyed[0].0, Weekday::Sunday);
    assert_eq!(keyed[1].0, Weekday::Monday);
    assert!(keyed[1].1.is_open());
    assert!(keyed.iter().all(|(weekday, day)| day.weekday == *weekday));
}

// ─────────────────────────── chat review 2026-12-15 ───────────────────────────

/// Meta is an array (PHP's `?array`): anything else is refused before it is saved, since the
/// cached copy, re-read through the parser, could never load.
#[test]
fn meta_that_is_no_array_is_refused() {
    use opening_hours_for_rust_laravel::ViolationCode;
    for meta in [json!("vip"), json!(5), json!(true)] {
        let builder = CalendarBuilder::new().meta(Some(meta.clone()));
        assert!(builder.violations().has(ViolationCode::InvalidStructure), "{meta}");
    }
    assert!(
        CalendarBuilder::new()
            .meta(Some(json!({"a": 1})))
            .violations()
            .is_empty()
    );
    assert!(CalendarBuilder::new().meta(Some(json!([1]))).violations().is_empty());
}

/// An empty or list-shaped meta object reads the same from the rows and from the cache, as PHP
/// reads it (`{}` → `[]`, `{"0": ..}` → a list).
#[laravel::test(app = create)]
async fn meta_reads_the_same_from_rows_and_from_the_cache(_app: Application) -> laravel::Result<()> {
    let clinic: Clinic = clinic().await?;
    clinic
        .set_opening_hours(data(&json!({"week": {"monday": ["09:00-10:00"]}})), None, None)
        .await?;
    let mut calendar: Calendar = clinic.opening_hours_calendar(None).await?.expect("a calendar");
    update!(calendar { meta: Some(json!({})) }).await?;
    let api = opening_hours().await?;
    api.flush_memo().await;
    let rows = api.definition_data(&calendar).await?.meta;
    api.flush_memo().await;
    let cached = api.definition_data(&calendar).await?.meta;
    assert_eq!(rows, cached);
    assert_eq!(rows, Some(json!([])));
    Ok(())
}

/// A direct header edit rolls the stored revision; the resource renders the stored revision and
/// time, so echoing it back to `sync` is not stale.
#[laravel::test(app = create)]
async fn the_stored_resource_renders_the_stored_revision(_app: Application) -> laravel::Result<()> {
    use opening_hours_for_rust_laravel::resources::{CalendarResource, ResourceOptions};
    let clinic: Clinic = clinic().await?;
    clinic
        .set_opening_hours(data(&json!({"week": {"monday": ["09:00-10:00"]}})), None, None)
        .await?;
    let mut calendar: Calendar = clinic.opening_hours_calendar(None).await?.expect("a calendar");
    update!(calendar {
        label: Some("Front desk".to_owned())
    })
    .await?;
    let rendered = CalendarResource::stored(&calendar, &ResourceOptions::default()).await?;
    let stored = Calendar::query().find(calendar.id).await?.expect("the calendar");
    assert_eq!(rendered["revision"], json!(stored.revision));
    assert_eq!(stored.revision, 2);
    Ok(())
}
