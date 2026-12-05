//! The fluent calendar and schedule builders (the PHP `CalendarBuilderTest`).

use opening_hours_for_rust_laravel::builders::{CalendarBuilder, ScheduleBuilder};
use opening_hours_for_rust_laravel::data::{CalendarData, ScheduleData, WeekData};
use opening_hours_for_rust_laravel::validation::ParseOptions;
use opening_hours_for_rust_laravel::values::{DateWindow, LocalDate, MonthDay, TimeRange, YearlyWindow};
use opening_hours_for_rust_laravel::{OpeningHoursError, ViolationCode, Weekday, timezone};
use serde_json::{Value, json};

type Result<T = ()> = std::result::Result<T, OpeningHoursError>;

fn parse(input: &Value) -> CalendarData {
    CalendarData::from_json(input, &ParseOptions::default()).unwrap_or_else(|error| panic!("{error}"))
}

fn date(value: &str) -> LocalDate {
    LocalDate::parse(value).unwrap_or_else(|error| panic!("{error}"))
}

fn texts(ranges: &[TimeRange]) -> Vec<String> {
    ranges.iter().map(|range| range.to_string_with("-")).collect()
}

#[test]
fn it_builds_the_same_definition_as_the_equivalent_json() -> Result {
    let built = CalendarBuilder::new()
        .timezone(Some("Europe/Bratislava"))
        .label(Some("Reception"))
        .meta(Some(json!({"a": 1})))
        .base_schedule(|week| {
            Ok(week
                .weekdays(&["08:00-12:00", "13:00-17:00"])?
                .saturday(&["09:00-12:00"])?
                .closed_on(&[Weekday::Sunday]))
        })?
        .schedule(|week| {
            week.label(Some("Summer"))
                .yearly("07-01", "08-31")?
                .priority(10)
                .weekdays(&["07:00-14:00"])
        })?
        .closed("2026-12-24", Some("2026-12-26"), Some("Christmas"), false, None)?
        .closed_yearly("01-01", None, Some("New Year"), None)?
        .exception("2026-10-17", None, &["10:00-12:00"], Some("Short day"), false, None)?
        .to_data();
    let both = ["08:00-12:00", "13:00-17:00"];
    let summer = ["07:00-14:00"];
    let expected = parse(&json!({
        "timezone": "Europe/Bratislava",
        "label": "Reception",
        "meta": {"a": 1},
        "schedules": [
            {"week": {"monday": both, "tuesday": both, "wednesday": both, "thursday": both, "friday": both, "saturday": ["09:00-12:00"]}},
            {"label": "Summer", "priority": 10, "window": {"from": "07-01", "until": "08-31"},
             "week": {"monday": summer, "tuesday": summer, "wednesday": summer, "thursday": summer, "friday": summer}},
        ],
        "exceptions": [
            {"from": "2026-12-24", "until": "2026-12-26", "label": "Christmas"},
            {"date": "01-01", "label": "New Year"},
            {"date": "2026-10-17", "ranges": ["10:00-12:00"], "label": "Short day"},
        ],
    }));
    assert_eq!(built.to_json(true), expected.to_json(true));
    Ok(())
}

#[test]
fn it_replaces_the_base_schedule_but_adds_seasonal_ones() -> Result {
    let seeded = parse(&json!({"schedules": [{"id": 7, "week": {"monday": ["09:00-10:00"]}}]}));
    let mut december = ScheduleData::new(WeekData::default());
    december.window = Some(DateWindow::Yearly(YearlyWindow::new(
        MonthDay::parse("12-01")?,
        MonthDay::parse("12-31")?,
    )));
    let data = CalendarBuilder::from_data(&seeded)
        .base_schedule(|week| week.every_day(&["10:00-11:00"]))?
        .schedule_with(december)
        .schedule(|week| {
            Ok(week
                .between(date("2027-01-01"), date("2027-01-31"))
                .weekend(&["10:00-12:00"])?
                .meta(Some(json!({"x": 1})))
                .label(Some("Jan")))
        })?
        .to_data();
    assert_eq!(data.schedules.len(), 3);
    assert_eq!(data.schedules[0].id, Some(7));
    assert_eq!(texts(data.schedules[0].week.day(Weekday::Sunday)), ["10:00-11:00"]);
    assert_eq!(
        data.schedules[2].window.as_ref().map(DateWindow::to_json),
        Some(json!({"from": "2027-01-01", "until": "2027-01-31", "recurrence": "none"}))
    );
    assert_eq!(data.schedules[2].week.day(Weekday::Saturday).len(), 1);
    assert_eq!(data.schedules[2].meta, Some(json!({"x": 1})));
    Ok(())
}

#[test]
fn a_base_schedule_closure_edits_the_existing_base() -> Result {
    let seeded = parse(&json!({"schedules": [
        {"id": 7, "label": "Regular", "priority": 5, "meta": {"k": "v"}, "week": {"monday": ["09:00-17:00"], "sunday": ["10:00-12:00"]}},
        {"id": 8, "label": "Summer", "window": {"from": "07-01", "until": "08-31"}, "week": {"monday": ["07:00-14:00"]}},
    ]}));
    let data = CalendarBuilder::from_data(&seeded)
        .base_schedule(|week| Ok(week.saturday(&["09:00-12:00"])?.closed_on(&[Weekday::Sunday])))?
        .to_data();
    let base = data.base_schedule().expect("a base schedule");
    assert_eq!(base.id, Some(7));
    assert_eq!(
        (base.label.as_deref(), base.priority, base.meta.clone()),
        (Some("Regular"), 5, Some(json!({"k": "v"})))
    );
    assert_eq!(texts(base.week.day(Weekday::Monday)), ["09:00-17:00"]);
    assert_eq!(texts(base.week.day(Weekday::Saturday)), ["09:00-12:00"]);
    assert_eq!(base.week.day(Weekday::Sunday), []);
    let replaced = CalendarBuilder::from_data(&seeded)
        .base_schedule_with(ScheduleData::new(WeekData::default()))
        .to_data();
    assert_eq!(replaced.schedules.len(), 2);
    assert!(replaced.base_schedule().is_some_and(|base| base.week.is_empty()));
    Ok(())
}

#[test]
fn every_schedule_builder_shortcut_works() -> Result {
    let schedule = ScheduleBuilder::new()
        .monday(&["08:00-09:00"])?
        .tuesday(&["08:00-09:00"])?
        .wednesday(&["08:00-09:00"])?
        .thursday(&["08:00-09:00"])?
        .friday(&["08:00-09:00"])?
        .saturday(&["08:00-09:00"])?
        .sunday(&["08:00-09:00"])?
        .open_24_hours(&[Weekday::Sunday])
        .days(&[Weekday::Monday, Weekday::Tuesday], &["10:00-11:00"])?
        .day_ranges(&[Weekday::Wednesday], &[TimeRange::parse("12:00-13:00")?])
        .from(date("2026-11-01"))
        .until(date("2026-12-31"))
        .id(Some(3))
        .to_data()?;
    assert!(schedule.week.day(Weekday::Sunday)[0].is_all_day());
    assert_eq!(texts(schedule.week.day(Weekday::Monday)), ["10:00-11:00"]);
    assert_eq!(texts(schedule.week.day(Weekday::Wednesday)), ["12:00-13:00"]);
    assert_eq!(
        schedule.window.as_ref().map(DateWindow::to_json),
        Some(json!({"from": "2026-11-01", "until": "2026-12-31", "recurrence": "none"}))
    );
    assert_eq!(schedule.id, Some(3));
    assert!(
        ScheduleBuilder::from_data(&schedule)
            .without_window()
            .to_data()?
            .is_base()
    );
    assert_eq!(
        ScheduleBuilder::from_data(&schedule)
            .to_data()?
            .window
            .as_ref()
            .map(DateWindow::to_json),
        schedule.window.as_ref().map(DateWindow::to_json)
    );
    assert!(ScheduleBuilder::new().monday(&["nope"]).is_err());
    assert!(ScheduleBuilder::new().yearly("13-01", "12-31").is_err());
    assert!(
        ScheduleBuilder::new()
            .between(date("2026-02-01"), date("2026-01-01"))
            .to_data()
            .is_err()
    );
    Ok(())
}

#[test]
fn it_removes_schedules_and_exceptions_by_id_and_rejects_unknown_ids() -> Result {
    let seeded = parse(&json!({
        "schedules": [{"id": 1, "week": {}}, {"id": 2, "window": {"from": "2026-01-01"}, "week": {}}],
        "exceptions": [{"id": 5, "date": "2026-01-01"}, {"id": 6, "date": "2026-01-02"}],
    }));
    let builder = CalendarBuilder::from_data(&seeded);
    let data = builder.clone().remove_schedule(2)?.remove_exception(5)?.to_data();
    assert_eq!((data.schedules.len(), data.exceptions.len()), (1, 1));
    let empty = builder.clone().without_schedules().without_exceptions().to_data();
    assert!(empty.schedules.is_empty() && empty.exceptions.is_empty());
    for error in [
        builder.clone().remove_exception(99).expect_err("unknown"),
        builder.remove_schedule(99).expect_err("unknown"),
    ] {
        assert_eq!(
            error.violations().first().map(|violation| violation.code),
            Some(ViolationCode::UnknownId)
        );
    }
    Ok(())
}

#[tokio::test]
async fn it_reports_violations_and_refuses_to_build_an_invalid_definition() -> Result {
    let builder = CalendarBuilder::new().base_schedule(|week| week.monday(&["09:00-12:00", "11:00-13:00"]))?;
    assert!(builder.violations().has(ViolationCode::Overlap));
    assert!(builder.build().is_err());
    assert!(builder.save().await.is_err());
    let merged = builder.merge_overlapping(true).build()?;
    assert_eq!(
        merged.for_date(date("2026-09-28")).text(", ", "-", Some("en"), None),
        "09:00-13:00"
    );
    Ok(())
}

#[tokio::test]
async fn it_builds_an_in_memory_calendar_detached_from_any_owner() -> Result {
    let hours = CalendarBuilder::new()
        .timezone(Some("Europe/Bratislava"))
        .base_schedule_with(ScheduleBuilder::new().monday(&["09:00-12:00"])?.to_data()?)
        .exception("2026-09-28", None, &["10:00-11:00"], None, false, None)?
        .exception("12-24", Some("12-26"), &[], None, true, None)?
        .expect_revision(3)
        .ignore_concurrent_changes()
        .save()
        .await?;
    assert_eq!(timezone::name(hours.timezone()), "Europe/Bratislava");
    assert_eq!(
        hours.for_date(date("2026-09-28")).text(", ", "-", Some("en"), None),
        "10:00-11:00"
    );
    assert!(hours.for_date(date("2026-12-25")).is_closed());
    Ok(())
}
