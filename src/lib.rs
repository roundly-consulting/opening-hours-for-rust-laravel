//! Opening Hours for Laravel Rust: weekly schedules, seasonal schedules and exceptions per owner,
//! DST-exact open/closed answers and navigation, business-time arithmetic, bookable slots and
//! SQL conditions over materialized intervals. The twin of `opening-hours-for-laravel`: the same
//! tables, wire shapes and messages.
//!
//! ```ignore
//! use opening_hours_for_rust_laravel::{HasOpeningHours, SoftDeletable, opening_hours};
//!
//! impl HasOpeningHours for Shop {}
//! impl SoftDeletable for Shop {} // or `const DELETED_AT: Option<&'static str> = Some("deleted_at");`
//!
//! let hours = shop.opening_hours(None).await?;
//! if hours.is_open() { /* … */ }
//! ```

pub mod actions;
pub mod availability;
pub mod builders;
mod commands;
mod config;
mod contract;
pub mod data;
mod dynamic;
pub mod engine;
mod enums;
mod error;
pub mod events;
mod fake;
mod handle;
mod helper;
mod jobs;
mod keys;
mod listeners;
mod manager;
pub mod models;
mod opening_hours;
mod owner;
mod provider;
pub mod resources;
pub mod rules;
mod scopes;
mod support;
pub mod validation;
pub mod values;

pub use config::{Limits, OpeningHoursConfig, Settings};
pub use contract::OpeningHoursApi;
pub use dynamic::{DynamicExceptionProvider, EasterOffsetProvider, easter_sunday};
pub use enums::{DaySource, Recurrence, UnavailableReason, ViolationCode, WeekMode, Weekday};
pub use error::OpeningHoursError;
pub use fake::{OpeningHoursFake, RecordedWrite, WriteOperation, WritePayload};
pub use handle::CalendarExceptions;
pub use helper::opening_hours;
pub use jobs::MaterializeIntervalsJob;
pub use keys::{HostKey, host_key_type};
pub use manager::OpeningHoursManager;
pub use opening_hours::OpeningHours;
pub use owner::{HasOpeningHours, OpeningHoursOwner, Owners};
pub use provider::OpeningHoursServiceProvider;
pub use rules::{ValidOpeningHours, ValidTimeRange};
pub use scopes::{open_at_condition, open_throughout_condition};
pub use support::memo::DefinitionMemo;
pub use support::time::iso;
pub use support::timezone;
pub use validation::{Violation, ViolationList};

/// The enum helpers (`label()`, `to_options()`) every public enum here derives.
pub use enums_for_rust_laravel::Helpers;
/// For your own [`DynamicExceptionProvider`] and availability sources.
pub use package_toolkit_for_rust_laravel::async_trait;
/// The host-model soft-delete hook every [`HasOpeningHours`] owner implements.
pub use package_toolkit_for_rust_laravel::database::SoftDeletable;
/// Host references: a bare [`ModelRef`] is an owner too.
pub use package_toolkit_for_rust_laravel::reference::{ModelRef, RefKey};

/// The translation namespace: `opening-hours::messages.closed`.
pub const NAMESPACE: &str = "opening-hours";
