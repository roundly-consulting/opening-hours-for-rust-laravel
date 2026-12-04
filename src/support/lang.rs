//! The package's language lines (`opening-hours::*`), registered on first use so a line reads
//! the same whether or not the provider ran first.

use std::sync::Once;

use laravel::embed::Embedded;
use package_toolkit_for_rust_laravel::{locale, translation};

use crate::NAMESPACE;

pub(crate) static LANG: Embedded = laravel::embed!("resources/lang");

static REGISTER: Once = Once::new();

/// Registers the language files (once per process; the provider registers them too).
pub(crate) fn register() {
    REGISTER.call_once(|| translation::register(NAMESPACE, &LANG));
}

/// `locale`, or the current locale.
pub(crate) fn locale_or_current(locale: Option<&str>) -> String {
    locale.map_or_else(locale::current, str::to_owned)
}

/// The line `opening-hours::{key}` in `locale` (the current one when `None`), with
/// `:placeholders` replaced.
pub(crate) fn line(key: &str, replace: &[(&str, &str)], locale: Option<&str>) -> String {
    register();
    translation::trans_in(&locale_or_current(locale), &format!("{NAMESPACE}::{key}"), replace)
}
