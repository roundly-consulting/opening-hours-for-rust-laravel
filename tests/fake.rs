//! The fake: records writes after the real checks, persists nothing (the PHP `FakeTest`).

// Integer owner keys; `tests/string_keys.rs` covers the `uuid-keys` / `ulid-keys` builds.
#![cfg(not(any(feature = "uuid-keys", feature = "ulid-keys")))]

mod common;

use std::sync::Arc;

use common::{Clinic, at, clinic, clinic_in, create, create_with, data, plain};
use laravel::event;
use laravel::model::create;
use laravel::testing::prelude::*;
use opening_hours_for_rust_laravel::data::{CalendarData, ExceptionData};
use opening_hours_for_rust_laravel::events::{OpeningHoursDeleted, OpeningHoursUpdated};
use opening_hours_for_rust_laravel::models::{Calendar, ExceptionRule};
use opening_hours_for_rust_laravel::{
    HasOpeningHours, OpeningHoursApi, OpeningHoursError, OpeningHoursFake, Recurrence, WriteOperation, opening_hours,
    timezone,
};
use serde_json::json;

fn fake(app: &Application) -> Arc<OpeningHoursFake> {
    let fake = Arc::new(OpeningHoursFake::default());
    app.swap_as(fake.clone() as Arc<dyn OpeningHoursApi>);
    fake
}

async fn revision(clinic: &Clinic) -> laravel::Result<i64> {
    Ok(clinic
        .opening_hours_calendar(None)
        .await?
        .map_or(0, |calendar| calendar.revision))
}

fn panics(assertion: impl FnOnce()) -> String {
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(assertion));
    match caught {
        Ok(()) => panic!("the assertion passed"),
        Err(payload) => payload
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| payload.downcast_ref::<&str>().map(|text| (*text).to_owned()))
            .unwrap_or_default(),
    }
}

#[laravel::test(app = create)]
async fn it_records_writes_without_touching_the_database_or_firing_events(app: Application) -> laravel::Result<()> {
    let clinic = clinic_in("Europe/Bratislava").await?;
    let api = opening_hours().await?;
    api.sync(
        &clinic,
        data(&json!({"week": {"monday": ["09:00-10:00"]}, "exceptions": [{"date": "2026-01-06"}]})),
        None,
        None,
    )
    .await?;
    api.sync(&clinic, data(&json!({})), Some("pickup"), None).await?;
    let rule_id = api.exceptions(&clinic, None).all().await?[0].id.expect("an id");
    let before = revision(&clinic).await?;
    let events = event::fake()
        .only::<OpeningHoursUpdated>()
        .only::<OpeningHoursDeleted>();
    let fake = fake(&app);
    let api = opening_hours().await?;
    let hours = api
        .sync(
            &clinic,
            data(&json!({"week": {"tuesday": ["09:00-10:00"]}})),
            None,
            None,
        )
        .await?;
    let rule = api
        .exceptions(&clinic, None)
        .open("2026-12-31", &["09:00-13:00"], None, Some("NYE"), false, None)
        .await?;
    let yearly = api
        .exceptions(&clinic, Some("pickup"))
        .closed("12-25", None, None, false, None)
        .await?;
    assert!(hours.is_open_at(at("2026-09-29 09:30")));
    assert_eq!(timezone::name(hours.timezone()), "Europe/Bratislava");
    assert_eq!(rule.id, 0);
    assert_eq!(rule.label.as_deref(), Some("NYE"));
    assert_eq!(rule.starts_on.to_string(), "2026-12-31");
    assert_eq!(yearly.recurrence, Recurrence::Yearly);
    assert!(api.exceptions(&clinic, None).remove(rule_id).await?);
    assert!(api.delete(&clinic, None, true).await?);
    assert_eq!(Calendar::query().count().await?, 2);
    assert_eq!(revision(&clinic).await?, before);
    assert_eq!(ExceptionRule::query().count().await?, 1);
    let writes = fake.writes();
    assert_eq!(writes.len(), 5);
    assert_eq!(writes[0].operation, WriteOperation::Sync);
    api.refresh(&clinic, None).await?;
    assert_eq!(revision(&clinic).await?, before);
    events.assert_nothing_dispatched();
    Ok(())
}

#[laravel::test(app = create)]
async fn it_still_validates_what_it_records(app: Application) -> laravel::Result<()> {
    let fake = fake(&app);
    let clinic = clinic().await?;
    let api = opening_hours().await?;
    let overlapping = CalendarData::from_json(
        &json!({"week": {"monday": ["10:00-09:00", "09:30-11:00"]}}),
        &opening_hours_for_rust_laravel::validation::ParseOptions::default(),
    );
    assert!(overlapping.is_err());
    let twice = CalendarData {
        exceptions: vec![
            ExceptionData::make("2026-12-24", None, &[], None, false)?,
            ExceptionData::make("2026-12-24", None, &[], None, false)?,
        ],
        ..CalendarData::default()
    };
    assert!(matches!(
        api.sync(&clinic, twice, None, None).await,
        Err(OpeningHoursError::InvalidOpeningHours { .. })
    ));
    fake.assert_nothing_synced();
    Ok(())
}

#[laravel::test(app = create)]
async fn it_refuses_every_write_the_real_manager_refuses(app: Application) -> laravel::Result<()> {
    let clinic = clinic().await?;
    clinic
        .set_opening_hours(
            data(&json!({"week": {"monday": ["09:00-17:00"]}, "exceptions": [{"date": "2026-12-24"}]})),
            None,
            None,
        )
        .await?;
    let bare = common::clinic().await?;
    let current = revision(&clinic).await?;
    let fake = fake(&app);
    let api = opening_hours().await?;
    let handle = api.exceptions(&clinic, None);
    assert!(
        handle
            .open("2026-12-31", &["09:00-13:00", "10:00-11:00"], None, None, false, None)
            .await
            .is_err()
    );
    assert!(handle.closed("2026-12-24", None, None, false, None).await.is_err());
    assert!(
        handle
            .closed("2026-12-25", None, Some(&"x".repeat(300)), false, None)
            .await
            .is_err()
    );
    let missing = api.exceptions(&bare, None);
    assert!(matches!(
        missing.closed("2026-12-25", None, None, false, None).await,
        Err(OpeningHoursError::CalendarNotFound { .. })
    ));
    assert!(matches!(
        missing.remove(1).await,
        Err(OpeningHoursError::CalendarNotFound { .. })
    ));
    assert!(
        api.sync(&clinic, data(&json!({})), Some("Bad Key!"), None)
            .await
            .is_err()
    );
    let mut unsaved = clinic.clone();
    unsaved.id = 0;
    assert!(matches!(
        api.sync(&unsaved, data(&json!({})), None, None).await,
        Err(OpeningHoursError::OwnerNotPersisted)
    ));
    for expected in [current + 1, 0] {
        assert!(matches!(
            api.sync(&clinic, data(&json!({})), None, Some(expected)).await,
            Err(OpeningHoursError::Stale { .. })
        ));
    }
    let foreign_id = data(&json!({"exceptions": [{"id": 1, "date": "2026-12-24"}]}));
    assert!(api.sync(&bare, foreign_id, None, None).await.is_err());
    let builder = api.edit(&clinic, None).await?.expect_revision(current + 1);
    assert!(matches!(builder.save().await, Err(OpeningHoursError::Stale { .. })));
    fake.assert_nothing_written();
    Ok(())
}

fn create_with_one_calendar() -> Application {
    create_with(&[("OPENING_HOURS_LIMIT_CALENDARS", "1")])
}

#[laravel::test(app = create_with_one_calendar)]
async fn it_enforces_the_calendar_limit_like_the_real_manager(app: Application) -> laravel::Result<()> {
    let clinic = clinic().await?;
    opening_hours()
        .await?
        .sync(&clinic, data(&json!({})), None, None)
        .await?;
    let fake = fake(&app);
    let api = opening_hours().await?;
    assert!(api.sync(&clinic, data(&json!({})), Some("pickup"), None).await.is_err());
    let current = revision(&clinic).await?;
    api.sync(&clinic, data(&json!({})), None, Some(current)).await?;
    fake.assert_synced(&clinic, None);
    Ok(())
}

#[laravel::test(app = create)]
async fn it_returns_false_and_records_nothing_where_there_is_nothing_to_do(app: Application) -> laravel::Result<()> {
    let clinic = clinic().await?;
    let api = opening_hours().await?;
    api.sync(
        &clinic,
        data(&json!({"exceptions": [{"date": "2026-12-24"}]})),
        None,
        None,
    )
    .await?;
    let rule_id = api.exceptions(&clinic, None).all().await?[0].id.expect("an id");
    let foreign = common::clinic().await?;
    api.sync(
        &foreign,
        data(&json!({"exceptions": [{"date": "2026-12-25"}]})),
        None,
        None,
    )
    .await?;
    let foreign_rule = api.exceptions(&foreign, None).all().await?[0].id.expect("an id");
    let bare = common::clinic().await?;
    let mut unsaved = bare.clone();
    unsaved.id = 0;
    let fake = fake(&app);
    let api = opening_hours().await?;
    assert!(!api.exceptions(&clinic, None).remove(999).await?);
    assert!(!api.exceptions(&clinic, None).remove(foreign_rule).await?);
    assert!(!api.delete(&bare, None, false).await?);
    assert!(!api.delete(&unsaved, None, false).await?);
    assert!(!api.delete(&clinic, Some("pickup"), true).await?);
    api.refresh(&bare, None).await?;
    fake.assert_nothing_written();
    assert!(api.exceptions(&clinic, None).remove(rule_id).await?);
    assert!(api.delete(&clinic, None, false).await?);
    api.refresh(&clinic, None).await?;
    fake.assert_exception_removed(&clinic, Some(rule_id), None);
    fake.assert_deleted(&clinic, None, Some(false));
    fake.assert_refreshed(&clinic, None);
    Ok(())
}

#[laravel::test(app = create)]
async fn a_soft_deleted_calendar_is_deleted_only_when_forced(app: Application) -> laravel::Result<()> {
    let clinic = clinic().await?;
    let api = opening_hours().await?;
    api.sync(&clinic, data(&json!({})), None, None).await?;
    api.delete(&clinic, None, false).await?;
    let fake = fake(&app);
    let api = opening_hours().await?;
    assert!(!api.delete(&clinic, None, false).await?);
    assert!(api.delete(&clinic, None, true).await?);
    fake.assert_deleted(&clinic, None, Some(true));
    Ok(())
}

#[laravel::test(app = create)]
async fn reads_stay_on_the_database(app: Application) -> laravel::Result<()> {
    let clinic = clinic().await?;
    opening_hours()
        .await?
        .sync(
            &clinic,
            data(&json!({"exceptions": [{"date": "2026-12-24", "label": "Eve"}]})),
            None,
            None,
        )
        .await?;
    fake(&app);
    let api = opening_hours().await?;
    assert!(api.has(&clinic, None).await?);
    assert_eq!(
        api.exceptions(&clinic, None).all().await?[0].label.as_deref(),
        Some("Eve")
    );
    Ok(())
}

#[laravel::test(app = create)]
async fn the_assertions_see_the_trait_the_builder_and_the_cascade(app: Application) -> laravel::Result<()> {
    let clinic = clinic().await?;
    let other = common::clinic().await?;
    let api = opening_hours().await?;
    api.sync(
        &clinic,
        data(&json!({"exceptions": [{"date": "2026-01-06"}]})),
        None,
        None,
    )
    .await?;
    api.sync(&clinic, data(&json!({})), Some("pickup"), None).await?;
    api.sync(&other, data(&json!({})), None, None).await?;
    let owner = plain().await?;
    create!(Calendar {
        owner_type: "plain_owner",
        owner_id: owner.id,
        key: "default",
    })
    .await?;
    let fake = fake(&app);
    fake.assert_nothing_synced();
    fake.assert_nothing_deleted();
    fake.assert_nothing_refreshed();
    fake.assert_no_exceptions_added();
    fake.assert_no_exceptions_removed();
    assert!(panics(|| fake.assert_synced(&clinic, None)).contains("[default]"));

    clinic
        .set_opening_hours(data(&json!({"week": {"monday": ["09:00-10:00"]}})), None, None)
        .await?;
    clinic
        .edit_opening_hours(Some("pickup"))
        .await?
        .label(Some("Pickup"))
        .save()
        .await?;
    opening_hours()
        .await?
        .edit(&other, None)
        .await?
        .closed("2026-12-24", None, None, false, None)?
        .save()
        .await?;
    fake.assert_synced(&clinic, None);
    fake.assert_synced_with(&clinic, Some("pickup"), |data| data.label.as_deref() == Some("Pickup"));
    fake.assert_synced_with(&other, None, |data| data.exceptions.len() == 1);
    assert!(panics(|| fake.assert_synced(&clinic, Some("reception"))).contains("reception"));
    assert!(panics(|| fake.assert_synced_with(&clinic, Some("pickup"), |_| false)).contains("pickup"));
    assert!(panics(|| fake.assert_nothing_synced()).contains("3 were recorded"));

    owner.clone().delete().await?;
    opening_hours().await?.delete(&clinic, Some("pickup"), false).await?;
    fake.assert_deleted(&owner, None, Some(true));
    fake.assert_deleted(&clinic, Some("pickup"), Some(false));
    fake.assert_deleted(&clinic, Some("pickup"), None);
    assert_eq!(Calendar::query().count().await?, 4);
    panics(|| fake.assert_deleted(&clinic, Some("pickup"), Some(true)));
    panics(|| fake.assert_deleted(&other, None, None));
    panics(|| fake.assert_nothing_deleted());

    opening_hours().await?.refresh(&clinic, None).await?;
    fake.assert_refreshed(&clinic, None);
    panics(|| fake.assert_refreshed(&other, None));
    panics(|| fake.assert_nothing_refreshed());

    let handle = opening_hours().await?.exceptions(&clinic, None);
    handle.closed("2026-12-31", None, Some("NYE"), false, None).await?;
    fake.assert_exception_added(&clinic, None);
    fake.assert_exception_added_with(&clinic, None, |exception| exception.label.as_deref() == Some("NYE"));
    panics(|| fake.assert_exception_added(&other, None));
    panics(|| fake.assert_no_exceptions_added());

    let rule = handle.all().await?[0].id.expect("an id");
    handle.remove(rule).await?;
    fake.assert_exception_removed(&clinic, None, None);
    fake.assert_exception_removed(&clinic, Some(rule), None);
    panics(|| fake.assert_exception_removed(&clinic, Some(rule + 100), None));
    panics(|| fake.assert_no_exceptions_removed());
    panics(|| fake.assert_nothing_written());
    Ok(())
}
