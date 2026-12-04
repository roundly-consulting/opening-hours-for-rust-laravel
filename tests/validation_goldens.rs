//! Parsing and validation match the PHP twin: codes, paths, params, en/sk messages, merged
//! ranges, the week-array format, path labels and single-range parsing (`validation.json`).

use opening_hours_for_rust_laravel::Violation;
use opening_hours_for_rust_laravel::validation::{CalendarParser, ParseOptions, PathLabel, WeekArrayParser};
use serde_json::{Value, json};

const DIR: &str = env!("CARGO_MANIFEST_DIR");

fn golden() -> Value {
    testing_for_rust_laravel::goldens::json(DIR, "contract/validation.json")
}

fn decode(input: &Value) -> Value {
    serde_json::from_str(input.as_str().unwrap_or_else(|| panic!("not a string: {input}")))
        .unwrap_or_else(|error| panic!("{error}"))
}

fn render(violation: &Violation) -> Value {
    let mut json = violation.to_json();
    if let Some(map) = json.as_object_mut() {
        map.insert("en".to_owned(), json!(violation.message(Some("en"), None)));
        map.insert("sk".to_owned(), json!(violation.message(Some("sk"), None)));
    }
    json
}

fn rendered(violations: &[Violation]) -> Value {
    violations.iter().map(render).collect()
}

/// PHP encodes an empty array as `[]`.
fn php_array(map: serde_json::Map<String, Value>) -> Value {
    if map.is_empty() { json!([]) } else { Value::Object(map) }
}

fn compare(failures: &mut Vec<String>, what: &str, actual: &Value, expected: &Value) {
    if actual != expected {
        failures.push(format!("{what}\n  rust: {actual}\n  PHP:  {expected}"));
    }
}

fn report(failures: &[String]) {
    assert!(
        failures.is_empty(),
        "{} mismatches:\n{}",
        failures.len(),
        failures.iter().take(10).cloned().collect::<Vec<_>>().join("\n")
    );
}

#[test]
fn canonical_definitions_validate_like_php() {
    let golden = golden();
    let cases = golden["canonical"].as_array().cloned().unwrap_or_default();
    assert_eq!(cases.len(), 53);
    let mut failures = Vec::new();
    for case in &cases {
        let input = case["input"].as_str().unwrap_or_default();
        let options = if input == "[]" {
            ParseOptions::default().requiring_timezone()
        } else {
            ParseOptions::default()
        };
        let result = CalendarParser::parse(&decode(&case["input"]), &options);
        let actual = json!({
            "input": input,
            "valid": result.is_valid(),
            "data": result.data.as_ref().map(|data| data.to_json(true)),
            "violations": rendered(result.violations.all()),
            "messages": php_array(result.violations.to_messages("hours", Some("en"))),
        });
        compare(&mut failures, input, &actual, case);
    }
    report(&failures);
}

#[test]
fn overlapping_ranges_merge_like_php() {
    let golden = golden();
    let mut failures = Vec::new();
    for case in golden["merged"].as_array().into_iter().flatten() {
        let input = case["input"].as_str().unwrap_or_default();
        let result = CalendarParser::parse(&decode(&case["input"]), &ParseOptions::default().merging());
        let actual = json!({
            "input": input,
            "valid": result.is_valid(),
            "data": result.data.as_ref().map(|data| data.to_json(true)),
            "violations": rendered(result.violations.all()),
        });
        compare(&mut failures, input, &actual, case);
    }
    report(&failures);
}

#[test]
fn week_arrays_parse_like_php() {
    let golden = golden();
    let mut failures = Vec::new();
    for (index, case) in golden["week_arrays"].as_array().into_iter().flatten().enumerate() {
        let input = case["input"].as_str().unwrap_or_default();
        let options = if index == 3 {
            ParseOptions::default().merging()
        } else {
            ParseOptions::default()
        };
        let result = WeekArrayParser::parse(&decode(&case["input"]), &options);
        let actual = json!({
            "input": input,
            "merge": options.merge_overlapping,
            "valid": result.is_valid(),
            "data": result.data.as_ref().map(|data| data.to_json(true)),
            "violations": rendered(result.violations.all()),
        });
        compare(&mut failures, input, &actual, case);
    }
    report(&failures);
}

#[test]
fn paths_are_labelled_like_php() {
    let golden = golden();
    let mut failures = Vec::new();
    for row in golden["path_labels"].as_array().into_iter().flatten() {
        let path = row[0].as_str().unwrap_or_default();
        let actual = json!([
            path,
            PathLabel::label(path, Some("en")),
            PathLabel::label(path, Some("sk"))
        ]);
        compare(&mut failures, path, &actual, row);
    }
    report(&failures);
}

#[test]
fn single_ranges_parse_like_php() {
    let golden = golden();
    let mut failures = Vec::new();
    for case in golden["ranges"].as_array().into_iter().flatten() {
        let (range, violations) = CalendarParser::parse_range(&case["input"], "lunch", &ParseOptions::default());
        let subjects: Vec<Value> = violations
            .all()
            .iter()
            .map(|violation| {
                let relative = violation
                    .path
                    .get("lunch".len()..)
                    .unwrap_or_default()
                    .trim_start_matches('.');
                let subject = PathLabel::for_range("Lunch", relative, Some("en"));
                json!(violation.message(Some("en"), Some(&subject)))
            })
            .collect();
        let actual = json!({
            "input": case["input"],
            "range": range.map(|range| range.to_json(true)),
            "violations": rendered(violations.all()),
            "subjects": subjects,
        });
        compare(&mut failures, &case["input"].to_string(), &actual, case);
    }
    report(&failures);
}
