//! Calendar owners keyed by UUID or ULID (`OPENING_HOURS_KEY_TYPE=uuid|ulid`), built with the
//! `uuid-keys` / `ulid-keys` feature: `cargo test --features sqlite,uuid-keys --test string_keys`.
//! The PHP twin's string-keyed `opening-hours.key_type`.

#![cfg(any(feature = "uuid-keys", feature = "ulid-keys"))]

use laravel::model::{create, model};
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use opening_hours_for_rust_laravel::actions::MaterializeIntervals;
use opening_hours_for_rust_laravel::data::CalendarData;
use opening_hours_for_rust_laravel::models::{Calendar, Interval};
use opening_hours_for_rust_laravel::validation::ParseOptions;
use opening_hours_for_rust_laravel::values::LocalDate;
use opening_hours_for_rust_laravel::{
    HasOpeningHours, HostKey, ModelRef, OpeningHoursError, OpeningHoursServiceProvider, RefKey, SoftDeletable,
    host_key_type, open_at_condition, opening_hours,
};
use serde_json::json;

laravel::db::migrations!(fn string_migrations = "tests/string_migrations");

/// A calendar owner keyed by UUID or ULID.
#[model(table = "shops", morph = "shop")]
pub struct Shop {
    /// The key.
    pub id: HostKey,
    /// The name.
    pub name: String,
    /// When it was created.
    pub created_at: Option<Timestamp>,
    /// When it last changed.
    pub updated_at: Option<Timestamp>,
}

impl SoftDeletable for Shop {}

impl HasOpeningHours for Shop {
    fn opening_hours_timezone(&self) -> Option<String> {
        Some("Europe/Bratislava".to_owned())
    }
}

fn new_key() -> HostKey {
    #[cfg(feature = "uuid-keys")]
    {
        laravel::str::uuid7()
    }
    #[cfg(feature = "ulid-keys")]
    {
        laravel::str::ulid()
    }
}

fn configure(key_type: &str) -> laravel::foundation::ApplicationBuilder {
    let connection = std::env::var("DB_CONNECTION").unwrap_or_else(|_| "sqlite".to_owned());
    let url = std::env::var("DATABASE_URL").unwrap_or_else(|_| "sqlite::memory:".to_owned());
    testing_for_rust_laravel::app::configure(
        env!("CARGO_MANIFEST_DIR"),
        OpeningHoursServiceProvider::new().owner::<Shop>(),
    )
    .with_envs([
        ("DB_CONNECTION".to_owned(), connection),
        ("DATABASE_URL".to_owned(), url),
        ("OPENING_HOURS_KEY_TYPE".to_owned(), key_type.to_owned()),
    ])
    .with_migrations(string_migrations())
    .refresh_database()
}

fn keyed() -> Application {
    configure(host_key_type()).create()
}

fn week() -> CalendarData {
    CalendarData::from_json(&json!({"week": {"monday": ["08:00-12:00"]}}), &ParseOptions::default())
        .unwrap_or_else(|error| panic!("{error}"))
}

/// Monday 2026-09-28 10:00 in Bratislava.
fn monday_morning() -> Timestamp {
    "2026-09-28T08:00:00Z".parse().unwrap_or_else(|error| panic!("{error}"))
}

fn date(value: &str) -> LocalDate {
    LocalDate::parse(value).unwrap_or_else(|error| panic!("{error}"))
}

async fn shop(name: &str) -> laravel::Result<Shop> {
    create!(Shop {
        id: new_key(),
        name: name
    })
    .await
}

#[laravel::test(app = keyed)]
async fn string_keyed_owners_keep_and_answer_calendars(app: Application) -> laravel::Result<()> {
    app.travel_to(monday_morning());
    let open = shop("open").await?;
    let reference = ModelRef::of(&open);
    assert!(matches!(reference.id, RefKey::String(_)));
    open.set_opening_hours(week(), None, None).await?;
    assert!(open.has_opening_hours(None).await?);
    assert!(open.opening_hours(None).await?.is_open_at(monday_morning()));
    let calendar = open.opening_hours_calendar(None).await?.unwrap();
    assert_eq!(calendar.owner_id, open.id);

    // The same calendar through a bare reference, and refreshed intervals carry the key.
    let hours = opening_hours().await?.hours(&reference, None).await?;
    assert_eq!(
        MaterializeIntervals
            .execute(&calendar, &hours, date("2026-09-28"), date("2026-09-29"))
            .await?,
        1
    );
    let interval = Interval::query().first().await?.unwrap();
    assert_eq!((interval.owner_type.as_str(), interval.owner_id), ("shop", open.id));

    // The scope correlates on the owner's string key.
    let closed = shop("closed").await?;
    let found: Vec<Shop> = Shop::query()
        .filter(open_at_condition::<Shop>(monday_morning(), None)?)
        .get()
        .await?;
    assert_eq!(found.iter().map(|shop| shop.id).collect::<Vec<_>>(), vec![open.id]);
    assert!(!closed.has_opening_hours(None).await?);

    // The show command loads the owner by its string key.
    app.command(&format!(
        "opening-hours:show shop {} --at=2026-09-28T10:00:00+02:00 --days=1",
        open.id
    ))
    .await
    .assert_successful();

    // A permanent delete takes the calendars along.
    open.delete().await?;
    assert_eq!(Calendar::query().count().await?, 0);
    Ok(())
}

#[laravel::test(app = keyed)]
async fn keys_this_build_does_not_store_are_refused(app: Application) -> laravel::Result<()> {
    let open = shop("open").await?;
    // A spelling the build doesn't store: an upper-case UUID, a mixed-case ULID.
    let other_case = if host_key_type() == "uuid" {
        open.id.to_string().to_uppercase()
    } else {
        let lower = open.id.to_string();
        format!("{}{}", &lower[..13], lower[13..].to_uppercase())
    };
    for owner in [ModelRef::new("shop", 5_i64), ModelRef::new("shop", other_case.as_str())] {
        let result = opening_hours().await?.sync(&owner, week(), None, None).await;
        assert!(
            matches!(result, Err(OpeningHoursError::UnsupportedKey(_))),
            "{result:?}"
        );
        let expected = if host_key_type() == "uuid" { "UUID" } else { "ULID" };
        let message = result.err().map_or_default(|error| error.to_string());
        assert!(message.starts_with(&format!("Only {expected} owner keys")), "{message}");
        assert!(!opening_hours().await?.has(&owner, None).await?);
    }
    assert_eq!(Calendar::query().count().await?, 0);
    app.command(&format!("opening-hours:show shop {other_case}"))
        .await
        .assert_failed();
    Ok(())
}

#[laravel::test]
async fn a_key_type_other_than_the_build_stores_stops_the_boot() {
    let error = configure("bigint")
        .create()
        .boot()
        .await
        .err()
        .map_or_default(|error| error.to_string());
    assert!(error.contains("OPENING_HOURS_KEY_TYPE"), "{error}");
    assert!(error.contains(host_key_type()), "{error}");
    let booted = configure(&format!(" {} ", host_key_type().to_uppercase()))
        .create()
        .boot()
        .await;
    assert!(booted.is_ok(), "{:?}", booted.err().map(|error| error.to_string()));
}

/// Q28: a ULID owner key is bound and stored lower case, as PHP's `HasUlids` writes it, so a
/// calendar PHP wrote is found however the caller spells the key.
#[cfg(feature = "ulid-keys")]
#[laravel::test(app = keyed)]
async fn ulid_owner_keys_are_stored_and_matched_lower_case(_app: Application) -> laravel::Result<()> {
    let open = shop("open").await?;
    let upper = ModelRef::new("shop", open.id.to_string().to_uppercase());
    let lower = ModelRef::new("shop", open.id.to_string().to_lowercase());
    opening_hours().await?.sync(&upper, week(), None, None).await?;
    let stored: Vec<String> = laravel::db::table("opening_hours_calendars")
        .select(["owner_id"])
        .pluck("owner_id")
        .await?;
    assert_eq!(stored, vec![open.id.to_string().to_lowercase()]);
    assert!(opening_hours().await?.has(&lower, None).await?);
    assert!(opening_hours().await?.has(&upper, None).await?);
    Ok(())
}
