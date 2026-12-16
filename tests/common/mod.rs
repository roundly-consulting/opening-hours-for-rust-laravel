//! Shared test helpers: wall-time parsing like Carbon, host owner fixtures (a soft-deleting
//! `Clinic` with a timezone hook, a `HolidayClinic` with an Easter Monday provider, a plain
//! owner) and the test application.
#![allow(dead_code)]

use std::sync::Arc;

use laravel::foundation::ApplicationBuilder;
use laravel::model::{create, model};
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use laravel::time::civil::DateTime;
use laravel::time::tz::{self, AmbiguousOffset};
use opening_hours_for_rust_laravel::data::CalendarData;
use opening_hours_for_rust_laravel::validation::ParseOptions;
use opening_hours_for_rust_laravel::{
    DynamicExceptionProvider, EasterOffsetProvider, HasOpeningHours, OpeningHoursServiceProvider, SoftDeletable,
};
use package_toolkit_for_rust_laravel::reference::ModelRef;
use serde_json::Value;

laravel::db::migrations!(fn fixture_migrations = "tests/migrations");

pub const DIR: &str = env!("CARGO_MANIFEST_DIR");

/// A local wall time in `zone`, read the way Carbon parses it: a time in a DST gap moves
/// forward, a repeated time takes its second (standard-time) occurrence.
pub fn at_in(local: &str, zone: &str) -> Timestamp {
    let wall: DateTime = local.parse().unwrap_or_else(|error| panic!("{local}: {error}"));
    let zone = tz::db().get(zone).unwrap_or_else(|error| panic!("{error}"));
    let ambiguous = zone.to_ambiguous_timestamp(wall);
    let result = match ambiguous.offset() {
        AmbiguousOffset::Fold { .. } => ambiguous.later(),
        _ => ambiguous.compatible(),
    };
    result.unwrap_or_else(|error| panic!("{error}"))
}

/// A local wall time in Bratislava.
pub fn at(local: &str) -> Timestamp {
    at_in(local, "Europe/Bratislava")
}

/// A definition from its canonical JSON.
pub fn data(json: &Value) -> CalendarData {
    CalendarData::from_json(json, &ParseOptions::default()).unwrap_or_else(|error| panic!("{error}"))
}

#[model(morph = "clinic")]
pub struct Clinic {
    pub id: i64,
    #[default]
    pub name: String,
    pub timezone: Option<String>,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
    pub deleted_at: Option<Timestamp>,
}

impl SoftDeletable for Clinic {
    const DELETED_AT: Option<&'static str> = Some("deleted_at");
}

impl HasOpeningHours for Clinic {
    fn opening_hours_timezone(&self) -> Option<String> {
        self.timezone.clone()
    }
}

#[model(table = "clinics", morph = "holiday_clinic")]
pub struct HolidayClinic {
    pub id: i64,
    #[default]
    pub name: String,
    pub timezone: Option<String>,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
    pub deleted_at: Option<Timestamp>,
}

impl SoftDeletable for HolidayClinic {}

impl HasOpeningHours for HolidayClinic {
    fn opening_hours_dynamic_exceptions(&self) -> Vec<Arc<dyn DynamicExceptionProvider>> {
        vec![Arc::new(EasterOffsetProvider::new(1).labelled("Easter Monday"))]
    }
}

#[model(morph = "plain_owner")]
pub struct PlainOwner {
    pub id: i64,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
}

impl HasOpeningHours for PlainOwner {}
impl SoftDeletable for PlainOwner {}

pub fn on_sqlite() -> bool {
    std::env::var("DB_CONNECTION").map_or(true, |connection| connection == "sqlite")
}

pub fn provider() -> OpeningHoursServiceProvider {
    OpeningHoursServiceProvider::new()
        .owner::<Clinic>()
        .owner::<HolidayClinic>()
        .owner::<PlainOwner>()
}

pub fn configure() -> ApplicationBuilder {
    configure_with(provider())
}

pub fn configure_with(provider: OpeningHoursServiceProvider) -> ApplicationBuilder {
    testing_for_rust_laravel::app::configure(DIR, provider)
        .with_envs([
            (
                "DB_CONNECTION",
                std::env::var("DB_CONNECTION").unwrap_or_else(|_| "sqlite".to_owned()),
            ),
            (
                "DATABASE_URL",
                std::env::var("DATABASE_URL").unwrap_or_else(|_| "sqlite::memory:".to_owned()),
            ),
        ])
        .with_migrations(fixture_migrations())
        .refresh_database()
}

pub fn create() -> Application {
    configure().create()
}

/// Settings for one test, as `OPENING_HOURS_*` env pairs.
pub fn create_with(envs: &[(&str, &str)]) -> Application {
    configure()
        .with_envs(envs.iter().map(|(key, value)| ((*key).to_owned(), (*value).to_owned())))
        .create()
}

pub fn r<M: laravel::model::Model<Key = i64>>(model: &M) -> ModelRef {
    ModelRef::new(M::META.morph, *M::META.key.get(model))
}

pub async fn clinic() -> laravel::Result<Clinic> {
    create!(Clinic { name: "Vet" }).await
}

pub async fn clinic_in(timezone: &str) -> laravel::Result<Clinic> {
    create!(Clinic {
        name: "Vet",
        timezone: Some(timezone.to_owned())
    })
    .await
}

pub async fn plain() -> laravel::Result<PlainOwner> {
    create!(PlainOwner {}).await
}
