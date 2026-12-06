//! Open-time arithmetic, summaries, week shapes and schema.org output match the PHP twin
//! (`arithmetic.json`).

// Integer owner keys; `tests/string_keys.rs` covers the `uuid-keys` / `ulid-keys` builds.
#![cfg(not(any(feature = "uuid-keys", feature = "ulid-keys")))]

use laravel::time::SignedDuration;
use opening_hours_for_rust_laravel::data::CalendarData;
use opening_hours_for_rust_laravel::values::LocalDate;
use opening_hours_for_rust_laravel::{OpeningHours, easter_sunday, iso};
use serde_json::{Value, json};

mod common;

use common::at;

const DIR: &str = env!("CARGO_MANIFEST_DIR");
const ZONE: &str = "Europe/Bratislava";

fn date(value: &str) -> LocalDate {
    LocalDate::parse(value).unwrap_or_else(|error| panic!("{error}"))
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_else(|| panic!("not a string: {value}"))
}

// One golden walk: splitting it would only scatter the shared fixture reads.
#[allow(clippy::too_many_lines)]
#[test]
fn arithmetic_and_summaries_match_php() {
    let golden = testing_for_rust_laravel::goldens::json(DIR, "contract/arithmetic.json");
    let data = CalendarData::from_trusted_json(&golden["calendar"]).unwrap_or_else(|error| panic!("{error}"));
    let hours = OpeningHours::make(data, Some(ZONE)).unwrap_or_else(|error| panic!("{error}"));
    let now = at("2026-03-20 10:00");
    let summer = at("2026-07-10 12:00");

    assert_eq!(
        hours.definition().to_json(true),
        golden["calendar"],
        "calendar round trip"
    );

    let mut days = Vec::new();
    for count in [1, 2, 3, 10, 40] {
        for local in [
            "2026-03-27 15:00",
            "2026-03-28 02:30",
            "2026-03-29 02:30",
            "2026-10-24 02:30",
            "2026-12-23 23:30",
        ] {
            days.push(json!([
                local,
                count,
                hours.add_open_days(at(local), count).ok().map(|z| iso(&z))
            ]));
        }
    }
    assert_eq!(Value::Array(days), golden["add_open_days"], "add_open_days");

    let mut time = Vec::new();
    for seconds in [60, 3600, 8 * 3600, 30 * 3600] {
        for local in [
            "2026-03-27 16:00",
            "2026-03-27 17:00",
            "2026-07-04 23:00",
            "2026-12-24 11:30",
        ] {
            let result = hours.add_open_time(at(local), SignedDuration::from_secs(seconds));
            time.push(json!([local, seconds, result.ok().map(|z| iso(&z))]));
        }
    }
    assert_eq!(Value::Array(time), golden["add_open_time"], "add_open_time");

    let start = at("2026-03-27 15:00");
    let zero = json!([
        hours.add_open_days(start, 0).ok().map(|z| iso(&z)),
        hours
            .add_open_time(start, SignedDuration::from_secs(-5))
            .ok()
            .map(|z| iso(&z)),
    ]);
    assert_eq!(zero, golden["zero"], "zero");

    let never = OpeningHours::make(CalendarData::default(), Some(ZONE)).unwrap_or_else(|error| panic!("{error}"));
    let failure = never.add_open_days(now, 1).err().map(|error| error.to_string());
    assert_eq!(json!(failure), golden["never_open"], "never_open");

    let weekdays = |days: Vec<opening_hours_for_rust_laravel::Weekday>| -> Value {
        days.into_iter().map(|day| json!(day.as_str())).collect()
    };
    assert_eq!(
        weekdays(hours.regular_closing_days(Some(now))),
        golden["regular_closing_days"]
    );
    assert_eq!(
        weekdays(hours.regular_closing_days(Some(summer))),
        golden["regular_closing_days_summer"]
    );

    let today = hours.local_date(now);
    let closing: Vec<Value> = hours
        .exceptional_closing_dates(Some(today), None)
        .unwrap_or_else(|error| panic!("{error}"))
        .into_iter()
        .map(|day| json!(day.to_date_string()))
        .collect();
    assert_eq!(
        Value::Array(closing),
        golden["exceptional_closing_dates"],
        "exceptional_closing_dates"
    );

    let between: Vec<Value> = hours
        .exceptions_between(date("2026-12-20"), date("2026-12-31"))
        .unwrap_or_else(|error| panic!("{error}"))
        .iter()
        .map(|day| day.to_json(false, Some("en")))
        .collect();
    assert_eq!(
        Value::Array(between),
        golden["exceptions_between"],
        "exceptions_between"
    );

    let week_of: Vec<Value> = hours
        .for_week_of(date("2026-07-08"))
        .iter()
        .map(|day| json!(day.date.map(LocalDate::to_date_string)))
        .collect();
    assert_eq!(Value::Array(week_of), golden["for_week_of"], "for_week_of");

    assert_eq!(
        hours.for_week(Some(now)).to_json(false, Some("en")),
        golden["week"],
        "week"
    );
    assert_eq!(
        hours.for_week(Some(summer)).to_json(true, Some("sk")),
        golden["week_summer"],
        "week_summer"
    );
    let grouped: Vec<Value> = hours
        .for_week(Some(now))
        .grouped(true)
        .iter()
        .map(|group| group.to_json(Some("en")))
        .collect();
    assert_eq!(Value::Array(grouped), golden["grouped"], "grouped");
    let grouped_any: Vec<Value> = hours
        .for_week(Some(now))
        .grouped(false)
        .iter()
        .map(|group| group.to_json(Some("sk")))
        .collect();
    assert_eq!(Value::Array(grouped_any), golden["grouped_any"], "grouped_any");

    assert_eq!(
        json!(hours.to_structured_data(Some(now)).to_json()),
        golden["structured_data"],
        "structured_data"
    );
    assert_eq!(
        json!(hours.to_structured_data(Some(at("2026-12-20 12:00"))).to_json()),
        golden["structured_data_summer"],
        "structured_data_summer"
    );

    let easter: Vec<Value> = (1900..=2200)
        .step_by(7)
        .map(|year| json!(easter_sunday(year).to_date_string()))
        .collect();
    assert_eq!(Value::Array(easter), golden["easter"], "easter");
    assert_eq!(text(&golden["zero"][0]), "2026-03-27T15:00:00+01:00");
}
