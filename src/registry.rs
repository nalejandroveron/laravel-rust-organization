use std::future::Future;
use std::sync::Arc;

use laravel::auth::Access;
use laravel::container::Registrar;
use laravel::str::Uuid;

use crate::access::AccessControl;
use crate::hooks::{
    AddMemberInput, CreateInvitationHookData, CreateOrganizationInput, OrganizationHooks,
    UpdateOrganizationInput,
};
use crate::mail::InvitationMailData;
use crate::models::{Invitation, Member, Organization, PermissionMap, Team, TeamMember};
use crate::policies::{
    DefaultOrganizationAuthorizer, ErasedOrganizationAuthorizer, OrganizationAction,
    OrganizationAuthorizer,
};

/// Internal callback used to build invitation acceptance URLs for the default invitation mailable.
pub(crate) type InvitationUrlBuilder =
    Arc<dyn Fn(&Organization, &Invitation, &str) -> String + Send + Sync>;

struct ClosureAuthorizer<F>(F);

impl<F, Fut> OrganizationAuthorizer for ClosureAuthorizer<F>
where
    F: Fn(Member, OrganizationAction) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = laravel::Result<Access>> + Send + 'static,
{
    async fn authorize(
        &self,
        member: &Member,
        action: OrganizationAction,
    ) -> laravel::Result<Access> {
        (self.0)(member.clone(), action).await
    }
}

/// Extensible package registry configured during application startup via [`RegistersOrganizations::organizations`].
///
/// Bound automatically as a singleton in Laravel's container after all service providers and
/// `with_services` callbacks finish running.
#[derive(Clone)]
pub struct OrganizationRegistry {
    access_control: AccessControl,
    authorizer: Arc<dyn ErasedOrganizationAuthorizer>,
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
    ///
    /// Accepts a plain async closure (no `Box::pin` required):
    ///
    /// ```no_run
    /// # use laravel::Application;
    /// # use laravel::auth::Access;
    /// # use laravel_rust_organization::{
    /// #     DefaultOrganizationAuthorizer, OrganizationAction, OrganizationAuthorizer,
    /// #     RegistersOrganizations,
    /// # };
    /// Application::configure().with_services(|app| {
    ///     app.organizations().authorize_with(async |member, action| {
    ///         if action == OrganizationAction::OrganizationUpdate && member.has_role("billing") {
    ///             return Ok(Access::allow());
    ///         }
    ///         DefaultOrganizationAuthorizer.authorize(&member, action).await
    ///     });
    /// });
    /// ```
    pub fn authorize_with<F, Fut>(&mut self, authorizer: F) -> &mut Self
    where
        F: Fn(Member, OrganizationAction) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<Access>> + Send + 'static,
    {
        self.authorizer = Arc::new(ClosureAuthorizer(authorizer));
        self
    }

    /// Evaluates the registered [`OrganizationAuthorizer`] for `member` and `action`.
    pub async fn authorize(
        &self,
        member: &Member,
        action: OrganizationAction,
    ) -> laravel::Result<Access> {
        self.authorizer.authorize(member, action).await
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
    pub(crate) fn hooks(&self) -> &OrganizationHooks {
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

    /// Builds an invitation acceptance URL using the registered [`Self::invitation_url`] callback,
    /// if configured.
    pub fn build_invitation_url(
        &self,
        org: &Organization,
        invitation: &Invitation,
        token: &str,
    ) -> Option<String> {
        self.invitation_url_builder
            .as_ref()
            .map(|builder| builder(org, invitation, token))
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

    /// Runs before creating an organization. Return the (optionally modified)
    /// [`CreateOrganizationInput`], or return an error to abort creation.
    pub fn before_create_organization<F, Fut>(&mut self, hook: F) -> &mut Self
    where
        F: Fn(CreateOrganizationInput, String) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<CreateOrganizationInput>> + Send + 'static,
    {
        self.hooks
            .before_create_organization
            .push(Arc::new(move |input, user_id| {
                Box::pin(hook(input, user_id))
            }));
        self
    }

    /// Runs before updating an organization. Return the (optionally modified)
    /// [`UpdateOrganizationInput`], or return an error to abort the update.
    pub fn before_update_organization<F, Fut>(&mut self, hook: F) -> &mut Self
    where
        F: Fn(UpdateOrganizationInput, Organization, Member) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<UpdateOrganizationInput>> + Send + 'static,
    {
        self.hooks
            .before_update_organization
            .push(Arc::new(move |input, org, member| {
                Box::pin(hook(input, org, member))
            }));
        self
    }

    /// Runs before deleting an organization. Return an error to abort deletion.
    pub fn before_delete_organization<F, Fut>(&mut self, hook: F) -> &mut Self
    where
        F: Fn(Organization, Member) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<()>> + Send + 'static,
    {
        self.hooks
            .before_delete_organization
            .push(Arc::new(move |org, member| Box::pin(hook(org, member))));
        self
    }

    /// Runs before adding a member. Return the (optionally modified) [`AddMemberInput`], or
    /// return an error to abort.
    pub fn before_add_member<F, Fut>(&mut self, hook: F) -> &mut Self
    where
        F: Fn(AddMemberInput, Organization) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<AddMemberInput>> + Send + 'static,
    {
        self.hooks
            .before_add_member
            .push(Arc::new(move |input, org| Box::pin(hook(input, org))));
        self
    }

    /// Runs before removing a member (or when a member leaves). Return an error to abort.
    pub fn before_remove_member<F, Fut>(&mut self, hook: F) -> &mut Self
    where
        F: Fn(Member, Organization) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<()>> + Send + 'static,
    {
        self.hooks
            .before_remove_member
            .push(Arc::new(move |member, org| Box::pin(hook(member, org))));
        self
    }

    /// Runs before updating a member's roles. Return the (optionally modified) role list, or
    /// return an error to abort.
    pub fn before_update_member_role<F, Fut>(&mut self, hook: F) -> &mut Self
    where
        F: Fn(Member, Vec<String>, Organization) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<Vec<String>>> + Send + 'static,
    {
        self.hooks
            .before_update_member_role
            .push(Arc::new(move |member, roles, org| {
                Box::pin(hook(member, roles, org))
            }));
        self
    }

    /// Runs before creating an invitation. Return the (optionally modified)
    /// [`CreateInvitationHookData`], or return an error to abort.
    pub fn before_create_invitation<F, Fut>(&mut self, hook: F) -> &mut Self
    where
        F: Fn(CreateInvitationHookData, Organization) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<CreateInvitationHookData>> + Send + 'static,
    {
        self.hooks
            .before_create_invitation
            .push(Arc::new(move |data, org| Box::pin(hook(data, org))));
        self
    }

    /// Runs before accepting an invitation. Return an error to abort.
    pub fn before_accept_invitation<F, Fut>(&mut self, hook: F) -> &mut Self
    where
        F: Fn(Invitation, Organization) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<()>> + Send + 'static,
    {
        self.hooks
            .before_accept_invitation
            .push(Arc::new(move |inv, org| Box::pin(hook(inv, org))));
        self
    }

    /// Runs before rejecting an invitation. Return an error to abort.
    pub fn before_reject_invitation<F, Fut>(&mut self, hook: F) -> &mut Self
    where
        F: Fn(Invitation, Organization) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<()>> + Send + 'static,
    {
        self.hooks
            .before_reject_invitation
            .push(Arc::new(move |inv, org| Box::pin(hook(inv, org))));
        self
    }

    /// Runs before canceling an invitation. Return an error to abort.
    pub fn before_cancel_invitation<F, Fut>(&mut self, hook: F) -> &mut Self
    where
        F: Fn(Invitation, Organization) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<()>> + Send + 'static,
    {
        self.hooks
            .before_cancel_invitation
            .push(Arc::new(move |inv, org| Box::pin(hook(inv, org))));
        self
    }

    /// Runs before creating a team. Return the (optionally modified) team name, or return an error
    /// to abort.
    pub fn before_create_team<F, Fut>(&mut self, hook: F) -> &mut Self
    where
        F: Fn(String, Organization) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<String>> + Send + 'static,
    {
        self.hooks
            .before_create_team
            .push(Arc::new(move |name, org| Box::pin(hook(name, org))));
        self
    }

    /// Runs before updating a team's name. Return the (optionally modified) team name, or return
    /// an error to abort.
    pub fn before_update_team<F, Fut>(&mut self, hook: F) -> &mut Self
    where
        F: Fn(String, Team, Organization) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<String>> + Send + 'static,
    {
        self.hooks
            .before_update_team
            .push(Arc::new(move |name, team, org| {
                Box::pin(hook(name, team, org))
            }));
        self
    }

    /// Runs before deleting a team. Return an error to abort.
    pub fn before_delete_team<F, Fut>(&mut self, hook: F) -> &mut Self
    where
        F: Fn(Team, Organization) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<()>> + Send + 'static,
    {
        self.hooks
            .before_delete_team
            .push(Arc::new(move |team, org| Box::pin(hook(team, org))));
        self
    }

    /// Runs before adding a member to a team. Return an error to abort.
    pub fn before_add_team_member<F, Fut>(&mut self, hook: F) -> &mut Self
    where
        F: Fn(Team, String, Organization) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<()>> + Send + 'static,
    {
        self.hooks
            .before_add_team_member
            .push(Arc::new(move |team, user_id, org| {
                Box::pin(hook(team, user_id, org))
            }));
        self
    }

    /// Runs before removing a member from a team. Return an error to abort.
    pub fn before_remove_team_member<F, Fut>(&mut self, hook: F) -> &mut Self
    where
        F: Fn(TeamMember, Team, Organization) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<()>> + Send + 'static,
    {
        self.hooks
            .before_remove_team_member
            .push(Arc::new(move |tm, team, org| Box::pin(hook(tm, team, org))));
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
