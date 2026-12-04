//! The engine matches the PHP twin's verdicts around every kind of DST transition: the
//! timezone list, the wall-clock boundary rule, and open/closed, navigation and arithmetic on
//! generated calendars (`timezones.json`, `boundaries.json`, `engine.json`).

use std::sync::Arc;

use laravel::time::{SignedDuration, Timestamp, ZonedDateTime};
use opening_hours_for_rust_laravel::data::CalendarData;
use opening_hours_for_rust_laravel::engine::{Definition, WallClock};
use opening_hours_for_rust_laravel::timezone;
use opening_hours_for_rust_laravel::values::LocalDate;
use opening_hours_for_rust_laravel::{OpeningHours, Settings};
use serde_json::{Value, json};

const DIR: &str = env!("CARGO_MANIFEST_DIR");

fn golden(name: &str) -> Value {
    testing_for_rust_laravel::goldens::json(DIR, &format!("contract/{name}"))
}

fn int(value: &Value) -> i64 {
    value.as_i64().unwrap_or_else(|| panic!("not an integer: {value}"))
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_else(|| panic!("not a string: {value}"))
}

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_second(seconds).unwrap_or_else(|error| panic!("{error}"))
}

fn report(failures: &[String]) {
    assert!(
        failures.is_empty(),
        "{} mismatches, first ones:\n{}",
        failures.len(),
        failures.iter().take(15).cloned().collect::<Vec<_>>().join("\n")
    );
}

#[test]
fn timezone_names_are_validated_like_php() {
    for verdict in golden("timezones.json").as_array().into_iter().flatten() {
        let name = text(&verdict[0]);
        assert_eq!(timezone::is_valid(name), verdict[1].as_bool() == Some(true), "[{name}]");
    }
}

#[test]
fn wall_clock_boundaries_match_php() {
    let mut failures = Vec::new();
    for case in golden("boundaries.json").as_array().into_iter().flatten() {
        let zone = text(&case["zone"]);
        let clock = WallClock::of(&timezone::get(zone).unwrap_or_else(|error| panic!("{error}")));
        for row in case["boundaries"].as_array().into_iter().flatten() {
            let (day, minute, expected) = (int(&row[0]), int(&row[1]), int(&row[2]));
            let actual = clock.boundary_at(day, minute);
            if actual != expected {
                failures.push(format!("{zone} boundary({day}, {minute}) = {actual}, PHP {expected}"));
            }
        }
        for row in case["instants"].as_array().into_iter().flatten() {
            let instant = int(&row[0]);
            let actual = json!([
                instant,
                clock.offset_at(instant),
                clock.local_epoch_day(instant),
                clock.local_second_of_day(instant),
                clock.next_transition_after(instant),
            ]);
            if &actual != row {
                failures.push(format!("{zone} instant {instant}: {actual}, PHP {row}"));
            }
        }
    }
    report(&failures);
}

fn relative(instant: Option<ZonedDateTime>, centre: i64) -> Value {
    instant.map_or(Value::Null, |instant| json!(instant.timestamp().as_second() - centre))
}

// One golden walk: splitting it would only scatter the shared failure list.
#[allow(clippy::too_many_lines)]
#[test]
fn engine_verdicts_match_php() {
    let mut failures = Vec::new();
    for case in golden("engine.json").as_array().into_iter().flatten() {
        let zone_name = text(&case["zone"]);
        let date = text(&case["date"]);
        let centre = int(&case["centre"]);
        let zone = timezone::get(zone_name).unwrap_or_else(|error| panic!("{error}"));
        let definition = CalendarData::from_trusted_json(&case["calendar"]).unwrap_or_else(|error| panic!("{error}"));
        let label = format!("{zone_name} {date} {}", case["calendar"]);
        let hours = OpeningHours::from_definition(
            Arc::new(Definition::compile(definition)),
            zone,
            Vec::new(),
            Settings::default(),
        );
        let rel = |instant: Option<ZonedDateTime>| relative(instant, centre);
        let from = centre - 36 * 3600;
        let until = centre + 36 * 3600;

        let mut check = |what: &str, actual: Value, expected: &Value| {
            if &actual != expected {
                failures.push(format!("{label}\n  {what}: {actual}\n  PHP: {expected}"));
            }
        };

        check("always_open", json!(hours.is_always_open()), &case["always_open"]);
        check("always_closed", json!(hours.is_always_closed()), &case["always_closed"]);

        let periods = hours
            .opening_periods_between(at(from), at(until))
            .unwrap_or_else(|error| panic!("{error}"));
        let actual_periods: Vec<Value> = periods
            .iter()
            .map(|period| {
                json!([
                    period.start.timestamp().as_second() - centre,
                    period.end.timestamp().as_second() - centre,
                    period.label,
                    period.source.as_str(),
                    period.capacity,
                ])
            })
            .collect();
        check("periods", json!(actual_periods), &case["periods"]);
        check(
            "open_seconds",
            json!(
                hours
                    .open_seconds_between(at(from), at(until))
                    .unwrap_or_else(|error| panic!("{error}"))
            ),
            &case["open_seconds"],
        );
        check(
            "open_during",
            json!([
                hours
                    .is_open_during(at(centre - 3600), at(centre + 3600))
                    .unwrap_or_default(),
                hours
                    .is_closed_during(at(centre - 3600), at(centre + 3600))
                    .unwrap_or_default(),
            ]),
            &case["open_during"],
        );

        let focus = LocalDate::parse(date).unwrap_or_else(|error| panic!("{error}"));
        let days: Vec<Value> = hours
            .for_period(focus.sub_days(2), focus.add_days(2))
            .unwrap_or_else(|error| panic!("{error}"))
            .iter()
            .map(|day| {
                json!([
                    day.date.map(LocalDate::to_date_string),
                    day.source.as_str(),
                    day.text(",", "-", Some("en"), Some("")),
                ])
            })
            .collect();
        check("days", json!(days), &case["days"]);

        for row in case["instants"].as_array().into_iter().flatten() {
            let offset = int(&row[0]);
            let instant = at(centre + offset);
            let current = hours.current_period(Some(instant)).map(|period| {
                json!([
                    period.start.timestamp().as_second() - centre,
                    period.end.timestamp().as_second() - centre,
                    period.label,
                    period.source.as_str(),
                    period.capacity,
                    period.starts_before_scan,
                    period.ends_after_scan,
                ])
            });
            let actual = json!([
                offset,
                hours.is_open_at(instant),
                current,
                hours
                    .current_range(Some(instant))
                    .map(|range| range.to_string_with("-")),
                rel(hours.next_open(Some(instant), None)),
                rel(hours.next_close(Some(instant), None)),
                rel(hours.previous_open(Some(instant), None)),
                rel(hours.previous_close(Some(instant), None)),
                rel(hours.next_period(Some(instant), None).map(|period| period.start)),
                rel(hours.next_open(Some(instant), Some(1))),
                rel(hours.next_close(Some(instant), Some(1))),
                rel(hours.previous_open(Some(instant), Some(1))),
            ]);
            check(&format!("instant {offset}"), actual, row);
        }

        for row in case["arithmetic"].as_array().into_iter().flatten() {
            let (kind, offset, amount) = (text(&row[0]), int(&row[1]), int(&row[2]));
            let start = at(centre + offset);
            let result = if kind == "days" {
                hours.add_open_days(start, amount)
            } else {
                hours.add_open_time(start, SignedDuration::from_secs(amount))
            };
            let actual = json!([kind, offset, amount, rel(result.ok())]);
            check(&format!("arithmetic {kind} {offset} {amount}"), actual, row);
        }
    }
    report(&failures);
}
