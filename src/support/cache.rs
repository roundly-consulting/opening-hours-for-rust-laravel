//! The definition cache: a calendar's canonical definition (plain JSON, never serialized
//! objects) under `{prefix}:{calendar}:{revision}:v1`, the PHP twin's key. Every write bumps the
//! revision inside its transaction, so a reader can never store stale data under a current key;
//! old keys simply expire. Works on every store.
//!
//! The payload is JSON, where the PHP twin stores a PHP-serialized array: give the twins
//! different prefixes when they share a store.

use laravel::cache;
use laravel::time::ToSpan;
use serde_json::Value;

use crate::config::OpeningHoursConfig;
use crate::data::CalendarData;

/// The payload format; part of the key.
const FORMAT: i64 = 1;

/// A year: the longest a cached definition lives when the TTL is unset (`null`).
const FOREVER_SECONDS: i64 = 31_536_000;

/// The key of a calendar revision.
#[must_use]
pub(crate) fn key(config: &OpeningHoursConfig, calendar_id: i64, revision: i64) -> String {
    format!("{}:{calendar_id}:{revision}:v{FORMAT}", config.cache_prefix())
}

async fn read(config: &OpeningHoursConfig, key: &str) -> laravel::Result<Option<Value>> {
    match config.cache_store.get() {
        Some(store) => cache::store(store)?.get(key).await,
        None => cache::get(key).await,
    }
}

async fn forget_key(config: &OpeningHoursConfig, key: &str) -> laravel::Result<()> {
    match config.cache_store.get() {
        Some(store) => cache::store(store)?.forget(key).await.map(|_| ()),
        None => cache::forget(key).await.map(|_| ()),
    }
}

type Boxed<T> = std::pin::Pin<Box<dyn Future<Output = T> + Send>>;

/// The cached definition, or `None`. A corrupt or foreign payload is a miss, never an error:
/// it is forgotten.
// Boxed: the cache's traced futures are `Send` only for concrete lifetimes, which the API's
// `async_trait` futures can't name.
pub(crate) fn get(calendar_id: i64, revision: i64) -> Boxed<Option<CalendarData>> {
    Box::pin(get_unboxed(calendar_id, revision))
}

async fn get_unboxed(calendar_id: i64, revision: i64) -> Option<CalendarData> {
    let config = OpeningHoursConfig::current();
    if !config.cache_enabled.0 {
        return None;
    }
    let key = key(&config, calendar_id, revision);
    let payload = match read(&config, &key).await {
        Ok(None) => return None,
        Ok(Some(payload)) => payload,
        Err(error) => {
            // A failing store is a miss, never an error: the definition is read from the rows.
            tracing::debug!(key = %key, error = %error, "opening-hours: could not read a cached definition");
            return None;
        }
    };
    match CalendarData::from_trusted_json(&payload) {
        Ok(data) => Some(data),
        Err(error) => {
            // A corrupt or foreign payload is a cache miss, never an error (the PHP twin's log line).
            let _ = forget_key(&config, &key).await;
            tracing::debug!(key = %key, error = %error, "opening-hours: discarded an unreadable cached definition");
            None
        }
    }
}

/// Stores a definition (best effort: a cache failure never fails a read).
pub(crate) fn put(calendar_id: i64, revision: i64, data: &CalendarData) -> Boxed<()> {
    let payload = data.to_json(true);
    Box::pin(put_unboxed(calendar_id, revision, payload))
}

async fn put_unboxed(calendar_id: i64, revision: i64, payload: Value) {
    let config = OpeningHoursConfig::current();
    if !config.cache_enabled.0 {
        return;
    }
    let key = key(&config, calendar_id, revision);
    let seconds = config.cache_ttl.0.unwrap_or(FOREVER_SECONDS);
    let ttl = seconds.seconds();
    let _ = match config.cache_store.get() {
        Some(store) => match cache::store(store) {
            Ok(repository) => repository.put(&key, payload, ttl).await,
            Err(error) => Err(error),
        },
        None => cache::put(&key, payload, ttl).await,
    };
}
