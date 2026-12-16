//! The README's usage example, run as written.

// Integer owner keys; `tests/string_keys.rs` covers the `uuid-keys` / `ulid-keys` builds.
#![cfg(not(any(feature = "uuid-keys", feature = "ulid-keys")))]

mod common;

use laravel::db::{self, Values};
use laravel::model::{create, model};
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use opening_hours_for_rust_laravel::availability::TableBusyPeriodProvider;
use opening_hours_for_rust_laravel::values::LocalDate;
use opening_hours_for_rust_laravel::{HasOpeningHours, OpeningHoursServiceProvider, SoftDeletable, opening_hours};
use serde_json::json;

#[model(table = "clinics", morph = "readme_clinic")]
struct Clinic {
    id: i64,
    #[default]
    name: String,
    timezone: Option<String>,
    created_at: Option<Timestamp>,
    updated_at: Option<Timestamp>,
    deleted_at: Option<Timestamp>,
}

impl HasOpeningHours for Clinic {}
impl SoftDeletable for Clinic {} // or `const DELETED_AT: Option<&'static str> = Some("deleted_at");`

fn create() -> Application {
    common::configure_with(OpeningHoursServiceProvider::new().owner::<Clinic>()).create()
}

#[rustfmt::skip]
#[laravel::test(app = create)]
async fn the_readme_example_works(app: Application) -> laravel::Result<()> {
    app.travel_to(common::at("2026-10-12 10:00"));
    let clinic = create!(Clinic { name: "Vet" }).await?;
    db::table("appointments")
        .insert(Values::new().set("starts_at", "2026-10-12 08:00:00".parse::<laravel::time::civil::DateTime>()?).set("ends_at", "2026-10-12 08:30:00".parse::<laravel::time::civil::DateTime>()?))
        .await?;

    let api = opening_hours().await?;
    api.sync_json(&clinic, &json!({
        "timezone": "Europe/Bratislava",
        "week": {
            "monday": ["08:00-12:00", "13:00-17:00"],
            "friday": ["08:00-15:00"],
            "saturday": ["22:00-03:00"],                              // overnight: ends 03:00 on Sunday
        },
        "exceptions": [{"date": "12-25", "label": "Christmas"}],      // every year, closed
    }), None, None).await?;

    api.exceptions(&clinic, None).closed("2026-10-16", None, Some("Staff training"), false, None).await?;

    let hours = clinic.opening_hours(None).await?;
    assert!(hours.is_open());                                         // right now
    assert_eq!(hours.next_close(None, None).map(|close| close.to_string()).as_deref(), Some("2026-10-12T12:00:00+02:00[Europe/Bratislava]"));
    assert_eq!(hours.for_date(LocalDate::parse("2026-10-12")?).to_text(), "08:00–12:00, 13:00–17:00");
    assert_eq!(hours.for_date(LocalDate::parse("2026-10-16")?).to_text(), "Closed");

    let busy = TableBusyPeriodProvider::new(db::table("appointments")).columns("starts_at", "ends_at")?;

    let slots = hours.availability()
        .with_busy_periods(busy)
        .min_notice(120)?
        .slots(LocalDate::parse("2026-10-12")?, LocalDate::parse("2026-10-16")?)
        .duration(30)?
        .get().await?;                                       // free 30-minute slots
    assert_ne!(slots, [] as [opening_hours_for_rust_laravel::availability::Slot; 0]);
    assert_eq!(slots[0].start.to_string(), "2026-10-12T13:00:00+02:00[Europe/Bratislava]");
    assert!(slots.iter().all(|slot| slot.available));
    Ok(())
}
