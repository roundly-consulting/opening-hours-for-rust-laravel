# Changelog

All notable changes to `opening-hours-for-rust-laravel` are documented in this file. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Semantic Versioning](https://semver.org/).

## 0.2.0 - 2026-12-17

### Changed

- Builds on Laravel Rust 0.4 (`laravel-rust = "0.4"`).
- **Breaking:** with the `ulid-keys` feature, `HostKey` is `laravel::str::Ulid` (Laravel Rust 0.4's lower-case ULID) instead of the toolkit's removed `LowerUlid`. Keys still bind and store lower case, and a mixed-case key is still refused.

## 0.1.0 - 2026-12-16

### Changed

- Zone names from PHP's `ALL_WITH_BC` list resolve through the toolkit's `timezone::get_with_bc`:
  a link the host's tz database lacks (`US/Eastern` on Ubuntu without `tzdata-legacy`) comes from the
  IANA copy bundled into the binary instead of computing as UTC.
- Builds on Laravel Rust 0.3 (`laravel-rust = "0.3"`); migrations take 0.3's `Transaction`.
- Time zone names are checked against PHP's `listIdentifiers(ALL_WITH_BC)` (the toolkit's copy)
  instead of the host's tz database, so links such as `US/Eastern` pass on hosts without the
  backward-compatible zone files, and database-only names (`posixrules`) are refused, as in PHP.
- With `ulid-keys`, `HostKey` is the toolkit's `LowerUlid`: `owner_id` on the calendars and
  intervals is bound and stored lower case, as PHP's `HasUlids` writes it, so calendars the PHP twin
  wrote match on PostgreSQL and SQLite. A ULID key is read in either one-case spelling (it was
  upper case only); a mixed-case one is still `UnsupportedKey`.
- `HasOpeningHours` builds on the toolkit's shared `SoftDeletable` (re-exported at the crate root)
  instead of its own `DELETED_AT` constant: move `const DELETED_AT` from `impl HasOpeningHours` to
  `impl SoftDeletable for <Model>` (an empty `impl` for a model without soft deletes).
  `opening-hours:show` still skips a trashed owner; materializing still reads it.

### Added

- UUID and ULID owner keys, as in PHP (`OPENING_HOURS_KEY_TYPE=uuid|ulid`), with the `uuid-keys` /
  `ulid-keys` feature; `HostKey` and `host_key_type()` name the build's type, and a key the build
  doesn't store is `OpeningHoursError::UnsupportedKey`.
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
- `ValidOpeningHours` and `ValidTimeRange` rule objects for `#[validate(...)]` (PHP's rules).
- `ModelRef`, `RefKey`, `async_trait` and the enum `Helpers` re-exported at the crate root.
- `APP_TIMEZONE` is the timezone fallback after `OPENING_HOURS_TIMEZONE` (PHP's `app.timezone`), then
  UTC; an invalid name stops the boot.
- The PHP twin's factory states (`for_owner`, `timezone`, `key`, `base`, `seasonal`, `on`,
  `between`, `closed`, `yearly`), `SlotCollection::available` / `group_by_date`, an optional
  `meta` on the exceptions handle's and the builder's exception methods, `LocalDate::today` /
  `from_timestamp` and `WeekHours::keyed`.

### Fixed

- Meta must be an array (object or list), as PHP's `?array`: the validator refuses a string, number
  or boolean (`invalid_structure`), which saved but could never load back from the cache. Meta read
  from the rows is normalised as the cache and PHP read it (`{}` → `[]`, `{"0": ..}` → a list), so
  both read paths agree.
- `CalendarResource::stored` renders the stored header's `revision` and `updated_at`; after a direct
  header edit it showed the value in hand, and echoing that revision to `sync` failed as stale
  (PHP's model carries the bump).
- `opening-hours:show --at` reads a wall time or date without an offset in `APP_TIMEZONE` (else
  UTC), as PHP's `CarbonImmutable::parse` does; it was read as UTC.
- `TableBusyPeriodProvider` compares its window through `datetime()` on SQLite, so rows written as
  `Timestamp`s (`YYYY-MM-DDTHH:MM:SS+00:00`) and as civil date-times (`YYYY-MM-DD HH:MM:SS`) are
  both found; a `Timestamp` row on the bound's own date was skipped and a booked slot reported free.
- A fixed-offset zone no longer shares the UTC wall clock; it is named `+02:00`, as in PHP.
- A `search_days` argument is capped at 3660 days, so a huge value can't hang a request.
- `TableBusyPeriodProvider` reads stored dates outside 1900–2200 (an open-ended `9999-12-31`
  booking stays busy).
- `add_open_time` with `SignedDuration::MIN` returns the start instead of panicking.
- A stored definition loads in four queries instead of one per schedule and exception.
- `definition_data` reads the stored revision, so a `Calendar` edited with `update!` gets the
  current definition.
- A discarded cached definition and a failing cache read are logged at `debug`.
- Setting values no longer convert from `&str` (that conversion could panic), and comments and
  command hints name the real `OPENING_HOURS_*` variables.
- `opening_hours()` and the owner/memo lookups return an error outside an application instead of
  panicking.
- Owner keys given as strings must be canonical: `"05"`, `"+5"` and `" 5"` no longer name owner 5
  (API and `opening-hours:show`).
