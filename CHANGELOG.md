# Changelog

All notable changes to `opening-hours-for-rust-laravel` are documented in this file. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Semantic Versioning](https://semver.org/).

## Unreleased

### Added

- First port of `opening-hours-for-laravel` 2.1: weekly hours, seasonal schedules, one-off,
  yearly and Easter-based exceptions, overnight ranges and the PHP twin's DST rule, pinned by
  its contract fixtures.
- Open/closed checks, next open/close, open-day and open-time arithmetic, week summaries,
  grouped weekdays and schema.org structured data.
- Availability: capacity, buffers, notice, horizon, slot grids and free periods, fed by any
  busy-period source, including `TableBusyPeriodProvider` for a host table.
- Calendars stored per owner (`HasOpeningHours`, `OpeningHoursServiceProvider::owner`), with
  revisions, stale-write checks, a definition cache and memo, events, the builders and the
  exceptions handle.
- Materialized UTC intervals with `open_at_condition` / `open_throughout_condition`, a unique
  queued rebuild job, and the `opening-hours:show`, `opening-hours:prune` and
  `opening-hours:materialize` commands.
- Status, calendar, day and slot resources, validation rule functions, en and sk messages, and
  `OpeningHoursFake`.
