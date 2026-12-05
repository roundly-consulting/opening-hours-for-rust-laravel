//! The facade stand-in: the API as registered in the container.

use laravel::container::Inject;

use crate::contract::OpeningHoursApi;
use crate::error::OpeningHoursError;

/// The API (the manager, or the fake a test swapped in).
///
/// ```ignore
/// let open = opening_hours().await?.hours(&shop, None).await?.is_open();
/// ```
///
/// # Errors
///
/// [`NoApplication`](package_toolkit_for_rust_laravel::app::NoApplication) outside a running
/// application, or when the provider isn't registered.
pub async fn opening_hours() -> laravel::Result<Inject<dyn OpeningHoursApi>> {
    package_toolkit_for_rust_laravel::app::resolve::<dyn OpeningHoursApi>().await
}

/// [`opening_hours`], with the package error.
pub(crate) async fn api() -> Result<Inject<dyn OpeningHoursApi>, OpeningHoursError> {
    Ok(opening_hours().await?)
}
