//! The service provider: config, translations, the API, migrations, commands, listeners and the
//! owner registry.

use std::fmt;
use std::sync::Arc;

use laravel::config::{Config, Env};
use laravel::container::{Container, Registrar};
use laravel::embed::Embedded;
use laravel::foundation::ServiceProvider;
use package_toolkit_for_rust_laravel::translation;

use crate::NAMESPACE;
use crate::config::OpeningHoursConfig;
use crate::contract::OpeningHoursApi;
use crate::error::OpeningHoursError;
use crate::listeners;
use crate::manager::OpeningHoursManager;
use crate::owner::{HasOpeningHours, Owners};
use crate::support::memo::DefinitionMemo;

static LANG: Embedded = laravel::embed!("resources/lang");

laravel::db::migrations!(fn migrations = "database/migrations");

type Registration = Arc<dyn Fn(&mut Registrar, &Owners) + Send + Sync>;

/// Registers the package, and every owner model with its delete cascade.
///
/// ```ignore
/// providers.add(OpeningHoursServiceProvider::new().owner::<Shop>());
/// ```
#[derive(Clone, Default)]
pub struct OpeningHoursServiceProvider {
    owners: Vec<Registration>,
}

impl fmt::Debug for OpeningHoursServiceProvider {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("OpeningHoursServiceProvider")
            .field("owners", &self.owners.len())
            .finish()
    }
}

impl OpeningHoursServiceProvider {
    /// The provider, with no owner types yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers the owner model `M`: materialization and `opening-hours:show` load it by its
    /// stored `{owner_type, owner_id}` to evaluate a calendar with its hooks, and deleting it
    /// for good deletes its calendars (`OPENING_HOURS_DELETE_WITH_OWNER`).
    #[must_use]
    pub fn owner<M: HasOpeningHours>(mut self) -> Self {
        self.owners.push(Arc::new(|app: &mut Registrar, owners: &Owners| {
            owners.register::<M>();
            listeners::listen_for_owner::<M>(app.events());
        }));
        self
    }
}

impl ServiceProvider for OpeningHoursServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        package_toolkit_for_rust_laravel::configure(config, env);
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        app.discover(env!("CARGO_CRATE_NAME"));
        translation::register(NAMESPACE, &LANG);
        app.instance_as(Arc::new(OpeningHoursManager) as Arc<dyn OpeningHoursApi>);
        app.instance(DefinitionMemo::default());
        let owners = Owners::default();
        for registration in &self.owners {
            registration(app, &owners);
        }
        app.instance(owners);
        listeners::listen_for_direct_edits(app.events());
        listeners::listen_for_changes(app.events());
        if app.config().section::<OpeningHoursConfig>().run_migrations {
            app.migrations().add(migrations());
        }
    }

    fn boot(&self, app: &Container) -> impl Future<Output = laravel::Result<()>> + Send {
        let valid = app
            .config()
            .section::<OpeningHoursConfig>()
            .validate()
            .map_err(|message| OpeningHoursError::InvalidConfiguration(message).into());
        std::future::ready(valid)
    }
}
