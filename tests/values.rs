//! Value objects, error messages and the busy-period sources, beyond what the goldens pin.

// Integer owner keys; `tests/string_keys.rs` covers the `uuid-keys` / `ulid-keys` builds.
#![cfg(not(any(feature = "uuid-keys", feature = "ulid-keys")))]

mod common;

use common::at;
use laravel::time::Timestamp;
use opening_hours_for_rust_laravel::availability::{
    ArrayBusyPeriodProvider, BusyPeriod, BusyPeriodProvider, ClosureBusyPeriodProvider, CompositeBusyPeriodProvider,
    NullBusyPeriodProvider,
};
use opening_hours_for_rust_laravel::validation::{Param, ViolationList};
use opening_hours_for_rust_laravel::values::{
    AbsoluteWindow, DateWindow, LocalDate, MonthDay, Time, TimeRange, YearlyWindow,
};
use opening_hours_for_rust_laravel::{OpeningHours, OpeningHoursError, Recurrence, Violation, ViolationCode, Weekday};
use serde_json::json;

type Result<T = ()> = std::result::Result<T, OpeningHoursError>;

fn date(value: &str) -> LocalDate {
    LocalDate::parse(value).unwrap_or_else(|error| panic!("{error}"))
}

fn hours(definition: &serde_json::Value) -> OpeningHours {
    OpeningHours::make(common::data(definition), Some("Europe/Bratislava")).unwrap_or_else(|error| panic!("{error}"))
}

#[test]
fn times_and_ranges() -> Result {
    let nine = Time::parse("09:30")?;
    assert_eq!(
        (nine.minutes(), nine.hours(), nine.minute(), nine.format()),
        (570, 9, 30, "09:30".to_owned())
    );
    assert_eq!(nine.to_string(), "09:30");
    assert!(Time::end_of_day().is_midnight_end() && !Time::midnight().is_midnight_end());
    assert!(Time::is_valid("24:00") && !Time::is_valid("24:01") && !Time::is_valid("9:30"));
    assert!(Time::new(1441).is_err() && Time::parse("ab:cd").is_err());

    let range = TimeRange::from_minutes(1320, 120)?
        .labelled("Night")
        .with_capacity(3)?
        .with_meta(json!({"a": 1}));
    assert!(range.is_overnight() && !range.is_all_day());
    assert_eq!((range.duration_minutes(), range.end_offset_minutes()), (240, 1560));
    assert_eq!(range.to_string(), "22:00–02:00");
    assert_eq!(
        range.to_json(true),
        json!({"from": "22:00", "to": "02:00", "label": "Night", "capacity": 3, "meta": {"a": 1}})
    );
    assert!(
        range.equals(
            &TimeRange::parse("22:00-02:00")?
                .labelled("Night")
                .with_capacity(3)?
                .with_meta(json!({"a": 1}))
        )
    );
    assert!(TimeRange::all_day().is_all_day());
    assert!(matches!(
        TimeRange::all_day().with_capacity(0),
        Err(OpeningHoursError::InvalidCapacity { capacity: 0 })
    ));
    for bad in ["10:00", "10:00-10:00", "24:00-01:00", "10:00-25:00"] {
        assert!(TimeRange::parse(bad).is_err(), "{bad}");
    }
    Ok(())
}

#[test]
fn dates_and_month_days() -> Result {
    let leap = LocalDate::new(2028, 2, 29)?;
    assert!(leap.is_leap_year() && LocalDate::leap(2000) && !LocalDate::leap(1900));
    assert!(LocalDate::new(2026, 2, 29).is_err() && LocalDate::parse("1899-12-31").is_err());
    assert_eq!(leap.to_string(), "2028-02-29");
    assert_eq!("2028-02-29".parse::<LocalDate>()?, leap);
    assert_eq!(LocalDate::from_epoch_day(leap.to_epoch_day()), leap);
    assert_eq!(LocalDate::from_civil(laravel::time::civil::date(2028, 2, 29)), leap);
    assert_eq!(LocalDate::from(laravel::time::civil::date(2028, 2, 29)), leap);
    assert_eq!(
        leap.to_civil().map(|civil| civil.to_string()).as_deref(),
        Some("2028-02-29")
    );
    assert_eq!(leap.add_days(1).sub_days(2), date("2028-02-28"));
    assert_eq!(
        (leap.weekday(), leap.month(), leap.day(), leap.year()),
        (Weekday::Tuesday, 2, 29, 2028)
    );
    assert_eq!(date("2028-03-10").diff_in_days(leap), -10);
    assert!(leap.is_before(date("2028-03-01")) && leap.is_after(date("2028-02-01")));
    assert!(leap < date("2028-03-01"));
    assert!(!LocalDate::is_valid("2026-02-30") && LocalDate::is_valid("2026-02-28"));

    let feb29 = MonthDay::new(2, 29)?;
    assert_eq!(leap.month_day(), feb29);
    assert!(!feb29.exists_in(2026) && feb29.exists_in(2028));
    assert_eq!(feb29.to_date_in(2026, false), date("2026-03-01"));
    assert_eq!(feb29.to_date_in(2026, true), date("2026-02-28"));
    assert_eq!((feb29.month(), feb29.day(), feb29.day_of_leap_year()), (2, 29, 60));
    assert_eq!(
        (feb29.to_month_day_string(), feb29.to_string()),
        ("02-29".to_owned(), "02-29".to_owned())
    );
    assert!(MonthDay::new(2, 30).is_err() && !MonthDay::is_valid("13-01") && MonthDay::parse("x").is_err());
    Ok(())
}

#[test]
fn windows() -> Result {
    let absolute = AbsoluteWindow::new(Some(date("2026-12-24")), Some(date("2026-12-26")))?;
    assert!(absolute.contains(date("2026-12-25")) && !absolute.contains(date("2026-12-27")));
    assert_eq!(absolute.span_days(), Some(3));
    assert!(!absolute.is_unbounded());
    let open = AbsoluteWindow::new(Some(date("2026-01-01")), None)?;
    assert!(!open.is_unbounded() && open.span_days().is_none());
    assert!(AbsoluteWindow::new(None, None)?.is_unbounded());
    assert!(AbsoluteWindow::new(Some(date("2026-02-01")), Some(date("2026-01-01"))).is_err());
    assert_eq!(AbsoluteWindow::single(date("2026-12-24")).span_days(), Some(1));

    let winter = YearlyWindow::new(MonthDay::parse("12-20")?, MonthDay::parse("01-06")?);
    assert!(winter.wraps() && winter.contains(date("2027-01-02")) && !winter.contains(date("2026-07-01")));
    assert_eq!(winter.span_days(), 18);
    assert_eq!(YearlyWindow::single(MonthDay::parse("12-25")?).span_days(), 1);

    let (a, b) = (DateWindow::from(absolute), DateWindow::from(winter));
    assert!(a.overlaps(&b) && b.overlaps(&a));
    assert!(!a.overlaps(&DateWindow::from(AbsoluteWindow::single(date("2027-03-01")))));
    assert_eq!((a.recurrence(), b.recurrence()), (Recurrence::None, Recurrence::Yearly));
    assert_eq!(b.bounds(), (Some("12-20".to_owned()), Some("01-06".to_owned())));
    assert_eq!(a.span_days(), Some(3));
    assert_eq!(
        b.to_json(),
        json!({"from": "12-20", "until": "01-06", "recurrence": "yearly"})
    );
    assert!(b.contains(date("2026-12-31")));
    Ok(())
}

#[test]
fn days_weeks_periods_and_structured_data() -> Result {
    let hours = hours(&json!({
        "week": {"monday": ["09:00-12:00", "13:00-17:00"], "tuesday": ["00:00-24:00"], "friday": ["22:00-02:00"]},
        "schedules": [{"window": {"from": "12-20", "until": "01-06"}, "priority": 1, "week": {"monday": ["10:00-11:00"]}},
                      {"window": {"from": "2026-07-01", "until": "2026-07-31"}, "priority": 2, "week": {}}],
    }));
    let monday = hours.for_date(date("2026-09-28"));
    assert!(monday.is_open() && !monday.is_closed() && !monday.is_open_all_day());
    assert!(monday.is_open_at(Time::parse("10:00")?) && !monday.is_open_at(Time::parse("12:30")?));
    assert_eq!(monday.total_minutes(), 420);
    assert!(hours.for_date(date("2026-09-29")).is_open_all_day());

    let week = hours.for_week(Some(at("2026-09-28 10:00")));
    let sunday_first = week.starting_on(Weekday::Sunday);
    assert_eq!(sunday_first.day(Weekday::Monday).total_minutes(), 420);
    let groups = week.grouped(true);
    assert!(
        groups
            .iter()
            .any(opening_hours_for_rust_laravel::values::WeekdayGroup::is_closed)
    );
    assert!(!groups[0].label(Some("en")).is_empty() && !groups[0].hours_text(Some("sk")).is_empty());

    let period = hours.current_period(Some(at("2026-09-28 10:00"))).expect("open");
    assert_eq!(period.duration_seconds(), 3 * 3600);
    assert!(period.contains(at("2026-09-28 11:59")) && !period.contains(at("2026-09-28 12:00")));
    let plain = period.to_period();
    assert_eq!(plain.duration_seconds(), 3 * 3600);
    assert!(plain.contains(at("2026-09-28 10:00")) && plain.overlaps(&plain.clone()));
    assert_eq!(plain.to_json().start, "2026-09-28T09:00:00+02:00");

    for as_of in [
        "2026-12-01 12:00",
        "2026-12-28 12:00",
        "2026-03-01 12:00",
        "2026-07-15 12:00",
    ] {
        let structured = hours.to_structured_data(Some(at(as_of)));
        let parsed: serde_json::Value = serde_json::from_str(&structured.to_json()).unwrap_or_default();
        assert_eq!(parsed, structured.to_value(), "{as_of}");
        assert!(structured.to_value().is_array());
    }
    Ok(())
}

#[test]
fn violations_and_errors_read_well() {
    let violation = Violation::new(ViolationCode::Overlap, "week.monday.1")
        .with("other", "week.monday.0")
        .with("n", 2);
    assert_eq!(violation.with_path("x").path, "x");
    assert_eq!(violation.param("n"), Some(&Param::Int(2)));
    assert_eq!(Param::from("a".to_owned()).to_string(), "a");
    assert_eq!(serde_json::to_value(&violation).ok(), Some(violation.to_json()));
    let list = ViolationList::new(vec![violation.clone()]).merge(ViolationList::new(vec![violation]));
    assert_eq!(list.len(), 2);
    assert!(!list.is_empty() && list.to_messages("h", Some("en")).contains_key("h.week.monday.1"));
    assert_eq!((&list).into_iter().count(), 2);
    let error = OpeningHoursError::InvalidOpeningHours {
        violations: list.clone(),
    };
    assert_eq!(
        error.to_string(),
        "The opening hours definition is invalid: overlap at [week.monday.1] (and 1 more)."
    );
    assert_eq!(
        OpeningHoursError::InvalidOpeningHours {
            violations: ViolationList::default()
        }
        .to_string(),
        "The opening hours definition is invalid."
    );
    let messages = [
        OpeningHoursError::SettingOutOfRange {
            setting: "x".into(),
            value: 0,
            min: 1,
            max: Some(5),
        }
        .to_string(),
        OpeningHoursError::SettingOutOfRange {
            setting: "x".into(),
            value: 0,
            min: 1,
            max: None,
        }
        .to_string(),
        OpeningHoursError::OwnerNotPersisted.to_string(),
        OpeningHoursError::MissingDuration.to_string(),
        OpeningHoursError::EmptyBusyPeriod.to_string(),
        OpeningHoursError::InvalidBusyWeight { weight: 0 }.to_string(),
        OpeningHoursError::InvalidBusyDuration { minutes: 0 }.to_string(),
        OpeningHoursError::QueryRangeTooLarge {
            requested_days: 400,
            max_days: 366,
        }
        .to_string(),
        OpeningHoursError::InvalidConfiguration("bad".into()).to_string(),
    ];
    assert!(messages[0].contains("between 1 and 5") && messages[1].contains("at least 1"));
    assert!(messages.iter().all(|message| !message.is_empty()));
    for (error, code) in [
        (
            OpeningHoursError::InvalidTimeFormat { value: "x".into() },
            Some(ViolationCode::InvalidTime),
        ),
        (
            OpeningHoursError::EmptyRange { value: "x".into() },
            Some(ViolationCode::EmptyRange),
        ),
        (
            OpeningHoursError::StartAt24 { value: "x".into() },
            Some(ViolationCode::StartAt24),
        ),
        (
            OpeningHoursError::InvalidCapacity { capacity: 0 },
            Some(ViolationCode::InvalidCapacity),
        ),
        (
            OpeningHoursError::InvalidWeekday { weekday: 9 },
            Some(ViolationCode::UnknownWeekday),
        ),
        (
            OpeningHoursError::InvalidDate { value: "x".into() },
            Some(ViolationCode::InvalidDate),
        ),
        (
            OpeningHoursError::InvalidMonthDay { value: "x".into() },
            Some(ViolationCode::InvalidMonthDay),
        ),
        (OpeningHoursError::MissingDuration, None),
    ] {
        assert_eq!(error.violation_code(), code, "{error}");
        assert!(error.violations().is_empty());
    }
    let single = OpeningHoursError::violation(Violation::new(ViolationCode::UnknownId, "schedules.0.id"));
    assert_eq!(single.violations().len(), 1);
    let framework = OpeningHoursError::lift(laravel::Error::msg("boom"));
    assert!(matches!(framework, OpeningHoursError::Framework(_)));
}

#[tokio::test]
async fn busy_period_sources_compose() -> Result {
    let (start, end) = (at("2026-09-28 09:00"), at("2026-09-28 10:00"));
    let period = BusyPeriod::make(start, end, 2, Some("a".to_owned()))?;
    assert!(BusyPeriod::new(end, start).is_err());
    assert!(BusyPeriod::make(start, end, 0, None).is_err());
    let closure = ClosureBusyPeriodProvider::new(move |_: Timestamp, _: Timestamp| vec![period.clone()]);
    assert_eq!(format!("{closure:?}"), "ClosureBusyPeriodProvider");
    let composite = CompositeBusyPeriodProvider::new()
        .with(closure)
        .with(ArrayBusyPeriodProvider::new([BusyPeriod::new(start, end)?]))
        .with(NullBusyPeriodProvider);
    assert!(format!("{composite:?}").contains('3'));
    let found = composite.busy_periods_between(start, end).await?;
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].weight, 2);
    assert_eq!(
        NullBusyPeriodProvider.busy_periods_between(start, end).await?,
        [] as [opening_hours_for_rust_laravel::availability::BusyPeriod; 0]
    );
    Ok(())
}
