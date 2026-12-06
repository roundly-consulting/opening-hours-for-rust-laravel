//! The package's one error type, with the PHP twin's exception messages.

use crate::enums::ViolationCode;
use crate::validation::ViolationList;

/// Everything the opening-hours API can fail with. Each variant is one of the PHP twin's
/// exception factories (named in its doc), with the same developer-facing English message;
/// user-facing text travels as translated [`Violation`](crate::Violation) messages.
#[derive(Debug, Clone, thiserror::Error, laravel::errors::Status)]
#[non_exhaustive]
pub enum OpeningHoursError {
    /// `InvalidTimeException::invalidFormat()`.
    #[error("Invalid time [{value}]; expected HH:MM between 00:00 and 24:00.")]
    #[status(422)]
    InvalidTimeFormat {
        /// The value given.
        value: String,
    },

    /// `InvalidTimeException::outOfRange()`.
    #[error("Time of [{minutes}] minutes is outside 0..1440.")]
    #[status(422)]
    TimeOutOfRange {
        /// The minutes given.
        minutes: i64,
    },

    /// `InvalidTimeException::invalidRange()`.
    #[error("Invalid time range [{value}]; expected HH:MM-HH:MM.")]
    #[status(422)]
    InvalidTimeRange {
        /// The value given.
        value: String,
    },

    /// `InvalidTimeException::emptyRange()`.
    #[error("Time range [{value}] is empty (start equals end).")]
    #[status(422)]
    EmptyRange {
        /// The range.
        value: String,
    },

    /// `InvalidTimeException::startAt24()`.
    #[error("Time range [{value}] cannot start at 24:00.")]
    #[status(422)]
    StartAt24 {
        /// The range.
        value: String,
    },

    /// `InvalidTimeException::invalidCapacity()`.
    #[error("Capacity [{capacity}] must be between 1 and 1000.")]
    #[status(422)]
    InvalidCapacity {
        /// The capacity given.
        capacity: i64,
    },

    /// `InvalidTimeException::invalidWeekday()`.
    #[error("Weekday [{weekday}] must be an ISO weekday between 1 and 7.")]
    #[status(422)]
    InvalidWeekday {
        /// The weekday given.
        weekday: i64,
    },

    /// `InvalidDateException::invalidDate()`.
    #[error("Invalid date [{value}]; expected a real Y-m-d date between 1900 and 2200.")]
    #[status(422)]
    InvalidDate {
        /// The value given.
        value: String,
    },

    /// `InvalidDateException::invalidMonthDay()`.
    #[error("Invalid month/day [{value}]; expected m-d.")]
    #[status(422)]
    InvalidMonthDay {
        /// The value given.
        value: String,
    },

    /// `InvalidDateException::inverted()`.
    #[error("Date window [{from}..{until}] ends before it starts.")]
    #[status(422)]
    InvertedWindow {
        /// The start.
        from: String,
        /// The end.
        until: String,
    },

    /// `InvalidOpeningHoursException`: a definition failed validation; carries every violation.
    #[error("{}", invalid_message(violations))]
    #[status(422)]
    InvalidOpeningHours {
        /// Every violation found.
        violations: ViolationList,
    },

    /// `InvalidOwnerException::notPersisted()`.
    #[error("Opening hours can only be written for a persisted owner model; save the owner first.")]
    #[status(422)]
    OwnerNotPersisted,

    /// `InvalidOwnerException::notAnOwner()`.
    #[error("[{owner}] does not implement the OpeningHoursOwner contract.")]
    #[status(422)]
    NotAnOwner {
        /// The owner type given.
        owner: String,
    },

    /// An owner reference whose key isn't one the `owner_id` columns hold: an integer
    /// (`OPENING_HOURS_KEY_TYPE=bigint`), or a UUID / ULID with the `uuid-keys` / `ulid-keys`
    /// feature, each in its canonical spelling (`"05"` is refused, `"5"` names owner 5).
    #[error("Only {} owner keys are supported, [{}#{}] given.", crate::keys::described(), .0.kind, .0.id)]
    #[status(422)]
    UnsupportedKey(package_toolkit_for_rust_laravel::reference::ModelRef),

    /// `InvalidOwnerException::notFound()`.
    #[error("No [{owner}] with id [{id}] was found.")]
    #[status(404)]
    OwnerNotFound {
        /// The owner type.
        owner: String,
        /// The key.
        id: String,
    },

    /// `InvalidSlotQueryException::missingDuration()`.
    #[error("A slot query needs a duration; call duration(minutes) first.")]
    #[status(422)]
    MissingDuration,

    /// `InvalidSlotQueryException::outOfRange()`.
    #[error("[{setting}] must be {}, [{value}] given.", bound(*min, *max))]
    #[status(422)]
    SettingOutOfRange {
        /// The setting.
        setting: String,
        /// The value given.
        value: i64,
        /// The lowest value allowed.
        min: i64,
        /// The highest value allowed, when bounded.
        max: Option<i64>,
    },

    /// `InvalidTimezoneException::unknown()`.
    #[error("Timezone [{timezone}] is not a valid IANA timezone identifier.")]
    #[status(422)]
    InvalidTimezone {
        /// The name given.
        timezone: String,
    },

    /// `CalendarNotFoundException::forKey()`.
    #[error("The owner has no live [{key}] opening-hours calendar; sync() one first.")]
    #[status(404)]
    CalendarNotFound {
        /// The calendar key.
        key: String,
    },

    /// `InvalidBusyPeriodException::emptyOrInverted()`.
    #[error("A busy period must end after it starts.")]
    #[status(422)]
    EmptyBusyPeriod,

    /// `InvalidBusyPeriodException::invalidWeight()`.
    #[error("A busy period weight must be at least 1, [{weight}] given.")]
    #[status(422)]
    InvalidBusyWeight {
        /// The weight given.
        weight: i64,
    },

    /// `InvalidBusyPeriodException::invalidIdentifier()`.
    #[error("[{identifier}] is not a valid column identifier.")]
    #[status(422)]
    InvalidIdentifier {
        /// The identifier given.
        identifier: String,
    },

    /// `InvalidBusyPeriodException::invalidDuration()`.
    #[error("A default duration must be at least 1 minute, [{minutes}] given.")]
    #[status(422)]
    InvalidBusyDuration {
        /// The minutes given.
        minutes: i64,
    },

    /// `OpenTimeNotFoundException::within()`.
    #[error(
        "The calendar has not enough open time within {search_days} days of the start (opening-hours.search_days)."
    )]
    #[status(422)]
    OpenTimeNotFound {
        /// The search window, in days.
        search_days: i64,
    },

    /// `OutsideMaterializedHorizonException::make()`.
    #[error("[{instant}] is outside the materialized horizon [{from} .. {until}].")]
    #[status(422)]
    OutsideMaterializedHorizon {
        /// The instant asked about.
        instant: String,
        /// The horizon start.
        from: String,
        /// The horizon end.
        until: String,
    },

    /// `QueryRangeTooLargeException::make()`.
    #[error("The query spans {requested_days} days; at most {max_days} are allowed.")]
    #[status(422)]
    QueryRangeTooLarge {
        /// The days asked for.
        requested_days: i64,
        /// The days allowed (`max_query_days`).
        max_days: i64,
    },

    /// `StaleOpeningHoursException::make()`.
    #[error("The opening hours changed concurrently: expected revision {expected}, found {actual}.")]
    #[status(409)]
    Stale {
        /// The revision expected.
        expected: i64,
        /// The revision found.
        actual: i64,
    },

    /// `TooManyBusyPeriodsException::make()`.
    #[error("More than {limit} busy periods were returned for one availability evaluation.")]
    #[status(422)]
    TooManyBusyPeriods {
        /// `limits.busy_periods`.
        limit: i64,
    },

    /// A setting is invalid (the PHP toolkit's `InvalidConfigurationException`).
    #[error("{0}")]
    #[status(500)]
    InvalidConfiguration(String),

    /// A framework error: the database, the cache or the container failed.
    #[error("{0}")]
    #[status(500)]
    Framework(laravel::Error),
}

fn bound(min: i64, max: Option<i64>) -> String {
    max.map_or_else(|| format!("at least {min}"), |max| format!("between {min} and {max}"))
}

fn invalid_message(violations: &ViolationList) -> String {
    let mut message = "The opening hours definition is invalid".to_owned();
    if let Some(first) = violations.first() {
        message.push_str(": ");
        message.push_str(first.code.as_str());
        if !first.path.is_empty() {
            message.push_str(" at [");
            message.push_str(&first.path);
            message.push(']');
        }
        if violations.len() > 1 {
            message.push_str(" (and ");
            message.push_str(&(violations.len() - 1).to_string());
            message.push_str(" more)");
        }
    }
    message.push('.');
    message
}

impl From<laravel::Error> for OpeningHoursError {
    fn from(error: laravel::Error) -> Self {
        Self::lift(error)
    }
}

impl OpeningHoursError {
    /// The package error inside a framework error (one that crossed a transaction or a
    /// listener), else the framework error itself.
    #[must_use]
    pub fn lift(error: laravel::Error) -> Self {
        error.downcast_ref::<Self>().cloned().unwrap_or(Self::Framework(error))
    }

    /// A definition with one violation.
    #[must_use]
    pub fn violation(violation: crate::Violation) -> Self {
        Self::InvalidOpeningHours {
            violations: ViolationList::new(vec![violation]),
        }
    }

    /// The violations of an invalid definition (empty for every other error).
    #[must_use]
    pub fn violations(&self) -> ViolationList {
        match self {
            Self::InvalidOpeningHours { violations } => violations.clone(),
            _ => ViolationList::default(),
        }
    }

    /// The violation code a malformed time or date maps to, like the PHP exceptions'
    /// `violationCode`.
    #[must_use]
    pub const fn violation_code(&self) -> Option<ViolationCode> {
        Some(match self {
            Self::InvalidTimeFormat { .. } | Self::TimeOutOfRange { .. } | Self::InvalidTimeRange { .. } => {
                ViolationCode::InvalidTime
            }
            Self::EmptyRange { .. } => ViolationCode::EmptyRange,
            Self::StartAt24 { .. } => ViolationCode::StartAt24,
            Self::InvalidCapacity { .. } => ViolationCode::InvalidCapacity,
            Self::InvalidWeekday { .. } => ViolationCode::UnknownWeekday,
            Self::InvalidDate { .. } => ViolationCode::InvalidDate,
            Self::InvalidMonthDay { .. } => ViolationCode::InvalidMonthDay,
            Self::InvertedWindow { .. } => ViolationCode::WindowInverted,
            _ => return None,
        })
    }
}
