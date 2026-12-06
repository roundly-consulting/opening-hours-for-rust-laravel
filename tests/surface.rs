//! The factories, the owner trait's arithmetic, the contract's defaults and the fake's reads.

// Integer owner keys; `tests/string_keys.rs` covers the `uuid-keys` / `ulid-keys` builds.
#![cfg(not(any(feature = "uuid-keys", feature = "ulid-keys")))]

mod common;

use std::sync::Arc;

use common::{at, clinic, create, data, r};
use laravel::testing::prelude::*;
use laravel::time::SignedDuration;
use opening_hours_for_rust_laravel::models::{
    Calendar, ExceptionRange, ExceptionRule, Interval, Schedule, ScheduleRange,
};
use opening_hours_for_rust_laravel::{
    HasOpeningHours, OpeningHoursApi, OpeningHoursFake, OpeningHoursManager, iso, opening_hours,
};
use serde_json::json;

#[laravel::test(app = create)]
async fn every_model_has_a_factory(_app: Application) -> laravel::Result<()> {
    let calendar = Calendar::factory().create().await?;
    assert_eq!(calendar.key, "default");
    let schedule = Schedule::factory().create().await?;
    let range = ScheduleRange::factory().create().await?;
    assert_eq!((range.start_minute, range.end_minute), (540, 1020));
    let rule = ExceptionRule::factory().create().await?;
    assert_eq!(rule.starts_on.to_string(), "2026-12-24");
    let exception_range = ExceptionRange::factory().create().await?;
    assert_eq!((exception_range.start_minute, exception_range.end_minute), (600, 720));
    let interval = Interval::factory().create().await?;
    assert_eq!(interval.opens(), common::at_in("2026-09-28 07:00", "UTC"));
    assert!(interval.closes() > interval.opens());
    assert!(schedule.to_data().await?.week.is_empty());
    assert_eq!(rule.window()?.span_days(), Some(1));
    assert!(schedule.window()?.is_none());
    assert!(!schedule.trashed() && !rule.trashed());
    Ok(())
}

#[laravel::test(app = create)]
async fn the_owner_trait_counts_open_days_and_open_time(_app: Application) -> laravel::Result<()> {
    let clinic = clinic().await?;
    clinic
        .set_opening_hours(
            data(&json!({"timezone": "Europe/Bratislava", "week": {"monday": ["09:00-17:00"], "tuesday": ["09:00-17:00"]}})),
            None,
            None,
        )
        .await?;
    let start = at("2026-09-28 16:00");
    assert_eq!(
        iso(&clinic.add_open_days(start, 1, None).await?),
        "2026-09-29T16:00:00+02:00"
    );
    assert_eq!(
        iso(&clinic.add_open_time(start, SignedDuration::from_hours(2), None).await?),
        "2026-09-29T10:00:00+02:00"
    );
    let reference = r(&clinic);
    let api = opening_hours().await?;
    assert_eq!(
        iso(&api.add_open_days(&reference, start, 1, None).await?),
        "2026-09-29T16:00:00+02:00"
    );
    assert!(api.add_open_days(&reference, start, 1, Some("missing")).await.is_err());
    Ok(())
}

#[laravel::test(app = create)]
async fn the_contract_defaults_and_the_fake_reads(app: Application) -> laravel::Result<()> {
    let clinic = clinic().await?;
    let manager = OpeningHoursManager;
    let hours = manager.make(data(&json!({"week": {"monday": ["09:00-10:00"]}})), Some("UTC"))?;
    assert!(hours.is_open_at(common::at_in("2026-09-28 09:30", "UTC")));
    assert!(
        manager
            .validate(&json!({"week": {"funday": []}}), None)
            .has(opening_hours_for_rust_laravel::ViolationCode::UnknownWeekday)
    );
    assert!(manager.validate(&json!({"week": {}}), None).is_empty());
    assert!(
        manager
            .sync_json(&clinic, &json!({"week": "nope"}), None, None)
            .await
            .is_err()
    );
    manager
        .sync_json(&clinic, &json!({"week": {"monday": ["09:00-17:00"]}}), None, None)
        .await?;
    assert_eq!(manager.prune(None, None, false).await?.rows_purged, 0);

    let fake = Arc::new(OpeningHoursFake::default());
    app.swap_as(fake.clone() as Arc<dyn OpeningHoursApi>);
    let api = opening_hours().await?;
    let start = at("2026-09-28 16:00");
    assert!(api.hours(&clinic, None).await?.revision().is_some());
    assert!(api.calendar(&clinic, None).await?.is_some());
    assert_eq!(
        api.add_open_days(&clinic, start, 1, None).await?.timestamp(),
        at("2026-10-05 16:00")
    );
    assert!(
        api.add_open_time(&clinic, start, SignedDuration::from_mins(30), None)
            .await
            .is_ok()
    );
    let header = api.calendar(&clinic, None).await?.expect("a calendar");
    assert_eq!(api.definition_data(&header).await?.schedules.len(), 1);
    manager
        .sync_json(
            &clinic,
            &json!({"exceptions": [{"date": "2026-01-01"}]}),
            Some("old"),
            None,
        )
        .await?;
    app.travel_to(at("2026-09-28 12:00"));
    assert_eq!(api.prune(Some(30), None, false).await?.exceptions_pruned, 1);
    assert_eq!(ExceptionRule::query().filter(ExceptionRule::kept()).count().await?, 1);
    assert_eq!(api.materialize(header.id).await?, 0);
    api.flush_memo().await;
    fake.assert_nothing_written();
    Ok(())
}
