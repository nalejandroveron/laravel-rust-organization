use std::collections::BTreeSet;

use laravel::auth::Authorizable;
use laravel::model::{BelongsTo, Faker, IntoCreate, create, factory, model};
use laravel::str::Uuid;
use laravel::time::Timestamp;

use super::Organization;
use crate::user::UserId;

/// Links a user to an [`Organization`] with one or more comma-separated roles.
#[model]
pub struct Member {
    /// Unique identifier for the membership record.
    pub id: Uuid,
    /// Organization this membership belongs to.
    pub organization_id: Uuid,
    /// Identifier of the user who holds this membership.
    pub user_id: UserId,
    /// Comma-separated role names (matching Better Auth's multi-role representation, e.g. `"admin,billing"`).
    pub role: String,
    /// Timestamp when the membership was created.
    pub created_at: Timestamp,
    /// Timestamp when the membership was last updated.
    pub updated_at: Timestamp,

    /// Parent [`Organization`] relation.
    #[belongs_to]
    pub organization: BelongsTo<Organization>,
}

impl Authorizable for Member {}

impl Member {
    /// Returns the list of role names held by this member.
    pub fn roles(&self) -> Vec<&str> {
        parse_roles(&self.role)
    }

    /// Returns `true` if this member holds the given role name.
    pub fn has_role(&self, role: &str) -> bool {
        self.roles().contains(&role)
    }

    /// Returns `true` if this member holds any of the given role names.
    pub fn has_any_role<'a>(&self, roles: impl IntoIterator<Item = &'a str>) -> bool {
        let held = self.roles();
        roles.into_iter().any(|candidate| held.contains(&candidate))
    }

    /// Returns `true` if this member holds the built-in `owner` role.
    pub fn is_owner(&self) -> bool {
        self.has_role("owner")
    }

    /// Returns `true` if this member holds the built-in `admin` role.
    pub fn is_admin(&self) -> bool {
        self.has_role("admin")
    }

    /// Checks whether this member has `(resource, action)` permission via registered static
    /// permissions or dynamic organization roles (when `dynamic_access_control_enabled = true`).
    pub async fn has_permission(&self, resource: &str, action: &str) -> laravel::Result<bool> {
        self.has_permissions(crate::access::PermissionRequest::one(resource, action))
            .await
    }

    /// Checks whether this member satisfies every `(resource, action)` in `required`.
    pub async fn has_permissions(
        &self,
        required: impl Into<crate::models::PermissionMap>,
    ) -> laravel::Result<bool> {
        let registry =
            laravel::container::resolve::<crate::registry::OrganizationRegistry>().await?;
        let config = laravel::config();
        let org_config = config.section::<crate::config::OrganizationConfig>();
        crate::access::member_has_permission(
            registry.access_control_ref(),
            org_config,
            self,
            &required.into(),
        )
        .await
    }

    /// Looks up `user`'s membership inside `organization_id`.
    pub async fn for_user<U: crate::user::OrganizationUser>(
        user: &U,
        organization_id: Uuid,
    ) -> laravel::Result<Option<Self>> {
        Self::query()
            .filter(Self::organization_id.eq(organization_id))
            .filter(Self::user_id.eq(user.organization_user_id()))
            .first()
            .await
    }
}

/// Model factory for generating [`Member`] test records.
#[factory(Member)]
pub struct MemberFactory;

impl MemberFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<Member> {
        create!(Member {
            organization: Organization::factory(),
            user_id: UserId::fake_for_active_schema(fake),
            role: "member",
        })
    }

    /// Sets the member's role to `"owner"`.
    pub fn owner(self) -> Self {
        self.with_role("owner")
    }

    /// Sets the member's role to `"admin"`.
    pub fn admin(self) -> Self {
        self.with_role("admin")
    }

    /// Sets the member's role string (supports comma-separated multi-roles).
    pub fn with_role(self, role: impl Into<String>) -> Self {
        let role = role.into();
        self.state(move |member, _| member.role(role.clone()))
    }

    /// Sets the member's `user_id` from any [`OrganizationUser`](crate::OrganizationUser).
    pub fn for_user<U: crate::user::OrganizationUser>(self, user: &U) -> Self {
        let user_id = user.organization_user_id();
        self.state(move |member, _| member.user_id(user_id.clone()))
    }
}

/// Builds a SQL condition matching rows whose comma-separated `role` column contains exact `role`.
pub(crate) fn role_column_contains<M>(
    column: laravel::model::Column<M, String>,
    role: &str,
) -> laravel::db::Condition {
    column.eq(role)
        | column.starts_with(format!("{role},"))
        | column.ends_with(format!(",{role}"))
        | column.contains(format!(",{role},"))
}

/// Parses a comma-separated role string into trimmed, non-empty role names.
pub fn parse_roles(raw: &str) -> Vec<&str> {
    raw.split(',')
        .map(str::trim)
        .filter(|segment| !segment.is_empty())
        .collect()
}

/// Formats and deduplicates a list of role names into a canonical comma-separated string.
pub fn format_roles<I, S>(roles: I) -> String
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut seen = BTreeSet::new();
    let mut ordered = Vec::new();

    for role in roles {
        let trimmed = role.as_ref().trim();
        if !trimmed.is_empty() && seen.insert(trimmed.to_owned()) {
            ordered.push(trimmed.to_owned());
        }
    }

    ordered.join(",")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_roles_trims_and_skips_empty_segments() {
        assert_eq!(parse_roles("owner"), vec!["owner"]);
        assert_eq!(
            parse_roles(" admin , billing ,, ,member "),
            vec!["admin", "billing", "member"]
        );
        assert_eq!(parse_roles(""), [] as [&str; 0]);
        assert_eq!(parse_roles(" , , "), [] as [&str; 0]);
    }

    #[test]
    fn format_roles_deduplicates_trims_and_preserves_order() {
        assert_eq!(
            format_roles([" admin ", "billing", "admin", "", "  ", "member"]),
            "admin,billing,member"
        );
        assert_eq!(format_roles(Vec::<&str>::new()), "");
    }
}
