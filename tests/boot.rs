//! Boot checks and what leaves the process.

// Integer owner keys; `tests/string_keys.rs` covers the `uuid-keys` / `ulid-keys` builds.
#![cfg(not(any(feature = "uuid-keys", feature = "ulid-keys")))]

mod common;

use common::{clinic, data};
use laravel::testing::prelude::*;
use opening_hours_for_rust_laravel::resources::{CalendarResource, OpeningStatusResource, ResourceOptions};
use opening_hours_for_rust_laravel::{HasOpeningHours, Owners};
use serde_json::json;

#[laravel::test]
async fn the_test_application_boots() {
    common::configure()
        .create()
        .boot()
        .await
        .unwrap_or_else(|error| panic!("{error}"));
}

async fn boot_error(key: &str, value: &str) -> String {
    common::configure()
        .with_env(key, value)
        .create()
        .boot()
        .await
        .err()
        .map_or_default(|error| error.to_string())
}

#[laravel::test]
async fn an_unsupported_key_type_stops_the_boot() {
    let error = boot_error("OPENING_HOURS_KEY_TYPE", "uuid").await;
    assert!(error.contains("OPENING_HOURS_KEY_TYPE"), "{error}");
}

#[laravel::test]
async fn an_invalid_timezone_stops_the_boot() {
    let error = boot_error("OPENING_HOURS_TIMEZONE", "Mars/Olympus").await;
    assert!(error.contains("Mars/Olympus"), "{error}");
}

#[test]
fn an_invalid_setting_stops_the_application() {
    for (key, value) in [
        ("OPENING_HOURS_LIMIT_CALENDARS", "0"),
        ("OPENING_HOURS_MAX_QUERY_DAYS", "abc"),
        ("OPENING_HOURS_FIRST_DAY_OF_WEEK", "funday"),
        ("OPENING_HOURS_API_WEEK_MODE", "sometimes"),
        ("OPENING_HOURS_MATERIALIZE", "maybe"),
        ("OPENING_HOURS_CACHE_TTL", "-5"),
        ("OPENING_HOURS_PRUNE_TRASHED_AFTER_DAYS", "x"),
    ] {
        let built = std::panic::catch_unwind(|| common::configure().with_env(key, value).create());
        assert!(built.is_err(), "{key}={value} built");
    }
}

#[laravel::test(app = common::create)]
async fn the_owners_are_registered(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let owners = laravel::resolve::<Owners>().await?;
    assert!(owners.knows("clinic"));
    assert!(owners.knows("plain_owner"));
    assert!(!owners.knows("ghost"));
    Ok(())
}

#[laravel::test(app = common::create)]
async fn no_class_name_leaves_in_a_resource(_app: Application) -> laravel::Result<()> {
    let clinic = clinic().await?;
    let hours = clinic
        .set_opening_hours(data(&json!({"week": {"monday": ["09:00-10:00"]}})), None, None)
        .await?;
    let calendar = clinic.opening_hours_calendar(None).await?.expect("a calendar");
    let options = ResourceOptions::current().locale("en");
    let stored = CalendarResource::stored(&calendar, &options).await?.to_string();
    let status = OpeningStatusResource::new(&hours)
        .options(options)
        .to_json()?
        .to_string();
    for payload in [stored, status] {
        assert!(!payload.contains("::"), "{payload}");
        assert!(!payload.contains("owner_type"), "{payload}");
    }
    Ok(())
}
