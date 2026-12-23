use std::marker::PhantomData;

use laravel::config::{Config, Env};
use laravel::container::{Container, Registrar};
use laravel::foundation::ServiceProvider;

use crate::access::RoleManager;
use crate::config::OrganizationConfig;
use crate::context::ActiveOrganizationManager;
use crate::errors::register_error_handling;
use crate::lang::PublishTranslations;
use crate::registry::{OrganizationRegistry, RegistersOrganizations};
use crate::services::{InvitationManager, MemberManager, OrganizationManager, TeamManager};
use crate::user::{OrganizationUser, register_user_key_schema, require_registered_user_schema};

laravel::db::migrations!(fn migrations = "database/migrations");

/// Registers `laravel-rust-organization` configuration, migrations, error rendering, views,
/// translations, console commands, page discovery, and services into a consuming Laravel for Rust
/// application.
///
/// Register it in `src/app.rs` parameterized with your application's [`OrganizationUser`] model:
///
/// ```no_run
/// # use laravel::Application;
/// # use laravel::auth::{Authenticatable, RememberToken};
/// # use laravel::hash::PasswordHash;
/// # use laravel::model::model;
/// # use laravel_rust_organization::{OrganizationServiceProvider, OrganizationUser};
/// # #[model]
/// # #[derive(Authenticatable)]
/// # pub struct User {
/// #     pub id: u64,
/// #     pub email: String,
/// #     #[serde(skip)] pub password: PasswordHash,
/// #     #[serde(skip)] pub remember_token: Option<RememberToken>,
/// # }
/// # impl OrganizationUser for User {
/// #     fn organization_email(&self) -> &str { &self.email }
/// # }
/// Application::configure()
///     .with_providers(|providers| {
///         providers.add(OrganizationServiceProvider::<User>::new());
///     });
/// ```
pub struct OrganizationServiceProvider<U: OrganizationUser> {
    _user: PhantomData<fn() -> U>,
}

impl<U: OrganizationUser> OrganizationServiceProvider<U> {
    /// Creates a new service provider bound to user type `U`.
    pub const fn new() -> Self {
        Self { _user: PhantomData }
    }
}

impl<U: OrganizationUser> Default for OrganizationServiceProvider<U> {
    fn default() -> Self {
        Self::new()
    }
}

impl<U: OrganizationUser> ServiceProvider for OrganizationServiceProvider<U> {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
        register_user_key_schema::<U>(config);
    }

    fn register(&self, app: &mut Registrar) {
        app.migrations().add(migrations());
        app.views()
            .namespace("organization", laravel::embed!("resources/views"));
        app.translations(laravel::embed!("lang"));
        app.commands().add::<PublishTranslations>();
        register_error_handling(app.errors());

        // Ensure `OrganizationRegistry` is always bound in the container, discovers any
        // `#[laravel_rust_organization::page(..)]` handlers in the standard `app` crate, and knows
        // how to resolve the authenticated `U: OrganizationUser` from incoming HTTP requests
        // without requiring route middleware to repeat `<User>`.
        app.organizations()
            .discover("app")
            .set_user_id_resolver::<U>();

        app.singleton(async |_| Ok(RoleManager::new()));
        app.singleton(async |_| Ok(OrganizationManager::new()));
        app.singleton(async |_| Ok(MemberManager::new()));
        app.singleton(async |_| Ok(InvitationManager::new()));
        app.singleton(async |_| Ok(TeamManager::new()));
        app.singleton(async |_| Ok(ActiveOrganizationManager::new()));
    }

    async fn boot(&self, app: &Container) -> laravel::Result<()> {
        require_registered_user_schema(app.config())?;

        let config = app.config().section::<OrganizationConfig>();
        let registry = app.resolve::<OrganizationRegistry>().await?;
        registry.validate_pages_on_boot()?;
        let ac = registry.access_control_ref();

        ac.validate_static_roles().map_err(|err| {
            laravel::abort_with(500, format!("Invalid AccessControl configuration: {err}"))
        })?;

        let creator_role = config.creator_role.trim();
        if creator_role.is_empty() || !ac.is_static_role(creator_role) {
            return Err(laravel::abort_with(
                500,
                format!(
                    "OrganizationConfig::creator_role `{}` is not registered in AccessControl.",
                    config.creator_role
                ),
            ));
        }

        let default_member_role = config.default_member_role.trim();
        if default_member_role.is_empty() || !ac.is_static_role(default_member_role) {
            return Err(laravel::abort_with(
                500,
                format!(
                    "OrganizationConfig::default_member_role `{}` is not registered in AccessControl.",
                    config.default_member_role
                ),
            ));
        }

        if config.invitation_expires_in_secs == 0 {
            return Err(laravel::abort_with(
                500,
                "OrganizationConfig::invitation_expires_in_secs must be greater than zero.",
            ));
        }

        if config.active_org_header.trim().is_empty() {
            return Err(laravel::abort_with(
                500,
                "OrganizationConfig::active_org_header must not be empty.",
            ));
        }

        Ok(())
    }
}
