//! The package's events, with the PHP twin's names and payloads. Both are dispatched after the
//! write commits (the PHP twin's `ShouldDispatchAfterCommit`), with scalar payloads that are
//! safe to queue.

use laravel::event::Event;

/// A calendar's definition changed: its revision moved.
#[derive(Debug, Clone, PartialEq, Eq, Event)]
pub struct OpeningHoursUpdated {
    /// The calendar.
    pub calendar_id: i64,
    /// The owner's morph type.
    pub owner_type: String,
    /// The owner's key.
    pub owner_id: crate::HostKey,
    /// The calendar key.
    pub calendar_key: String,
    /// The new revision.
    pub revision: i64,
}

/// A calendar was soft-deleted (`forced: false`) or removed for good.
#[derive(Debug, Clone, PartialEq, Eq, Event)]
pub struct OpeningHoursDeleted {
    /// The calendar.
    pub calendar_id: i64,
    /// The owner's morph type.
    pub owner_type: String,
    /// The owner's key.
    pub owner_id: crate::HostKey,
    /// The calendar key.
    pub calendar_key: String,
    /// Removed for good.
    pub forced: bool,
}
