use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use laravel::container::Registrar;
use laravel::http::Request;
use laravel::routing::RouteHandler;
use laravel::str::Uuid;

use crate::access::AccessControl;
use crate::models::{Invitation, Organization, PermissionMap, Team};
use crate::pages::{__Page, __PageKind, OrganizationPages};
use crate::user::{OrganizationUser, UserId};

/// Internal boxed `Send` future used for type-erased resolvers.
pub(crate) type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Internal callback used to build invitation acceptance URLs.
pub(crate) type InvitationUrlBuilder =
    Arc<dyn Fn(&Organization, &Invitation, &str) -> String + Send + Sync>;

/// Internal type-erased resolver extracting the authenticated user's organization ID from a request.
/// Registered once by [`OrganizationServiceProvider`](crate::OrganizationServiceProvider) so route
/// middleware never needs a `<User>` type parameter.
pub(crate) type RequestUserIdResolver = Arc<
    dyn for<'a> Fn(&'a Request) -> BoxFuture<'a, laravel::Result<Option<UserId>>> + Send + Sync,
>;

pub(crate) type OrgLimitFn =
    Arc<dyn Fn(UserId) -> BoxFuture<'static, laravel::Result<Option<u64>>> + Send + Sync>;
pub(crate) type MembershipLimitFn =
    Arc<dyn Fn(Organization) -> BoxFuture<'static, laravel::Result<Option<u64>>> + Send + Sync>;
pub(crate) type InvitationLimitFn = Arc<
    dyn Fn(UserId, Organization) -> BoxFuture<'static, laravel::Result<Option<u64>>> + Send + Sync,
>;
pub(crate) type TeamLimitFn =
    Arc<dyn Fn(Organization) -> BoxFuture<'static, laravel::Result<Option<u64>>> + Send + Sync>;
pub(crate) type TeamMemberLimitFn = Arc<
    dyn Fn(Organization, Team) -> BoxFuture<'static, laravel::Result<Option<u64>>> + Send + Sync,
>;
pub(crate) type RoleLimitFn =
    Arc<dyn Fn(Organization) -> BoxFuture<'static, laravel::Result<Option<u64>>> + Send + Sync>;
pub(crate) type InitialActiveOrgFn =
    Arc<dyn Fn(UserId) -> BoxFuture<'static, laravel::Result<Option<Uuid>>> + Send + Sync>;

/// Collection of dynamic limit and initial-organization resolvers registered on [`OrganizationRegistry`].
#[derive(Clone, Default)]
pub(crate) struct OrganizationResolvers {
    pub(crate) organization_limit: Option<OrgLimitFn>,
    pub(crate) membership_limit: Option<MembershipLimitFn>,
    pub(crate) invitation_limit: Option<InvitationLimitFn>,
    pub(crate) maximum_teams: Option<TeamLimitFn>,
    pub(crate) maximum_members_per_team: Option<TeamMemberLimitFn>,
    pub(crate) maximum_roles_per_organization: Option<RoleLimitFn>,
    pub(crate) initial_active_organization: Option<InitialActiveOrgFn>,
}

impl std::fmt::Debug for OrganizationResolvers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OrganizationResolvers")
            .field("organization_limit", &self.organization_limit.is_some())
            .field("membership_limit", &self.membership_limit.is_some())
            .field("invitation_limit", &self.invitation_limit.is_some())
            .field("maximum_teams", &self.maximum_teams.is_some())
            .field(
                "maximum_members_per_team",
                &self.maximum_members_per_team.is_some(),
            )
            .field(
                "maximum_roles_per_organization",
                &self.maximum_roles_per_organization.is_some(),
            )
            .field(
                "initial_active_organization",
                &self.initial_active_organization.is_some(),
            )
            .finish()
    }
}

/// Extensible package registry configured during application startup via [`RegistersOrganizations::organizations`].
///
/// Bound automatically as a singleton in Laravel's container after all service providers and
/// `with_services` callbacks finish running.
#[derive(Clone, Default)]
pub struct OrganizationRegistry {
    access_control: AccessControl,
    resolvers: OrganizationResolvers,
    pages: OrganizationPages,
    invitation_url_builder: Option<InvitationUrlBuilder>,
    user_id_resolver: Option<RequestUserIdResolver>,
}

impl std::fmt::Debug for OrganizationRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OrganizationRegistry")
            .field("access_control", &self.access_control)
            .field("resolvers", &self.resolvers)
            .field("pages", &self.pages)
            .field(
                "invitation_url_builder",
                &self.invitation_url_builder.is_some(),
            )
            .field("user_id_resolver", &self.user_id_resolver.is_some())
            .finish()
    }
}

impl OrganizationRegistry {
    /// Registers additional static role names (e.g., `"billing"`, `"support"`) so they can be
    /// assigned to members and checked inside Laravel `#[policy]` structs or route middleware
    /// without needing to configure permission maps.
    pub fn static_roles<I, S>(&mut self, roles: I) -> &mut Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        for role in roles {
            let name = role.into();
            if !self.access_control.is_static_role(&name) {
                self.access_control.define_role(name, PermissionMap::new());
            }
        }
        self
    }

    /// Customizes the [`AccessControl`] statements and static role permission maps in place
    /// (adding resources, extending or revoking role permissions, or defining new static roles).
    ///
    /// ```no_run
    /// # use laravel::Application;
    /// # use laravel_rust_organization::{PermissionRequest, RegistersOrganizations};
    /// Application::configure().with_services(|app| {
    ///     app.organizations().access_control(|ac| {
    ///         ac.resource("project", ["create", "update", "delete"])
    ///             .extend_role("admin", PermissionRequest::new().allow("project", ["create", "update"]))
    ///             .revoke_from_role("admin", PermissionRequest::one("team", "delete"))
    ///             .define_role("billing", PermissionRequest::one("organization", "update"));
    ///     });
    /// });
    /// ```
    pub fn access_control(&mut self, configure: impl FnOnce(&mut AccessControl)) -> &mut Self {
        configure(&mut self.access_control);
        self
    }

    /// Replaces the entire [`AccessControl`] configuration.
    pub fn set_access_control(&mut self, access_control: AccessControl) -> &mut Self {
        self.access_control = access_control;
        self
    }

    /// Returns a reference to the configured [`AccessControl`].
    pub fn access_control_ref(&self) -> &AccessControl {
        &self.access_control
    }

    /// Returns a reference to registered dynamic limit and initial-organization resolvers.
    pub(crate) fn resolvers(&self) -> &OrganizationResolvers {
        &self.resolvers
    }

    /// Registers the request user-ID resolver for `U` (called by `OrganizationServiceProvider<U>`).
    pub(crate) fn set_user_id_resolver<U: OrganizationUser>(&mut self) {
        self.user_id_resolver = Some(Arc::new(|request: &Request| {
            Box::pin(async move {
                Ok(request
                    .user::<U>()
                    .await?
                    .map(|user| user.organization_user_id()))
            })
        }));
    }

    /// Resolves the authenticated user's organization ID from `request` using the user type
    /// registered with `OrganizationServiceProvider<U>`.
    pub(crate) async fn resolve_request_user_id(
        &self,
        request: &Request,
    ) -> laravel::Result<Option<UserId>> {
        let resolver = self.user_id_resolver.as_ref().ok_or_else(|| {
            laravel::abort_with(
                500,
                "OrganizationServiceProvider::<User>::new() must be registered before using organization middleware.",
            )
        })?;
        resolver(request).await
    }

    /// Discovers handlers marked with [`#[laravel_rust_organization::page(..)]`](crate::page) in
    /// `crate_name`.
    ///
    /// [`OrganizationServiceProvider`](crate::OrganizationServiceProvider) automatically discovers
    /// the application's `"app"` crate, so standard Laravel for Rust apps need no extra setup.
    /// Call `discover(env!("CARGO_CRATE_NAME"))` if your marked handlers live in another crate
    /// (such as a workspace package or integration test). Calling `discover` twice for the same
    /// crate has no effect.
    ///
    /// ```no_run
    /// # use laravel::Application;
    /// # use laravel_rust_organization::RegistersOrganizations;
    /// Application::configure().with_services(|app| {
    ///     app.organizations().discover(env!("CARGO_CRATE_NAME"));
    /// });
    /// ```
    pub fn discover(&mut self, crate_name: &str) -> &mut Self {
        if self.pages.discovered_crates.insert(crate_name.to_owned()) {
            for page in inventory::iter::<__Page>
                .into_iter()
                .filter(|page| page.crate_name == crate_name)
            {
                (page.register)(self);
            }
        }
        self
    }

    #[doc(hidden)]
    pub fn __page<H, T>(&mut self, kind: __PageKind, handler: H, location: &'static str)
    where
        H: RouteHandler<T> + Copy + Send + Sync + 'static,
    {
        self.pages.mark(kind, handler, location);
    }

    pub(crate) fn validate_pages_on_boot(&self) -> laravel::Result<()> {
        self.pages.validate_on_boot()
    }

    /// Registers a custom URL builder for invitations (`(org, invitation, token) -> url`).
    ///
    /// Prefer marking your invitation acceptance route handler with
    /// [`#[laravel_rust_organization::page(accept_invitation)]`](crate::page) for standard
    /// Laravel for Rust routes. Use `invitation_url(...)` when you need a custom URL shape
    /// (for example, an external SPA URL or embedding `org.slug` / `invitation.id`). When set,
    /// `invitation_url(...)` takes precedence over a marked page.
    ///
    /// Used both for the default [`OrganizationInvitationEmail`](crate::OrganizationInvitationEmail)
    /// and passed on the [`InvitationCreated`](crate::events::InvitationCreated) event.
    pub fn invitation_url<F>(&mut self, builder: F) -> &mut Self
    where
        F: Fn(&Organization, &Invitation, &str) -> String + Send + Sync + 'static,
    {
        self.invitation_url_builder = Some(Arc::new(builder));
        self
    }

    /// Resolves an invitation acceptance URL using [`Self::invitation_url`] if configured, falling
    /// back to the handler marked [`#[laravel_rust_organization::page(accept_invitation)]`](crate::page).
    pub(crate) fn resolve_invitation_url(
        &self,
        org: &Organization,
        invitation: &Invitation,
        token: &str,
    ) -> laravel::Result<Option<String>> {
        if let Some(builder) = &self.invitation_url_builder {
            return Ok(Some(builder(org, invitation, token)));
        }

        if let Some(page) = &self.pages.accept_invitation {
            return Ok(Some((page.build_url)(token)?));
        }

        Ok(None)
    }

    /// Builds an invitation acceptance URL using [`Self::invitation_url`] or the handler marked
    /// [`#[laravel_rust_organization::page(accept_invitation)]`](crate::page), if configured.
    pub fn build_invitation_url(
        &self,
        org: &Organization,
        invitation: &Invitation,
        token: &str,
    ) -> Option<String> {
        self.resolve_invitation_url(org, invitation, token)
            .ok()
            .flatten()
    }

    // ---- Dynamic limit resolvers ----

    /// Dynamic per-user organization creation limit (`None` = unlimited).
    pub fn organization_limit<F, Fut>(&mut self, callback: F) -> &mut Self
    where
        F: Fn(UserId) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<Option<u64>>> + Send + 'static,
    {
        self.resolvers.organization_limit = Some(Arc::new(move |uid| Box::pin(callback(uid))));
        self
    }

    /// Dynamic per-organization membership limit (`None` = unlimited).
    pub fn membership_limit<F, Fut>(&mut self, callback: F) -> &mut Self
    where
        F: Fn(Organization) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<Option<u64>>> + Send + 'static,
    {
        self.resolvers.membership_limit = Some(Arc::new(move |org| Box::pin(callback(org))));
        self
    }

    /// Dynamic per-inviter pending invitation limit (`None` = unlimited).
    pub fn invitation_limit<F, Fut>(&mut self, callback: F) -> &mut Self
    where
        F: Fn(UserId, Organization) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<Option<u64>>> + Send + 'static,
    {
        self.resolvers.invitation_limit =
            Some(Arc::new(move |uid, org| Box::pin(callback(uid, org))));
        self
    }

    /// Dynamic per-organization team limit (`None` = unlimited).
    pub fn maximum_teams<F, Fut>(&mut self, callback: F) -> &mut Self
    where
        F: Fn(Organization) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<Option<u64>>> + Send + 'static,
    {
        self.resolvers.maximum_teams = Some(Arc::new(move |org| Box::pin(callback(org))));
        self
    }

    /// Dynamic per-team member limit (`None` = unlimited).
    pub fn maximum_members_per_team<F, Fut>(&mut self, callback: F) -> &mut Self
    where
        F: Fn(Organization, Team) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<Option<u64>>> + Send + 'static,
    {
        self.resolvers.maximum_members_per_team =
            Some(Arc::new(move |org, team| Box::pin(callback(org, team))));
        self
    }

    /// Dynamic per-organization dynamic role limit (`None` = unlimited).
    pub fn maximum_roles_per_organization<F, Fut>(&mut self, callback: F) -> &mut Self
    where
        F: Fn(Organization) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<Option<u64>>> + Send + 'static,
    {
        self.resolvers.maximum_roles_per_organization =
            Some(Arc::new(move |org| Box::pin(callback(org))));
        self
    }

    /// Resolves which organization should be set active when `user_id` logs in (used when
    /// `OrganizationConfig::auto_set_active_org_on_login` is `true`).
    pub fn initial_active_organization<F, Fut>(&mut self, callback: F) -> &mut Self
    where
        F: Fn(UserId) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<Option<Uuid>>> + Send + 'static,
    {
        self.resolvers.initial_active_organization =
            Some(Arc::new(move |uid| Box::pin(callback(uid))));
        self
    }
}

/// Extension trait adding `.organizations()` to Laravel's [`Registrar`] for configuring
/// `laravel-rust-organization` inside `ServiceProvider::register` or `Application::with_services`.
pub trait RegistersOrganizations {
    /// Returns a mutable reference to the application's [`OrganizationRegistry`].
    fn organizations(&mut self) -> &mut OrganizationRegistry;
}

impl RegistersOrganizations for Registrar {
    fn organizations(&mut self) -> &mut OrganizationRegistry {
        self.builder()
    }
}
