use std::future::Future;
use std::sync::Arc;

use laravel::auth::Access;
use laravel::container::Registrar;
use laravel::str::Uuid;

use crate::access::AccessControl;
use crate::hooks::{
    AddMemberInput, BoxFuture, CreateInvitationHookData, CreateOrganizationInput,
    OrganizationHooks, UpdateOrganizationInput,
};
use crate::mail::InvitationMailData;
use crate::models::{Invitation, Member, Organization, PermissionMap, Team, TeamMember};
use crate::policies::{DefaultOrganizationAuthorizer, OrganizationAction, OrganizationAuthorizer};

/// Optional callback used to build invitation acceptance URLs for the default invitation mailable.
pub type InvitationUrlBuilder =
    Arc<dyn Fn(&Organization, &Invitation, &str) -> String + Send + Sync>;

struct ClosureAuthorizer<F>(F);

impl<F> OrganizationAuthorizer for ClosureAuthorizer<F>
where
    F: for<'a> Fn(&'a Member, OrganizationAction) -> BoxFuture<'a, laravel::Result<Access>>
        + Send
        + Sync
        + 'static,
{
    fn authorize<'a>(
        &'a self,
        member: &'a Member,
        action: OrganizationAction,
    ) -> BoxFuture<'a, laravel::Result<Access>> {
        (self.0)(member, action)
    }
}

/// Extensible package registry configured during application startup via [`RegistersOrganizations::organizations`].
///
/// Bound automatically as a singleton in Laravel's container after all service providers and
/// `with_services` callbacks finish running.
#[derive(Clone)]
pub struct OrganizationRegistry {
    access_control: AccessControl,
    authorizer: Arc<dyn OrganizationAuthorizer>,
    hooks: OrganizationHooks,
    invitation_url_builder: Option<InvitationUrlBuilder>,
}

impl Default for OrganizationRegistry {
    fn default() -> Self {
        Self {
            access_control: AccessControl::with_defaults(),
            authorizer: Arc::new(DefaultOrganizationAuthorizer),
            hooks: OrganizationHooks::default(),
            invitation_url_builder: None,
        }
    }
}

impl std::fmt::Debug for OrganizationRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OrganizationRegistry")
            .field("access_control", &self.access_control)
            .field("hooks", &self.hooks)
            .field(
                "invitation_url_builder",
                &self.invitation_url_builder.is_some(),
            )
            .finish()
    }
}

impl OrganizationRegistry {
    /// Registers additional static role names (e.g., `"billing"`, `"support"`) so they can be
    /// assigned to members and checked inside Laravel `#[policy]` structs or a custom
    /// [`OrganizationAuthorizer`] without needing to configure permission maps.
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

    /// Overrides the policy [`OrganizationAuthorizer`] used by all package policies and services.
    ///
    /// Your implementation may call [`DefaultOrganizationAuthorizer::authorize`] to extend the default
    /// `owner` / `admin` rules instead of replacing them from scratch.
    pub fn authorizer<A: OrganizationAuthorizer>(&mut self, authorizer: A) -> &mut Self {
        self.authorizer = Arc::new(authorizer);
        self
    }

    /// Closure shorthand for [`Self::authorizer`].
    pub fn authorize_with<F>(&mut self, authorizer: F) -> &mut Self
    where
        F: for<'a> Fn(&'a Member, OrganizationAction) -> BoxFuture<'a, laravel::Result<Access>>
            + Send
            + Sync
            + 'static,
    {
        self.authorizer = Arc::new(ClosureAuthorizer(authorizer));
        self
    }

    /// Returns the active [`OrganizationAuthorizer`].
    pub fn authorizer_ref(&self) -> &dyn OrganizationAuthorizer {
        self.authorizer.as_ref()
    }

    /// Returns a cloned `Arc` to the active [`OrganizationAuthorizer`].
    pub fn authorizer_arc(&self) -> Arc<dyn OrganizationAuthorizer> {
        self.authorizer.clone()
    }

    /// Customizes the [`AccessControl`] statements and static role permission maps in place
    /// (primarily for dynamic RBAC statements or fine-grained permission-based roles).
    ///
    /// ```no_run
    /// # use laravel::Application;
    /// # use laravel_rust_organization::{PermissionRequest, RegistersOrganizations};
    /// Application::configure().with_services(|app| {
    ///     app.organizations().access_control(|ac| {
    ///         ac.resource("project", ["create", "update", "delete"])
    ///             .extend_role("admin", PermissionRequest::new().allow("project", ["create", "update"]));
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

    /// Returns a reference to registered hooks and dynamic limit resolvers.
    pub fn hooks(&self) -> &OrganizationHooks {
        &self.hooks
    }

    /// Registers a custom URL builder for the default invitation email (`(org, invitation, token) -> url`).
    pub fn invitation_url<F>(&mut self, builder: F) -> &mut Self
    where
        F: Fn(&Organization, &Invitation, &str) -> String + Send + Sync + 'static,
    {
        self.invitation_url_builder = Some(Arc::new(builder));
        self
    }

    /// Returns the configured invitation URL builder, if any.
    pub fn invitation_url_builder(&self) -> Option<&InvitationUrlBuilder> {
        self.invitation_url_builder.as_ref()
    }

    /// Registers a custom invitation email sender (for sending your own `#[derive(Mailable)]`
    /// with custom subject, layout, headers, attachments, or provider templates).
    ///
    /// When set, this callback replaces the built-in
    /// [`OrganizationInvitationEmail`](crate::OrganizationInvitationEmail) automatically.
    pub fn send_invitation_email<F, Fut>(&mut self, sender: F) -> &mut Self
    where
        F: Fn(InvitationMailData) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<()>> + Send + 'static,
    {
        self.hooks.send_invitation_email = Some(Arc::new(move |data| Box::pin(sender(data))));
        self
    }

    // ---- Dynamic limit resolvers ----

    /// Dynamic per-user organization creation limit (`None` = unlimited).
    pub fn organization_limit<F, Fut>(&mut self, callback: F) -> &mut Self
    where
        F: Fn(String) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<Option<u64>>> + Send + 'static,
    {
        self.hooks.organization_limit = Some(Arc::new(move |uid| Box::pin(callback(uid))));
        self
    }

    /// Dynamic per-organization membership limit (`None` = unlimited).
    pub fn membership_limit<F, Fut>(&mut self, callback: F) -> &mut Self
    where
        F: Fn(Organization) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<Option<u64>>> + Send + 'static,
    {
        self.hooks.membership_limit = Some(Arc::new(move |org| Box::pin(callback(org))));
        self
    }

    /// Dynamic per-inviter pending invitation limit (`None` = unlimited).
    pub fn invitation_limit<F, Fut>(&mut self, callback: F) -> &mut Self
    where
        F: Fn(String, Organization) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<Option<u64>>> + Send + 'static,
    {
        self.hooks.invitation_limit = Some(Arc::new(move |uid, org| Box::pin(callback(uid, org))));
        self
    }

    /// Dynamic per-organization team limit (`None` = unlimited).
    pub fn maximum_teams<F, Fut>(&mut self, callback: F) -> &mut Self
    where
        F: Fn(Organization) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<Option<u64>>> + Send + 'static,
    {
        self.hooks.maximum_teams = Some(Arc::new(move |org| Box::pin(callback(org))));
        self
    }

    /// Dynamic per-team member limit (`None` = unlimited).
    pub fn maximum_members_per_team<F, Fut>(&mut self, callback: F) -> &mut Self
    where
        F: Fn(Organization, Team) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<Option<u64>>> + Send + 'static,
    {
        self.hooks.maximum_members_per_team =
            Some(Arc::new(move |org, team| Box::pin(callback(org, team))));
        self
    }

    /// Dynamic per-organization dynamic role limit (`None` = unlimited).
    pub fn maximum_roles_per_organization<F, Fut>(&mut self, callback: F) -> &mut Self
    where
        F: Fn(Organization) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<Option<u64>>> + Send + 'static,
    {
        self.hooks.maximum_roles_per_organization =
            Some(Arc::new(move |org| Box::pin(callback(org))));
        self
    }

    /// Resolves which organization should be set active when `user_id` logs in (used when
    /// `OrganizationConfig::auto_set_active_org_on_login` is `true`).
    pub fn initial_active_organization<F, Fut>(&mut self, callback: F) -> &mut Self
    where
        F: Fn(String) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<Option<Uuid>>> + Send + 'static,
    {
        self.hooks.initial_active_organization = Some(Arc::new(move |uid| Box::pin(callback(uid))));
        self
    }

    // ---- Lifecycle before_* hooks ----

    pub fn before_create_organization<F>(&mut self, hook: F) -> &mut Self
    where
        F: for<'a> Fn(
                &'a mut CreateOrganizationInput,
                &'a str,
            ) -> BoxFuture<'a, laravel::Result<()>>
            + Send
            + Sync
            + 'static,
    {
        self.hooks.before_create_organization.push(Arc::new(hook));
        self
    }

    pub fn before_update_organization<F>(&mut self, hook: F) -> &mut Self
    where
        F: for<'a> Fn(
                &'a mut UpdateOrganizationInput,
                &'a Organization,
                &'a Member,
            ) -> BoxFuture<'a, laravel::Result<()>>
            + Send
            + Sync
            + 'static,
    {
        self.hooks.before_update_organization.push(Arc::new(hook));
        self
    }

    pub fn before_delete_organization<F>(&mut self, hook: F) -> &mut Self
    where
        F: for<'a> Fn(&'a Organization, &'a Member) -> BoxFuture<'a, laravel::Result<()>>
            + Send
            + Sync
            + 'static,
    {
        self.hooks.before_delete_organization.push(Arc::new(hook));
        self
    }

    pub fn before_add_member<F>(&mut self, hook: F) -> &mut Self
    where
        F: for<'a> Fn(
                &'a mut AddMemberInput,
                &'a Organization,
            ) -> BoxFuture<'a, laravel::Result<()>>
            + Send
            + Sync
            + 'static,
    {
        self.hooks.before_add_member.push(Arc::new(hook));
        self
    }

    pub fn before_remove_member<F>(&mut self, hook: F) -> &mut Self
    where
        F: for<'a> Fn(&'a Member, &'a Organization) -> BoxFuture<'a, laravel::Result<()>>
            + Send
            + Sync
            + 'static,
    {
        self.hooks.before_remove_member.push(Arc::new(hook));
        self
    }

    pub fn before_update_member_role<F>(&mut self, hook: F) -> &mut Self
    where
        F: for<'a> Fn(
                &'a Member,
                &'a mut Vec<String>,
                &'a Organization,
            ) -> BoxFuture<'a, laravel::Result<()>>
            + Send
            + Sync
            + 'static,
    {
        self.hooks.before_update_member_role.push(Arc::new(hook));
        self
    }

    pub fn before_create_invitation<F>(&mut self, hook: F) -> &mut Self
    where
        F: for<'a> Fn(
                &'a mut CreateInvitationHookData,
                &'a Organization,
            ) -> BoxFuture<'a, laravel::Result<()>>
            + Send
            + Sync
            + 'static,
    {
        self.hooks.before_create_invitation.push(Arc::new(hook));
        self
    }

    pub fn before_accept_invitation<F>(&mut self, hook: F) -> &mut Self
    where
        F: for<'a> Fn(&'a Invitation, &'a Organization) -> BoxFuture<'a, laravel::Result<()>>
            + Send
            + Sync
            + 'static,
    {
        self.hooks.before_accept_invitation.push(Arc::new(hook));
        self
    }

    pub fn before_reject_invitation<F>(&mut self, hook: F) -> &mut Self
    where
        F: for<'a> Fn(&'a Invitation, &'a Organization) -> BoxFuture<'a, laravel::Result<()>>
            + Send
            + Sync
            + 'static,
    {
        self.hooks.before_reject_invitation.push(Arc::new(hook));
        self
    }

    pub fn before_cancel_invitation<F>(&mut self, hook: F) -> &mut Self
    where
        F: for<'a> Fn(&'a Invitation, &'a Organization) -> BoxFuture<'a, laravel::Result<()>>
            + Send
            + Sync
            + 'static,
    {
        self.hooks.before_cancel_invitation.push(Arc::new(hook));
        self
    }

    pub fn before_create_team<F>(&mut self, hook: F) -> &mut Self
    where
        F: for<'a> Fn(&'a mut String, &'a Organization) -> BoxFuture<'a, laravel::Result<()>>
            + Send
            + Sync
            + 'static,
    {
        self.hooks.before_create_team.push(Arc::new(hook));
        self
    }

    pub fn before_update_team<F>(&mut self, hook: F) -> &mut Self
    where
        F: for<'a> Fn(
                &'a mut String,
                &'a Team,
                &'a Organization,
            ) -> BoxFuture<'a, laravel::Result<()>>
            + Send
            + Sync
            + 'static,
    {
        self.hooks.before_update_team.push(Arc::new(hook));
        self
    }

    pub fn before_delete_team<F>(&mut self, hook: F) -> &mut Self
    where
        F: for<'a> Fn(&'a Team, &'a Organization) -> BoxFuture<'a, laravel::Result<()>>
            + Send
            + Sync
            + 'static,
    {
        self.hooks.before_delete_team.push(Arc::new(hook));
        self
    }

    pub fn before_add_team_member<F>(&mut self, hook: F) -> &mut Self
    where
        F: for<'a> Fn(&'a Team, &'a str, &'a Organization) -> BoxFuture<'a, laravel::Result<()>>
            + Send
            + Sync
            + 'static,
    {
        self.hooks.before_add_team_member.push(Arc::new(hook));
        self
    }

    pub fn before_remove_team_member<F>(&mut self, hook: F) -> &mut Self
    where
        F: for<'a> Fn(
                &'a TeamMember,
                &'a Team,
                &'a Organization,
            ) -> BoxFuture<'a, laravel::Result<()>>
            + Send
            + Sync
            + 'static,
    {
        self.hooks.before_remove_team_member.push(Arc::new(hook));
        self
    }
}

/// Extension trait adding `.organizations()` to Laravel's [`Registrar`] for configuring
/// `laravel-rust-organization` inside `ServiceProvider::register` or `Application::with_services`.
pub trait RegistersOrganizations {
    fn organizations(&mut self) -> &mut OrganizationRegistry;
}

impl RegistersOrganizations for Registrar {
    fn organizations(&mut self) -> &mut OrganizationRegistry {
        self.builder()
    }
}
