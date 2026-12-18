use laravel::auth::Authorizable;
use laravel::feature::{HasFeatures, ScopeKey};
use laravel::model::{BelongsTo, Faker, HasMany, IntoCreate, create, factory, model};
use laravel::str::Uuid;
use laravel::time::Timestamp;

use super::Organization;

/// A sub-group within an [`Organization`].
#[model]
pub struct Team {
    pub id: Uuid,
    pub name: String,
    pub organization_id: Uuid,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,

    #[belongs_to]
    pub organization: BelongsTo<Organization>,
    #[has_many]
    pub members: HasMany<TeamMember>,
}

impl Authorizable for Team {}

impl HasFeatures for Team {
    fn feature_key(&self) -> ScopeKey {
        ScopeKey::new("Team", self.id)
    }
}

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
    pub id: Uuid,
    pub team_id: Uuid,
    pub user_id: String,
    pub created_at: Timestamp,

    #[belongs_to]
    pub team: BelongsTo<Team>,
}

#[factory(TeamMember)]
pub struct TeamMemberFactory;

impl TeamMemberFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<TeamMember> {
        create!(TeamMember {
            team: Team::factory(),
            user_id: fake.uuid().to_string(),
            created_at: laravel::now(),
        })
    }

    /// Sets the team member's `user_id` from any [`OrganizationUser`](crate::OrganizationUser).
    pub fn for_user<U: crate::user::OrganizationUser>(self, user: &U) -> Self {
        let user_id = user.organization_user_id();
        self.state(move |tm, _| tm.user_id(user_id.clone()))
    }
}
