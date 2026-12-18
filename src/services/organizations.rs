use laravel::db;
use laravel::event;
use laravel::model::{create, update};
use laravel::str::Uuid;
use serde::Serialize;

use crate::config::OrganizationConfig;
use crate::errors::OrganizationError;
use crate::events::{OrganizationCreated, OrganizationDeleted, OrganizationUpdated};
use crate::hooks::{CreateOrganizationInput, UpdateOrganizationInput};
use crate::models::{Invitation, Member, Organization, OrganizationRole, Team};
use crate::policies::{OrganizationAction, authorize_member_action};
use crate::registry::OrganizationRegistry;
use crate::user::OrganizationUser;

/// Identifies an [`Organization`] by either its [`Uuid`] primary key or its unique `slug`.
#[derive(Clone, Debug)]
pub enum OrganizationIdentifier {
    Id(Uuid),
    Slug(String),
}

impl From<Uuid> for OrganizationIdentifier {
    fn from(id: Uuid) -> Self {
        Self::Id(id)
    }
}

impl From<&str> for OrganizationIdentifier {
    fn from(slug: &str) -> Self {
        Self::Slug(slug.to_owned())
    }
}

impl From<String> for OrganizationIdentifier {
    fn from(slug: String) -> Self {
        Self::Slug(slug)
    }
}

/// Full hydrated view of an organization (mirroring Better Auth's `getFullOrganization`).
#[derive(Clone, Debug, Serialize)]
pub struct FullOrganization {
    pub organization: Organization,
    pub members: Vec<Member>,
    /// Included only when the requesting member has `invitation:create` permission (matching
    /// Better Auth's security rules), otherwise empty.
    pub invitations: Vec<Invitation>,
    /// Populated when `OrganizationConfig::teams_enabled` is `true`.
    pub teams: Vec<Team>,
    /// Populated when `OrganizationConfig::dynamic_access_control_enabled` is `true`.
    pub roles: Vec<OrganizationRole>,
}

/// Service managing [`Organization`] lifecycle, slug validation, limits, hooks, and events.
#[derive(Clone, Default)]
pub struct OrganizationManager;

impl OrganizationManager {
    pub fn new() -> Self {
        Self
    }

    /// Validates slug format and returns `true` if `slug` is available (not yet taken).
    pub async fn check_slug(&self, slug: &str) -> laravel::Result<bool> {
        let normalized = validate_and_normalize_slug(slug)?;
        let exists = Organization::query()
            .filter(Organization::slug.eq(normalized))
            .exists()
            .await?;
        Ok(!exists)
    }

    /// Creates a new organization owned by `user`, enforcing eligibility, creation limits,
    /// slug uniqueness, `before_create_organization` hooks, and dispatching [`OrganizationCreated`].
    pub async fn create<U: OrganizationUser>(
        &self,
        user: &U,
        input: CreateOrganizationInput,
    ) -> laravel::Result<(Organization, Member)> {
        self.create_for_user_id(user.organization_user_id(), input)
            .await
    }

    /// Server-side organization creation on behalf of `user_id` (mirrors Better Auth's server-only
    /// `userId` parameter).
    pub async fn create_for_user_id(
        &self,
        user_id: impl Into<String>,
        mut input: CreateOrganizationInput,
    ) -> laravel::Result<(Organization, Member)> {
        let user_id = user_id.into();
        let config = laravel::config();
        let org_config = config.section::<OrganizationConfig>();
        let registry = laravel::container::resolve::<OrganizationRegistry>().await?;

        // 1. Enforce organization creation limit.
        let limit = match &registry.hooks().organization_limit {
            Some(resolver) => resolver(user_id.clone()).await?,
            None => org_config.organization_limit,
        };
        if let Some(max_orgs) = limit {
            let current_count = Member::query()
                .filter(Member::user_id.eq(&user_id))
                .count()
                .await?;
            if current_count >= max_orgs {
                return Err(OrganizationError::OrganizationLimitReached.into());
            }
        }

        // 2. Run before_create_organization hooks (may transform input or reject).
        for hook in &registry.hooks().before_create_organization {
            input = hook(input, user_id.clone()).await?;
        }

        // 4. Validate and normalize slug after hooks.
        let normalized_slug = validate_and_normalize_slug(&input.slug)?;
        input.slug = normalized_slug.clone();

        let slug_taken = Organization::query()
            .filter(Organization::slug.eq(&normalized_slug))
            .exists()
            .await?;
        if slug_taken {
            return Err(OrganizationError::SlugTaken(normalized_slug).into());
        }

        let creator_role = org_config.creator_role.clone();
        let name = input.name.trim().to_owned();
        let logo = input.logo;
        let metadata = input.metadata;

        // 5. Create Organization + creator Member atomically inside a transaction.
        let (org, member) = db::transaction(async |_| -> laravel::Result<(Organization, Member)> {
            let org = create!(Organization {
                name: &name,
                slug: &normalized_slug,
                logo: logo.clone(),
                metadata: metadata.clone(),
            })
            .await?;

            let member = create!(Member {
                organization_id: org.id,
                user_id: &user_id,
                role: &creator_role,
            })
            .await?;

            event::dispatch(OrganizationCreated {
                organization: org.clone(),
                member: member.clone(),
                creator_user_id: user_id.clone(),
            })
            .await?;

            Ok((org, member))
        })
        .await?;

        Ok((org, member))
    }

    /// Retrieves an organization by ID or slug if `user` is a member (returns
    /// [`OrganizationError::OrganizationNotFound`] otherwise to avoid cross-tenant leakage).
    pub async fn get<U: OrganizationUser>(
        &self,
        user: &U,
        identifier: impl Into<OrganizationIdentifier>,
    ) -> laravel::Result<Organization> {
        let org = find_organization(identifier.into()).await?;
        let is_member = Member::query()
            .filter(Member::organization_id.eq(org.id))
            .filter(Member::user_id.eq(user.organization_user_id()))
            .exists()
            .await?;

        if !is_member {
            return Err(OrganizationError::OrganizationNotFound.into());
        }

        Ok(org)
    }

    /// Retrieves the full hydrated organization view (members, permitted invitations, teams,
    /// dynamic roles) for a member `user`.
    pub async fn get_full<U: OrganizationUser>(
        &self,
        user: &U,
        identifier: impl Into<OrganizationIdentifier>,
    ) -> laravel::Result<FullOrganization> {
        let org = find_organization(identifier.into()).await?;
        let Some(member) = Member::query()
            .filter(Member::organization_id.eq(org.id))
            .filter(Member::user_id.eq(user.organization_user_id()))
            .first()
            .await?
        else {
            return Err(OrganizationError::OrganizationNotFound.into());
        };

        let config = laravel::config();
        let org_config = config.section::<OrganizationConfig>();

        let members = Member::query()
            .filter(Member::organization_id.eq(org.id))
            .order_by(Member::created_at.asc())
            .get()
            .await?;

        let can_view_invitations =
            authorize_member_action(&member, OrganizationAction::InvitationCreate)
                .await?
                .allowed();

        let invitations = if can_view_invitations {
            let mut list = Invitation::query()
                .filter(Invitation::organization_id.eq(org.id))
                .order_by(Invitation::created_at.desc())
                .get()
                .await?;

            // Match Better Auth: invitations granting creator_role are visible only to holders of creator_role.
            if !member.has_role(&org_config.creator_role) {
                list.retain(|inv| !inv.roles().iter().any(|r| *r == org_config.creator_role));
            }
            list
        } else {
            Vec::new()
        };

        let teams = if org_config.teams_enabled {
            Team::query()
                .filter(Team::organization_id.eq(org.id))
                .order_by(Team::created_at.asc())
                .get()
                .await?
        } else {
            Vec::new()
        };

        let roles = if org_config.dynamic_access_control_enabled {
            OrganizationRole::query()
                .filter(OrganizationRole::organization_id.eq(org.id))
                .order_by(OrganizationRole::role.asc())
                .get()
                .await?
        } else {
            Vec::new()
        };

        Ok(FullOrganization {
            organization: org,
            members,
            invitations,
            teams,
            roles,
        })
    }

    /// Lists all organizations that `user` belongs to.
    pub async fn list_for_user<U: OrganizationUser>(
        &self,
        user: &U,
    ) -> laravel::Result<Vec<Organization>> {
        self.list_for_user_id(&user.organization_user_id()).await
    }

    /// Lists all organizations that `user_id` belongs to.
    pub async fn list_for_user_id(&self, user_id: &str) -> laravel::Result<Vec<Organization>> {
        let memberships = Member::query()
            .filter(Member::user_id.eq(user_id))
            .order_by(Member::created_at.asc())
            .get()
            .await?;

        if memberships.is_empty() {
            return Ok(Vec::new());
        }

        let ids: Vec<Uuid> = memberships.iter().map(|m| m.organization_id).collect();
        Organization::find_many(ids).await
    }

    /// Updates an organization's name, slug, logo, or metadata. Requires `organization:update`.
    pub async fn update<U: OrganizationUser>(
        &self,
        actor: &U,
        organization_id: Uuid,
        mut input: UpdateOrganizationInput,
    ) -> laravel::Result<Organization> {
        let mut org = find_organization(OrganizationIdentifier::Id(organization_id)).await?;
        let actor_id = actor.organization_user_id();
        let member = require_member_action(
            &actor_id,
            organization_id,
            OrganizationAction::OrganizationUpdate,
        )
        .await?;

        let registry = laravel::container::resolve::<OrganizationRegistry>().await?;
        for hook in &registry.hooks().before_update_organization {
            input = hook(input, org.clone(), member.clone()).await?;
        }

        let next_name = input
            .name
            .map(|n| n.trim().to_owned())
            .unwrap_or_else(|| org.name.clone());

        let next_slug = match input.slug {
            Some(candidate) => {
                let normalized = validate_and_normalize_slug(&candidate)?;
                if normalized != org.slug {
                    let taken = Organization::query()
                        .filter(Organization::slug.eq(&normalized))
                        .exists()
                        .await?;
                    if taken {
                        return Err(OrganizationError::SlugTaken(normalized).into());
                    }
                }
                normalized
            }
            None => org.slug.clone(),
        };

        let next_logo = input.logo.unwrap_or_else(|| org.logo.clone());
        let next_metadata = input.metadata.unwrap_or_else(|| org.metadata.clone());

        db::transaction(async |_| -> laravel::Result<Organization> {
            update!(org {
                name: &next_name,
                slug: &next_slug,
                logo: next_logo.clone(),
                metadata: next_metadata.clone(),
            })
            .await?;

            event::dispatch(OrganizationUpdated {
                organization: org.clone(),
                actor_user_id: actor_id.clone(),
            })
            .await?;

            Ok(org)
        })
        .await
    }

    /// Permanently deletes an organization and cascades its members, invitations, teams, and
    /// dynamic roles. Requires `organization:delete`.
    pub async fn delete<U: OrganizationUser>(
        &self,
        actor: &U,
        organization_id: Uuid,
    ) -> laravel::Result<Organization> {
        let org = find_organization(OrganizationIdentifier::Id(organization_id)).await?;
        let actor_id = actor.organization_user_id();
        let member = require_member_action(
            &actor_id,
            organization_id,
            OrganizationAction::OrganizationDelete,
        )
        .await?;

        let registry = laravel::container::resolve::<OrganizationRegistry>().await?;
        for hook in &registry.hooks().before_delete_organization {
            hook(org.clone(), member.clone()).await?;
        }

        db::transaction(async |_| -> laravel::Result<Organization> {
            org.clone().delete().await?;

            event::dispatch(OrganizationDeleted {
                organization: org.clone(),
                actor_user_id: actor_id.clone(),
            })
            .await?;

            Ok(org)
        })
        .await
    }
}

pub(crate) async fn find_organization(
    identifier: OrganizationIdentifier,
) -> laravel::Result<Organization> {
    let found = match identifier {
        OrganizationIdentifier::Id(id) => Organization::find(id).await?,
        OrganizationIdentifier::Slug(slug) => {
            Organization::query()
                .filter(Organization::slug.eq(slug.trim().to_ascii_lowercase()))
                .first()
                .await?
        }
    };

    found.ok_or_else(|| OrganizationError::OrganizationNotFound.into())
}

pub(crate) async fn require_member_action(
    user_id: &str,
    organization_id: Uuid,
    action: OrganizationAction,
) -> laravel::Result<Member> {
    let Some(member) = Member::query()
        .filter(Member::organization_id.eq(organization_id))
        .filter(Member::user_id.eq(user_id))
        .first()
        .await?
    else {
        return Err(OrganizationError::NotAMember.into());
    };

    if !authorize_member_action(&member, action).await?.allowed() {
        return Err(OrganizationError::InsufficientPermissions.into());
    }

    Ok(member)
}

/// Validates and normalizes an organization slug (`[a-z0-9]`, hyphens allowed in the middle,
/// length 1..=63).
pub fn validate_and_normalize_slug(raw: &str) -> Result<String, OrganizationError> {
    let slug = raw.trim().to_ascii_lowercase();
    let valid = !slug.is_empty()
        && slug.len() <= 63
        && !slug.starts_with('-')
        && !slug.ends_with('-')
        && !slug.contains("--")
        && slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');

    if !valid {
        return Err(OrganizationError::InvalidSlug(raw.to_owned()));
    }

    Ok(slug)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_and_normalize_slug_accepts_valid_inputs() {
        assert_eq!(validate_and_normalize_slug("acme").unwrap(), "acme");
        assert_eq!(
            validate_and_normalize_slug("  Acme-Corp-42  ").unwrap(),
            "acme-corp-42"
        );
        assert_eq!(validate_and_normalize_slug("a").unwrap(), "a");
        let max_len = "a".repeat(63);
        assert_eq!(validate_and_normalize_slug(&max_len).unwrap(), max_len);
    }

    #[test]
    fn validate_and_normalize_slug_rejects_invalid_inputs() {
        for invalid in [
            "",
            "   ",
            "-leading",
            "trailing-",
            "double--hyphen",
            "has space",
            "under_score",
            "bang!",
            "dot.com",
            &"a".repeat(64),
        ] {
            let err = validate_and_normalize_slug(invalid).unwrap_err();
            assert!(
                matches!(err, OrganizationError::InvalidSlug(_)),
                "expected InvalidSlug for `{invalid}`, got {err:?}"
            );
        }
    }

    #[test]
    fn organization_identifier_conversions() {
        let id = laravel::str::uuid();
        assert!(matches!(
            OrganizationIdentifier::from(id),
            OrganizationIdentifier::Id(got) if got == id
        ));
        assert!(matches!(
            OrganizationIdentifier::from("acme"),
            OrganizationIdentifier::Slug(s) if s == "acme"
        ));
        assert!(matches!(
            OrganizationIdentifier::from(String::from("beta")),
            OrganizationIdentifier::Slug(s) if s == "beta"
        ));
    }
}
