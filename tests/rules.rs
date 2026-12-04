//! The validation rule functions and the editor-facing messages (the PHP
//! `ValidationRulesTest`). Every message names its locale, so no test depends on another's.

use opening_hours_for_rust_laravel::rules::{valid_opening_hours, valid_time_range};
use opening_hours_for_rust_laravel::validation::{CalendarParser, ParseOptions, PathLabel, WeekArrayParser};
use serde_json::{Value, json};

fn first(bag: &serde_json::Map<String, Value>, key: &str) -> String {
    bag.get(key)
        .and_then(|messages| messages.get(0))
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("no message for {key}: {bag:?}"))
        .to_owned()
}

#[test]
fn it_reports_nested_error_keys_with_translated_messages() {
    let value = json!({"schedules": [{"week": {"monday": ["09:00-12:00", "11:00-13:00", "9:00-10:00"]}}]});
    let bag = valid_opening_hours("opening_hours", &value, &ParseOptions::default(), None, Some("en"));
    let mut keys: Vec<&String> = bag.keys().collect();
    keys.sort();
    assert_eq!(
        keys,
        [
            "opening_hours.schedules.0.week.monday.1",
            "opening_hours.schedules.0.week.monday.2"
        ]
    );
    assert_eq!(
        first(&bag, "opening_hours.schedules.0.week.monday.1"),
        "Schedule 1, Monday, range 2 (11:00–13:00) overlaps Schedule 1, Monday, range 1 (09:00–12:00)."
    );
}

#[test]
fn it_translates_messages_into_slovak() {
    let value = json!({"week": {"monday": ["12:00-12:00"]}});
    let bag = valid_opening_hours("hours", &value, &ParseOptions::default(), None, Some("sk"));
    assert_eq!(
        first(&bag, "hours.week.monday.0"),
        "Pondelok, 1. interval: 12:00-12:00 je prázdny interval; začína a končí v rovnakom čase."
    );
}

#[test]
fn it_passes_a_valid_payload_and_honours_its_options() {
    let ok = json!({"timezone": "UTC", "week": {"monday": ["09:00-12:00", "11:00-13:00"]}});
    let options = ParseOptions::default().merging().requiring_timezone();
    assert!(valid_opening_hours("h", &ok, &options, None, Some("en")).is_empty());
    let missing = valid_opening_hours(
        "h",
        &json!({"week": {}}),
        &ParseOptions::default().requiring_timezone(),
        None,
        Some("en"),
    );
    assert_eq!(missing.keys().collect::<Vec<_>>(), ["h.timezone"]);
}

#[test]
fn it_fails_a_non_object_payload_on_the_attribute_itself() {
    let bag = valid_opening_hours("h", &json!("nope"), &ParseOptions::default(), None, Some("en"));
    assert_eq!(first(&bag, "h"), "H: missing or not in the expected format.");
    let bag = valid_opening_hours(
        "h",
        &json!({"timezone": "x"}),
        &ParseOptions::default(),
        None,
        Some("en"),
    );
    assert_eq!(
        first(&bag, "h.timezone"),
        "Time zone: “x” is not a valid IANA time zone (e.g. Europe/Bratislava)."
    );
}

#[test]
fn it_names_every_problem_the_way_an_editor_sees_it() {
    let payload = json!({
        "timezone": "+02:00",
        "week": {
            "monday": ["08:00-12:00", "11:00-13:00"],
            "tuesday": ["25:00-26:00"],
            "wednesday": ["09:00-09:00"],
            "friday": ["22:00-03:00"],
            "saturday": ["01:00-02:00"],
            "funday": ["10:00-11:00"],
        },
        "exceptions": [{"date": "2026-02-30", "label": "Nope"}],
    });
    let violations = CalendarParser::parse(&payload, &ParseOptions::default()).violations;
    let messages = |locale: &str| -> Vec<(String, String)> {
        violations
            .iter()
            .map(|violation| (violation.path.clone(), violation.message(Some(locale), None)))
            .collect()
    };
    let pairs = |rows: &[(&str, &str)]| -> Vec<(String, String)> {
        rows.iter()
            .map(|(path, text)| ((*path).to_owned(), (*text).to_owned()))
            .collect()
    };
    assert_eq!(
        messages("en"),
        pairs(&[
            (
                "timezone",
                "Time zone: “+02:00” is not a valid IANA time zone (e.g. Europe/Bratislava)."
            ),
            (
                "week.tuesday.0",
                "Tuesday, range 1: “25:00” is not a valid time; use HH:MM between 00:00 and 24:00."
            ),
            (
                "week.wednesday.0",
                "Wednesday, range 1: 09:00-09:00 is empty; it starts and ends at the same time."
            ),
            (
                "week.funday",
                "Weekly hours: “funday” is not a weekday; use monday to sunday."
            ),
            (
                "exceptions.0.date",
                "Exception 1 (date): “2026-02-30” is not a real date; use YYYY-MM-DD."
            ),
            (
                "week.monday.1",
                "Monday, range 2 (11:00–13:00) overlaps Monday, range 1 (08:00–12:00)."
            ),
            (
                "week.saturday.0",
                "Saturday, range 1 (01:00–02:00) overlaps Friday, range 1 (22:00–03:00)."
            ),
        ])
    );
    assert_eq!(
        messages("sk"),
        pairs(&[
            (
                "timezone",
                "Časové pásmo: „+02:00“ nie je platné časové pásmo IANA (napr. Europe/Bratislava)."
            ),
            (
                "week.tuesday.0",
                "Utorok, 1. interval: „25:00“ nie je platný čas; použite HH:MM od 00:00 do 24:00."
            ),
            (
                "week.wednesday.0",
                "Streda, 1. interval: 09:00-09:00 je prázdny interval; začína a končí v rovnakom čase."
            ),
            (
                "week.funday",
                "Týždenné hodiny: „funday“ nie je deň v týždni; použite monday až sunday."
            ),
            (
                "exceptions.0.date",
                "Výnimka 1 (dátum): „2026-02-30“ nie je skutočný dátum; použite RRRR-MM-DD."
            ),
            (
                "week.monday.1",
                "Pondelok, 2. interval (11:00–13:00): prekrýva sa s iným intervalom – Pondelok, 1. interval (08:00–12:00)."
            ),
            (
                "week.saturday.0",
                "Sobota, 1. interval (01:00–02:00): prekrýva sa s iným intervalom – Piatok, 1. interval (22:00–03:00)."
            ),
        ])
    );
}

#[test]
fn it_names_a_single_range_after_its_form_field() {
    assert_eq!(
        valid_time_range("lunch", &json!({"from": "12:00", "to": "25:00"}), None, Some("en")),
        ["Lunch (end time): “25:00” is not a valid time; use HH:MM between 00:00 and 24:00."]
    );
    assert_eq!(
        valid_time_range("r", &json!("12:00-12:00"), Some("lunch break"), Some("en")),
        ["Lunch break: 12:00-12:00 is empty; it starts and ends at the same time."]
    );
    assert_eq!(
        valid_time_range("r", &json!("12:00-13:00"), None, Some("en")),
        [] as [std::string::String; 0]
    );
    assert_eq!(PathLabel::for_range("Obed", "from", Some("sk")), "Obed (čas začiatku)");
}

#[test]
fn week_array_overlaps_point_at_the_legacy_keys() {
    let parsed = WeekArrayParser::parse(
        &json!({"exceptions": {"2026-12-24": ["10:00-12:00", "11:00-13:00"]}}),
        &ParseOptions::default(),
    );
    let violation = parsed.violations.iter().next().expect("an overlap").clone();
    assert_eq!(violation.path, "exceptions.2026-12-24.1");
    assert_eq!(
        violation.param("other"),
        Some(&opening_hours_for_rust_laravel::validation::Param::Text(
            "exceptions.2026-12-24.0".to_owned()
        ))
    );
    assert_eq!(
        violation.message(Some("en"), None),
        "Exception 2026-12-24, range 2 (11:00–13:00) overlaps Exception 2026-12-24, range 1 (10:00–12:00)."
    );
}
