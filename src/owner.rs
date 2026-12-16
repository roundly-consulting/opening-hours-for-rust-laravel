//! Owners: the host models that own calendars. A model implements [`HasOpeningHours`]
//! (overriding the two hooks as needed) and is registered with the provider, so a stored
//! `{owner_type, owner_id}` can be loaded back: materialization, the `opening-hours:show`
//! command and the delete cascade evaluate a calendar the way its owner sees it.

use std::collections::BTreeMap;
use std::fmt;
use std::pin::Pin;
use std::sync::{Arc, RwLock};

use laravel::model::Model;
use laravel::time::{SignedDuration, Timestamp, ZonedDateTime};
use package_toolkit_for_rust_laravel::database::{self, SoftDeletable};
use package_toolkit_for_rust_laravel::reference::ModelRef;

use crate::builders::CalendarBuilder;
use crate::data::CalendarData;
use crate::dynamic::DynamicExceptionProvider;
use crate::error::OpeningHoursError;
use crate::helper::api;
use crate::keys::HostKey;
use crate::models::Calendar;
use crate::opening_hours::OpeningHours;

/// Whatever owns calendars, as the API reads it: its `{type, id}` and its two hooks. Every
/// [`HasOpeningHours`] model is one, and so is a bare [`ModelRef`] (without hooks).
pub trait OpeningHoursOwner: Send + Sync {
    /// The owner's `{type, id}`.
    fn owner_reference(&self) -> ModelRef;

    /// The timezone calendars without their own are evaluated in (`None` = the configured one).
    fn owner_timezone(&self) -> Option<String> {
        None
    }

    /// Computed exceptions (movable holidays, …), checked after one-off exceptions.
    fn owner_dynamic_exceptions(&self) -> Vec<Arc<dyn DynamicExceptionProvider>> {
        Vec::new()
    }
}

impl OpeningHoursOwner for ModelRef {
    fn owner_reference(&self) -> ModelRef {
        self.clone()
    }
}

/// The key of an owner as this build stores it ([`HostKey`]), only in its canonical spelling, so
/// `"05"` never aliases owner `5`.
pub(crate) fn owner_key(owner: &ModelRef) -> Result<HostKey, OpeningHoursError> {
    crate::keys::parse(&owner.id).ok_or_else(|| OpeningHoursError::UnsupportedKey(owner.clone()))
}

/// A host model with opening hours. Override the hooks as needed; every other method goes
/// through [`opening_hours()`](crate::opening_hours), so a fake sees each call.
///
/// ```ignore
/// impl HasOpeningHours for Shop {
///     fn opening_hours_timezone(&self) -> Option<String> {
///         Some(self.timezone.clone())
///     }
/// }
///
/// let open = shop.opening_hours(None).await?.is_open();
/// ```
///
/// It is also [`SoftDeletable`](crate::SoftDeletable) (re-exported from the toolkit): when its
/// `DELETED_AT` names a column, `opening-hours:show` skips trashed owners, as PHP's `SoftDeletes`
/// scope hides them, and only a permanent delete takes the calendars along.
pub trait HasOpeningHours: Model<Key = HostKey> + SoftDeletable + Clone + Send + Sync + 'static {
    /// The timezone calendars without their own are evaluated in (`None` = the configured one).
    fn opening_hours_timezone(&self) -> Option<String> {
        None
    }

    /// Computed exceptions (movable holidays, …).
    fn opening_hours_dynamic_exceptions(&self) -> Vec<Arc<dyn DynamicExceptionProvider>> {
        Vec::new()
    }

    /// The query object of calendar `calendar` (the default one when `None`).
    fn opening_hours(
        &self,
        calendar: Option<&str>,
    ) -> impl Future<Output = Result<OpeningHours, OpeningHoursError>> + Send {
        let (owner, calendar) = (OwnerSnapshot::of(self), calendar.map(str::to_owned));
        async move { api().await?.hours(&owner, calendar.as_deref()).await }
    }

    /// The live calendar header.
    fn opening_hours_calendar(
        &self,
        calendar: Option<&str>,
    ) -> impl Future<Output = Result<Option<Calendar>, OpeningHoursError>> + Send {
        let (owner, calendar) = (OwnerSnapshot::of(self), calendar.map(str::to_owned));
        async move { api().await?.calendar(&owner, calendar.as_deref()).await }
    }

    /// Whether it has a live calendar.
    fn has_opening_hours(
        &self,
        calendar: Option<&str>,
    ) -> impl Future<Output = Result<bool, OpeningHoursError>> + Send {
        let (owner, calendar) = (OwnerSnapshot::of(self), calendar.map(str::to_owned));
        async move { api().await?.has(&owner, calendar.as_deref()).await }
    }

    /// "N business days" on this owner's calendar.
    fn add_open_days(
        &self,
        from: Timestamp,
        days: i64,
        calendar: Option<&str>,
    ) -> impl Future<Output = Result<ZonedDateTime, OpeningHoursError>> + Send {
        let (owner, calendar) = (OwnerSnapshot::of(self), calendar.map(str::to_owned));
        async move {
            api()
                .await?
                .add_open_days(&owner, from, days, calendar.as_deref())
                .await
        }
    }

    /// "N business hours" on this owner's calendar.
    fn add_open_time(
        &self,
        from: Timestamp,
        duration: SignedDuration,
        calendar: Option<&str>,
    ) -> impl Future<Output = Result<ZonedDateTime, OpeningHoursError>> + Send {
        let (owner, calendar) = (OwnerSnapshot::of(self), calendar.map(str::to_owned));
        async move {
            api()
                .await?
                .add_open_time(&owner, from, duration, calendar.as_deref())
                .await
        }
    }

    /// Replaces the calendar's whole definition.
    fn set_opening_hours(
        &self,
        data: CalendarData,
        calendar: Option<&str>,
        expected_revision: Option<i64>,
    ) -> impl Future<Output = Result<OpeningHours, OpeningHoursError>> + Send {
        let (owner, calendar) = (OwnerSnapshot::of(self), calendar.map(str::to_owned));
        async move {
            api()
                .await?
                .sync(&owner, data, calendar.as_deref(), expected_revision)
                .await
        }
    }

    /// A builder seeded with the current definition; `save()` is optimistic.
    fn edit_opening_hours(
        &self,
        calendar: Option<&str>,
    ) -> impl Future<Output = Result<CalendarBuilder, OpeningHoursError>> + Send {
        let (owner, calendar) = (OwnerSnapshot::of(self), calendar.map(str::to_owned));
        async move { api().await?.edit(&owner, calendar.as_deref()).await }
    }
}

impl<M: HasOpeningHours> OpeningHoursOwner for M {
    fn owner_reference(&self) -> ModelRef {
        ModelRef::new(M::META.morph, *M::META.key.get(self))
    }

    fn owner_timezone(&self) -> Option<String> {
        self.opening_hours_timezone()
    }

    fn owner_dynamic_exceptions(&self) -> Vec<Arc<dyn DynamicExceptionProvider>> {
        self.opening_hours_dynamic_exceptions()
    }
}

/// An owner captured with its hooks, so it can travel into a builder or a future.
#[derive(Clone)]
pub(crate) struct OwnerSnapshot {
    pub(crate) reference: ModelRef,
    pub(crate) timezone: Option<String>,
    pub(crate) providers: Vec<Arc<dyn DynamicExceptionProvider>>,
}

impl fmt::Debug for OwnerSnapshot {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("OwnerSnapshot")
            .field("reference", &self.reference)
            .field("timezone", &self.timezone)
            .finish_non_exhaustive()
    }
}

impl OwnerSnapshot {
    pub(crate) fn of(owner: &(impl OpeningHoursOwner + ?Sized)) -> Self {
        Self {
            reference: owner.owner_reference(),
            timezone: owner.owner_timezone(),
            providers: owner.owner_dynamic_exceptions(),
        }
    }
}

impl OpeningHoursOwner for OwnerSnapshot {
    fn owner_reference(&self) -> ModelRef {
        self.reference.clone()
    }

    fn owner_timezone(&self) -> Option<String> {
        self.timezone.clone()
    }

    fn owner_dynamic_exceptions(&self) -> Vec<Arc<dyn DynamicExceptionProvider>> {
        self.providers.clone()
    }
}

type Boxed<T> = Pin<Box<dyn Future<Output = laravel::Result<T>> + Send>>;
type LoadFn = fn(HostKey, bool) -> Boxed<Option<OwnerSnapshot>>;

/// The owner models registered with the provider, by morph type.
#[derive(Default)]
pub struct Owners {
    loaders: RwLock<BTreeMap<String, LoadFn>>,
}

impl fmt::Debug for Owners {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<String> = self
            .loaders
            .read()
            .map_or_else(|_| Vec::new(), |loaders| loaders.keys().cloned().collect());
        formatter.debug_struct("Owners").field("models", &names).finish()
    }
}

impl Owners {
    /// Registers the owner model `M`.
    pub(crate) fn register<M: HasOpeningHours>(&self) {
        if let Ok(mut loaders) = self.loaders.write() {
            loaders.insert(M::META.morph.to_owned(), load::<M>);
        }
    }

    /// Whether `morph` is a registered owner type.
    #[must_use]
    pub fn knows(&self, morph: &str) -> bool {
        self.loaders.read().is_ok_and(|loaders| loaders.contains_key(morph))
    }

    /// The owner `{morph, id}` with its hooks; `None` when its type isn't registered or the
    /// row is gone (or trashed, unless `with_trashed`).
    pub(crate) async fn load(
        &self,
        morph: &str,
        id: HostKey,
        with_trashed: bool,
    ) -> Result<Option<OwnerSnapshot>, OpeningHoursError> {
        let loader = self.loaders.read().ok().and_then(|loaders| loaders.get(morph).copied());
        match loader {
            Some(load) => Ok(load(id, with_trashed).await?),
            None => Ok(None),
        }
    }
}

fn load<M: HasOpeningHours>(id: HostKey, with_trashed: bool) -> Boxed<Option<OwnerSnapshot>> {
    Box::pin(async move {
        let query = if with_trashed {
            database::query::<M>()
        } else {
            database::query_without_trashed::<M>()
        };
        Ok(query.find(id).await?.map(|model| OwnerSnapshot::of(&model)))
    })
}

/// The registered owners, or an empty registry outside an application.
pub(crate) async fn owners() -> Arc<Owners> {
    match package_toolkit_for_rust_laravel::app::resolve::<Owners>().await {
        Ok(owners) => Arc::from(owners),
        Err(_) => Arc::new(Owners::default()),
    }
}
