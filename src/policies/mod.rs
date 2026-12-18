use std::future::Future;

use laravel::auth::{Access, policy};
use laravel::str::Uuid;

use crate::access::{PermissionRequest, member_has_permission};
use crate::config::OrganizationConfig;
use crate::hooks::BoxFuture;
use crate::models::{Invitation, Member, Organization, OrganizationRole, Team};
use crate::registry::OrganizationRegistry;
use crate::user::OrganizationUser;

/// Built-in tenant management actions evaluated by [`OrganizationAuthorizer`], package policies, and
/// package services.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OrganizationAction {
    OrganizationUpdate,
    OrganizationDelete,
    MemberCreate,
    MemberUpdate,
    MemberDelete,
    InvitationCreate,
    InvitationCancel,
    TeamCreate,
    TeamUpdate,
    TeamDelete,
    RoleCreate,
    RoleRead,
    RoleUpdate,
    RoleDelete,
}

impl OrganizationAction {
    /// Maps this action to its `(resource, action)` key used by dynamic database roles and
    /// custom [`AccessControl`](crate::AccessControl) permission statements.
    pub const fn resource_action(self) -> (&'static str, &'static str) {
        match self {
            Self::OrganizationUpdate => ("organization", "update"),
            Self::OrganizationDelete => ("organization", "delete"),
            Self::MemberCreate => ("member", "create"),
            Self::MemberUpdate => ("member", "update"),
            Self::MemberDelete => ("member", "delete"),
            Self::InvitationCreate => ("invitation", "create"),
            Self::InvitationCancel => ("invitation", "cancel"),
            Self::TeamCreate => ("team", "create"),
            Self::TeamUpdate => ("team", "update"),
            Self::TeamDelete => ("team", "delete"),
            Self::RoleCreate => ("ac", "create"),
            Self::RoleRead => ("ac", "read"),
            Self::RoleUpdate => ("ac", "update"),
            Self::RoleDelete => ("ac", "delete"),
        }
    }
}

/// Policy authorizer governing built-in organization actions across services and Laravel policies.
///
/// Implement this trait with plain `async fn` (optionally delegating to
/// [`DefaultOrganizationAuthorizer`] to extend default `owner` / `admin` rules) and register it
/// via `app.organizations().authorizer(...)`:
///
/// ```no_run
/// # use laravel::auth::Access;
/// # use laravel_rust_organization::{
/// #     DefaultOrganizationAuthorizer, Member, OrganizationAction, OrganizationAuthorizer,
/// # };
/// pub struct AppOrganizationAuthorizer;
///
/// impl OrganizationAuthorizer for AppOrganizationAuthorizer {
///     async fn authorize(
///         &self,
///         member: &Member,
///         action: OrganizationAction,
///     ) -> laravel::Result<Access> {
///         if action == OrganizationAction::OrganizationUpdate && member.has_role("billing") {
///             return Ok(Access::allow());
///         }
///         DefaultOrganizationAuthorizer.authorize(member, action).await
///     }
/// }
/// ```
pub trait OrganizationAuthorizer: Send + Sync + 'static {
    fn authorize(
        &self,
        member: &Member,
        action: OrganizationAction,
    ) -> impl Future<Output = laravel::Result<Access>> + Send;
}

/// Internal type-erased wrapper so [`OrganizationRegistry`] can store any
/// [`OrganizationAuthorizer`] without exposing `BoxFuture` in the public API.
pub(crate) trait ErasedOrganizationAuthorizer: Send + Sync + 'static {
    fn authorize<'a>(
        &'a self,
        member: &'a Member,
        action: OrganizationAction,
    ) -> BoxFuture<'a, laravel::Result<Access>>;
}

impl<T: OrganizationAuthorizer> ErasedOrganizationAuthorizer for T {
    fn authorize<'a>(
        &'a self,
        member: &'a Member,
        action: OrganizationAction,
    ) -> BoxFuture<'a, laravel::Result<Access>> {
        Box::pin(OrganizationAuthorizer::authorize(self, member, action))
    }
}

/// Default policy rules for built-in organization actions:
///
/// - `owner` is allowed every [`OrganizationAction`].
/// - `admin` is allowed every [`OrganizationAction`] except [`OrganizationAction::OrganizationDelete`].
/// - Any custom static permissions or runtime dynamic [`OrganizationRole`] permissions (when
///   `dynamic_access_control_enabled = true`) are also evaluated.
#[derive(Clone, Copy, Debug, Default)]
pub struct DefaultOrganizationAuthorizer;

impl OrganizationAuthorizer for DefaultOrganizationAuthorizer {
    async fn authorize(
        &self,
        member: &Member,
        action: OrganizationAction,
    ) -> laravel::Result<Access> {
        let (resource, act) = action.resource_action();
        let registry = laravel::container::resolve::<OrganizationRegistry>().await?;
        let config = laravel::config();
        let org_config = config.section::<OrganizationConfig>();
        let required = PermissionRequest::one(resource, act).into_map();

        if member_has_permission(registry.access_control_ref(), org_config, member, &required)
            .await?
        {
            Ok(Access::allow())
        } else {
            Ok(Access::deny(format!(
                "Missing required permission `{resource}:{act}`."
            )))
        }
    }
}

/// Evaluates the currently registered [`OrganizationAuthorizer`] for `member` and `action`.
pub async fn authorize_member_action(
    member: &Member,
    action: OrganizationAction,
) -> laravel::Result<Access> {
    let registry = laravel::container::resolve::<OrganizationRegistry>().await?;
    registry.authorize(member, action).await
}

/// Authorization policy for [`Organization`] operations.
///
/// Works directly with Laravel's `user.authorize(OrganizationPolicy::update, &org).await?`,
/// `user.can(...)`, and `#[validate(authorize(OrganizationPolicy::update::<User>, route))]`.
///
/// Non-members receive [`Access::deny_as_not_found()`] (`404`) so cross-tenant probes do not
/// leak whether an organization exists.
pub struct OrganizationPolicy;

impl OrganizationPolicy {
    /// Allows any current member of `org` to view it; hides `org` (`404`) from non-members.
    pub async fn view<U: OrganizationUser>(
        user: &U,
        org: &Organization,
    ) -> laravel::Result<Access> {
        let Some(_member) = Member::for_user(user, org.id).await? else {
            return Ok(Access::deny_as_not_found());
        };
        Ok(Access::allow())
    }

    /// Evaluates [`OrganizationAction::OrganizationUpdate`] through the active [`OrganizationAuthorizer`].
    pub async fn update<U: OrganizationUser>(
        user: &U,
        org: &Organization,
    ) -> laravel::Result<Access> {
        authorize_user_action(user, org.id, OrganizationAction::OrganizationUpdate).await
    }

    /// Evaluates [`OrganizationAction::OrganizationDelete`] through the active [`OrganizationAuthorizer`].
    pub async fn delete<U: OrganizationUser>(
        user: &U,
        org: &Organization,
    ) -> laravel::Result<Access> {
        authorize_user_action(user, org.id, OrganizationAction::OrganizationDelete).await
    }
}

/// Authorization policy for [`Member`] management inside an organization.
pub struct MemberPolicy;

impl MemberPolicy {
    pub async fn view_any<U: OrganizationUser>(
        user: &U,
        org: &Organization,
    ) -> laravel::Result<Access> {
        OrganizationPolicy::view(user, org).await
    }

    pub async fn create<U: OrganizationUser>(
        user: &U,
        org: &Organization,
    ) -> laravel::Result<Access> {
        authorize_user_action(user, org.id, OrganizationAction::MemberCreate).await
    }

    pub async fn update<U: OrganizationUser>(user: &U, target: &Member) -> laravel::Result<Access> {
        authorize_user_action(
            user,
            target.organization_id,
            OrganizationAction::MemberUpdate,
        )
        .await
    }

    pub async fn delete<U: OrganizationUser>(user: &U, target: &Member) -> laravel::Result<Access> {
        authorize_user_action(
            user,
            target.organization_id,
            OrganizationAction::MemberDelete,
        )
        .await
    }
}

/// Authorization policy for [`Invitation`] management inside an organization.
pub struct InvitationPolicy;

impl InvitationPolicy {
    /// Better Auth restricts listing org invitations to members permitted to create invitations.
    pub async fn view_any<U: OrganizationUser>(
        user: &U,
        org: &Organization,
    ) -> laravel::Result<Access> {
        authorize_user_action(user, org.id, OrganizationAction::InvitationCreate).await
    }

    pub async fn create<U: OrganizationUser>(
        user: &U,
        org: &Organization,
    ) -> laravel::Result<Access> {
        authorize_user_action(user, org.id, OrganizationAction::InvitationCreate).await
    }

    pub async fn cancel<U: OrganizationUser>(
        user: &U,
        invitation: &Invitation,
    ) -> laravel::Result<Access> {
        authorize_user_action(
            user,
            invitation.organization_id,
            OrganizationAction::InvitationCancel,
        )
        .await
    }
}

/// Authorization policy for [`Team`] management inside an organization.
pub struct TeamPolicy;

impl TeamPolicy {
    pub async fn view_any<U: OrganizationUser>(
        user: &U,
        org: &Organization,
    ) -> laravel::Result<Access> {
        if !laravel::config()
            .section::<OrganizationConfig>()
            .teams_enabled
        {
            return Ok(Access::deny("Teams are disabled."));
        }
        OrganizationPolicy::view(user, org).await
    }

    pub async fn create<U: OrganizationUser>(
        user: &U,
        org: &Organization,
    ) -> laravel::Result<Access> {
        if !laravel::config()
            .section::<OrganizationConfig>()
            .teams_enabled
        {
            return Ok(Access::deny("Teams are disabled."));
        }
        authorize_user_action(user, org.id, OrganizationAction::TeamCreate).await
    }

    pub async fn update<U: OrganizationUser>(user: &U, team: &Team) -> laravel::Result<Access> {
        if !laravel::config()
            .section::<OrganizationConfig>()
            .teams_enabled
        {
            return Ok(Access::deny("Teams are disabled."));
        }
        authorize_user_action(user, team.organization_id, OrganizationAction::TeamUpdate).await
    }

    pub async fn delete<U: OrganizationUser>(user: &U, team: &Team) -> laravel::Result<Access> {
        if !laravel::config()
            .section::<OrganizationConfig>()
            .teams_enabled
        {
            return Ok(Access::deny("Teams are disabled."));
        }
        authorize_user_action(user, team.organization_id, OrganizationAction::TeamDelete).await
    }
}

/// Authorization policy for dynamic [`OrganizationRole`] management.
pub struct OrganizationRolePolicy;

impl OrganizationRolePolicy {
    pub async fn view_any<U: OrganizationUser>(
        user: &U,
        org: &Organization,
    ) -> laravel::Result<Access> {
        if !laravel::config()
            .section::<OrganizationConfig>()
            .dynamic_access_control_enabled
        {
            return Ok(Access::deny("Dynamic access control is disabled."));
        }
        authorize_user_action(user, org.id, OrganizationAction::RoleRead).await
    }

    pub async fn create<U: OrganizationUser>(
        user: &U,
        org: &Organization,
    ) -> laravel::Result<Access> {
        if !laravel::config()
            .section::<OrganizationConfig>()
            .dynamic_access_control_enabled
        {
            return Ok(Access::deny("Dynamic access control is disabled."));
        }
        authorize_user_action(user, org.id, OrganizationAction::RoleCreate).await
    }

    pub async fn update<U: OrganizationUser>(
        user: &U,
        role: &OrganizationRole,
    ) -> laravel::Result<Access> {
        if !laravel::config()
            .section::<OrganizationConfig>()
            .dynamic_access_control_enabled
        {
            return Ok(Access::deny("Dynamic access control is disabled."));
        }
        authorize_user_action(user, role.organization_id, OrganizationAction::RoleUpdate).await
    }

    pub async fn delete<U: OrganizationUser>(
        user: &U,
        role: &OrganizationRole,
    ) -> laravel::Result<Access> {
        if !laravel::config()
            .section::<OrganizationConfig>()
            .dynamic_access_control_enabled
        {
            return Ok(Access::deny("Dynamic access control is disabled."));
        }
        authorize_user_action(user, role.organization_id, OrganizationAction::RoleDelete).await
    }
}

/// Concrete `#[policy]` for checking abilities directly on a resolved [`Member`]
/// (e.g. `member.authorize(MemberAccessPolicy::update_organization, ()).await?`).
pub struct MemberAccessPolicy;

#[policy]
impl MemberAccessPolicy {
    pub async fn update_organization(member: &Member) -> laravel::Result<Access> {
        authorize_member_action(member, OrganizationAction::OrganizationUpdate).await
    }

    pub async fn delete_organization(member: &Member) -> laravel::Result<Access> {
        authorize_member_action(member, OrganizationAction::OrganizationDelete).await
    }

    pub async fn manage_members(member: &Member) -> laravel::Result<Access> {
        authorize_member_action(member, OrganizationAction::MemberUpdate).await
    }

    pub async fn create_invitation(member: &Member) -> laravel::Result<Access> {
        authorize_member_action(member, OrganizationAction::InvitationCreate).await
    }

    pub async fn cancel_invitation(member: &Member) -> laravel::Result<Access> {
        authorize_member_action(member, OrganizationAction::InvitationCancel).await
    }

    pub async fn manage_teams(member: &Member) -> laravel::Result<Access> {
        authorize_member_action(member, OrganizationAction::TeamUpdate).await
    }

    pub async fn manage_roles(member: &Member) -> laravel::Result<Access> {
        authorize_member_action(member, OrganizationAction::RoleUpdate).await
    }
}

async fn authorize_user_action<U: OrganizationUser>(
    user: &U,
    organization_id: Uuid,
    action: OrganizationAction,
) -> laravel::Result<Access> {
    let Some(member) = Member::for_user(user, organization_id).await? else {
        return Ok(Access::deny_as_not_found());
    };

    authorize_member_action(&member, action).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::access::AccessControl;

    #[test]
    fn every_organization_action_maps_to_declared_default_access_control_statement() {
        let ac = AccessControl::with_defaults();
        let all_actions = [
            OrganizationAction::OrganizationUpdate,
            OrganizationAction::OrganizationDelete,
            OrganizationAction::MemberCreate,
            OrganizationAction::MemberUpdate,
            OrganizationAction::MemberDelete,
            OrganizationAction::InvitationCreate,
            OrganizationAction::InvitationCancel,
            OrganizationAction::TeamCreate,
            OrganizationAction::TeamUpdate,
            OrganizationAction::TeamDelete,
            OrganizationAction::RoleCreate,
            OrganizationAction::RoleRead,
            OrganizationAction::RoleUpdate,
            OrganizationAction::RoleDelete,
        ];

        for action in all_actions {
            let (resource, act) = action.resource_action();
            let req = PermissionRequest::one(resource, act).into_map();
            ac.validate_permissions(&req).expect(
                "built-in OrganizationAction must exist in default AccessControl statements",
            );
            assert!(
                ac.check_role_permission("owner", &req),
                "owner must hold {resource}:{act}"
            );
            if action == OrganizationAction::OrganizationDelete {
                assert!(
                    !ac.check_role_permission("admin", &req),
                    "admin must NOT hold organization:delete"
                );
            } else {
                assert!(
                    ac.check_role_permission("admin", &req),
                    "admin must hold {resource}:{act}"
                );
            }
            assert!(
                !ac.check_role_permission("member", &req),
                "member must NOT hold {resource}:{act}"
            );
        }
    }
}
