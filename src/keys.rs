//! The key type of the models that own calendars (the PHP twin's `opening-hours.key_type`),
//! chosen at build time because a model's field types can't follow runtime config.

use package_toolkit_for_rust_laravel::reference::RefKey;

#[cfg(all(feature = "ulid-keys", feature = "uuid-keys"))]
compile_error!("enable one of the `ulid-keys` and `uuid-keys` features, not both");

/// The key of a calendar owner as the `owner_id` columns store it: an integer, or a ULID / UUID
/// with the `ulid-keys` / `uuid-keys` feature (`OPENING_HOURS_KEY_TYPE`).
#[cfg(not(any(feature = "ulid-keys", feature = "uuid-keys")))]
pub type HostKey = i64;
/// The key of a calendar owner (the `ulid-keys` feature): the toolkit's `LowerUlid`, bound and
/// stored lower case as PHP's `HasUlids` writes it.
#[cfg(feature = "ulid-keys")]
pub type HostKey = package_toolkit_for_rust_laravel::ulid::LowerUlid;
/// The key of a calendar owner (the `uuid-keys` feature).
#[cfg(feature = "uuid-keys")]
pub type HostKey = laravel::str::Uuid;

/// The host key type this build stores (`bigint`, `ulid` or `uuid`): what `OPENING_HOURS_KEY_TYPE` must say.
#[must_use]
pub const fn host_key_type() -> &'static str {
    if cfg!(feature = "ulid-keys") {
        "ulid"
    } else if cfg!(feature = "uuid-keys") {
        "uuid"
    } else {
        "bigint"
    }
}

/// The key type in an error message: `integer`, `ULID` or `UUID`.
#[must_use]
pub(crate) const fn described() -> &'static str {
    if cfg!(feature = "ulid-keys") {
        "ULID"
    } else if cfg!(feature = "uuid-keys") {
        "UUID"
    } else {
        "integer"
    }
}

/// `key` as this build's host key, only in its canonical spelling: an integer as `5` or `"5"`
/// (never `"05"`, `"+5"` or `" 5"`), a UUID in lowercase hyphenated form, a ULID all lower case
/// (as PHP's `HasUlids` and this build store it) or all upper case (as a `Ulid` prints it), never
/// mixed. Either ULID spelling binds lower case, so one row never answers to two keys.
#[must_use]
pub(crate) fn parse(key: &RefKey) -> Option<HostKey> {
    #[cfg(not(any(feature = "ulid-keys", feature = "uuid-keys")))]
    {
        key.as_int()
    }
    #[cfg(feature = "uuid-keys")]
    {
        let RefKey::String(text) = key else {
            return None;
        };
        let parsed: HostKey = text.parse().ok()?;
        (parsed.to_string() == *text).then_some(parsed)
    }
    #[cfg(feature = "ulid-keys")]
    {
        let RefKey::String(text) = key else {
            return None;
        };
        let parsed: HostKey = text.parse().ok()?;
        parsed.to_string().eq_ignore_ascii_case(text).then_some(parsed)
    }
}

/// Whether `id` can name a saved row: an integer key from 1 up; a UUID or ULID always.
#[must_use]
#[allow(clippy::trivially_copy_pass_by_ref, clippy::missing_const_for_fn)]
pub(crate) fn is_persisted(id: &HostKey) -> bool {
    #[cfg(not(any(feature = "ulid-keys", feature = "uuid-keys")))]
    {
        *id >= 1
    }
    #[cfg(any(feature = "ulid-keys", feature = "uuid-keys"))]
    {
        let _ = id;
        true
    }
}

/// A random key of this build's type, for the factories.
pub(crate) fn fake(fake: &mut laravel::model::Faker) -> HostKey {
    #[cfg(not(any(feature = "ulid-keys", feature = "uuid-keys")))]
    {
        fake.number(1_i64..=1_000_000)
    }
    #[cfg(feature = "ulid-keys")]
    {
        fake.ulid().into()
    }
    #[cfg(feature = "uuid-keys")]
    {
        fake.uuid()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(any(feature = "ulid-keys", feature = "uuid-keys")))]
    #[test]
    fn integer_keys_are_canonical() {
        assert_eq!(parse(&RefKey::Int(7)), Some(7));
        assert_eq!(parse(&RefKey::String("7".into())), Some(7));
        for spelling in ["05", "+5", " 5", "-5", "abc", "9223372036854775808"] {
            assert_eq!(parse(&RefKey::String(spelling.into())), None, "{spelling}");
        }
        assert_eq!((host_key_type(), described()), ("bigint", "integer"));
    }

    #[cfg(feature = "uuid-keys")]
    #[test]
    fn uuid_keys_are_canonical() {
        let spelled = "0193b6a2-6f1e-7c3a-9d2b-4c5e6f708192";
        let parsed = parse(&RefKey::String(spelled.into()));
        assert_eq!(parsed.map(|id| id.to_string()).as_deref(), Some(spelled));
        assert_eq!(parse(&RefKey::String(spelled.to_uppercase())), None);
        assert_eq!(parse(&RefKey::Int(5)), None);
        assert_eq!((host_key_type(), described()), ("uuid", "UUID"));
    }

    #[cfg(feature = "ulid-keys")]
    #[test]
    fn ulid_keys_are_canonical() {
        let spelled = "01HZY3M5Q8V2N4K6R9T0W1X2Y3";
        let parsed = parse(&RefKey::String(spelled.into()));
        // Stored and printed lower case, as PHP's `HasUlids` writes it; either one-case spelling
        // is the same key, a mixed one none.
        assert_eq!(parsed.map(|id| id.to_string()), Some(spelled.to_lowercase()));
        assert_eq!(parse(&RefKey::String(spelled.to_lowercase())), parsed);
        assert_eq!(parse(&RefKey::String("01HZY3M5Q8V2N4K6R9T0W1x2y3".into())), None);
        assert_eq!(parse(&RefKey::Int(5)), None);
        assert_eq!((host_key_type(), described()), ("ulid", "ULID"));
    }
}
