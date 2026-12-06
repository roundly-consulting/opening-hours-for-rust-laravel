//! The HTTP resource shapes match the PHP twin byte for byte: status (with an output timezone),
//! the editable calendar, day hours, slots and day texts, in en and sk, with and without meta
//! (`resources.json`).

// Integer owner keys; `tests/string_keys.rs` covers the `uuid-keys` / `ulid-keys` builds.
#![cfg(not(any(feature = "uuid-keys", feature = "ulid-keys")))]

mod common;

use common::at;
use opening_hours_for_rust_laravel::availability::Slot;
use opening_hours_for_rust_laravel::resources::{
    CalendarResource, OpeningStatusResource, ResourceOptions, day_hours_resource, slot_resource,
};
use opening_hours_for_rust_laravel::values::LocalDate;
use opening_hours_for_rust_laravel::{OpeningHours, WeekMode, Weekday};
use serde_json::{Value, json};

const DIR: &str = env!("CARGO_MANIFEST_DIR");

fn ok<T, E: std::fmt::Display>(result: Result<T, E>) -> T {
    result.unwrap_or_else(|error| panic!("{error}"))
}

fn definition() -> Value {
    json!({
        "timezone": "Europe/Bratislava",
        "label": "Clinic",
        "meta": {"floor": 2},
        "week": {
            "monday": [{"from": "08:00", "to": "12:00", "label": "Morning", "capacity": 2, "meta": {"room": "A"}}, "13:00-17:00"],
            "saturday": ["09:00-14:00"],
            "sunday": ["00:00-24:00"],
        },
        "schedules": [{"window": {"from": "12-20", "until": "01-06"}, "priority": 1, "label": "Winter", "week": {"friday": ["22:00-02:00"]}}],
        "exceptions": [
            {"date": "2026-12-24", "label": "Christmas Eve"},
            {"from": "2026-12-27", "until": "2026-12-28", "ranges": ["10:00-12:00"], "label": "Short", "meta": {"note": "x"}},
            {"date": "01-01", "label": "New Year"},
        ],
    })
}

fn compare(failures: &mut Vec<String>, what: &str, actual: &Value, expected: &Value) {
    if actual != expected {
        failures.push(format!("{what}\n  rust: {actual}\n  PHP:  {expected}"));
    }
}

// One golden walk: splitting it would only scatter the shared failure list.
#[allow(clippy::too_many_lines)]
#[test]
fn resources_match_php() {
    let golden = testing_for_rust_laravel::goldens::json(DIR, "contract/resources.json");
    let entries = golden.as_array().cloned().unwrap_or_default();
    assert_eq!(entries.len(), 13);
    let data = common::data(&definition());
    let hours = ok(OpeningHours::make(data.clone(), None));
    let new_york = ok(hours.with_output_timezone("America/New_York"));
    let day_of = |value: &str| ok(LocalDate::parse(value));
    let mut failures = Vec::new();
    let mut index = 0;
    for (locale, meta, mode) in [("en", false, WeekMode::Upcoming), ("sk", true, WeekMode::CalendarWeek)] {
        let options = ResourceOptions {
            expose_meta: meta,
            week_mode: mode,
            locale: Some(locale.to_owned()),
        };
        for local in [
            "2026-12-21 12:00",
            "2026-12-24 08:00",
            "2026-12-25 23:30",
            "2026-03-29 02:30",
            "2026-09-26 12:00",
        ] {
            let expected = &entries[index];
            index += 1;
            assert_eq!(expected["at"], json!(local));
            let status = ok(OpeningStatusResource::new(&hours)
                .at(Some(at(local)))
                .options(options.clone())
                .to_json());
            compare(
                &mut failures,
                &format!("{locale} {local} status"),
                &status,
                &expected["status"],
            );
            let shifted = ok(OpeningStatusResource::new(&new_york)
                .at(Some(at(local)))
                .options(options.clone())
                .to_json());
            compare(
                &mut failures,
                &format!("{locale} {local} status_new_york"),
                &shifted,
                &expected["status_new_york"],
            );
        }
        let expected = &entries[index];
        index += 1;
        compare(
            &mut failures,
            &format!("{locale} calendar"),
            &CalendarResource::of(hours.definition(), &options),
            &expected["calendar"],
        );
        compare(
            &mut failures,
            &format!("{locale} day"),
            &day_hours_resource(&hours.for_date(day_of("2026-12-27")), &options),
            &expected["day"],
        );
        compare(
            &mut failures,
            &format!("{locale} weekday"),
            &day_hours_resource(
                &hours.for_weekday(Weekday::Monday, Some(at("2026-09-26 12:00"))),
                &options,
            ),
            &expected["weekday"],
        );
        let slot = Slot {
            start: hours.instant(at("2026-03-29 01:30").as_second()),
            end: hours.instant(at("2026-03-29 03:30").as_second()),
            available: false,
            remaining_capacity: 0,
            reason: None,
        };
        compare(
            &mut failures,
            &format!("{locale} slot"),
            &slot_resource(&slot),
            &expected["slot"],
        );
        let texts = json!([
            hours.for_date(day_of("2026-12-24")).text(", ", "–", Some(locale), None),
            hours
                .for_weekday(Weekday::Sunday, None)
                .text(", ", "–", Some(locale), None),
            hours
                .for_weekday(Weekday::Monday, None)
                .text(" / ", "-", Some(locale), None),
            hours
                .for_date(day_of("2026-12-24"))
                .text(", ", "–", Some(locale), Some("")),
        ]);
        compare(
            &mut failures,
            &format!("{locale} day_texts"),
            &texts,
            &expected["day_texts"],
        );
    }
    let last = &entries[index];
    compare(&mut failures, "canonical", &data.to_json(true), &last["canonical"]);
    compare(
        &mut failures,
        "canonical_no_meta",
        &data.to_json(false),
        &last["canonical_no_meta"],
    );
    assert!(
        failures.is_empty(),
        "{} mismatches:\n{}",
        failures.len(),
        failures.iter().take(6).cloned().collect::<Vec<_>>().join("\n")
    );
}
