//! The package settings (`OPENING_HOURS_*`), the PHP twin's `config/opening-hours.php`.

use std::fmt;
use std::str::FromStr;

use laravel::config::Section;
use package_toolkit_for_rust_laravel::config::Ranged;

use crate::enums::{WeekMode, Weekday};

/// The package's settings, read from the environment.
///
/// The PHP twin's env variables keep their names. Settings PHP keeps in the config file without
/// an env variable read `OPENING_HOURS_<GROUP>_<KEY>` here (`OPENING_HOURS_LIMIT_SCHEDULES`,
/// `OPENING_HOURS_API_EXPOSE_META`); hosts may also set them in code with
/// `config.section_mut::<OpeningHoursConfig>()`.
#[derive(Clone, Debug, Section)]
pub struct OpeningHoursConfig {
    /// Run the package migrations (`OPENING_HOURS_RUN_MIGRATIONS`); off when the host copies
    /// them.
    #[env("OPENING_HOURS_RUN_MIGRATIONS", default = true)]
    pub run_migrations: bool,

    /// The key type of the owner morph columns (`OPENING_HOURS_KEY_TYPE`): only `bigint` is
    /// supported.
    #[env("OPENING_HOURS_KEY_TYPE", default = "bigint")]
    pub key_type: String,

    /// The calendar key used when none is given (`OPENING_HOURS_DEFAULT_CALENDAR`).
    #[env("OPENING_HOURS_DEFAULT_CALENDAR", default = Name::new("default"))]
    pub default_calendar: Name,

    /// The timezone a calendar is evaluated in when neither the calendar nor its owner names
    /// one (`OPENING_HOURS_TIMEZONE`; unset = the app timezone). IANA identifiers only.
    #[env("OPENING_HOURS_TIMEZONE", default = Name::unset())]
    pub timezone: Name,

    /// The app timezone, the last fallback before UTC (`APP_TIMEZONE`, PHP `app.timezone`; unset =
    /// UTC). IANA identifiers only.
    #[env("APP_TIMEZONE", default = Name::unset())]
    pub app_timezone: Name,

    /// The first day of the week (`OPENING_HOURS_FIRST_DAY_OF_WEEK`: `monday` … `sunday`).
    #[env("OPENING_HOURS_FIRST_DAY_OF_WEEK", default = FirstDay(Weekday::Monday))]
    pub first_day_of_week: FirstDay,

    /// How many local days navigation and slot searches look ahead or back
    /// (`OPENING_HOURS_SEARCH_DAYS`, 1–3660).
    #[env("OPENING_HOURS_SEARCH_DAYS", default = "366")]
    pub search_days: Ranged<1, 3660>,

    /// The largest span a query may cover, in days (`OPENING_HOURS_MAX_QUERY_DAYS`, 1–3660).
    #[env("OPENING_HOURS_MAX_QUERY_DAYS", default = "366")]
    pub max_query_days: Ranged<1, 3660>,

    /// Deleting an owner deletes its calendars (`OPENING_HOURS_DELETE_WITH_OWNER`).
    #[env("OPENING_HOURS_DELETE_WITH_OWNER", default = Flag(true))]
    pub delete_with_owner: Flag,

    /// Calendars per owner (`OPENING_HOURS_LIMIT_CALENDARS`, 1–1000).
    #[env("OPENING_HOURS_LIMIT_CALENDARS", default = "16")]
    pub limit_calendars: Ranged<1, 1000>,

    /// Schedules per calendar (`OPENING_HOURS_LIMIT_SCHEDULES`, 1–1000).
    #[env("OPENING_HOURS_LIMIT_SCHEDULES", default = "20")]
    pub limit_schedules: Ranged<1, 1000>,

    /// Ranges per day (`OPENING_HOURS_LIMIT_RANGES_PER_DAY`, 1–100).
    #[env("OPENING_HOURS_LIMIT_RANGES_PER_DAY", default = "12")]
    pub limit_ranges_per_day: Ranged<1, 100>,

    /// Exceptions per calendar (`OPENING_HOURS_LIMIT_EXCEPTIONS`, 1–32767: positions are
    /// smallints).
    #[env("OPENING_HOURS_LIMIT_EXCEPTIONS", default = "1000")]
    pub limit_exceptions: Ranged<1, 32767>,

    /// Label length in characters (`OPENING_HOURS_LIMIT_LABEL_LENGTH`, 1–191).
    #[env("OPENING_HOURS_LIMIT_LABEL_LENGTH", default = "191")]
    pub limit_label_length: Ranged<1, 191>,

    /// Encoded meta size in bytes (`OPENING_HOURS_LIMIT_META_BYTES`, 1–1048576).
    #[env("OPENING_HOURS_LIMIT_META_BYTES", default = "4096")]
    pub limit_meta_bytes: Ranged<1, 1_048_576>,

    /// Busy periods per availability evaluation (`OPENING_HOURS_LIMIT_BUSY_PERIODS`).
    #[env("OPENING_HOURS_LIMIT_BUSY_PERIODS", default = "10000")]
    pub limit_busy_periods: Ranged<1, 1_000_000>,

    /// Slots per slot query (`OPENING_HOURS_LIMIT_SLOTS`, 1–100000).
    #[env("OPENING_HOURS_LIMIT_SLOTS", default = "2000")]
    pub limit_slots: Ranged<1, 100_000>,

    /// Cache compiled definitions (`OPENING_HOURS_CACHE_ENABLED`).
    #[env("OPENING_HOURS_CACHE_ENABLED", default = Flag(true))]
    pub cache_enabled: Flag,

    /// The cache store (`OPENING_HOURS_CACHE_STORE`; unset = the default store).
    #[env("OPENING_HOURS_CACHE_STORE", default = Name::unset())]
    pub cache_store: Name,

    /// Seconds a cached definition lives (`OPENING_HOURS_CACHE_TTL`, 1–31536000; `null` = a
    /// year, the longest the package keeps an entry; blank = a day).
    #[env("OPENING_HOURS_CACHE_TTL", default = CacheTtl(Some(86_400)))]
    pub cache_ttl: CacheTtl,

    /// The cache key prefix (`OPENING_HOURS_CACHE_PREFIX`).
    #[env("OPENING_HOURS_CACHE_PREFIX", default = Name::new("opening-hours"))]
    pub cache_prefix: Name,

    /// Include `meta` in resources (`OPENING_HOURS_API_EXPOSE_META`).
    #[env("OPENING_HOURS_API_EXPOSE_META", default = Flag(false))]
    pub api_expose_meta: Flag,

    /// Which week the status resource lists (`OPENING_HOURS_API_WEEK_MODE`: `upcoming` or
    /// `calendar_week`).
    #[env("OPENING_HOURS_API_WEEK_MODE", default = Mode(WeekMode::Upcoming))]
    pub api_week_mode: Mode,

    /// How far ahead the status resource and structured data list exceptions
    /// (`OPENING_HOURS_API_UPCOMING_EXCEPTIONS_DAYS`, 0–3660).
    #[env("OPENING_HOURS_API_UPCOMING_EXCEPTIONS_DAYS", default = "60")]
    pub api_upcoming_exceptions_days: Ranged<0, 3660>,

    /// `opening-hours:prune` prunes one-off exceptions ended this many days ago
    /// (`OPENING_HOURS_PRUNE_EXCEPTIONS_AFTER_DAYS`, 0–36500; unset = off).
    #[env("OPENING_HOURS_PRUNE_EXCEPTIONS_AFTER_DAYS", default = Days(None))]
    pub prune_exceptions_after_days: Days,

    /// `opening-hours:prune` purges rows soft-deleted this many days ago
    /// (`OPENING_HOURS_PRUNE_TRASHED_AFTER_DAYS`, 0–36500; unset = off).
    #[env("OPENING_HOURS_PRUNE_TRASHED_AFTER_DAYS", default = Days(None))]
    pub prune_trashed_after_days: Days,

    /// Keep `opening_hours_intervals` filled (`OPENING_HOURS_MATERIALIZE`).
    #[env("OPENING_HOURS_MATERIALIZE", default = Flag(false))]
    pub materialize: Flag,

    /// Days ahead to materialize (`OPENING_HOURS_MATERIALIZE_DAYS_AHEAD`, 1–3660).
    #[env("OPENING_HOURS_MATERIALIZE_DAYS_AHEAD", default = "60")]
    pub materialize_days_ahead: Ranged<1, 3660>,

    /// Days behind to keep (`OPENING_HOURS_MATERIALIZE_DAYS_BEHIND`, 0–3660).
    #[env("OPENING_HOURS_MATERIALIZE_DAYS_BEHIND", default = "1")]
    pub materialize_days_behind: Ranged<0, 3660>,

    /// The queue connection of the materialize job (`OPENING_HOURS_QUEUE_CONNECTION`).
    #[env("OPENING_HOURS_QUEUE_CONNECTION", default = Name::unset())]
    pub queue_connection: Name,

    /// The queue of the materialize job (`OPENING_HOURS_QUEUE`).
    #[env("OPENING_HOURS_QUEUE", default = Name::unset())]
    pub queue: Name,
}

impl OpeningHoursConfig {
    /// The current settings.
    #[must_use]
    pub fn current() -> Self {
        if laravel::context::Context::current().is_none() {
            return Self::default_values();
        }
        laravel::config()
            .get::<Self>()
            .cloned()
            .unwrap_or_else(Self::default_values)
    }

    /// The settings every variable left unset gives.
    fn default_values() -> Self {
        Self::from_env(&laravel::config::Env::default())
    }

    /// The key type must be the one this build stores, and a configured timezone an IANA name.
    ///
    /// # Errors
    ///
    /// A message naming the setting otherwise.
    pub fn validate(&self) -> Result<(), String> {
        // Blank reads as bigint; trimmed and case-insensitive, as PHP's `KeyType::fromConfig`.
        let key_type = self.key_type.trim().to_ascii_lowercase();
        let key_type = if key_type.is_empty() {
            "bigint"
        } else {
            key_type.as_str()
        };
        if !matches!(key_type, "bigint" | "uuid" | "ulid") {
            return Err(format!(
                "[OPENING_HOURS_KEY_TYPE] must be bigint, uuid or ulid, [{}] given.",
                self.key_type
            ));
        }
        if key_type != crate::keys::host_key_type() {
            return Err(format!(
                "[OPENING_HOURS_KEY_TYPE] must be \"{}\", the type this build stores (enable the `uuid-keys` or `ulid-keys` feature for another), [{}] given.",
                crate::keys::host_key_type(),
                self.key_type
            ));
        }
        for timezone in [self.timezone.get(), self.app_timezone.get()].into_iter().flatten() {
            if !crate::support::timezone::is_valid(timezone) {
                return Err(format!(
                    "Timezone [{timezone}] is not a valid IANA timezone identifier."
                ));
            }
        }
        Ok(())
    }

    /// The definition limits.
    #[must_use]
    pub const fn limits(&self) -> Limits {
        Limits {
            calendars: self.limit_calendars.get(),
            schedules: self.limit_schedules.get(),
            ranges_per_day: self.limit_ranges_per_day.get(),
            exceptions: self.limit_exceptions.get(),
            label_length: self.limit_label_length.get(),
            meta_bytes: self.limit_meta_bytes.get(),
            busy_periods: self.limit_busy_periods.get(),
            slots: self.limit_slots.get(),
        }
    }

    /// The engine settings.
    #[must_use]
    pub fn settings(&self) -> Settings {
        Settings {
            timezone: self.timezone.get().or(self.app_timezone.get()).map(str::to_owned),
            first_day_of_week: self.first_day_of_week.0,
            search_days: self.search_days.get(),
            max_query_days: self.max_query_days.get(),
            upcoming_exceptions_days: self.api_upcoming_exceptions_days.get(),
            limits: self.limits(),
        }
    }

    /// The default calendar key.
    #[must_use]
    pub fn default_calendar(&self) -> &str {
        self.default_calendar.get().unwrap_or("default")
    }

    /// The cache prefix.
    #[must_use]
    pub fn cache_prefix(&self) -> &str {
        self.cache_prefix.get().unwrap_or("opening-hours")
    }
}

/// The guards against oversized definitions (`OPENING_HOURS_LIMIT_*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Calendars per owner.
    pub calendars: i64,
    /// Schedules per calendar.
    pub schedules: i64,
    /// Ranges per day.
    pub ranges_per_day: i64,
    /// Exceptions per calendar.
    pub exceptions: i64,
    /// Label length in characters.
    pub label_length: i64,
    /// Encoded meta size in bytes.
    pub meta_bytes: i64,
    /// Busy periods per availability evaluation.
    pub busy_periods: i64,
    /// Slots per slot query.
    pub slots: i64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            calendars: 16,
            schedules: 20,
            ranges_per_day: 12,
            exceptions: 1000,
            label_length: 191,
            meta_bytes: 4096,
            busy_periods: 10_000,
            slots: 2000,
        }
    }
}

/// The settings an [`OpeningHours`](crate::OpeningHours) evaluates with: the configured ones
/// through the manager, the PHP twin's defaults otherwise.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// The fallback timezone: `OPENING_HOURS_TIMEZONE`, else `APP_TIMEZONE` (UTC when `None`).
    pub timezone: Option<String>,
    /// The first day of the week.
    pub first_day_of_week: Weekday,
    /// Navigation and slot search window, in local days.
    pub search_days: i64,
    /// The largest span a query may cover, in days.
    pub max_query_days: i64,
    /// How far ahead structured data and the status resource list exceptions.
    pub upcoming_exceptions_days: i64,
    /// The definition limits.
    pub limits: Limits,
}

impl Settings {
    /// The configured settings inside an application, the PHP twin's defaults outside one.
    #[must_use]
    pub fn current() -> Self {
        if laravel::context::Context::current().is_none() {
            return Self::default();
        }
        laravel::config()
            .get::<OpeningHoursConfig>()
            .map_or_else(Self::default, OpeningHoursConfig::settings)
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            timezone: None,
            first_day_of_week: Weekday::Monday,
            search_days: 366,
            max_query_days: 366,
            upcoming_exceptions_days: 60,
            limits: Limits::default(),
        }
    }
}

/// A boolean with the PHP twin's spellings: `true`/`1`/`yes`/`on` and `false`/`0`/`no`/`off`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Flag(pub bool);

impl FromStr for Flag {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim().to_ascii_lowercase().as_str() {
            "1" | "true" | "yes" | "on" => Ok(Self(true)),
            "" | "0" | "false" | "no" | "off" => Ok(Self(false)),
            other => Err(format!(
                "expected a boolean (true/false, 1/0, yes/no, on/off), got [{other}]"
            )),
        }
    }
}

impl fmt::Display for Flag {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.0)
    }
}

/// An optional name: blank is unset.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Name(Option<String>);

impl Name {
    /// The name, unless unset.
    #[must_use]
    pub fn get(&self) -> Option<&str> {
        self.0.as_deref()
    }

    /// No name.
    #[must_use]
    pub const fn unset() -> Self {
        Self(None)
    }

    /// A set name (blank is unset).
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        let value = value.into();
        Self((!value.trim().is_empty()).then_some(value))
    }
}

impl FromStr for Name {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Ok(Self::new(value))
    }
}

impl fmt::Display for Name {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.get().unwrap_or_default())
    }
}

/// The first day of the week: `monday` … `sunday`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FirstDay(pub Weekday);

impl FromStr for FirstDay {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let value = value.trim();
        if value.is_empty() {
            return Ok(Self(Weekday::Monday));
        }
        Weekday::ordered(None)
            .into_iter()
            .find(|day| day.as_str() == value)
            .map(Self)
            .ok_or_else(|| {
                format!(
                    "Configuration value [opening-hours.first_day_of_week] must be one of [monday, tuesday, wednesday, thursday, friday, saturday, sunday], [{value}] given."
                )
            })
    }
}

impl fmt::Display for FirstDay {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.0.as_str())
    }
}

/// The status resource's week mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mode(pub WeekMode);

impl FromStr for Mode {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim() {
            "" | "upcoming" => Ok(Self(WeekMode::Upcoming)),
            "calendar_week" => Ok(Self(WeekMode::CalendarWeek)),
            other => Err(format!(
                "Configuration value [opening-hours.api.week_mode] must be one of [upcoming, calendar_week], [{other}] given."
            )),
        }
    }
}

impl fmt::Display for Mode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self.0 {
            WeekMode::Upcoming => "upcoming",
            WeekMode::CalendarWeek => "calendar_week",
        })
    }
}

/// The cache lifetime in seconds (1–31536000), or `null`: a year (the PHP twin caches forever).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CacheTtl(pub Option<i64>);

impl FromStr for CacheTtl {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let value = value.trim();
        if value.eq_ignore_ascii_case("null") || value == "(null)" {
            return Ok(Self(None));
        }
        if value.is_empty() {
            return Ok(Self(Some(86_400)));
        }
        match value.parse::<i64>() {
            Ok(seconds) if (1..=31_536_000).contains(&seconds) => Ok(Self(Some(seconds))),
            _ => Err(format!(
                "Configuration value [opening-hours.cache.ttl] must be an integer between 1 and 31536000, [{value}] given."
            )),
        }
    }
}

impl fmt::Display for CacheTtl {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(seconds) => write!(formatter, "{seconds}"),
            None => formatter.write_str("null"),
        }
    }
}

/// A number of days (0–36500), or unset (blank).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Days(pub Option<i64>);

impl FromStr for Days {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let value = value.trim();
        if value.is_empty() {
            return Ok(Self(None));
        }
        match value.parse::<i64>() {
            Ok(days) if (0..=36_500).contains(&days) => Ok(Self(Some(days))),
            _ => Err(format!(
                "expected a whole number of days between 0 and 36500, got [{value}]"
            )),
        }
    }
}

impl fmt::Display for Days {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(days) => write!(formatter, "{days}"),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::marker::PhantomData;

    use super::{CacheTtl, Days, FirstDay, Flag, Mode, Name, OpeningHoursConfig};
    use crate::enums::{WeekMode, Weekday};

    /// Whether a type converts from `&str` (autoref specialisation: the inherent-looking impl on
    /// `Probe<T>` wins over the fallback on `&Probe<T>` only when the bound holds).
    struct Probe<T>(PhantomData<T>);

    trait Converts {
        fn converts(&self) -> bool {
            true
        }
    }

    impl<T: for<'a> From<&'a str>> Converts for Probe<T> {}

    trait DoesNot {
        fn converts(&self) -> bool {
            false
        }
    }

    impl<T> DoesNot for &Probe<T> {}

    macro_rules! converts {
        ($type:ty) => {
            (&Probe::<$type>(PhantomData)).converts()
        };
    }

    #[test]
    fn no_setting_value_converts_from_a_str_that_could_panic() {
        assert!(!converts!(Flag));
        assert!(!converts!(Name));
        assert!(!converts!(FirstDay));
        assert!(!converts!(Mode));
        assert!(!converts!(CacheTtl));
        assert!(!converts!(Days));
        // The probe itself works.
        assert!(converts!(String));
    }

    #[test]
    fn the_defaults_are_the_php_twins() {
        let config = OpeningHoursConfig::default();
        assert_eq!(config.default_calendar.get(), Some("default"));
        assert_eq!(config.timezone.get(), None);
        assert_eq!(config.first_day_of_week, FirstDay(Weekday::Monday));
        assert_eq!(config.delete_with_owner, Flag(true));
        assert_eq!(config.cache_enabled, Flag(true));
        assert_eq!(config.cache_store.get(), None);
        assert_eq!(config.cache_ttl, CacheTtl(Some(86_400)));
        assert_eq!(config.cache_prefix.get(), Some("opening-hours"));
        assert_eq!(config.api_expose_meta, Flag(false));
        assert_eq!(config.api_week_mode, Mode(WeekMode::Upcoming));
        assert_eq!(config.prune_exceptions_after_days, Days(None));
        assert_eq!(config.prune_trashed_after_days, Days(None));
        assert_eq!(config.materialize, Flag(false));
        assert_eq!(config.queue_connection.get(), None);
        assert_eq!(config.queue.get(), None);
    }
}
