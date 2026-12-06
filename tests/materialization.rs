//! Materialized UTC intervals, the SQL open-at conditions and the queued rebuild (the PHP
//! `MaterializationTest`).

// Integer owner keys; `tests/string_keys.rs` covers the `uuid-keys` / `ulid-keys` builds.
#![cfg(not(any(feature = "uuid-keys", feature = "ulid-keys")))]

mod common;

use common::{Clinic, PlainOwner, at, at_in, clinic_in, create_with, data};
use laravel::model::create;
use laravel::queue;
use laravel::testing::prelude::*;
use opening_hours_for_rust_laravel::actions::MaterializeIntervals;
use opening_hours_for_rust_laravel::models::{Calendar, Interval, Schedule, ScheduleRange};
use opening_hours_for_rust_laravel::values::LocalDate;
use opening_hours_for_rust_laravel::{
    HasOpeningHours, MaterializeIntervalsJob, OpeningHours, OpeningHoursError, open_at_condition,
    open_throughout_condition, opening_hours,
};
use serde_json::{Value, json};

const ENABLED: [(&str, &str); 3] = [
    ("OPENING_HOURS_MATERIALIZE", "true"),
    ("OPENING_HOURS_MATERIALIZE_DAYS_AHEAD", "14"),
    ("OPENING_HOURS_MATERIALIZE_DAYS_BEHIND", "1"),
];

fn enabled() -> Application {
    create_with(&ENABLED)
}

fn enabled_with(extra: &[(&'static str, &'static str)]) -> Application {
    let mut envs = ENABLED.to_vec();
    envs.extend_from_slice(extra);
    create_with(&envs)
}

fn date(value: &str) -> LocalDate {
    LocalDate::parse(value).unwrap_or_else(|error| panic!("{error}"))
}

fn default_week() -> Value {
    json!({"sunday": ["00:00-24:00"], "monday": ["08:00-12:00", "12:00-17:00"]})
}

async fn materialized(week: Value, timezone: &str) -> laravel::Result<Clinic> {
    let clinic = clinic_in(timezone).await?;
    clinic
        .set_opening_hours(data(&json!({"week": week})), None, None)
        .await?;
    Ok(clinic)
}

async fn calendar_of(clinic: &Clinic) -> laravel::Result<Calendar> {
    Ok(clinic.opening_hours_calendar(None).await?.expect("a calendar"))
}

async fn run(calendar: &Calendar, from: &str, to: &str) -> laravel::Result<u64> {
    let owner = Clinic::query().find(calendar.owner_id).await?.expect("the owner");
    let hours = owner.opening_hours(Some(&calendar.key)).await?;
    Ok(MaterializeIntervals
        .execute(calendar, &hours, date(from), date(to))
        .await?)
}

async fn rows() -> laravel::Result<Vec<String>> {
    Ok(Interval::query()
        .order_by(Interval::opens_at)
        .get()
        .await?
        .iter()
        .map(|interval| format!("{}|{}", interval.opens_at, interval.closes_at))
        .collect())
}

#[laravel::test(app = enabled)]
async fn it_stores_coalesced_utc_intervals_dst_days_included(app: Application) -> laravel::Result<()> {
    app.travel_to(at("2026-10-20 12:00"));
    let _jobs = queue::fake();
    let clinic = materialized(default_week(), "Europe/Bratislava").await?;
    let calendar = calendar_of(&clinic).await?;
    assert_eq!(run(&calendar, "2026-10-24", "2026-10-27").await?, 2);
    assert_eq!(
        rows().await?,
        [
            "2026-10-24T22:00:00|2026-10-25T23:00:00",
            "2026-10-26T07:00:00|2026-10-26T16:00:00"
        ]
    );
    let first = Interval::query()
        .order_by(Interval::opens_at)
        .first()
        .await?
        .expect("a row");
    assert_eq!(first.closes().duration_since(first.opens()).as_hours(), 25);
    assert_eq!(first.calendar_key, "default");
    assert_eq!(first.owner_id, clinic.id);
    Ok(())
}

fn enabled_with_short_queries() -> Application {
    enabled_with(&[("OPENING_HOURS_MAX_QUERY_DAYS", "1")])
}

#[laravel::test(app = enabled_with_short_queries)]
async fn a_25_hour_day_materializes_under_one_query_day(app: Application) -> laravel::Result<()> {
    app.travel_to(at("2026-10-20 12:00"));
    let _jobs = queue::fake();
    let clinic = materialized(default_week(), "Europe/Bratislava").await?;
    let calendar = calendar_of(&clinic).await?;
    assert_eq!(run(&calendar, "2026-10-24", "2026-10-27").await?, 2);
    assert_eq!(
        rows().await?,
        [
            "2026-10-24T22:00:00|2026-10-25T23:00:00",
            "2026-10-26T07:00:00|2026-10-26T16:00:00"
        ]
    );
    let all_week = json!({
        "monday": ["00:00-24:00"], "tuesday": ["00:00-24:00"], "wednesday": ["00:00-24:00"],
        "thursday": ["00:00-24:00"], "friday": ["00:00-24:00"], "saturday": ["00:00-24:00"], "sunday": ["00:00-24:00"],
    });
    let always = materialized(all_week, "Europe/Bratislava").await?;
    assert_eq!(run(&calendar_of(&always).await?, "2026-10-19", "2026-10-30").await?, 1);
    Ok(())
}

#[laravel::test(app = enabled)]
async fn it_replaces_all_intervals_on_every_run(app: Application) -> laravel::Result<()> {
    let _jobs = queue::fake();
    let week = json!({"monday": ["08:00-12:00"], "tuesday": ["08:00-12:00"], "wednesday": ["08:00-12:00"], "thursday": ["08:00-12:00"], "friday": ["08:00-12:00"]});
    app.travel_to(at("2026-10-20 03:00"));
    let clinic = materialized(week, "Europe/Bratislava").await?;
    let id = calendar_of(&clinic).await?.id;
    let mut most = 0;
    for night in 0..30_i64 {
        app.travel_to(at("2026-10-20 03:00") + laravel::time::SignedDuration::from_hours(24 * night));
        opening_hours().await?.materialize(id).await?;
        most = most.max(Interval::query().count().await?);
    }
    assert!(most <= 12, "{most}");
    assert_eq!(opening_hours().await?.materialize(999_999).await?, 0);
    Ok(())
}

#[laravel::test(app = enabled)]
async fn conditions_filter_owners_open_at_an_instant_or_throughout_a_span(app: Application) -> laravel::Result<()> {
    app.travel_to(at("2026-10-20 12:00"));
    let _jobs = queue::fake();
    let open = materialized(default_week(), "Europe/Bratislava").await?;
    let _closed = materialized(json!({"tuesday": ["08:00-12:00"]}), "Europe/Bratislava").await?;
    let pickup = materialized(json!({"tuesday": ["08:00-12:00"]}), "Europe/Bratislava").await?;
    pickup
        .set_opening_hours(
            data(&json!({"week": {"monday": ["09:00-10:00"]}})),
            Some("pickup"),
            None,
        )
        .await?;
    for calendar in Calendar::query().get().await? {
        run(&calendar, "2026-10-19", "2026-11-03").await?;
    }
    let ids = |condition| async move {
        Clinic::query()
            .filter(condition)
            .order_by(Clinic::id)
            .pluck::<_, i64>(Clinic::id)
            .await
    };
    assert_eq!(
        ids(open_at_condition::<Clinic>(at("2026-10-26 10:00"), None)?).await?,
        [open.id]
    );
    assert_eq!(
        ids(open_at_condition::<Clinic>(at("2026-10-26 09:30"), Some("pickup"))?).await?,
        [pickup.id]
    );
    assert_eq!(
        ids(open_throughout_condition::<Clinic>(
            at("2026-10-26 11:00"),
            at("2026-10-26 13:00"),
            None
        )?)
        .await?,
        [open.id]
    );
    assert_eq!(
        ids(open_throughout_condition::<Clinic>(
            at("2026-10-26 07:00"),
            at("2026-10-26 13:00"),
            None
        )?)
        .await?,
        [] as [i64; 0]
    );
    let plain = PlainOwner::query()
        .filter(open_at_condition::<PlainOwner>(at("2026-10-26 10:00"), None)?)
        .count()
        .await?;
    assert_eq!(plain, 0);
    Ok(())
}

#[laravel::test(app = enabled)]
async fn a_soft_deleted_calendar_never_matches(app: Application) -> laravel::Result<()> {
    app.travel_to(at("2026-10-20 12:00"));
    let _jobs = queue::fake();
    let clinic = materialized(default_week(), "Europe/Bratislava").await?;
    let calendar = calendar_of(&clinic).await?;
    run(&calendar, "2026-10-19", "2026-11-03").await?;
    opening_hours().await?.delete(&clinic, None, false).await?;
    let open = Clinic::query()
        .filter(open_at_condition::<Clinic>(at("2026-10-26 10:00"), None)?)
        .count()
        .await?;
    assert_eq!(open, 0);
    let trashed = Calendar::query().first().await?.expect("the trashed calendar");
    assert_eq!(run(&trashed, "2026-10-19", "2026-11-03").await?, 0);
    Ok(())
}

#[laravel::test(app = enabled)]
async fn instants_outside_the_horizon_are_refused(app: Application) -> laravel::Result<()> {
    app.travel_to(at("2026-10-20 12:00"));
    let inside = Clinic::query()
        .filter(open_at_condition::<Clinic>(at("2026-10-26 10:00"), None)?)
        .count()
        .await?;
    assert_eq!(inside, 0);
    for instant in ["2026-10-18 12:00", "2026-11-04 13:00"] {
        let refused = open_at_condition::<Clinic>(at(instant), None);
        assert!(
            matches!(refused, Err(OpeningHoursError::OutsideMaterializedHorizon { .. })),
            "{instant}"
        );
        let refused = open_throughout_condition::<Clinic>(at("2026-10-20 12:00"), at(instant), None);
        assert!(refused.is_err(), "{instant}");
    }
    Ok(())
}

fn enabled_on_a_queue() -> Application {
    enabled_with(&[
        ("OPENING_HOURS_QUEUE", "hours"),
        ("OPENING_HOURS_QUEUE_CONNECTION", "sync"),
    ])
}

#[laravel::test(app = enabled_on_a_queue)]
async fn a_change_queues_one_unique_job(app: Application) -> laravel::Result<()> {
    app.travel_to(at("2026-10-20 12:00"));
    let jobs = queue::fake();
    let clinic = materialized(default_week(), "Europe/Bratislava").await?;
    let id = calendar_of(&clinic).await?.id;
    jobs.assert_pushed_where::<MaterializeIntervalsJob>(|pushed| {
        pushed.job().calendar_id == id && pushed.queue() == "hours" && pushed.connection() == "sync"
    });
    clinic
        .set_opening_hours(data(&json!({"week": {"monday": ["08:00-12:00"]}})), None, None)
        .await?;
    app.command(&format!("opening-hours:materialize --calendar={id}"))
        .await
        .assert_successful()
        .assert_error_output_contains("Queued 1 calendar(s).");
    jobs.assert_pushed_times::<MaterializeIntervalsJob>(1);
    app.command(&format!("opening-hours:materialize --calendar={id} --sync"))
        .await
        .assert_successful()
        .assert_error_output_contains("Materialized 1 calendar(s).");
    assert!(Interval::query().count().await? > 0);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn nothing_is_queued_or_materialized_when_disabled(app: Application) -> laravel::Result<()> {
    let jobs = queue::fake();
    materialized(default_week(), "Europe/Bratislava").await?;
    jobs.assert_nothing_pushed();
    app.command("opening-hours:materialize")
        .await
        .assert_successful()
        .assert_error_output_contains("Materialization is disabled");
    Ok(())
}

#[laravel::test(app = enabled)]
async fn a_calendar_of_an_unregistered_owner_materializes(app: Application) -> laravel::Result<()> {
    app.travel_to(at("2026-10-20 12:00"));
    let calendar = create!(Calendar {
        owner_type: "ghost",
        owner_id: 5_i64,
        key: "default",
        timezone: Some("UTC".to_owned()),
    })
    .await?;
    let schedule = create!(Schedule {
        calendar_id: calendar.id
    })
    .await?;
    create!(ScheduleRange {
        schedule_id: schedule.id,
        weekday: 1_i64,
        start_minute: 540_i64,
        end_minute: 1020_i64,
    })
    .await?;
    let calendar = Calendar::query().find(calendar.id).await?.expect("the calendar");
    let hours = OpeningHours::make(calendar.to_data().await?, Some("UTC"))?;
    assert_eq!(
        MaterializeIntervals
            .execute(&calendar, &hours, date("2026-10-19"), date("2026-10-27"))
            .await?,
        2
    );
    assert!(opening_hours().await?.materialize(calendar.id).await? > 0);
    Ok(())
}

fn enabled_two_days() -> Application {
    enabled_with(&[("OPENING_HOURS_MATERIALIZE_DAYS_AHEAD", "2")])
}

#[laravel::test(app = enabled_two_days)]
async fn an_instant_past_the_last_run_is_refused(app: Application) -> laravel::Result<()> {
    app.travel_to(at_in("2026-10-10 03:00", "UTC"));
    let _jobs = queue::fake();
    let every_day = json!({
        "monday": ["00:00-24:00"], "tuesday": ["00:00-24:00"], "wednesday": ["00:00-24:00"],
        "thursday": ["00:00-24:00"], "friday": ["00:00-24:00"], "saturday": ["00:00-24:00"], "sunday": ["00:00-24:00"],
    });
    let clinic = materialized(every_day, "UTC").await?;
    opening_hours()
        .await?
        .materialize(calendar_of(&clinic).await?.id)
        .await?;
    app.travel_to(at_in("2026-10-11 02:00", "UTC"));
    let last = Interval::query()
        .latest(Interval::closes_at)
        .first()
        .await?
        .expect("a row");
    assert_eq!(last.closes_at.to_string(), "2026-10-13T00:00:00");
    let ids = Clinic::query()
        .filter(open_at_condition::<Clinic>(at_in("2026-10-12 01:00", "UTC"), None)?)
        .pluck::<_, i64>(Clinic::id)
        .await?;
    assert_eq!(ids, [clinic.id]);
    assert!(open_at_condition::<Clinic>(at_in("2026-10-13 01:00", "UTC"), None).is_err());
    Ok(())
}

#[laravel::test(app = enabled)]
async fn a_soft_deleted_owner_keeps_its_timezone(app: Application) -> laravel::Result<()> {
    app.travel_to(at("2026-10-20 12:00"));
    let _jobs = queue::fake();
    let mut clinic = materialized(json!({"monday": ["09:00-10:00"]}), "America/New_York").await?;
    laravel::model::update!(clinic {
        deleted_at: Some(laravel::time::Timestamp::now())
    })
    .await?;
    let calendar = Calendar::query().first().await?.expect("the calendar");
    let hours = clinic.opening_hours(None).await?;
    MaterializeIntervals
        .execute(&calendar, &hours, date("2026-10-19"), date("2026-10-20"))
        .await?;
    opening_hours().await?.materialize(calendar.id).await?;
    let first = Interval::query()
        .order_by(Interval::opens_at)
        .first()
        .await?
        .expect("a row");
    assert_eq!(first.opens_at.to_string(), "2026-10-19T13:00:00");
    Ok(())
}
