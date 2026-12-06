//! Fleet sweep pins: no panic outside an application, canonical host keys only.

// Integer owner keys; `tests/string_keys.rs` covers the `uuid-keys` / `ulid-keys` builds.
#![cfg(not(any(feature = "uuid-keys", feature = "ulid-keys")))]

mod common;

use common::{clinic, create, data};
use laravel::testing::prelude::*;
use opening_hours_for_rust_laravel::{HasOpeningHours, ModelRef, OpeningHoursError, opening_hours, timezone};
use package_toolkit_for_rust_laravel::app::NoApplication;
use serde_json::json;

#[tokio::test]
async fn the_helper_is_an_error_outside_an_application() {
    let error = opening_hours().await.err().unwrap_or_else(|| panic!("resolved"));
    assert_eq!(error.status(), 500);
    assert!(error.downcast_ref::<NoApplication>().is_some());
}

#[laravel::test(app = create)]
async fn a_non_canonical_owner_key_is_refused(_app: Application) -> laravel::Result<()> {
    let clinic = clinic().await?;
    let id = clinic.id;
    for spelling in [format!("0{id}"), format!("+{id}"), format!(" {id}")] {
        let owner = ModelRef::new("clinic", spelling.as_str());
        let result = opening_hours()
            .await?
            .sync(&owner, data(&json!({"week": {"monday": ["08:00-12:00"]}})), None, None)
            .await;
        assert!(
            matches!(result, Err(OpeningHoursError::UnsupportedKey(_))),
            "{spelling}: {result:?}"
        );
    }
    let canonical = ModelRef::new("clinic", id.to_string().as_str());
    opening_hours()
        .await?
        .sync(
            &canonical,
            data(&json!({"week": {"monday": ["08:00-12:00"]}})),
            None,
            None,
        )
        .await?;
    Ok(())
}

#[laravel::test(app = create)]
async fn show_refuses_a_non_canonical_id(app: Application) -> laravel::Result<()> {
    let id = clinic().await?.id;
    app.command(&format!("opening-hours:show clinic 0{id}"))
        .await
        .assert_exit_code(1);
    app.command(&format!("opening-hours:show clinic {id}"))
        .await
        .assert_successful();
    Ok(())
}

mod rules {
    #![allow(missing_docs)] // Host-style input types.

    use laravel::testing::prelude::*;
    use laravel::validation::Valid;
    use opening_hours_for_rust_laravel::{ValidOpeningHours, ValidTimeRange};
    use serde_json::{Value, json};

    use super::common::configure;

    #[laravel::input]
    #[validate(anyone)]
    pub struct SaveHours {
        #[validate(required, ValidOpeningHours::new())]
        opening_hours: Value,
        #[validate(ValidOpeningHours::new().merging().requiring_timezone())]
        strict: Option<Value>,
        #[validate(ValidTimeRange)]
        lunch: Option<Value>,
    }

    async fn save(Valid(_input): Valid<SaveHours>) -> &'static str {
        "ok"
    }

    fn create() -> Application {
        configure()
            .with_routing(|routing, _| {
                routing.api(|route| {
                    route.post("/hours", save);
                });
            })
            .create()
    }

    #[laravel::test(app = create)]
    async fn the_rule_objects_validate_request_fields(app: Application) -> laravel::Result<()> {
        app.post("/api/hours")
            .json(json!({"opening_hours": {"week": {"monday": ["08:00-12:00"]}}, "lunch": "12:00-13:00"}))
            .await
            .assert_ok();
        app.post("/api/hours")
            .json(json!({"opening_hours": {"week": {"monday": ["08:00-12:00", "09:00-10:00"]}}}))
            .await
            .assert_invalid(&["opening_hours"]);
        app.post("/api/hours")
            .json(json!({"opening_hours": "every day"}))
            .await
            .assert_invalid(&["opening_hours"]);
        app.post("/api/hours")
            .json(json!({"opening_hours": {"week": {}}, "lunch": "13:00-25:00"}))
            .await
            .assert_invalid(&["lunch"]);
        // Overlaps merge, but the timezone is required.
        app.post("/api/hours")
            .json(
                json!({"opening_hours": {"week": {}}, "strict": {"week": {"monday": ["08:00-12:00", "11:00-13:00"]}}}),
            )
            .await
            .assert_invalid(&["strict"]);
        app.post("/api/hours")
            .json(json!({"opening_hours": {"week": {}}, "strict": {"timezone": "Europe/Bratislava", "week": {"monday": ["08:00-12:00", "11:00-13:00"]}}}))
            .await
            .assert_ok();
        Ok(())
    }

    #[test]
    fn messages_give_every_violation() {
        let bag = ValidOpeningHours::new().messages(
            "opening_hours",
            &json!({"week": {"monday": ["12:00-08:00x", "25:00-26:00"]}}),
            Some("en"),
        );
        assert!(bag.len() >= 2, "{bag:?}");
        assert!(bag.keys().all(|key| key.starts_with("opening_hours.")), "{bag:?}");
    }
}

fn app_in_bratislava() -> Application {
    common::create_with(&[("APP_TIMEZONE", "Europe/Bratislava")])
}

fn app_and_package_zones() -> Application {
    common::create_with(&[
        ("APP_TIMEZONE", "Europe/Bratislava"),
        ("OPENING_HOURS_TIMEZONE", "Asia/Tokyo"),
    ])
}

async fn fallback_zone() -> laravel::Result<String> {
    let plain = common::plain().await?;
    plain.set_opening_hours(data(&json!({"week": {}})), None, None).await?;
    Ok(timezone::name(plain.opening_hours(None).await?.timezone()))
}

#[laravel::test(app = app_in_bratislava)]
async fn the_app_timezone_is_the_last_configured_fallback(_app: Application) -> laravel::Result<()> {
    assert_eq!(fallback_zone().await?, "Europe/Bratislava");
    Ok(())
}

#[laravel::test(app = app_and_package_zones)]
async fn the_package_timezone_wins_over_the_app_timezone(_app: Application) -> laravel::Result<()> {
    assert_eq!(fallback_zone().await?, "Asia/Tokyo");
    Ok(())
}

#[laravel::test]
async fn an_invalid_app_timezone_stops_the_boot() {
    let error = common::configure()
        .with_env("APP_TIMEZONE", "Mars/Olympus")
        .create()
        .boot()
        .await
        .err()
        .map_or_default(|error| error.to_string());
    assert!(error.contains("Mars/Olympus"), "{error}");
}
