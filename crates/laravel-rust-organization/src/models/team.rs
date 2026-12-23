use laravel::feature::{HasFeatures, ScopeKey};
use laravel::model::{BelongsTo, Faker, HasMany, IntoCreate, create, factory, model};
use laravel::str::Uuid;
use laravel::time::Timestamp;

use super::Organization;
use crate::user::UserId;

/// A sub-group within an [`Organization`].
#[model]
pub struct Team {
    /// Unique identifier for the team.
    pub id: Uuid,
    /// Display name of the team.
    pub name: String,
    /// Organization that owns this team.
    pub organization_id: Uuid,
    /// Timestamp when the team was created.
    pub created_at: Timestamp,
    /// Timestamp when the team was last updated.
    pub updated_at: Timestamp,

    /// Parent [`Organization`] relation.
    #[belongs_to]
    pub organization: BelongsTo<Organization>,
    /// Team [`TeamMember`] records relation.
    #[has_many]
    pub members: HasMany<TeamMember>,
}

impl HasFeatures for Team {
    fn feature_key(&self) -> ScopeKey {
        ScopeKey::new("Team", self.id)
    }
}

/// Model factory for generating [`Team`] test records.
#[factory(Team)]
pub struct TeamFactory;

impl TeamFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<Team> {
        create!(Team {
            name: fake.words(2),
            organization: Organization::factory(),
        })
    }
}

/// Links a user to a [`Team`].
#[model]
pub struct TeamMember {
    /// Unique identifier for the team membership record.
    pub id: Uuid,
    /// Team this membership belongs to.
    pub team_id: Uuid,
    /// Identifier of the user who belongs to the team.
    pub user_id: UserId,
    /// Timestamp when the user joined the team.
    pub created_at: Timestamp,

    /// Parent [`Team`] relation.
    #[belongs_to]
    pub team: BelongsTo<Team>,
}

/// Model factory for generating [`TeamMember`] test records.
#[factory(TeamMember)]
pub struct TeamMemberFactory;

impl TeamMemberFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<TeamMember> {
        create!(TeamMember {
            team: Team::factory(),
            user_id: UserId::fake_for_active_schema(fake),
            created_at: laravel::now(),
        })
    }

    /// Sets the team member's `user_id` from any [`OrganizationUser`](crate::OrganizationUser).
    pub fn for_user<U: crate::user::OrganizationUser>(self, user: &U) -> Self {
        let user_id = user.organization_user_id();
        self.state(move |tm, _| tm.user_id(user_id.clone()))
    }
}
