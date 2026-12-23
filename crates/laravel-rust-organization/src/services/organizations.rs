use laravel::db;
use laravel::event;
use laravel::model::{create, update};
use laravel::str::Uuid;

use crate::config::OrganizationConfig;
use crate::errors::OrganizationError;
use crate::events::{OrganizationCreated, OrganizationDeleted, OrganizationUpdated};
use crate::models::{Member, Organization};
use crate::policies::{OrganizationAction, authorize_member_action};
use crate::registry::OrganizationRegistry;
use crate::user::{OrganizationUser, UserId};

/// Input payload for [`OrganizationManager::create`] and [`OrganizationManager::create_for_user_id`].
#[derive(Clone, Debug)]
pub struct CreateOrganizationInput {
    /// Human-readable display name for the organization.
    pub name: String,
    /// Unique URL-safe slug for the organization.
    pub slug: String,
    /// Optional logo URL.
    pub logo: Option<String>,
    /// Optional arbitrary JSON metadata.
    pub metadata: Option<serde_json::Value>,
}

impl CreateOrganizationInput {
    /// Creates a new organization input with explicit `name` and `slug`.
    pub fn new(name: impl Into<String>, slug: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            slug: slug.into(),
            logo: None,
            metadata: None,
        }
    }

    /// Creates an input whose `slug` is automatically derived from `name` via [`laravel::str::Str::slug`].
    pub fn from_name(name: impl Into<String>) -> Self {
        use laravel::str::Str;
        let name = name.into();
        let slug = name.slug();
        Self::new(name, slug)
    }

    /// Sets the organization's logo URL.
    pub fn logo(mut self, logo: impl Into<String>) -> Self {
        self.logo = Some(logo.into());
        self
    }

    /// Sets arbitrary JSON metadata on the organization.
    pub fn metadata(mut self, metadata: serde_json::Value) -> Self {
        self.metadata = Some(metadata);
        self
    }
}

/// Input payload for [`OrganizationManager::update`].
#[derive(Clone, Debug, Default)]
pub struct UpdateOrganizationInput {
    /// Replacement organization name, or `None` to leave unchanged.
    pub name: Option<String>,
    /// Replacement organization slug, or `None` to leave unchanged.
    pub slug: Option<String>,
    /// `Some(Some(url))` sets logo, `Some(None)` clears logo, `None` leaves unchanged.
    pub logo: Option<Option<String>>,
    /// `Some(Some(val))` sets metadata, `Some(None)` clears metadata, `None` leaves unchanged.
    pub metadata: Option<Option<serde_json::Value>>,
}

impl UpdateOrganizationInput {
    /// Creates an empty [`UpdateOrganizationInput`] that leaves all fields unchanged.
    pub fn new() -> Self {
        Self::default()
    }

    /// Updates the organization's display name.
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Updates the organization's slug.
    pub fn slug(mut self, slug: impl Into<String>) -> Self {
        self.slug = Some(slug.into());
        self
    }

    /// Sets (`Some(url)`) or clears (`None`) the organization's logo URL.
    pub fn logo(mut self, logo: Option<String>) -> Self {
        self.logo = Some(logo);
        self
    }

    /// Sets (`Some(value)`) or clears (`None`) the organization's metadata.
    pub fn metadata(mut self, metadata: Option<serde_json::Value>) -> Self {
        self.metadata = Some(metadata);
        self
    }
}

/// Identifies an [`Organization`] by either its [`Uuid`] primary key or its unique `slug`.
#[derive(Clone, Debug)]
pub enum OrganizationIdentifier {
    /// Identify an organization by its primary key UUID.
    Id(Uuid),
    /// Identify an organization by its unique slug.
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

/// Service managing [`Organization`] lifecycle, slug validation, limits, and events.
#[derive(Clone, Default)]
pub struct OrganizationManager;

impl OrganizationManager {
    /// Creates a new [`OrganizationManager`] instance.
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

    /// Creates a new organization owned by `user`, enforcing creation limits,
    /// slug uniqueness, and dispatching [`OrganizationCreated`].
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
        user_id: impl Into<UserId>,
        input: CreateOrganizationInput,
    ) -> laravel::Result<(Organization, Member)> {
        let user_id = user_id.into();
        user_id.validate_for_active_schema()?;
        let config = laravel::config();
        let org_config = config.section::<OrganizationConfig>();
        let registry = laravel::container::resolve::<OrganizationRegistry>().await?;

        // 1. Enforce organization creation limit.
        let limit = match &registry.resolvers().organization_limit {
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

        // 2. Validate and normalize slug.
        let normalized_slug = validate_and_normalize_slug(&input.slug)?;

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

    /// Lists all organizations that `user` belongs to.
    pub async fn list_for_user<U: OrganizationUser>(
        &self,
        user: &U,
    ) -> laravel::Result<Vec<Organization>> {
        self.list_for_user_id(user.organization_user_id()).await
    }

    /// Lists all organizations that `user_id` belongs to.
    pub async fn list_for_user_id(
        &self,
        user_id: impl Into<UserId>,
    ) -> laravel::Result<Vec<Organization>> {
        let user_id = user_id.into();
        user_id.validate_for_active_schema()?;
        let memberships = Member::query()
            .filter(Member::user_id.eq(&user_id))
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
        input: UpdateOrganizationInput,
    ) -> laravel::Result<Organization> {
        let mut org = find_organization(OrganizationIdentifier::Id(organization_id)).await?;
        let actor_id = actor.organization_user_id();
        require_member_action(
            &actor_id,
            organization_id,
            OrganizationAction::OrganizationUpdate,
        )
        .await?;

        let next_name = input
            .name
            .map_or_else(|| org.name.clone(), |n| n.trim().to_owned());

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
        require_member_action(
            &actor_id,
            organization_id,
            OrganizationAction::OrganizationDelete,
        )
        .await?;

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
    user_id: &UserId,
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

    #[test]
    fn input_builders_populate_fields() {
        let create = CreateOrganizationInput::from_name("Acme & Co.!")
            .logo("https://cdn.test/logo.png")
            .metadata(serde_json::json!({ "tier": "enterprise" }));
        assert_eq!(create.name, "Acme & Co.!");
        assert_eq!(create.slug, "acme-co");
        assert_eq!(create.logo.as_deref(), Some("https://cdn.test/logo.png"));
        assert_eq!(
            create.metadata,
            Some(serde_json::json!({ "tier": "enterprise" }))
        );

        let update = UpdateOrganizationInput::new()
            .name("Renamed")
            .slug("renamed")
            .logo(None)
            .metadata(Some(serde_json::json!({ "active": true })));
        assert_eq!(update.name.as_deref(), Some("Renamed"));
        assert_eq!(update.slug.as_deref(), Some("renamed"));
        assert_eq!(update.logo, Some(None));
        assert_eq!(
            update.metadata,
            Some(Some(serde_json::json!({ "active": true })))
        );
    }
}
