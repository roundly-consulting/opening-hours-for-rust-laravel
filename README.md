<!-- roundly-hero:start -->
<p align="center">
  <a href="https://roundly-consulting.com/open-source/docs/opening-hours-for-rust-laravel?utm_source=github&utm_medium=readme&utm_campaign=open-source&utm_content=opening-hours-for-rust-laravel">
    <img src="https://raw.githubusercontent.com/roundly-consulting/opening-hours-for-rust-laravel/main/art/hero.png" alt="Opening Hours for Rust Laravel — Roundly open source" width="100%">
  </a>
</p>
<!-- roundly-hero:end -->

<!-- roundly-badges:start -->
<p align="center">
  <a href="https://crates.io/crates/opening-hours-for-rust-laravel"><img src="https://img.shields.io/crates/v/opening-hours-for-rust-laravel?style=flat-square&label=release" alt="Latest release"></a>
  <a href="https://docs.rs/opening-hours-for-rust-laravel"><img src="https://img.shields.io/docsrs/opening-hours-for-rust-laravel?style=flat-square&label=docs.rs" alt="docs.rs"></a>
  <a href="https://github.com/roundly-consulting/opening-hours-for-rust-laravel/actions/workflows/run-tests.yml"><img src="https://img.shields.io/github/actions/workflow/status/roundly-consulting/opening-hours-for-rust-laravel/run-tests.yml?branch=main&style=flat-square&label=tests" alt="Tests"></a>
  <a href="https://github.com/roundly-consulting/opening-hours-for-rust-laravel/actions/workflows/lint.yml"><img src="https://img.shields.io/github/actions/workflow/status/roundly-consulting/opening-hours-for-rust-laravel/lint.yml?branch=main&style=flat-square&label=lint" alt="Lint"></a>
  <a href="https://donate.stripe.com/dRmeVe8FX5PF1Qd9pXcEw00"><img src="https://img.shields.io/badge/donate-support%20our%20open%20source-F24E29?style=flat-square&logo=stripe&logoColor=white" alt="Donate"></a>
  <a href="https://www.patreon.com/cw/roundly"><img src="https://img.shields.io/badge/patreon-become%20a%20patron-F96854?style=flat-square&logo=patreon&logoColor=white" alt="Patreon"></a>
  <a href="https://roundly-consulting.com/support-us?utm_source=github&utm_medium=readme&utm_campaign=open-source&utm_content=opening-hours-for-rust-laravel#crypto"><img src="https://img.shields.io/badge/crypto-BTC%20%C2%B7%20ETH%20%C2%B7%20BNB%20%C2%B7%20SOL-F7931A?style=flat-square&logo=bitcoin&logoColor=white" alt="Crypto"></a>
</p>
<!-- roundly-badges:end -->

# Opening Hours for Rust Laravel

Opening hours, seasonal schedules, holidays and bookable availability for any Laravel Rust model:
clinics, shops, venues, pickup points. Overnight ranges, yearly and Easter-based exceptions, one
explicit DST rule, and capacity-aware booking slots fed by any busy-period source.

## Installation

Requires Rust 1.99, Laravel Rust 0.3, and SQLite, PostgreSQL or MySQL.

```bash
cargo add opening-hours-for-rust-laravel
```

Your app's own `laravel-rust` driver feature (`database-sqlite`, `database-postgres` or
`database-mysql`) completes the build. The crate's `sqlite` / `postgres` / `mysql` features are for
standalone builds, tests and docs.rs only.

The migrations run with the provider (`OPENING_HOURS_RUN_MIGRATIONS=false` when you copy them).

## Usage

Make a model an owner and register it:

```rust
use opening_hours_for_rust_laravel::{HasOpeningHours, OpeningHoursServiceProvider, SoftDeletable};

impl HasOpeningHours for Clinic {}
impl SoftDeletable for Clinic {} // or `const DELETED_AT: Option<&'static str> = Some("deleted_at");`

Application::configure().with_providers(|providers| {
    providers.add(OpeningHoursServiceProvider::new().owner::<Clinic>());
});
```

Give it hours and exceptions, then ask questions:

```rust
use opening_hours_for_rust_laravel::opening_hours;
use serde_json::json;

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
hours.is_open();                                         // right now
hours.next_close(None, None);                            // Option<ZonedDateTime>, in the calendar's zone
hours.for_date(LocalDate::parse("2026-10-12")?).to_text();   // "08:00–12:00, 13:00–17:00"
hours.for_date(LocalDate::parse("2026-10-16")?).to_text();   // "Closed"
```

Offer bookable slots around the appointments already in your own table:

```rust
use opening_hours_for_rust_laravel::availability::TableBusyPeriodProvider;

let busy = TableBusyPeriodProvider::new(db::table("appointments")).columns("starts_at", "ends_at")?;

let slots = hours.availability()
    .with_busy_periods(busy)
    .min_notice(120)?
    .slots(LocalDate::parse("2026-10-12")?, LocalDate::parse("2026-10-16")?)
    .duration(30)?
    .get().await?;                                       // free 30-minute slots
```

<!-- roundly-docs:start -->
## Documentation

The full documentation (configuration, every feature and its API, and testing) lives on our
website: **[roundly-consulting.com/open-source/docs/opening-hours-for-rust-laravel](https://roundly-consulting.com/open-source/docs/opening-hours-for-rust-laravel?utm_source=github&utm_medium=readme&utm_campaign=open-source&utm_content=opening-hours-for-rust-laravel)**

Release notes are in [CHANGELOG.md](CHANGELOG.md). To contribute, see the
[contributing guide](https://github.com/roundly-consulting/.github/blob/main/CONTRIBUTING.md).
<!-- roundly-docs:end -->

<!-- roundly-support:start -->
## Support our work

This crate is free and open source, built and maintained by
[Roundly Consulting](https://roundly-consulting.com/open-source?utm_source=github&utm_medium=readme&utm_campaign=open-source&utm_content=opening-hours-for-rust-laravel).
If it saves you time, please consider supporting our open-source work — a one-time donation, a
monthly pledge on Patreon or a crypto donation helps fund maintenance, new features and new
packages.

<a href="https://donate.stripe.com/dRmeVe8FX5PF1Qd9pXcEw00"><img src="https://img.shields.io/badge/Donate-Support%20Roundly%20open%20source-F24E29?style=for-the-badge&logo=stripe&logoColor=white" alt="Donate to Roundly open source"></a>
<a href="https://www.patreon.com/cw/roundly"><img src="https://img.shields.io/badge/Patreon-Become%20a%20patron-F96854?style=for-the-badge&logo=patreon&logoColor=white" alt="Become a patron on Patreon"></a>
<a href="https://roundly-consulting.com/support-us?utm_source=github&utm_medium=readme&utm_campaign=open-source&utm_content=opening-hours-for-rust-laravel#crypto"><img src="https://img.shields.io/badge/Crypto-BTC%20%C2%B7%20ETH%20%C2%B7%20BNB%20%C2%B7%20SOL-F7931A?style=for-the-badge&logo=bitcoin&logoColor=white" alt="Donate crypto: BTC, ETH, BNB or SOL"></a>
<!-- roundly-support:end -->

## License

The MIT License (MIT). See [LICENSE.md](LICENSE.md).
