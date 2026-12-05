//! The per-application memo of compiled definitions, keyed `calendar:revision` (the PHP
//! manager's request memo). Revisions never repeat once committed, so an entry is never stale;
//! it is bounded, and a calendar's entries are dropped when it changes.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use crate::engine::Definition;

/// Entries kept.
const CAPACITY: usize = 256;

/// Compiled definitions of committed revisions.
#[derive(Debug, Default)]
pub struct DefinitionMemo {
    entries: Mutex<VecDeque<Entry>>,
}

/// `((calendar, revision), definition)`.
type Entry = ((i64, i64), Arc<Definition>);

impl DefinitionMemo {
    /// The definition of `calendar` at `revision`.
    pub(crate) fn get(&self, calendar: i64, revision: i64) -> Option<Arc<Definition>> {
        let entries = self.entries.lock().ok()?;
        entries
            .iter()
            .find(|(key, _)| *key == (calendar, revision))
            .map(|(_, definition)| Arc::clone(definition))
    }

    /// Remembers a definition, evicting the oldest entry when full.
    pub(crate) fn put(&self, calendar: i64, revision: i64, definition: Arc<Definition>) {
        if let Ok(mut entries) = self.entries.lock() {
            entries.retain(|(key, _)| *key != (calendar, revision));
            if entries.len() >= CAPACITY {
                entries.pop_front();
            }
            entries.push_back(((calendar, revision), definition));
        }
    }

    /// Drops every entry of `calendar`.
    pub(crate) fn forget(&self, calendar: i64) {
        if let Ok(mut entries) = self.entries.lock() {
            entries.retain(|((id, _), _)| *id != calendar);
        }
    }

    /// Drops everything.
    pub(crate) fn flush(&self) {
        if let Ok(mut entries) = self.entries.lock() {
            entries.clear();
        }
    }
}

/// The application's memo, or a throwaway one outside an application.
pub(crate) async fn memo() -> Arc<DefinitionMemo> {
    match package_toolkit_for_rust_laravel::app::resolve::<DefinitionMemo>().await {
        Ok(memo) => Arc::from(memo),
        Err(_) => Arc::new(DefinitionMemo::default()),
    }
}
