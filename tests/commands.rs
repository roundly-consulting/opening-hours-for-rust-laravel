//! The `opening-hours:*` commands (the PHP `CommandsTest`).

// Integer owner keys; `tests/string_keys.rs` covers the `uuid-keys` / `ulid-keys` builds.
#![cfg(not(any(feature = "uuid-keys", feature = "ulid-keys")))]

mod common;

use common::{at, at_in, clinic, clinic_in, create, create_with, data};
use laravel::testing::prelude::*;
use opening_hours_for_rust_laravel::HasOpeningHours;
use opening_hours_for_rust_laravel::models::ExceptionRule;
use serde_json::json;

#[laravel::test(app = create)]
async fn show_prints_the_status_and_coming_days(app: Application) -> laravel::Result<()> {
    let clinic = clinic_in("Europe/Bratislava").await?;
    clinic
        .set_opening_hours(
            data(&json!({"week": {"monday": ["08:00-12:00"]}, "exceptions": [{"date": "2026-12-24", "label": "Eve"}]})),
            None,
            None,
        )
        .await?;
    let id = clinic.id;
    app.command(&format!(
        "opening-hours:show clinic {id} --at=2026-09-28T10:00:00+02:00 --days=2"
    ))
    .await
    .assert_successful()
    .assert_error_output_contains("Open until 2026-09-28 12:00 (Europe/Bratislava)")
    .assert_output_contains("2026-09-28")
    .assert_output_contains("Monday")
    .assert_output_contains("08:00–12:00")
    .assert_output_contains("2026-09-29")
    .assert_output_contains("Closed");
    app.command(&format!(
        "opening-hours:show clinic {id} --at=2026-09-28T13:00:00+02:00 --date=2026-12-24 --days=1"
    ))
    .await
    .assert_successful()
    .assert_error_output_contains("Closed, opens 2026-10-05 08:00")
    .assert_output_contains("Thursday")
    .assert_output_contains("exception")
    .assert_output_contains("Eve");
    app.command(&format!(
        "opening-hours:show clinic {id} --at=2026-09-28 --calendar=pickup"
    ))
    .await
    .assert_successful()
    .assert_error_output_contains("Closed (Europe/Bratislava)");
    Ok(())
}

#[laravel::test(app = create)]
async fn show_rejects_unknown_owners(app: Application) -> laravel::Result<()> {
    app.command("opening-hours:show nope 1")
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("nope");
    app.command("opening-hours:show clinic 999")
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("999");
    app.command("opening-hours:show clinic abc").await.assert_exit_code(1);
    Ok(())
}

async fn two_exceptions() -> laravel::Result<()> {
    let clinic = clinic().await?;
    clinic
        .set_opening_hours(
            data(&json!({"exceptions": [{"date": "2026-01-01"}, {"date": "2026-12-24"}]})),
            None,
            None,
        )
        .await?;
    Ok(())
}

#[laravel::test(app = create)]
async fn prune_takes_options_and_refuses_invalid_ones(app: Application) -> laravel::Result<()> {
    app.travel_to(at("2026-09-26 12:00"));
    two_exceptions().await?;
    app.command("opening-hours:prune")
        .await
        .assert_successful()
        .assert_error_output_contains("Nothing to prune");
    app.command("opening-hours:prune --exceptions-after-days=30 --dry-run")
        .await
        .assert_successful()
        .assert_error_output_contains("Would prune 1 past exception(s)");
    app.command("opening-hours:prune --exceptions-after-days=abc")
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("--exceptions-after-days must be a whole number of days");
    app.command("opening-hours:prune --trashed-after-days=-5")
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("--trashed-after-days must be a whole number of days");
    app.command("opening-hours:prune --trashed-after-days=36501")
        .await
        .assert_exit_code(1);
    assert_eq!(ExceptionRule::query().count().await?, 2);
    Ok(())
}

fn create_with_prune_defaults() -> Application {
    create_with(&[
        ("OPENING_HOURS_PRUNE_EXCEPTIONS_AFTER_DAYS", "30"),
        ("OPENING_HOURS_PRUNE_TRASHED_AFTER_DAYS", "365"),
    ])
}

#[laravel::test(app = create_with_prune_defaults)]
async fn prune_falls_back_to_the_configured_days(app: Application) -> laravel::Result<()> {
    app.travel_to(at("2026-09-26 12:00"));
    two_exceptions().await?;
    app.command("opening-hours:prune")
        .await
        .assert_successful()
        .assert_error_output_contains("Pruned 1 past exception(s) and 0 soft-deleted row(s).");
    assert_eq!(ExceptionRule::query().filter(ExceptionRule::kept()).count().await?, 1);
    Ok(())
}

fn create_with_blank_prune() -> Application {
    create_with(&[
        ("OPENING_HOURS_PRUNE_EXCEPTIONS_AFTER_DAYS", "  "),
        ("OPENING_HOURS_PRUNE_TRASHED_AFTER_DAYS", ""),
    ])
}

#[laravel::test(app = create_with_blank_prune)]
async fn a_blank_prune_setting_is_off(app: Application) -> laravel::Result<()> {
    app.command("opening-hours:prune")
        .await
        .assert_successful()
        .assert_error_output_contains("Nothing to prune");
    Ok(())
}

#[laravel::test(app = create)]
async fn prune_keeps_an_exception_still_in_effect_west_of_utc(app: Application) -> laravel::Result<()> {
    // 02:00 UTC on Wednesday is still Tuesday 22:00 in New York.
    app.travel_to(at_in("2026-10-07 02:00", "UTC"));
    let clinic = clinic_in("America/New_York").await?;
    clinic
        .set_opening_hours(
            data(&json!({"week": {"tuesday": ["09:00-23:00"]}, "exceptions": [{"date": "2026-10-06"}]})),
            None,
            None,
        )
        .await?;
    app.command("opening-hours:prune --exceptions-after-days=0")
        .await
        .assert_successful();
    assert_eq!(ExceptionRule::query().filter(ExceptionRule::kept()).count().await?, 1);
    assert!(!clinic.opening_hours(None).await?.is_open());
    Ok(())
}

fn in_bratislava() -> Application {
    create_with(&[("APP_TIMEZONE", "Europe/Bratislava")])
}

/// `--at` without an offset is a wall time in the app timezone, as PHP's `CarbonImmutable::parse`
/// reads it.
#[laravel::test(app = in_bratislava)]
async fn show_reads_an_offset_less_at_in_the_app_timezone(app: Application) -> laravel::Result<()> {
    let clinic = clinic_in("Europe/Bratislava").await?;
    clinic
        .set_opening_hours(data(&json!({"week": {"monday": ["08:00-11:00"]}})), None, None)
        .await?;
    let id = clinic.id;
    app.command(&format!("opening-hours:show clinic {id} --at=2026-09-28T10:30:00"))
        .await
        .assert_successful()
        .assert_error_output_contains("Open until 2026-09-28 11:00");
    Ok(())
}
