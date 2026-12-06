//! The write actions, revision bumps and the definition cache (the PHP `OtherActionsTest` and
//! `CachingTest`).

// Integer owner keys; `tests/string_keys.rs` covers the `uuid-keys` / `ulid-keys` builds.
#![cfg(not(any(feature = "uuid-keys", feature = "ulid-keys")))]

mod common;

use common::{Clinic, at, clinic, create, create_with, data};
use laravel::cache;
use laravel::db;
use laravel::event;
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use opening_hours_for_rust_laravel::actions::{AddException, BumpRevision, DeleteCalendar, Prune, RemoveException};
use opening_hours_for_rust_laravel::data::ExceptionData;
use opening_hours_for_rust_laravel::events::{OpeningHoursDeleted, OpeningHoursUpdated};
use opening_hours_for_rust_laravel::models::{
    Calendar, ExceptionRange, ExceptionRule, Interval, Schedule, ScheduleRange,
};
use opening_hours_for_rust_laravel::{HasOpeningHours, OpeningHoursError, opening_hours};
use serde_json::{Value, json};

async fn calendar_of(clinic: &Clinic) -> laravel::Result<Calendar> {
    Ok(clinic.opening_hours_calendar(None).await?.expect("a calendar"))
}

async fn clinic_calendar(payload: Value) -> laravel::Result<(Clinic, Calendar)> {
    let clinic = clinic().await?;
    clinic.set_opening_hours(data(&payload), None, None).await?;
    let calendar = calendar_of(&clinic).await?;
    Ok((clinic, calendar))
}

async fn revision(calendar: &Calendar) -> laravel::Result<i64> {
    Ok(Calendar::query().find(calendar.id).await?.map_or(0, |row| row.revision))
}

fn exception(from: &str, ranges: &[&str], label: Option<&str>) -> ExceptionData {
    ExceptionData::make(from, None, ranges, label, false).expect("an exception")
}

#[laravel::test(app = create)]
async fn it_adds_an_exception_validated_against_the_whole_definition(_app: Application) -> laravel::Result<()> {
    let (_, calendar) = clinic_calendar(json!({"exceptions": [{"date": "2026-12-24"}]})).await?;
    let rule = AddException::default()
        .execute(&calendar, exception("2026-12-31", &["09:00-12:00"], Some("NYE")))
        .await?;
    assert_eq!(rule.label.as_deref(), Some("NYE"));
    assert_eq!(rule.position, 1);
    assert_eq!(
        ExceptionRange::query()
            .filter(ExceptionRange::exception_rule_id.eq(rule.id))
            .count()
            .await?,
        1
    );
    assert_eq!(revision(&calendar).await?, 2);
    let error = AddException::default()
        .execute(&calendar, exception("2026-12-24", &[], None))
        .await
        .expect_err("a duplicate");
    assert!(matches!(error, OpeningHoursError::InvalidOpeningHours { .. }));
    Ok(())
}

#[laravel::test(app = create)]
async fn it_removes_only_this_calendars_exceptions(_app: Application) -> laravel::Result<()> {
    let (_, calendar) = clinic_calendar(json!({"exceptions": [{"date": "2026-12-24"}]})).await?;
    let (_, other) = clinic_calendar(json!({"exceptions": [{"date": "2026-12-25"}]})).await?;
    let rule_of = |calendar_id: i64| async move {
        ExceptionRule::query()
            .filter(ExceptionRule::calendar_id.eq(calendar_id))
            .first()
            .await
            .map(|rule| rule.expect("a rule"))
    };
    let foreign = rule_of(other.id).await?;
    let own = rule_of(calendar.id).await?;
    assert!(!RemoveException::default().execute(&calendar, foreign.id).await?);
    assert!(RemoveException::default().execute(&calendar, own.id).await?);
    assert!(!RemoveException::default().execute(&calendar, own.id).await?);
    assert_eq!(ExceptionRule::query().filter(ExceptionRule::kept()).count().await?, 1);
    assert_eq!(revision(&calendar).await?, 2);
    Ok(())
}

#[laravel::test(app = create)]
async fn it_refuses_writes_to_a_calendar_deleted_meanwhile(_app: Application) -> laravel::Result<()> {
    let (_, calendar) = clinic_calendar(json!({"exceptions": [{"date": "2026-12-24"}]})).await?;
    let rule = ExceptionRule::query().first().await?.expect("a rule");
    DeleteCalendar.execute(&calendar, false).await?;
    let added = AddException::default()
        .execute(&calendar, exception("2026-12-31", &[], None))
        .await;
    assert!(matches!(added, Err(OpeningHoursError::CalendarNotFound { .. })));
    let removed = RemoveException::default().execute(&calendar, rule.id).await;
    assert!(matches!(removed, Err(OpeningHoursError::CalendarNotFound { .. })));
    assert_eq!(ExceptionRule::query().filter(ExceptionRule::kept()).count().await?, 1);
    Ok(())
}

#[laravel::test(app = create)]
async fn it_soft_or_force_deletes_a_calendar_and_drops_its_intervals(_app: Application) -> laravel::Result<()> {
    let events = event::fake().only::<OpeningHoursDeleted>();
    let (_, calendar) = clinic_calendar(json!({"week": {"monday": ["09:00-17:00"]}})).await?;
    let wall = laravel::time::civil::date(2026, 9, 28);
    create!(Interval {
        calendar_id: calendar.id,
        owner_type: "clinic",
        owner_id: calendar.owner_id,
        calendar_key: "default",
        opens_at: wall.at(7, 0, 0, 0),
        closes_at: wall.at(15, 0, 0, 0),
    })
    .await?;
    DeleteCalendar.execute(&calendar, false).await?;
    assert_eq!(Calendar::query().filter(Calendar::kept()).count().await?, 0);
    assert_eq!(Calendar::query().count().await?, 1);
    assert_eq!(Interval::query().count().await?, 0);
    DeleteCalendar.execute(&calendar, true).await?;
    assert_eq!(Calendar::query().count().await?, 0);
    assert_eq!(Schedule::query().count().await?, 0);
    assert_eq!(ScheduleRange::query().count().await?, 0);
    events.assert_dispatched_where::<OpeningHoursDeleted>(|event| event.forced);
    events.assert_dispatched_where::<OpeningHoursDeleted>(|event| !event.forced && event.calendar_key == "default");
    Ok(())
}

#[laravel::test(app = create)]
async fn it_bumps_revisions_including_for_direct_row_edits(_app: Application) -> laravel::Result<()> {
    let (_, calendar) = clinic_calendar(json!({"week": {"monday": ["09:00-17:00"]}})).await?;
    let mut schedule = Schedule::query().first().await?.expect("a schedule");
    create!(ScheduleRange {
        schedule_id: schedule.id,
        weekday: 2_i64,
        start_minute: 60_i64,
        end_minute: 120_i64,
    })
    .await?;
    assert_eq!(revision(&calendar).await?, 2);
    update!(schedule {
        label: Some("Edited".to_owned())
    })
    .await?;
    assert_eq!(revision(&calendar).await?, 3);
    let rule = create!(ExceptionRule {
        calendar_id: calendar.id,
        starts_on: laravel::time::civil::date(2026, 1, 1),
        ends_on: laravel::time::civil::date(2026, 1, 1),
    })
    .await?;
    create!(ExceptionRange {
        exception_rule_id: rule.id,
        start_minute: 60_i64,
        end_minute: 90_i64,
    })
    .await?;
    assert_eq!(revision(&calendar).await?, 5);
    rule.delete().await?;
    assert_eq!(revision(&calendar).await?, 6);
    assert_eq!(BumpRevision.execute(calendar.id).await?, 7);
    assert_eq!(BumpRevision.execute(999_999).await?, 0);
    Ok(())
}

#[laravel::test(app = create)]
async fn direct_writes_guard_range_and_window_invariants(_app: Application) -> laravel::Result<()> {
    let (_, calendar) = clinic_calendar(json!({"week": {"monday": ["09:00-17:00"]}})).await?;
    let schedule = Schedule::query().first().await?.expect("a schedule");
    for (weekday, start, end) in [(1_i64, 1440_i64, 60_i64), (1, 60, 0), (1, 60, 60), (8, 60, 120)] {
        let created = create!(ScheduleRange {
            schedule_id: schedule.id,
            weekday: weekday,
            start_minute: start,
            end_minute: end,
        })
        .await;
        let error = created.expect_err("an impossible range");
        assert!(
            matches!(
                OpeningHoursError::lift(error),
                OpeningHoursError::TimeOutOfRange { .. }
                    | OpeningHoursError::EmptyRange { .. }
                    | OpeningHoursError::InvalidWeekday { .. }
            ),
            "{weekday} {start} {end}"
        );
    }
    let mut range = ScheduleRange::query().first().await?.expect("a range");
    let updated = update!(range { end_minute: 2000_i64 }).await;
    assert!(updated.is_err());
    let rule = create!(ExceptionRule {
        calendar_id: calendar.id,
        starts_on: laravel::time::civil::date(2026, 2, 1),
        ends_on: laravel::time::civil::date(2026, 1, 1),
    })
    .await;
    assert!(matches!(
        rule.map_err(OpeningHoursError::lift),
        Err(OpeningHoursError::InvertedWindow { .. })
    ));
    let range = create!(ExceptionRange {
        exception_rule_id: 1_i64,
        start_minute: 10_i64,
        end_minute: 10_i64,
    })
    .await;
    assert!(matches!(
        range.map_err(OpeningHoursError::lift),
        Err(OpeningHoursError::EmptyRange { .. })
    ));
    Ok(())
}

#[laravel::test(app = create)]
async fn it_prunes_past_exceptions_and_purges_old_trashed_rows(app: Application) -> laravel::Result<()> {
    app.travel_to(at("2026-09-26 12:00"));
    let (_, calendar) = clinic_calendar(json!({"exceptions": [
        {"date": "2026-01-01"},
        {"from": "2026-08-01", "until": "2026-09-20"},
        {"date": "12-25"},
        {"date": "2026-12-24"},
    ]}))
    .await?;
    let before = revision(&calendar).await?;
    let dry = Prune::default().execute(Some(30), None, true).await?;
    assert_eq!(dry.exceptions_pruned, 1);
    assert_eq!(ExceptionRule::query().filter(ExceptionRule::kept()).count().await?, 4);
    let result = Prune::default().execute(Some(30), None, false).await?;
    assert_eq!(result.exceptions_pruned, 1);
    assert_eq!(ExceptionRule::query().filter(ExceptionRule::kept()).count().await?, 3);
    assert_eq!(revision(&calendar).await?, before + 1);

    app.travel_to(at("2027-02-01 12:00"));
    assert_eq!(Prune::default().execute(None, Some(90), true).await?.rows_purged, 1);
    assert_eq!(Prune::default().execute(None, Some(90), false).await?.rows_purged, 1);
    assert_eq!(ExceptionRule::query().count().await?, 3);
    assert_eq!(Prune::default().execute(None, None, false).await?.rows_purged, 0);
    Ok(())
}

#[laravel::test(app = create)]
async fn a_sync_fires_one_update_event(_app: Application) -> laravel::Result<()> {
    let events = event::fake().only::<OpeningHoursUpdated>();
    let clinic = clinic().await?;
    clinic
        .set_opening_hours(
            data(&json!({
                "week": {"monday": ["09:00-10:00", "11:00-12:00"], "tuesday": ["09:00-10:00"]},
                "exceptions": [{"date": "2026-12-24", "ranges": ["10:00-11:00"]}],
            })),
            None,
            None,
        )
        .await?;
    let calendar = calendar_of(&clinic).await?;
    assert_eq!(calendar.revision, 1);
    events.assert_dispatched_times::<OpeningHoursUpdated>(1);
    events.assert_dispatched_where::<OpeningHoursUpdated>(|event| {
        event.calendar_id == calendar.id
            && event.owner_type == "clinic"
            && event.owner_id == clinic.id
            && event.calendar_key == "default"
            && event.revision == 1
    });
    Ok(())
}

// ─────────────────────────────── Cache ───────────────────────────────

async fn cached_clinic() -> laravel::Result<(Clinic, Calendar)> {
    clinic_calendar(json!({"week": {"monday": ["09:00-10:00"]}, "exceptions": [{"date": "12-25"}]})).await
}

#[laravel::test(app = create)]
async fn it_caches_the_definition_under_a_revision_key(_app: Application) -> laravel::Result<()> {
    let (clinic, calendar) = cached_clinic().await?;
    clinic.opening_hours(None).await?;
    let stored: Option<Value> = cache::get(&format!("opening-hours:{}:1:v1", calendar.id)).await?;
    let stored = stored.expect("a cached definition");
    assert_eq!(stored["exceptions"].as_array().map(Vec::len), Some(1));
    Ok(())
}

fn create_with_prefix() -> Application {
    create_with(&[("OPENING_HOURS_CACHE_PREFIX", "oh"), ("OPENING_HOURS_CACHE_TTL", "")])
}

#[laravel::test(app = create_with_prefix)]
async fn it_uses_the_configured_prefix_and_a_long_ttl(_app: Application) -> laravel::Result<()> {
    let (clinic, calendar) = cached_clinic().await?;
    clinic.opening_hours(None).await?;
    let stored: Option<Value> = cache::get(&format!("oh:{}:1:v1", calendar.id)).await?;
    assert!(stored.is_some());
    Ok(())
}

fn create_without_cache() -> Application {
    create_with(&[("OPENING_HOURS_CACHE_ENABLED", "false")])
}

#[laravel::test(app = create_without_cache)]
async fn it_compiles_from_the_database_when_the_cache_is_off(_app: Application) -> laravel::Result<()> {
    let (clinic, calendar) = cached_clinic().await?;
    opening_hours().await?.flush_memo().await;
    let christmas = opening_hours_for_rust_laravel::values::LocalDate::parse("2026-12-25")?;
    assert!(clinic.opening_hours(None).await?.for_date(christmas).is_closed());
    let stored: Option<Value> = cache::get(&format!("opening-hours:{}:1:v1", calendar.id)).await?;
    assert!(stored.is_none());
    Ok(())
}

#[laravel::test(app = create)]
async fn it_recovers_from_a_corrupt_or_foreign_payload(_app: Application) -> laravel::Result<()> {
    let (clinic, calendar) = cached_clinic().await?;
    let key = format!("opening-hours:{}:1:v1", calendar.id);
    let christmas = opening_hours_for_rust_laravel::values::LocalDate::parse("2026-12-25")?;
    for payload in [
        json!("garbage"),
        json!({"schedules": "x"}),
        json!({"exceptions": [{"date": "nope"}]}),
    ] {
        cache::put(&key, &payload, laravel::time::ToSpan::hours(1)).await?;
        opening_hours().await?.flush_memo().await;
        assert!(clinic.opening_hours(None).await?.for_date(christmas).is_closed());
        let healed: Option<Value> = cache::get(&key).await?;
        let healed = healed.expect("the definition is cached again");
        assert_eq!(healed["exceptions"].as_array().map(Vec::len), Some(1), "{payload}");
    }
    Ok(())
}

#[laravel::test(app = create)]
async fn a_refresh_rolls_the_revision(_app: Application) -> laravel::Result<()> {
    let (clinic, _) = cached_clinic().await?;
    clinic.opening_hours(None).await?;
    opening_hours().await?.refresh(&clinic, None).await?;
    assert_eq!(clinic.opening_hours(None).await?.revision(), Some(2));
    Ok(())
}

#[laravel::test(app = create)]
async fn a_direct_header_edit_rolls_the_revision(_app: Application) -> laravel::Result<()> {
    let (clinic, mut calendar) = cached_clinic().await?;
    clinic.opening_hours(None).await?;
    let events = event::fake().only::<OpeningHoursUpdated>();
    update!(calendar {
        timezone: Some("America/New_York".to_owned()),
        label: Some("Front desk".to_owned()),
    })
    .await?;
    assert_eq!(revision(&calendar).await?, 2);
    let edited = opening_hours().await?.edit(&clinic, None).await?.to_data();
    assert_eq!(edited.timezone.as_deref(), Some("America/New_York"));
    assert_eq!(edited.label.as_deref(), Some("Front desk"));
    events.assert_dispatched_times::<OpeningHoursUpdated>(1);
    let mut fresh = calendar_of(&clinic).await?;
    update!(fresh {
        key: "default".to_owned()
    })
    .await?;
    assert_eq!(revision(&calendar).await?, 2);
    Ok(())
}

#[laravel::test(app = create)]
async fn nothing_read_inside_a_rolled_back_transaction_is_cached(_app: Application) -> laravel::Result<()> {
    // 2026-09-28 is a Monday, 2026-09-29 a Tuesday.
    let clinic = clinic().await?;
    clinic
        .set_opening_hours(data(&json!({"week": {"wednesday": ["09:00-17:00"]}})), None, None)
        .await?;
    let owner = clinic.clone();
    let rolled_back: laravel::Result<()> = db::transaction(async move |_tx| {
        owner
            .set_opening_hours(data(&json!({"week": {"monday": ["09:00-10:00"]}})), None, None)
            .await?;
        Err(laravel::Error::msg("host rollback"))
    })
    .await;
    assert!(rolled_back.is_err());
    let returned = clinic
        .set_opening_hours(data(&json!({"week": {"tuesday": ["09:00-17:00"]}})), None, None)
        .await?;
    opening_hours().await?.flush_memo().await;
    let fresh = clinic.opening_hours(None).await?;
    let utc = |local: &str| common::at_in(local, "UTC");
    assert!(returned.is_open_at(utc("2026-09-29 10:00")));
    assert!(!returned.is_open_at(utc("2026-09-28 09:30")));
    assert!(fresh.is_open_at(utc("2026-09-29 10:00")));
    assert!(!fresh.is_open_at(utc("2026-09-28 09:30")));
    Ok(())
}
