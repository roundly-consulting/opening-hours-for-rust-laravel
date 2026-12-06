//! Availability matches the PHP twin: checks with capacity, buffers, notice and horizon, slot
//! grids across DST, the next available slot and free periods (`availability.json`).

// Integer owner keys; `tests/string_keys.rs` covers the `uuid-keys` / `ulid-keys` builds.
#![cfg(not(any(feature = "uuid-keys", feature = "ulid-keys")))]

use opening_hours_for_rust_laravel::availability::{Availability, BusyPeriod, Slot};
use opening_hours_for_rust_laravel::data::CalendarData;
use opening_hours_for_rust_laravel::validation::ParseOptions;
use opening_hours_for_rust_laravel::values::{LocalDate, Period};
use opening_hours_for_rust_laravel::{OpeningHours, iso};
use serde_json::{Value, json};

mod common;

use common::{at, at_in};

const DIR: &str = env!("CARGO_MANIFEST_DIR");
const ZONE: &str = "Europe/Bratislava";

type Variant = fn(Availability) -> Availability;

fn date(value: &str) -> LocalDate {
    LocalDate::parse(value).unwrap_or_else(|error| panic!("{error}"))
}

fn ok<T, E: std::fmt::Display>(result: Result<T, E>) -> T {
    result.unwrap_or_else(|error| panic!("{error}"))
}

fn hours(definition: &Value, zone: &str) -> OpeningHours {
    let data = ok(CalendarData::from_json(definition, &ParseOptions::default()));
    ok(OpeningHours::make(data, Some(zone)))
}

fn slots(list: &[Slot]) -> Value {
    list.iter().map(Slot::to_json).collect()
}

fn periods(list: &[Period]) -> Value {
    list.iter()
        .map(|period| ok(serde_json::to_value(period.to_json())))
        .collect()
}

fn compare(failures: &mut Vec<String>, what: &str, actual: &Value, expected: &Value) {
    if actual != expected {
        failures.push(format!("{what}\n  rust: {actual}\n  PHP:  {expected}"));
    }
}

// One golden walk: splitting it would only scatter the shared failure list.
#[allow(clippy::too_many_lines)]
async fn office(failures: &mut Vec<String>, scenarios: &[Value]) {
    let office = hours(
        &json!({
            "week": {
                "monday": [{"from": "09:00", "to": "12:00", "capacity": 2}, "13:00-17:00"],
                "tuesday": ["09:00-17:00"],
                "saturday": ["22:00-02:00"],
                "sunday": ["02:30-04:30"],
            },
            "exceptions": [{"date": "2026-03-31", "label": "Closed"}],
        }),
        ZONE,
    );
    let busy = vec![
        ok(BusyPeriod::new(at("2026-03-30 09:00"), at("2026-03-30 10:00"))),
        ok(BusyPeriod::make(
            at("2026-03-30 09:30"),
            at("2026-03-30 11:00"),
            1,
            Some("b".to_owned()),
        )),
        ok(BusyPeriod::make(
            at("2026-03-30 14:00"),
            at("2026-03-30 15:00"),
            2,
            Some("c".to_owned()),
        )),
        ok(BusyPeriod::new(at("2026-03-29 01:00"), at("2026-03-29 03:15"))),
    ];
    let variants: [(&str, Variant); 5] = [
        ("plain", |a| a),
        ("capacity3", |a| ok(a.capacity(3))),
        ("buffers", |a| ok(a.buffers(15, 30, true))),
        ("buffers_outside", |a| ok(a.buffers(30, 45, false))),
        ("notice_horizon", |a| ok(ok(a.min_notice(90)).horizon(Some(1)))),
    ];
    let checks = [
        ("2026-03-30 09:00", "2026-03-30 09:30", 1),
        ("2026-03-30 10:00", "2026-03-30 11:00", 1),
        ("2026-03-30 11:00", "2026-03-30 12:00", 1),
        ("2026-03-30 11:00", "2026-03-30 12:00", 2),
        ("2026-03-30 11:30", "2026-03-30 13:30", 1),
        ("2026-03-30 14:00", "2026-03-30 14:30", 1),
        ("2026-03-30 16:30", "2026-03-30 17:00", 1),
        ("2026-03-28 23:00", "2026-03-29 01:30", 1),
        ("2026-03-29 01:00", "2026-03-29 03:30", 1),
        ("2026-03-27 10:00", "2026-03-27 11:00", 1),
        ("2026-03-28 08:30", "2026-03-28 09:00", 1),
        ("2026-03-31 10:00", "2026-03-31 11:00", 1),
        ("2026-04-06 09:00", "2026-04-06 10:00", 1),
        ("2026-03-30 10:00", "2026-03-30 10:00", 1),
    ];
    for (index, (name, variant)) in variants.into_iter().enumerate() {
        let availability = variant(
            office
                .availability()
                .with_busy_list(busy.clone())
                .at(at("2026-03-28 08:00")),
        );
        let expected = &scenarios[index];
        assert_eq!(expected["variant"], json!(name));
        let mut rows = Vec::new();
        for (start, end, weight) in checks {
            let result = ok(availability.check(at(start), at(end), weight).await);
            rows.push(json!([
                start,
                end,
                weight,
                result.available,
                result
                    .reason
                    .map(opening_hours_for_rust_laravel::UnavailableReason::as_str),
                result.remaining_capacity,
                result.conflict.as_ref().and_then(|conflict| conflict.reference.clone()),
                result
                    .conflict
                    .as_ref()
                    .map(|conflict| iso(&office.instant(conflict.start.as_second()))),
                result.message(Some("sk")),
            ]));
        }
        compare(
            failures,
            &format!("{name} checks"),
            &Value::Array(rows),
            &expected["checks"],
        );

        let list = ok(
            ok(ok(availability.slots(date("2026-03-28"), date("2026-03-30")).duration(60)).step(Some(30)))
                .include_unavailable(true)
                .get()
                .await,
        );
        compare(failures, &format!("{name} slots"), &slots(&list), &expected["slots"]);

        let query = availability.slots(at("2026-03-30 08:10"), at("2026-03-30 18:00"));
        let query = ok(ok(ok(ok(ok(query.duration(45)).step(Some(20))).align_to(Some(15), 5)).weight(1)).limit(10));
        compare(
            failures,
            &format!("{name} slots_aligned"),
            &slots(&ok(query.get().await)),
            &expected["slots_aligned"],
        );

        let first = ok(
            ok(availability.slots(date("2026-03-30"), date("2026-04-06")).duration(120))
                .first()
                .await,
        );
        compare(
            failures,
            &format!("{name} first"),
            &json!(first.map(|slot| slot.to_json())),
            &expected["first"],
        );

        let next = ok(availability.next_available_slot(60, None, None, 1).await);
        compare(
            failures,
            &format!("{name} next"),
            &json!(next.map(|slot| slot.to_json())),
            &expected["next"],
        );

        let next_after = ok(availability
            .next_available_slot(90, Some(at("2026-03-30 16:00")), Some(30), 1)
            .await);
        compare(
            failures,
            &format!("{name} next_after"),
            &json!(next_after.map(|slot| slot.to_json())),
            &expected["next_after"],
        );

        let free = ok(availability
            .free_periods(date("2026-03-28"), date("2026-03-30"), 1)
            .await);
        compare(failures, &format!("{name} free"), &periods(&free), &expected["free"]);
        let free2 = ok(availability
            .free_periods(date("2026-03-30"), date("2026-03-30"), 2)
            .await);
        compare(
            failures,
            &format!("{name} free_weight2"),
            &periods(&free2),
            &expected["free_weight2"],
        );
    }
}

async fn dst(failures: &mut Vec<String>, scenarios: &[Value]) {
    let cases = [
        ("Europe/Bratislava", "2026-03-29"),
        ("Europe/Bratislava", "2026-10-25"),
        ("Australia/Lord_Howe", "2026-10-04"),
        ("Australia/Lord_Howe", "2026-04-05"),
        ("America/Santiago", "2026-09-06"),
    ];
    for (index, (zone, day)) in cases.into_iter().enumerate() {
        let expected = &scenarios[5 + index];
        assert_eq!(expected["calendar"], json!(zone));
        let all_day = hours(
            &json!({"week": {
                "monday": ["00:00-24:00"], "tuesday": ["00:00-24:00"], "wednesday": ["00:00-24:00"],
                "thursday": ["00:00-24:00"], "friday": ["00:00-24:00"], "saturday": ["23:30-24:00", "00:00-23:00"],
                "sunday": ["00:00-24:00"],
            }}),
            zone,
        );
        let availability = all_day.availability().at(at_in("2026-01-01 00:00", "UTC"));
        let focus = date(day);
        let label = format!("{zone} {day}");

        let grid60 = ok(ok(availability.slots(focus, focus).duration(60)).get().await);
        compare(
            failures,
            &format!("{label} grid60"),
            &slots(&grid60),
            &expected["grid60"],
        );

        let grid100 = ok(
            ok(ok(availability.slots(focus.sub_days(1), focus).duration(30)).step(Some(100)))
                .get()
                .await,
        );
        compare(
            failures,
            &format!("{label} grid100"),
            &slots(&grid100),
            &expected["grid100"],
        );

        let anchored = ok(
            ok(ok(ok(availability.slots(focus, focus).duration(30)).align_to(Some(30), 15)).limit(60))
                .get()
                .await,
        );
        compare(
            failures,
            &format!("{label} anchored"),
            &slots(&anchored),
            &expected["anchored"],
        );

        let rental = ok(
            ok(ok(availability.slots(focus.sub_days(1), focus).duration(1800)).step(Some(720)))
                .get()
                .await,
        );
        compare(
            failures,
            &format!("{label} rental"),
            &slots(&rental),
            &expected["rental"],
        );

        let next = ok(availability
            .next_available_slot(45, Some(at_in(&format!("{day} 01:50"), zone)), None, 1)
            .await);
        compare(
            failures,
            &format!("{label} next"),
            &json!(next.map(|slot| slot.to_json())),
            &expected["next"],
        );
    }
}

#[tokio::test]
async fn availability_matches_php() {
    let golden = testing_for_rust_laravel::goldens::json(DIR, "contract/availability.json");
    let scenarios = golden.as_array().cloned().unwrap_or_default();
    assert_eq!(scenarios.len(), 10);
    let mut failures = Vec::new();
    office(&mut failures, &scenarios).await;
    dst(&mut failures, &scenarios).await;
    assert!(
        failures.is_empty(),
        "{} mismatches:\n{}",
        failures.len(),
        failures.iter().take(8).cloned().collect::<Vec<_>>().join("\n")
    );
}
