//! Storing and reading calendars through the owner trait (the PHP `HasOpeningHoursTest` and
//! `SyncCalendarActionTest`).

// Integer owner keys; `tests/string_keys.rs` covers the `uuid-keys` / `ulid-keys` builds.
#![cfg(not(any(feature = "uuid-keys", feature = "ulid-keys")))]

mod common;

use common::{Clinic, HolidayClinic, at, clinic, clinic_in, create, create_with, data, plain, r};
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use opening_hours_for_rust_laravel::actions::SyncCalendar;
use opening_hours_for_rust_laravel::models::{Calendar, ExceptionRule, Schedule, ScheduleRange};
use opening_hours_for_rust_laravel::values::LocalDate;
use opening_hours_for_rust_laravel::{
    DaySource, HasOpeningHours, OpeningHoursApi, OpeningHoursError, ViolationCode, opening_hours, timezone,
};
use serde_json::json;

fn date(value: &str) -> LocalDate {
    LocalDate::parse(value).unwrap_or_else(|error| panic!("{error}"))
}

fn code(error: &OpeningHoursError) -> Option<ViolationCode> {
    error.violations().first().map(|violation| violation.code)
}

#[laravel::test(app = create)]
async fn it_stores_and_reads_opening_hours_for_an_owner(_app: Application) -> laravel::Result<()> {
    let clinic = clinic().await?;
    let hours = clinic
        .set_opening_hours(
            data(&json!({
                "timezone": "Europe/Bratislava",
                "week": {"monday": ["08:00-12:00", "13:00-17:00"], "friday": ["08:00-15:00"]},
                "exceptions": [{"date": "12-25", "label": "Christmas"}],
            })),
            None,
            None,
        )
        .await?;
    assert_eq!(hours.revision(), Some(1));
    assert!(hours.is_open_at(at("2026-09-28 10:00")));
    assert!(clinic.has_opening_hours(None).await?);
    let reread = clinic.opening_hours(None).await?;
    assert_eq!(reread.for_date(date("2026-12-25")).label.as_deref(), Some("Christmas"));
    let header = clinic.opening_hours_calendar(None).await?.expect("a calendar");
    assert_eq!(header.key, "default");
    assert_eq!((header.owner_type.as_str(), header.owner_id), ("clinic", clinic.id));
    Ok(())
}

#[laravel::test(app = create)]
async fn it_keeps_named_calendars_apart(_app: Application) -> laravel::Result<()> {
    let clinic = clinic().await?;
    clinic
        .set_opening_hours(data(&json!({"week": {"monday": ["08:00-12:00"]}})), None, None)
        .await?;
    clinic
        .set_opening_hours(
            data(&json!({"week": {"monday": ["14:00-16:00"]}})),
            Some("pickup"),
            None,
        )
        .await?;
    let monday = date("2026-09-28");
    let text = |day: opening_hours_for_rust_laravel::values::DayHours| day.text(", ", "-", Some("en"), None);
    assert_eq!(
        text(clinic.opening_hours(Some("pickup")).await?.for_date(monday)),
        "14:00-16:00"
    );
    assert_eq!(text(clinic.opening_hours(None).await?.for_date(monday)), "08:00-12:00");
    assert!(!clinic.has_opening_hours(Some("reception")).await?);
    assert!(clinic.opening_hours(Some("reception")).await?.is_always_closed());
    Ok(())
}

#[laravel::test(app = create)]
async fn it_reads_empty_and_refuses_writes_for_an_unsaved_owner(_app: Application) -> laravel::Result<()> {
    let mut unsaved = clinic_in("Asia/Tokyo").await?;
    unsaved.id = 0;
    let hours = unsaved.opening_hours(None).await?;
    assert!(hours.is_always_closed());
    assert_eq!(timezone::name(hours.timezone()), "Asia/Tokyo");
    assert!(!unsaved.has_opening_hours(None).await?);
    let error = unsaved
        .set_opening_hours(data(&json!({})), None, None)
        .await
        .expect_err("an unsaved owner");
    assert!(matches!(error, OpeningHoursError::OwnerNotPersisted));
    Ok(())
}

#[laravel::test(app = create)]
async fn it_resolves_the_timezone_calendar_owner_config_utc(_app: Application) -> laravel::Result<()> {
    let clinic = clinic_in("America/New_York").await?;
    clinic
        .set_opening_hours(data(&json!({"week": {"monday": ["09:00-10:00"]}})), None, None)
        .await?;
    assert_eq!(
        timezone::name(clinic.opening_hours(None).await?.timezone()),
        "America/New_York"
    );
    clinic
        .set_opening_hours(data(&json!({"timezone": "Europe/Bratislava", "week": {}})), None, None)
        .await?;
    assert_eq!(
        timezone::name(clinic.opening_hours(None).await?.timezone()),
        "Europe/Bratislava"
    );
    let plain = plain().await?;
    plain.set_opening_hours(data(&json!({"week": {}})), None, None).await?;
    assert_eq!(timezone::name(plain.opening_hours(None).await?.timezone()), "UTC");
    Ok(())
}

fn create_in_kathmandu() -> Application {
    create_with(&[("OPENING_HOURS_TIMEZONE", "Asia/Kathmandu")])
}

#[laravel::test(app = create_in_kathmandu)]
async fn it_falls_back_to_the_configured_timezone(_app: Application) -> laravel::Result<()> {
    let plain = plain().await?;
    plain.set_opening_hours(data(&json!({"week": {}})), None, None).await?;
    assert_eq!(
        timezone::name(plain.opening_hours(None).await?.timezone()),
        "Asia/Kathmandu"
    );
    Ok(())
}

#[laravel::test(app = create)]
async fn it_applies_the_owners_dynamic_exception_providers(_app: Application) -> laravel::Result<()> {
    let clinic = create!(HolidayClinic { name: "Holiday" }).await?;
    clinic
        .set_opening_hours(data(&json!({"week": {"monday": ["09:00-10:00"]}})), None, None)
        .await?;
    let easter_monday = date("2026-04-06");
    let day = clinic.opening_hours(None).await?.for_date(easter_monday);
    assert_eq!(day.source, DaySource::Dynamic);
    assert_eq!(day.label.as_deref(), Some("Easter Monday"));
    assert_eq!(
        clinic
            .opening_hours(Some("missing"))
            .await?
            .for_date(easter_monday)
            .source,
        DaySource::Dynamic
    );
    Ok(())
}

#[laravel::test(app = create)]
async fn it_edits_the_current_definition_optimistically(_app: Application) -> laravel::Result<()> {
    let clinic = clinic().await?;
    clinic
        .set_opening_hours(data(&json!({"week": {"monday": ["09:00-10:00"]}})), None, None)
        .await?;
    let hours = clinic
        .edit_opening_hours(None)
        .await?
        .closed("2026-12-24", None, Some("Eve"), false, None)?
        .save()
        .await?;
    assert_eq!(hours.revision(), Some(2));
    assert_eq!(hours.definition().schedules.len(), 1);
    assert_eq!(Schedule::query().count().await?, 1);
    assert_eq!(hours.for_date(date("2026-12-24")).label.as_deref(), Some("Eve"));

    let stale = clinic.edit_opening_hours(None).await?;
    clinic
        .set_opening_hours(data(&json!({"week": {"tuesday": ["09:00-10:00"]}})), None, None)
        .await?;
    let error = stale.save().await.expect_err("a concurrent change");
    assert!(matches!(error, OpeningHoursError::Stale { expected: 2, actual: 3 }));
    let saved = stale.ignore_concurrent_changes().save().await?;
    assert_eq!(saved.revision(), Some(4));
    Ok(())
}

fn create_with_two_calendars() -> Application {
    create_with(&[("OPENING_HOURS_LIMIT_CALENDARS", "2")])
}

#[laravel::test(app = create_with_two_calendars)]
async fn it_validates_the_calendar_key_and_the_calendar_limit(_app: Application) -> laravel::Result<()> {
    let clinic = clinic().await?;
    clinic.set_opening_hours(data(&json!({})), Some("a"), None).await?;
    clinic.set_opening_hours(data(&json!({})), Some("b"), None).await?;
    clinic
        .set_opening_hours(data(&json!({"week": {"monday": ["09:00-10:00"]}})), Some("a"), None)
        .await?;
    let error = clinic
        .set_opening_hours(data(&json!({})), Some("c"), None)
        .await
        .expect_err("over the limit");
    assert_eq!(code(&error), Some(ViolationCode::LimitExceeded));
    let error = clinic
        .set_opening_hours(data(&json!({})), Some("Not Valid"), None)
        .await
        .expect_err("a bad key");
    assert_eq!(code(&error), Some(ViolationCode::InvalidCalendarKey));
    Ok(())
}

#[laravel::test(app = create_with_two_calendars)]
async fn a_restored_calendar_counts_against_the_limit(app: Application) -> laravel::Result<()> {
    let clinic = clinic().await?;
    clinic.set_opening_hours(data(&json!({})), Some("a"), None).await?;
    clinic.set_opening_hours(data(&json!({})), Some("c"), None).await?;
    opening_hours().await?.delete(&clinic, Some("c"), false).await?;
    clinic.set_opening_hours(data(&json!({})), Some("b"), None).await?;
    for fake in [false, true] {
        if fake {
            let fake = std::sync::Arc::new(opening_hours_for_rust_laravel::OpeningHoursFake::default());
            app.swap_as(fake as std::sync::Arc<dyn OpeningHoursApi>);
        }
        let error = clinic
            .set_opening_hours(data(&json!({})), Some("c"), None)
            .await
            .expect_err("restoring went past the limit");
        assert_eq!(code(&error), Some(ViolationCode::LimitExceeded));
    }
    assert_eq!(Calendar::query().filter(Calendar::kept()).count().await?, 2);
    assert_eq!(
        Calendar::query()
            .filter(Calendar::deleted_at.is_not_null())
            .count()
            .await?,
        1
    );
    Ok(())
}

#[laravel::test(app = create)]
async fn it_deletes_calendars_with_a_permanently_deleted_owner_only(_app: Application) -> laravel::Result<()> {
    let plain = plain().await?;
    plain.set_opening_hours(data(&json!({"week": {}})), None, None).await?;
    let mut soft = clinic().await?;
    soft.set_opening_hours(data(&json!({"week": {}})), None, None).await?;
    let forced = clinic().await?;
    forced.set_opening_hours(data(&json!({"week": {}})), None, None).await?;

    let (plain_id, soft_id, forced_id) = (plain.id, soft.id, forced.id);
    plain.delete().await?;
    update!(soft {
        deleted_at: Some(laravel::now().timestamp())
    })
    .await?;
    forced.delete().await?;

    let count = |kind: &'static str, id: i64| async move {
        Calendar::query().filter(Calendar::for_owner(kind, id)).count().await
    };
    assert_eq!(count("plain_owner", plain_id).await?, 0);
    assert_eq!(count("clinic", soft_id).await?, 1);
    assert_eq!(count("clinic", forced_id).await?, 0);
    Ok(())
}

fn create_keeping_calendars() -> Application {
    create_with(&[("OPENING_HOURS_DELETE_WITH_OWNER", "false")])
}

#[laravel::test(app = create_keeping_calendars)]
async fn it_keeps_calendars_when_delete_with_owner_is_off(_app: Application) -> laravel::Result<()> {
    let plain = plain().await?;
    plain.set_opening_hours(data(&json!({"week": {}})), None, None).await?;
    plain.delete().await?;
    assert_eq!(Calendar::query().count().await?, 1);
    Ok(())
}

async fn sync(
    clinic: &Clinic,
    payload: serde_json::Value,
    expected: Option<i64>,
) -> Result<Calendar, OpeningHoursError> {
    SyncCalendar
        .execute(&r(clinic), &data(&payload), "default", expected)
        .await
}

#[laravel::test(app = create)]
async fn sync_creates_updates_by_id_and_soft_deletes_what_is_gone(_app: Application) -> laravel::Result<()> {
    let clinic = clinic().await?;
    sync(
        &clinic,
        json!({
            "schedules": [{"week": {"monday": ["09:00-10:00"]}}, {"window": {"from": "07-01", "until": "08-31"}, "priority": 5, "week": {}}],
            "exceptions": [{"date": "2026-12-24"}, {"date": "12-25"}],
        }),
        None,
    )
    .await?;
    let base = Schedule::query()
        .filter(Schedule::priority.eq(0))
        .first()
        .await?
        .expect("base");
    let christmas = ExceptionRule::query()
        .filter(ExceptionRule::recurrence.eq(opening_hours_for_rust_laravel::Recurrence::Yearly))
        .first()
        .await?
        .expect("christmas");
    let calendar = sync(
        &clinic,
        json!({
            "schedules": [{"id": base.id, "label": "Regular", "week": {"monday": ["10:00-11:00"], "tuesday": ["10:00-11:00"]}}],
            "exceptions": [{"id": christmas.id, "date": "12-25", "label": "Christmas"}],
        }),
        None,
    )
    .await?;
    assert_eq!(calendar.revision, 2);
    let live = Schedule::query().filter(Schedule::kept()).get().await?;
    assert_eq!(live.len(), 1);
    assert_eq!(live[0].id, base.id);
    assert_eq!(live[0].label.as_deref(), Some("Regular"));
    assert_eq!(
        Schedule::query()
            .filter(Schedule::deleted_at.is_not_null())
            .count()
            .await?,
        1
    );
    assert_eq!(ScheduleRange::query().count().await?, 2);
    let rules = ExceptionRule::query().filter(ExceptionRule::kept()).get().await?;
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].label.as_deref(), Some("Christmas"));
    let stored = calendar.to_data().await?;
    assert_eq!(
        stored.exceptions[0].window.to_json(),
        json!({"from": "12-25", "until": "12-25", "recurrence": "yearly"})
    );
    Ok(())
}

#[laravel::test(app = create)]
async fn sync_restores_a_trashed_row_when_its_id_comes_back(_app: Application) -> laravel::Result<()> {
    let clinic = clinic().await?;
    sync(&clinic, json!({"exceptions": [{"date": "2026-12-24"}]}), None).await?;
    let rule = ExceptionRule::query().first().await?.expect("rule");
    sync(&clinic, json!({"exceptions": []}), None).await?;
    sync(
        &clinic,
        json!({"exceptions": [{"id": rule.id, "date": "2026-12-31"}]}),
        None,
    )
    .await?;
    let rules = ExceptionRule::query().filter(ExceptionRule::kept()).get().await?;
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].id, rule.id);
    assert_eq!(rules[0].starts_on.to_string(), "2026-12-31");
    Ok(())
}

#[laravel::test(app = create)]
async fn sync_rejects_ids_of_another_calendar(_app: Application) -> laravel::Result<()> {
    let other = clinic().await?;
    sync(
        &other,
        json!({"schedules": [{"week": {}}], "exceptions": [{"date": "2026-12-24"}]}),
        None,
    )
    .await?;
    let foreign_schedule = Schedule::query().first().await?.expect("schedule").id;
    let foreign_rule = ExceptionRule::query().first().await?.expect("rule").id;
    let clinic = clinic().await?;
    let error = sync(
        &clinic,
        json!({"schedules": [{"id": foreign_schedule, "week": {}}]}),
        None,
    )
    .await
    .expect_err("a foreign schedule");
    assert_eq!(code(&error), Some(ViolationCode::UnknownId));
    assert_eq!(
        error
            .violations()
            .first()
            .map(|violation| violation.path.clone())
            .as_deref(),
        Some("schedules.0.id")
    );
    let error = sync(
        &clinic,
        json!({"exceptions": [{"id": foreign_rule, "date": "2026-01-01"}]}),
        None,
    )
    .await
    .expect_err("a foreign rule");
    assert_eq!(code(&error), Some(ViolationCode::UnknownId));
    assert_eq!(Calendar::query().count().await?, 1);
    Ok(())
}

#[laravel::test(app = create)]
async fn sync_rejects_an_id_used_twice(_app: Application) -> laravel::Result<()> {
    let clinic = clinic().await?;
    sync(
        &clinic,
        json!({"exceptions": [{"date": "2026-12-24"}, {"date": "2026-12-31"}]}),
        None,
    )
    .await?;
    let header = opening_hours().await?.calendar(&clinic, None).await?.expect("calendar");
    let mut payload = opening_hours().await?.definition_data(&header).await?.to_json(true);
    payload["exceptions"][1]["id"] = payload["exceptions"][0]["id"].clone();
    let parsed = opening_hours_for_rust_laravel::data::CalendarData::from_json(
        &payload,
        &opening_hours_for_rust_laravel::validation::ParseOptions::default(),
    );
    let error = match parsed {
        Err(error) => error,
        Ok(definition) => SyncCalendar
            .execute(&r(&clinic), &definition, "default", None)
            .await
            .expect_err("a duplicated id"),
    };
    assert_eq!(code(&error), Some(ViolationCode::DuplicateId));
    let starts: Vec<String> = ExceptionRule::query()
        .filter(ExceptionRule::kept())
        .order_by(ExceptionRule::starts_on)
        .get()
        .await?
        .iter()
        .map(|rule| rule.starts_on.to_string())
        .collect();
    assert_eq!(starts, ["2026-12-24", "2026-12-31"]);
    Ok(())
}

#[laravel::test(app = create)]
async fn sync_checks_the_expected_revision_and_rolls_back_on_a_mismatch(_app: Application) -> laravel::Result<()> {
    let owner = clinic().await?;
    let clinic = &owner;
    sync(clinic, json!({"week": {"monday": ["09:00-10:00"]}}), Some(0)).await?;
    assert!(matches!(
        sync(clinic, json!({"week": {}}), Some(0)).await,
        Err(OpeningHoursError::Stale { expected: 0, actual: 1 })
    ));
    assert!(matches!(
        sync(clinic, json!({"week": {}}), Some(7)).await,
        Err(OpeningHoursError::Stale { expected: 7, actual: 1 })
    ));
    assert_eq!(ScheduleRange::query().count().await?, 1);
    assert_eq!(Calendar::query().first().await?.expect("calendar").revision, 1);
    assert_eq!(sync(clinic, json!({"week": {}}), Some(1)).await?.revision, 2);
    let fresh = common::clinic().await?;
    assert!(matches!(
        sync(&fresh, json!({"week": {}}), Some(3)).await,
        Err(OpeningHoursError::Stale { expected: 3, actual: 0 })
    ));
    Ok(())
}

#[laravel::test(app = create)]
async fn a_soft_deleted_calendar_is_restored_by_the_next_sync(_app: Application) -> laravel::Result<()> {
    let clinic = clinic().await?;
    clinic
        .set_opening_hours(data(&json!({"week": {"monday": ["09:00-10:00"]}})), None, None)
        .await?;
    let api = opening_hours().await?;
    assert!(api.delete(&clinic, None, false).await?);
    assert!(!clinic.has_opening_hours(None).await?);
    assert!(clinic.opening_hours(None).await?.is_always_closed());
    assert!(!api.delete(&clinic, None, false).await?);
    let calendar = sync(&clinic, json!({"week": {"monday": ["09:00-10:00"]}}), Some(0)).await?;
    assert!(!calendar.trashed());
    assert_eq!(calendar.revision, 2);
    assert_eq!(Calendar::query().count().await?, 1);
    Ok(())
}

#[laravel::test(app = create)]
async fn sync_survives_a_concurrent_first_insert(_app: Application) -> laravel::Result<()> {
    let clinic = clinic().await?;
    create!(Calendar {
        owner_type: "clinic",
        owner_id: clinic.id,
        key: "default",
        revision: 0_i64,
    })
    .await?;
    let calendar = sync(&clinic, json!({"week": {"monday": ["09:00-10:00"]}}), None).await?;
    assert_eq!(Calendar::query().count().await?, 1);
    assert_eq!(calendar.revision, 1);
    Ok(())
}
