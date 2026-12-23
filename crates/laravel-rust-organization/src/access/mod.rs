use std::collections::{BTreeMap, BTreeSet};

use laravel::db;
use laravel::event;
use laravel::model::{create, update};
use laravel::pagination::Paginator;
use laravel::str::Uuid;

use crate::config::OrganizationConfig;
use crate::errors::OrganizationError;
use crate::events::{DynamicRoleCreated, DynamicRoleDeleted, DynamicRoleUpdated};
use crate::models::{
    Invitation, InvitationStatus, Member, Organization, OrganizationRole, PermissionMap,
    format_roles, parse_roles, role_column_contains,
};
use crate::policies::{OrganizationAction, authorize_member_action};
use crate::registry::OrganizationRegistry;
use crate::user::OrganizationUser;

/// Built-in static owner role name (`"owner"`).
pub const ROLE_OWNER: &str = "owner";
/// Built-in static admin role name (`"admin"`).
pub const ROLE_ADMIN: &str = "admin";
/// Built-in static member role name (`"member"`).
pub const ROLE_MEMBER: &str = "member";

/// Ergonomic builder for constructing a [`PermissionMap`] (e.g. for role definitions or permission checks).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PermissionRequest {
    permissions: PermissionMap,
}

impl PermissionRequest {
    /// Creates an empty permission request.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a permission request requiring a single `(resource, action)`.
    pub fn one(resource: impl Into<String>, action: impl Into<String>) -> Self {
        Self::new().allow(resource, [action])
    }

    /// Adds one or more actions on `resource`.
    pub fn allow<I, A>(mut self, resource: impl Into<String>, actions: I) -> Self
    where
        I: IntoIterator<Item = A>,
        A: Into<String>,
    {
        let entry = self.permissions.entry(resource.into()).or_default();
        for action in actions {
            entry.insert(action.into());
        }
        self
    }

    /// Consumes the builder and returns the underlying [`PermissionMap`].
    pub fn into_map(self) -> PermissionMap {
        self.permissions
    }

    /// Borrows the underlying [`PermissionMap`].
    pub fn as_map(&self) -> &PermissionMap {
        &self.permissions
    }
}

impl From<PermissionRequest> for PermissionMap {
    fn from(value: PermissionRequest) -> Self {
        value.permissions
    }
}

impl From<PermissionMap> for PermissionRequest {
    fn from(permissions: PermissionMap) -> Self {
        Self { permissions }
    }
}

/// Static Access Control registry declaring valid `(resource -> actions)` statements and
/// static role definitions (`owner`, `admin`, `member`, plus any custom application roles).
#[derive(Clone, Debug)]
pub struct AccessControl {
    statements: PermissionMap,
    roles: BTreeMap<String, PermissionMap>,
}

impl Default for AccessControl {
    fn default() -> Self {
        Self::with_defaults()
    }
}

impl AccessControl {
    /// Creates an empty [`AccessControl`] with no statements or roles.
    pub fn empty() -> Self {
        Self {
            statements: BTreeMap::new(),
            roles: BTreeMap::new(),
        }
    }

    /// Creates an [`AccessControl`] pre-populated with Better Auth's default organization
    /// statements (`organization`, `member`, `invitation`, `team`, `ac`) and default roles
    /// (`owner`, `admin`, `member`).
    pub fn with_defaults() -> Self {
        let mut ac = Self::empty();

        ac.resource("organization", ["update", "delete"])
            .resource("member", ["create", "update", "delete"])
            .resource("invitation", ["create", "cancel"])
            .resource("team", ["create", "update", "delete"])
            .resource("ac", ["create", "read", "update", "delete"]);

        let owner_perms = PermissionRequest::new()
            .allow("organization", ["update", "delete"])
            .allow("member", ["create", "update", "delete"])
            .allow("invitation", ["create", "cancel"])
            .allow("team", ["create", "update", "delete"])
            .allow("ac", ["create", "read", "update", "delete"])
            .into_map();

        let admin_perms = PermissionRequest::new()
            .allow("organization", ["update"])
            .allow("member", ["create", "update", "delete"])
            .allow("invitation", ["create", "cancel"])
            .allow("team", ["create", "update", "delete"])
            .allow("ac", ["create", "read", "update", "delete"])
            .into_map();

        ac.define_role(ROLE_OWNER, owner_perms)
            .define_role(ROLE_ADMIN, admin_perms)
            .define_role(ROLE_MEMBER, PermissionMap::new());

        ac
    }

    /// Declares or extends the allowed actions for a `resource` statement.
    pub fn resource<I, A>(&mut self, resource: impl Into<String>, actions: I) -> &mut Self
    where
        I: IntoIterator<Item = A>,
        A: Into<String>,
    {
        let entry = self.statements.entry(resource.into()).or_default();
        for action in actions {
            entry.insert(action.into());
        }
        self
    }

    /// Defines or replaces a static role's permission map.
    pub fn define_role(
        &mut self,
        role: impl Into<String>,
        permissions: impl Into<PermissionMap>,
    ) -> &mut Self {
        self.roles.insert(role.into(), permissions.into());
        self
    }

    /// Merges additional permissions into an existing static role (creating it if absent).
    pub fn extend_role(
        &mut self,
        role: impl Into<String>,
        additional: impl Into<PermissionMap>,
    ) -> &mut Self {
        let target = self.roles.entry(role.into()).or_default();
        merge_permission_maps(target, &additional.into());
        self
    }

    /// Removes specific permissions from an existing static role (no-op if the role or
    /// permission is not present).
    ///
    /// Useful for tightening built-in defaults (for example, revoking `team:delete` from
    /// `"admin"`) without rewriting the entire role definition.
    pub fn revoke_from_role(
        &mut self,
        role: impl AsRef<str>,
        revoked: impl Into<PermissionMap>,
    ) -> &mut Self {
        if let Some(target) = self.roles.get_mut(role.as_ref()) {
            subtract_permission_maps(target, &revoked.into());
        }
        self
    }

    /// Returns all declared resource statements.
    pub fn statements(&self) -> &PermissionMap {
        &self.statements
    }

    /// Returns all registered static roles and their permissions.
    pub fn roles(&self) -> &BTreeMap<String, PermissionMap> {
        &self.roles
    }

    /// Returns `true` if `role` is a registered static role.
    pub fn is_static_role(&self, role: &str) -> bool {
        self.roles.contains_key(role)
    }

    /// Returns `true` if `role` is reserved and cannot be created or modified dynamically.
    pub fn is_reserved_role(&self, role: &str) -> bool {
        matches!(role, ROLE_OWNER | ROLE_ADMIN | ROLE_MEMBER) || self.is_static_role(role)
    }

    /// Validates that every `(resource, action)` in `permissions` is declared in `self.statements`.
    pub fn validate_permissions(
        &self,
        permissions: &PermissionMap,
    ) -> Result<(), OrganizationError> {
        for (resource, actions) in permissions {
            let Some(allowed_actions) = self.statements.get(resource) else {
                let first_action = actions.iter().next().cloned().unwrap_or_default();
                return Err(OrganizationError::UnknownPermission {
                    resource: resource.clone(),
                    action: first_action,
                });
            };

            for action in actions {
                if !allowed_actions.contains(action) {
                    return Err(OrganizationError::UnknownPermission {
                        resource: resource.clone(),
                        action: action.clone(),
                    });
                }
            }
        }

        Ok(())
    }

    /// Validates all registered static roles against the declared statements (used at boot).
    pub fn validate_static_roles(&self) -> Result<(), OrganizationError> {
        for permissions in self.roles.values() {
            self.validate_permissions(permissions)?;
        }
        Ok(())
    }

    /// Synchronously checks whether a single static role (or comma-separated static roles)
    /// satisfies every `(resource, action)` in `required`.
    ///
    /// Mirrors Better Auth's `checkRolePermission` (does not query dynamic database roles).
    pub fn check_role_permission(&self, role: &str, required: &PermissionMap) -> bool {
        let roles = parse_roles(role);
        self.check_static_roles_permission(&roles, required)
    }

    /// Synchronously checks whether the union of the provided static `roles` satisfies `required`.
    pub fn check_static_roles_permission(&self, roles: &[&str], required: &PermissionMap) -> bool {
        let mut combined = PermissionMap::new();
        for role in roles {
            if let Some(perms) = self.roles.get(*role) {
                merge_permission_maps(&mut combined, perms);
            }
        }
        permission_map_satisfies(&combined, required)
    }
}

/// Evaluates whether `member` satisfies `required`, checking static roles first and falling back
/// to dynamic [`OrganizationRole`] records in the database when dynamic access control is enabled.
pub async fn member_has_permission(
    ac: &AccessControl,
    config: &OrganizationConfig,
    member: &Member,
    required: &PermissionMap,
) -> laravel::Result<bool> {
    if required.is_empty() {
        return Ok(true);
    }

    let roles = member.roles();
    if roles.is_empty() {
        return Ok(false);
    }

    let mut combined = PermissionMap::new();
    let mut dynamic_candidates: Vec<String> = Vec::new();

    for role in roles {
        if let Some(perms) = ac.roles().get(role) {
            merge_permission_maps(&mut combined, perms);
        } else if config.dynamic_access_control_enabled {
            dynamic_candidates.push(role.to_owned());
        }
    }

    if permission_map_satisfies(&combined, required) {
        return Ok(true);
    }

    if dynamic_candidates.is_empty() {
        return Ok(false);
    }

    let org_roles = OrganizationRole::query()
        .filter(OrganizationRole::organization_id.eq(member.organization_id))
        .filter(OrganizationRole::role.is_in(dynamic_candidates))
        .get()
        .await?;

    for org_role in org_roles {
        merge_permission_maps(&mut combined, &org_role.permission);
    }

    Ok(permission_map_satisfies(&combined, required))
}

/// Verifies that every role name in `role_names` exists either as a static role in `ac` or
/// (when dynamic access control is enabled) as an [`OrganizationRole`] in `organization_id`.
pub async fn validate_roles_exist(
    ac: &AccessControl,
    config: &OrganizationConfig,
    organization_id: Uuid,
    role_names: &[&str],
) -> laravel::Result<()> {
    if role_names.is_empty() {
        return Err(OrganizationError::UnknownRole(String::new()).into());
    }

    let mut unresolved: Vec<&str> = Vec::new();
    for role in role_names {
        if !ac.is_static_role(role) {
            unresolved.push(*role);
        }
    }

    if unresolved.is_empty() {
        return Ok(());
    }

    if !config.dynamic_access_control_enabled {
        return Err(OrganizationError::UnknownRole(unresolved[0].to_owned()).into());
    }

    let unresolved_owned: Vec<String> = unresolved.iter().map(|r| (*r).to_owned()).collect();
    let org_roles = OrganizationRole::query()
        .filter(OrganizationRole::organization_id.eq(organization_id))
        .filter(OrganizationRole::role.is_in(unresolved_owned))
        .get()
        .await?;

    let dynamic_names: BTreeSet<&str> = org_roles.iter().map(|r| r.role.as_str()).collect();
    for role in unresolved {
        if !dynamic_names.contains(role) {
            return Err(OrganizationError::UnknownRole(role.to_owned()).into());
        }
    }

    Ok(())
}

/// Selector for retrieving, updating, or deleting a dynamic [`OrganizationRole`].
#[derive(Clone, Debug)]
pub enum RoleIdentifier {
    /// Identify a dynamic role by its primary key UUID.
    Id(Uuid),
    /// Identify a dynamic role by its name within the organization.
    Name(String),
}

impl From<Uuid> for RoleIdentifier {
    fn from(id: Uuid) -> Self {
        Self::Id(id)
    }
}

impl From<&str> for RoleIdentifier {
    fn from(name: &str) -> Self {
        Self::Name(name.to_owned())
    }
}

impl From<String> for RoleIdentifier {
    fn from(name: String) -> Self {
        Self::Name(name)
    }
}

/// Service for checking static/dynamic permissions and managing runtime [`OrganizationRole`]
/// records when Dynamic Access Control is enabled.
#[derive(Clone, Default)]
pub struct RoleManager;

impl RoleManager {
    /// Creates a new [`RoleManager`] instance.
    pub fn new() -> Self {
        Self
    }

    /// Synchronously checks a static role against `required` permissions (no DB queries).
    pub async fn check_role_permission(
        &self,
        role: &str,
        required: impl Into<PermissionMap>,
    ) -> laravel::Result<bool> {
        let registry = laravel::container::resolve::<OrganizationRegistry>().await?;
        Ok(registry
            .access_control_ref()
            .check_role_permission(role, &required.into()))
    }

    /// Checks whether `user` has `required` permissions inside `organization_id` (static + dynamic).
    pub async fn has_permission<U: OrganizationUser>(
        &self,
        user: &U,
        organization_id: Uuid,
        required: impl Into<PermissionMap>,
    ) -> laravel::Result<bool> {
        let Some(member) = Member::query()
            .filter(Member::organization_id.eq(organization_id))
            .filter(Member::user_id.eq(user.organization_user_id()))
            .first()
            .await?
        else {
            return Ok(false);
        };

        self.member_has_permission(&member, required).await
    }

    /// Checks whether a loaded [`Member`] satisfies `required` permissions (static + dynamic).
    pub async fn member_has_permission(
        &self,
        member: &Member,
        required: impl Into<PermissionMap>,
    ) -> laravel::Result<bool> {
        let registry = laravel::container::resolve::<OrganizationRegistry>().await?;
        let config = laravel::config();
        let org_config = config.section::<OrganizationConfig>();
        member_has_permission(
            registry.access_control_ref(),
            org_config,
            member,
            &required.into(),
        )
        .await
    }

    /// Creates a new dynamic role scoped to `organization_id`.
    pub async fn create_role<U: OrganizationUser>(
        &self,
        actor: &U,
        organization_id: Uuid,
        role_name: impl AsRef<str>,
        permissions: impl Into<PermissionMap>,
    ) -> laravel::Result<OrganizationRole> {
        let config = laravel::config();
        let org_config = config.section::<OrganizationConfig>();
        ensure_dynamic_ac_enabled(org_config)?;

        let registry = laravel::container::resolve::<OrganizationRegistry>().await?;
        let ac = registry.access_control_ref();

        require_actor_action(actor, organization_id, OrganizationAction::RoleCreate).await?;

        let role_name = validate_dynamic_role_name(ac, role_name.as_ref())?;
        let permissions = permissions.into();
        ac.validate_permissions(&permissions)?;

        let role_limit = match &registry.resolvers().maximum_roles_per_organization {
            Some(resolver) => {
                let org = Organization::find(organization_id)
                    .await?
                    .ok_or(OrganizationError::OrganizationNotFound)?;
                resolver(org).await?
            }
            None => org_config.maximum_roles_per_organization,
        };
        if let Some(limit) = role_limit {
            let existing_count = OrganizationRole::query()
                .filter(OrganizationRole::organization_id.eq(organization_id))
                .count()
                .await?;
            if existing_count >= limit {
                return Err(OrganizationError::RoleLimitReached.into());
            }
        }

        let exists = OrganizationRole::query()
            .filter(OrganizationRole::organization_id.eq(organization_id))
            .filter(OrganizationRole::role.eq(&role_name))
            .exists()
            .await?;
        if exists {
            return Err(OrganizationError::RoleAlreadyExists(role_name).into());
        }

        let actor_id = actor.organization_user_id();
        db::transaction(async |_| -> laravel::Result<OrganizationRole> {
            let role = create!(OrganizationRole {
                organization_id,
                role: role_name.clone(),
                permission: permissions.clone(),
            })
            .await?;

            event::dispatch(DynamicRoleCreated {
                role: role.clone(),
                actor_user_id: actor_id.clone(),
            })
            .await?;

            Ok(role)
        })
        .await
    }

    /// Paginates dynamic roles for `organization_id` using Laravel's native SQL
    /// [`Paginator<OrganizationRole>`].
    pub async fn paginate_roles<U: OrganizationUser>(
        &self,
        actor: &U,
        organization_id: Uuid,
        per_page: u64,
        page: Option<u64>,
    ) -> laravel::Result<Paginator<OrganizationRole>> {
        let config = laravel::config();
        let org_config = config.section::<OrganizationConfig>();
        ensure_dynamic_ac_enabled(org_config)?;

        require_actor_action(actor, organization_id, OrganizationAction::RoleRead).await?;

        let pending = OrganizationRole::query()
            .filter(OrganizationRole::organization_id.eq(organization_id))
            .order_by(OrganizationRole::role.asc())
            .paginate(per_page);

        match page {
            Some(p) => pending.page(p).await,
            None => pending.await,
        }
    }

    /// Retrieves a single dynamic role by ID or name inside `organization_id`.
    pub async fn get_role<U: OrganizationUser>(
        &self,
        actor: &U,
        organization_id: Uuid,
        identifier: impl Into<RoleIdentifier>,
    ) -> laravel::Result<OrganizationRole> {
        let config = laravel::config();
        let org_config = config.section::<OrganizationConfig>();
        ensure_dynamic_ac_enabled(org_config)?;

        require_actor_action(actor, organization_id, OrganizationAction::RoleRead).await?;

        find_dynamic_role(organization_id, identifier.into()).await
    }

    /// Updates a dynamic role's name and/or permission map inside a transaction.
    ///
    /// If renamed, updates existing members and pending invitations in the same organization that
    /// reference the previous role name.
    pub async fn update_role<U: OrganizationUser>(
        &self,
        actor: &U,
        organization_id: Uuid,
        identifier: impl Into<RoleIdentifier>,
        new_name: Option<&str>,
        new_permissions: Option<PermissionMap>,
    ) -> laravel::Result<OrganizationRole> {
        let config = laravel::config();
        let org_config = config.section::<OrganizationConfig>();
        ensure_dynamic_ac_enabled(org_config)?;

        let registry = laravel::container::resolve::<OrganizationRegistry>().await?;
        let ac = registry.access_control_ref();
        require_actor_action(actor, organization_id, OrganizationAction::RoleUpdate).await?;

        let mut role = find_dynamic_role(organization_id, identifier.into()).await?;
        let old_name = role.role.clone();

        let target_name = match new_name {
            Some(candidate) => {
                let validated = validate_dynamic_role_name(ac, candidate)?;
                if validated != old_name {
                    let conflict = OrganizationRole::query()
                        .filter(OrganizationRole::organization_id.eq(organization_id))
                        .filter(OrganizationRole::role.eq(&validated))
                        .exists()
                        .await?;
                    if conflict {
                        return Err(OrganizationError::RoleAlreadyExists(validated).into());
                    }
                }
                validated
            }
            None => old_name.clone(),
        };

        let target_permissions = match new_permissions {
            Some(perms) => {
                ac.validate_permissions(&perms)?;
                perms
            }
            None => (*role.permission).clone(),
        };

        let actor_id = actor.organization_user_id();
        db::transaction(async |_| -> laravel::Result<OrganizationRole> {
            update!(role {
                role: &target_name,
                permission: target_permissions.clone(),
            })
            .await?;

            if target_name != old_name {
                let members = Member::query()
                    .filter(Member::organization_id.eq(organization_id))
                    .filter(role_column_contains(Member::role, &old_name))
                    .get()
                    .await?;
                for mut member in members {
                    if member.has_role(&old_name) {
                        let rewritten: Vec<String> = member
                            .roles()
                            .into_iter()
                            .map(|r| {
                                if r == old_name {
                                    target_name.clone()
                                } else {
                                    r.to_owned()
                                }
                            })
                            .collect();
                        let next_role = format_roles(rewritten);
                        update!(member { role: next_role }).await?;
                    }
                }

                let invitations = Invitation::query()
                    .filter(Invitation::organization_id.eq(organization_id))
                    .filter(Invitation::status.eq(InvitationStatus::Pending))
                    .filter(role_column_contains(Invitation::role, &old_name))
                    .get()
                    .await?;
                for mut invitation in invitations {
                    if invitation.roles().iter().any(|r| *r == old_name) {
                        let rewritten: Vec<String> = invitation
                            .roles()
                            .into_iter()
                            .map(|r| {
                                if r == old_name {
                                    target_name.clone()
                                } else {
                                    r.to_owned()
                                }
                            })
                            .collect();
                        let next_role = format_roles(rewritten);
                        update!(invitation { role: next_role }).await?;
                    }
                }
            }

            event::dispatch(DynamicRoleUpdated {
                role: role.clone(),
                previous_name: old_name.clone(),
                actor_user_id: actor_id.clone(),
            })
            .await?;

            Ok(role)
        })
        .await
    }

    /// Deletes a dynamic role from `organization_id`.
    ///
    /// Fails with [`OrganizationError::RoleInUse`] if any member or active (pending, non-expired)
    /// invitation in `organization_id` still references the role.
    pub async fn delete_role<U: OrganizationUser>(
        &self,
        actor: &U,
        organization_id: Uuid,
        identifier: impl Into<RoleIdentifier>,
    ) -> laravel::Result<OrganizationRole> {
        let config = laravel::config();
        let org_config = config.section::<OrganizationConfig>();
        ensure_dynamic_ac_enabled(org_config)?;

        require_actor_action(actor, organization_id, OrganizationAction::RoleDelete).await?;

        let role = find_dynamic_role(organization_id, identifier.into()).await?;

        let assigned_to_member = Member::query()
            .filter(Member::organization_id.eq(organization_id))
            .filter(role_column_contains(Member::role, &role.role))
            .exists()
            .await?;
        if assigned_to_member {
            return Err(OrganizationError::RoleInUse(role.role).into());
        }

        let now: laravel::time::Timestamp = laravel::now().into();
        let assigned_to_invitation = Invitation::query()
            .filter(Invitation::organization_id.eq(organization_id))
            .filter(Invitation::status.eq(InvitationStatus::Pending))
            .filter(Invitation::expires_at.gt(now))
            .filter(role_column_contains(Invitation::role, &role.role))
            .exists()
            .await?;
        if assigned_to_invitation {
            return Err(OrganizationError::RoleInUse(role.role).into());
        }

        let actor_id = actor.organization_user_id();
        db::transaction(async |_| -> laravel::Result<OrganizationRole> {
            role.clone().delete().await?;
            event::dispatch(DynamicRoleDeleted {
                role: role.clone(),
                actor_user_id: actor_id.clone(),
            })
            .await?;
            Ok(role)
        })
        .await
    }
}

fn ensure_dynamic_ac_enabled(config: &OrganizationConfig) -> Result<(), OrganizationError> {
    if !config.dynamic_access_control_enabled {
        return Err(OrganizationError::DynamicAccessControlDisabled);
    }
    Ok(())
}

fn validate_dynamic_role_name(ac: &AccessControl, raw: &str) -> Result<String, OrganizationError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains(',') {
        return Err(OrganizationError::ReservedRoleName(raw.to_owned()));
    }
    if ac.is_reserved_role(trimmed) {
        return Err(OrganizationError::ReservedRoleName(trimmed.to_owned()));
    }
    Ok(trimmed.to_owned())
}

async fn find_dynamic_role(
    organization_id: Uuid,
    identifier: RoleIdentifier,
) -> laravel::Result<OrganizationRole> {
    let role = match &identifier {
        RoleIdentifier::Id(id) => {
            OrganizationRole::query()
                .filter(OrganizationRole::organization_id.eq(organization_id))
                .filter(OrganizationRole::id.eq(*id))
                .first()
                .await?
        }
        RoleIdentifier::Name(name) => {
            OrganizationRole::query()
                .filter(OrganizationRole::organization_id.eq(organization_id))
                .filter(OrganizationRole::role.eq(name.as_str()))
                .first()
                .await?
        }
    };

    role.ok_or_else(|| {
        let label = match identifier {
            RoleIdentifier::Id(id) => id.to_string(),
            RoleIdentifier::Name(name) => name,
        };
        OrganizationError::RoleNotFound(label).into()
    })
}

async fn require_actor_action<U: OrganizationUser>(
    actor: &U,
    organization_id: Uuid,
    action: OrganizationAction,
) -> laravel::Result<Member> {
    let Some(member) = Member::for_user(actor, organization_id).await? else {
        return Err(OrganizationError::NotAMember.into());
    };

    if !authorize_member_action(&member, action).await?.allowed() {
        return Err(OrganizationError::InsufficientPermissions.into());
    }

    Ok(member)
}

fn merge_permission_maps(target: &mut PermissionMap, source: &PermissionMap) {
    for (resource, actions) in source {
        let entry = target.entry(resource.clone()).or_default();
        for action in actions {
            entry.insert(action.clone());
        }
    }
}

fn subtract_permission_maps(target: &mut PermissionMap, removed: &PermissionMap) {
    for (resource, actions) in removed {
        if let Some(entry) = target.get_mut(resource) {
            for action in actions {
                entry.remove(action);
            }
            if entry.is_empty() {
                target.remove(resource);
            }
        }
    }
}

fn permission_map_satisfies(granted: &PermissionMap, required: &PermissionMap) -> bool {
    required.iter().all(|(resource, required_actions)| {
        let Some(granted_actions) = granted.get(resource) else {
            return required_actions.is_empty();
        };
        required_actions
            .iter()
            .all(|action| granted_actions.contains(action))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permission_request_builder_and_conversions() {
        let req = PermissionRequest::one("project", "create")
            .allow("project", ["read", "update"])
            .allow("invoice", ["read"]);
        assert_eq!(req.as_map().len(), 2);
        assert!(req.as_map()["project"].contains("create"));
        assert!(req.as_map()["project"].contains("update"));

        let map: PermissionMap = req.clone().into();
        let roundtrip = PermissionRequest::from(map);
        assert_eq!(roundtrip, req);
    }

    #[test]
    fn access_control_empty_resource_extend_and_validation() {
        let mut ac = AccessControl::empty();
        assert!(ac.statements().is_empty());
        assert!(ac.roles().is_empty());
        assert!(ac.is_reserved_role(ROLE_OWNER));
        assert!(ac.is_reserved_role(ROLE_ADMIN));
        assert!(ac.is_reserved_role(ROLE_MEMBER));
        assert!(!ac.is_reserved_role("custom"));

        ac.resource("project", ["create", "read", "delete"]);
        ac.define_role("viewer", PermissionRequest::one("project", "read"));
        ac.extend_role("viewer", PermissionRequest::one("project", "create"));

        assert!(ac.is_static_role("viewer"));
        assert!(ac.is_reserved_role("viewer"));
        assert!(ac.validate_static_roles().is_ok());

        let both = PermissionRequest::new()
            .allow("project", ["read", "create"])
            .into_map();
        assert!(ac.check_role_permission("viewer", &both));

        let invalid_action = PermissionRequest::one("project", "archive").into_map();
        assert!(matches!(
            ac.validate_permissions(&invalid_action),
            Err(OrganizationError::UnknownPermission { resource, action })
                if resource == "project" && action == "archive"
        ));

        let invalid_resource = PermissionRequest::one("unknown", "read").into_map();
        assert!(matches!(
            ac.validate_permissions(&invalid_resource),
            Err(OrganizationError::UnknownPermission { resource, action })
                if resource == "unknown" && action == "read"
        ));
    }

    #[test]
    fn empty_required_permissions_are_always_satisfied() {
        let ac = AccessControl::with_defaults();
        let empty = PermissionMap::new();
        assert!(ac.check_role_permission("member", &empty));
        assert!(ac.check_role_permission("unknown_role", &empty));
    }

    #[test]
    fn multi_role_union_combines_permissions_across_static_roles() {
        let mut ac = AccessControl::with_defaults();
        ac.resource("billing", ["read", "manage"]);
        ac.define_role("billing_reader", PermissionRequest::one("billing", "read"));
        ac.define_role(
            "billing_writer",
            PermissionRequest::one("billing", "manage"),
        );

        let both = PermissionRequest::new()
            .allow("billing", ["read", "manage"])
            .into_map();
        assert!(!ac.check_role_permission("billing_reader", &both));
        assert!(!ac.check_role_permission("billing_writer", &both));
        assert!(ac.check_role_permission("billing_reader,billing_writer", &both));
    }

    #[test]
    fn revoke_from_role_removes_specific_permissions_and_prunes_empty_resources() {
        let mut ac = AccessControl::with_defaults();
        let team_delete = PermissionRequest::one("team", "delete").into_map();
        let team_create = PermissionRequest::one("team", "create").into_map();
        let org_update = PermissionRequest::one("organization", "update").into_map();

        assert!(ac.check_role_permission(ROLE_ADMIN, &team_delete));
        assert!(ac.check_role_permission(ROLE_ADMIN, &org_update));

        ac.revoke_from_role(ROLE_ADMIN, PermissionRequest::one("team", "delete"))
            .revoke_from_role(ROLE_ADMIN, PermissionRequest::one("organization", "update"))
            // Revoking from an unknown role or unknown action is a harmless no-op.
            .revoke_from_role("nonexistent", PermissionRequest::one("team", "delete"))
            .revoke_from_role(ROLE_ADMIN, PermissionRequest::one("nonexistent", "delete"));

        assert!(!ac.check_role_permission(ROLE_ADMIN, &team_delete));
        assert!(ac.check_role_permission(ROLE_ADMIN, &team_create));
        assert!(!ac.check_role_permission(ROLE_ADMIN, &org_update));
        assert!(
            !ac.roles()[ROLE_ADMIN].contains_key("organization"),
            "empty resource entry should be pruned"
        );
        // Owner permissions remain untouched.
        assert!(ac.check_role_permission(ROLE_OWNER, &team_delete));
    }
}
