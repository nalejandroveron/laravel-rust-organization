use laravel::auth::Access;
use laravel::str::Uuid;

use crate::access::{PermissionRequest, member_has_permission};
use crate::config::OrganizationConfig;
use crate::models::{Invitation, Member, Organization, OrganizationRole, Team};
use crate::registry::OrganizationRegistry;
use crate::user::OrganizationUser;

/// Built-in tenant management actions evaluated against [`AccessControl`](crate::AccessControl)
/// by package policies and package services.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OrganizationAction {
    /// Update an organization's attributes (`organization:update`).
    OrganizationUpdate,
    /// Delete an organization (`organization:delete`).
    OrganizationDelete,
    /// Add a member to an organization (`member:create`).
    MemberCreate,
    /// Update a member's roles (`member:update`).
    MemberUpdate,
    /// Remove a member from an organization (`member:delete`).
    MemberDelete,
    /// Create or list organization invitations (`invitation:create`).
    InvitationCreate,
    /// Cancel a pending organization invitation (`invitation:cancel`).
    InvitationCancel,
    /// Create a team inside an organization (`team:create`).
    TeamCreate,
    /// Update a team or its membership (`team:update`).
    TeamUpdate,
    /// Delete a team (`team:delete`).
    TeamDelete,
    /// Create a dynamic organization role (`ac:create`).
    RoleCreate,
    /// Read or list dynamic organization roles (`ac:read`).
    RoleRead,
    /// Update a dynamic organization role (`ac:update`).
    RoleUpdate,
    /// Delete a dynamic organization role (`ac:delete`).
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

/// Evaluates whether `member` holds the permission for `action` against the configured
/// [`AccessControl`](crate::AccessControl) (static roles + optional dynamic database roles).
pub async fn authorize_member_action(
    member: &Member,
    action: OrganizationAction,
) -> laravel::Result<Access> {
    let (resource, act) = action.resource_action();
    let registry = laravel::container::resolve::<OrganizationRegistry>().await?;
    let config = laravel::config();
    let org_config = config.section::<OrganizationConfig>();
    let required = PermissionRequest::one(resource, act).into_map();

    if member_has_permission(registry.access_control_ref(), org_config, member, &required).await? {
        Ok(Access::allow())
    } else {
        Ok(Access::deny(format!(
            "Missing required permission `{resource}:{act}`."
        )))
    }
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

    /// Evaluates [`OrganizationAction::OrganizationUpdate`] against [`AccessControl`](crate::AccessControl).
    pub async fn update<U: OrganizationUser>(
        user: &U,
        org: &Organization,
    ) -> laravel::Result<Access> {
        authorize_user_action(user, org.id, OrganizationAction::OrganizationUpdate).await
    }

    /// Evaluates [`OrganizationAction::OrganizationDelete`] against [`AccessControl`](crate::AccessControl).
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
    /// Allows any current member of `org` to list members; hides `org` (`404`) from non-members.
    pub async fn view_any<U: OrganizationUser>(
        user: &U,
        org: &Organization,
    ) -> laravel::Result<Access> {
        OrganizationPolicy::view(user, org).await
    }

    /// Evaluates [`OrganizationAction::MemberCreate`] against [`AccessControl`](crate::AccessControl).
    pub async fn create<U: OrganizationUser>(
        user: &U,
        org: &Organization,
    ) -> laravel::Result<Access> {
        authorize_user_action(user, org.id, OrganizationAction::MemberCreate).await
    }

    /// Evaluates [`OrganizationAction::MemberUpdate`] for `target`'s organization.
    pub async fn update<U: OrganizationUser>(user: &U, target: &Member) -> laravel::Result<Access> {
        authorize_user_action(
            user,
            target.organization_id,
            OrganizationAction::MemberUpdate,
        )
        .await
    }

    /// Evaluates [`OrganizationAction::MemberDelete`] for `target`'s organization.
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

    /// Evaluates [`OrganizationAction::InvitationCreate`] for `org`.
    pub async fn create<U: OrganizationUser>(
        user: &U,
        org: &Organization,
    ) -> laravel::Result<Access> {
        authorize_user_action(user, org.id, OrganizationAction::InvitationCreate).await
    }

    /// Evaluates [`OrganizationAction::InvitationCancel`] for `invitation`'s organization.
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
    /// Allows any current member of `org` to list teams when teams are enabled.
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

    /// Evaluates [`OrganizationAction::TeamCreate`] for `org` when teams are enabled.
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

    /// Evaluates [`OrganizationAction::TeamUpdate`] for `team`'s organization when teams are enabled.
    pub async fn update<U: OrganizationUser>(user: &U, team: &Team) -> laravel::Result<Access> {
        if !laravel::config()
            .section::<OrganizationConfig>()
            .teams_enabled
        {
            return Ok(Access::deny("Teams are disabled."));
        }
        authorize_user_action(user, team.organization_id, OrganizationAction::TeamUpdate).await
    }

    /// Evaluates [`OrganizationAction::TeamDelete`] for `team`'s organization when teams are enabled.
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
    /// Evaluates [`OrganizationAction::RoleRead`] for `org` when dynamic access control is enabled.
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

    /// Evaluates [`OrganizationAction::RoleCreate`] for `org` when dynamic access control is enabled.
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

    /// Evaluates [`OrganizationAction::RoleUpdate`] for `role`'s organization when dynamic access control is enabled.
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

    /// Evaluates [`OrganizationAction::RoleDelete`] for `role`'s organization when dynamic access control is enabled.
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
