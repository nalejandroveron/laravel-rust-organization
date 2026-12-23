use laravel::feature::{HasFeatures, ScopeKey};
use laravel::model::{Faker, HasMany, IntoCreate, create, factory, model};
use laravel::str::Uuid;
use laravel::time::Timestamp;

use super::{Invitation, Member, OrganizationRole, Team};

/// A tenant workspace (organization / company) that groups members, roles, invitations, and teams.
#[model(route_key = "slug")]
pub struct Organization {
    /// Unique identifier for the organization.
    pub id: Uuid,
    /// Human-readable organization display name.
    pub name: String,
    /// Unique URL-safe slug identifying the organization.
    pub slug: String,
    /// Optional logo URL for the organization.
    pub logo: Option<String>,
    /// Optional arbitrary JSON metadata attached to the organization.
    pub metadata: Option<serde_json::Value>,
    /// Timestamp when the organization was created.
    pub created_at: Timestamp,
    /// Timestamp when the organization was last updated.
    pub updated_at: Timestamp,

    /// Organization [`Member`] records relation.
    #[has_many]
    pub members: HasMany<Member>,
    /// Organization [`Team`] records relation.
    #[has_many]
    pub teams: HasMany<Team>,
    /// Organization [`Invitation`] records relation.
    #[has_many]
    pub invitations: HasMany<Invitation>,
    /// Organization dynamic [`OrganizationRole`] records relation.
    #[has_many]
    pub roles: HasMany<OrganizationRole>,
}

impl HasFeatures for Organization {
    fn feature_key(&self) -> ScopeKey {
        ScopeKey::new("Organization", self.id)
    }
}

impl Organization {
    /// Looks up `user`'s [`Member`] record in this organization, if any.
    pub async fn member_for<U: crate::user::OrganizationUser>(
        &self,
        user: &U,
    ) -> laravel::Result<Option<Member>> {
        Member::for_user(user, self.id).await
    }
}

/// Model factory for generating [`Organization`] test records.
#[factory(Organization)]
pub struct OrganizationFactory;

impl OrganizationFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<Organization> {
        create!(Organization {
            name: fake.company(),
            slug: fake.unique().slug(),
        })
    }

    /// Sets the organization's `logo` URL.
    pub fn with_logo(self, logo: impl Into<String>) -> Self {
        let logo = logo.into();
        self.state(move |org, _| org.logo(logo.clone()))
    }

    /// Sets the organization's `metadata` JSON value.
    pub fn with_metadata(self, metadata: serde_json::Value) -> Self {
        self.state(move |org, _| org.metadata(metadata.clone()))
    }
}
