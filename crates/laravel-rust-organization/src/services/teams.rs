use laravel::db;
use laravel::event;
use laravel::model::{create, update};
use laravel::pagination::Paginator;
use laravel::str::Uuid;

use crate::config::OrganizationConfig;
use crate::errors::OrganizationError;
use crate::events::{TeamCreated, TeamDeleted, TeamMemberAdded, TeamMemberRemoved, TeamUpdated};
use crate::models::{Member, Team, TeamMember};
use crate::policies::OrganizationAction;
use crate::registry::OrganizationRegistry;
use crate::services::organizations::{
    OrganizationIdentifier, find_organization, require_member_action,
};
use crate::user::{OrganizationUser, UserId};

/// Service managing sub-teams and team memberships within organizations.
#[derive(Clone, Default)]
pub struct TeamManager;

impl TeamManager {
    /// Creates a new [`TeamManager`] instance.
    pub fn new() -> Self {
        Self
    }

    /// Creates a new [`Team`] inside `organization_id`. Requires `team:create`.
    pub async fn create_team<U: OrganizationUser>(
        &self,
        actor: &U,
        organization_id: Uuid,
        name: impl Into<String>,
    ) -> laravel::Result<Team> {
        let config = laravel::config();
        let org_config = config.section::<OrganizationConfig>();
        ensure_teams_enabled(org_config)?;

        let org = find_organization(OrganizationIdentifier::Id(organization_id)).await?;
        let actor_id = actor.organization_user_id();
        require_member_action(&actor_id, organization_id, OrganizationAction::TeamCreate).await?;

        let registry = laravel::container::resolve::<OrganizationRegistry>().await?;

        // Enforce maximum_teams limit.
        let max_teams = match &registry.resolvers().maximum_teams {
            Some(resolver) => resolver(org.clone()).await?,
            None => org_config.maximum_teams,
        };
        if let Some(limit) = max_teams {
            let current = Team::query()
                .filter(Team::organization_id.eq(organization_id))
                .count()
                .await?;
            if current >= limit {
                return Err(OrganizationError::TeamLimitReached.into());
            }
        }

        let team_name = name.into().trim().to_owned();

        db::transaction(async |_| -> laravel::Result<Team> {
            let team = create!(Team {
                name: &team_name,
                organization_id,
            })
            .await?;

            event::dispatch(TeamCreated {
                organization: org.clone(),
                team: team.clone(),
                actor_user_id: actor_id.clone(),
            })
            .await?;

            Ok(team)
        })
        .await
    }

    /// Retrieves a single [`Team`] by `team_id` (requires membership in its organization;
    /// returns [`OrganizationError::TeamNotFound`] for outsiders to avoid cross-tenant leakage).
    pub async fn get_team<U: OrganizationUser>(
        &self,
        actor: &U,
        team_id: Uuid,
    ) -> laravel::Result<Team> {
        let config = laravel::config();
        ensure_teams_enabled(config.section::<OrganizationConfig>())?;

        let team = find_team(team_id).await?;
        let is_member = Member::query()
            .filter(Member::organization_id.eq(team.organization_id))
            .filter(Member::user_id.eq(actor.organization_user_id()))
            .exists()
            .await?;
        if !is_member {
            return Err(OrganizationError::TeamNotFound.into());
        }

        Ok(team)
    }

    /// Paginates teams inside `organization_id` using Laravel's native SQL [`Paginator<Team>`]
    /// (requires org membership).
    pub async fn paginate_teams<U: OrganizationUser>(
        &self,
        actor: &U,
        organization_id: Uuid,
        per_page: u64,
        page: Option<u64>,
    ) -> laravel::Result<Paginator<Team>> {
        let config = laravel::config();
        ensure_teams_enabled(config.section::<OrganizationConfig>())?;

        let is_member = Member::query()
            .filter(Member::organization_id.eq(organization_id))
            .filter(Member::user_id.eq(actor.organization_user_id()))
            .exists()
            .await?;
        if !is_member {
            return Err(OrganizationError::NotAMember.into());
        }

        let pending = Team::query()
            .filter(Team::organization_id.eq(organization_id))
            .order_by(Team::created_at.asc())
            .paginate(per_page);

        match page {
            Some(p) => pending.page(p).await,
            None => pending.await,
        }
    }

    /// Updates a team's name. Requires `team:update`.
    pub async fn update_team<U: OrganizationUser>(
        &self,
        actor: &U,
        team_id: Uuid,
        name: impl Into<String>,
    ) -> laravel::Result<Team> {
        let config = laravel::config();
        ensure_teams_enabled(config.section::<OrganizationConfig>())?;

        let mut team = find_team(team_id).await?;
        let org = find_organization(OrganizationIdentifier::Id(team.organization_id)).await?;
        let actor_id = actor.organization_user_id();
        require_member_action(&actor_id, org.id, OrganizationAction::TeamUpdate).await?;

        let new_name = name.into().trim().to_owned();

        db::transaction(async |_| -> laravel::Result<Team> {
            update!(team { name: &new_name }).await?;

            event::dispatch(TeamUpdated {
                organization: org.clone(),
                team: team.clone(),
                actor_user_id: actor_id.clone(),
            })
            .await?;

            Ok(team)
        })
        .await
    }

    /// Removes a team from its organization. Requires `team:delete`.
    ///
    /// Respects `OrganizationConfig::allow_removing_all_teams` (blocks removing the final team when `false`).
    pub async fn remove_team<U: OrganizationUser>(
        &self,
        actor: &U,
        team_id: Uuid,
    ) -> laravel::Result<Team> {
        let config = laravel::config();
        let org_config = config.section::<OrganizationConfig>();
        ensure_teams_enabled(org_config)?;

        let team = find_team(team_id).await?;
        let org = find_organization(OrganizationIdentifier::Id(team.organization_id)).await?;
        let actor_id = actor.organization_user_id();
        require_member_action(&actor_id, org.id, OrganizationAction::TeamDelete).await?;

        if !org_config.allow_removing_all_teams {
            let count = Team::query()
                .filter(Team::organization_id.eq(org.id))
                .count()
                .await?;
            if count <= 1 {
                return Err(OrganizationError::CannotRemoveLastTeam.into());
            }
        }

        db::transaction(async |_| -> laravel::Result<Team> {
            team.clone().delete().await?;

            event::dispatch(TeamDeleted {
                organization: org.clone(),
                team: team.clone(),
                actor_user_id: actor_id.clone(),
            })
            .await?;

            Ok(team)
        })
        .await
    }

    /// Lists all teams across organizations that `user` belongs to.
    pub async fn list_user_teams<U: OrganizationUser>(
        &self,
        user: &U,
    ) -> laravel::Result<Vec<Team>> {
        let config = laravel::config();
        ensure_teams_enabled(config.section::<OrganizationConfig>())?;

        let memberships = TeamMember::query()
            .filter(TeamMember::user_id.eq(user.organization_user_id()))
            .order_by(TeamMember::created_at.asc())
            .get()
            .await?;

        if memberships.is_empty() {
            return Ok(Vec::new());
        }

        let ids: Vec<Uuid> = memberships.iter().map(|tm| tm.team_id).collect();
        Team::find_many(ids).await
    }

    /// Lists all teams inside `organization_id` that `user` belongs to.
    pub async fn list_user_teams_in_organization<U: OrganizationUser>(
        &self,
        user: &U,
        organization_id: Uuid,
    ) -> laravel::Result<Vec<Team>> {
        let config = laravel::config();
        ensure_teams_enabled(config.section::<OrganizationConfig>())?;

        let user_team_ids = db::table("team_members")
            .select(["team_id"])
            .filter(db::col("user_id").eq(user.organization_user_id()));

        Team::query()
            .filter(Team::organization_id.eq(organization_id))
            .filter(Team::id.is_in(user_team_ids))
            .order_by(Team::created_at.asc())
            .get()
            .await
    }

    /// Paginates members of `team_id` using Laravel's native SQL [`Paginator<TeamMember>`]
    /// (requires membership in the parent organization).
    pub async fn paginate_team_members<U: OrganizationUser>(
        &self,
        actor: &U,
        team_id: Uuid,
        per_page: u64,
        page: Option<u64>,
    ) -> laravel::Result<Paginator<TeamMember>> {
        let config = laravel::config();
        ensure_teams_enabled(config.section::<OrganizationConfig>())?;

        let team = find_team(team_id).await?;
        let is_org_member = Member::query()
            .filter(Member::organization_id.eq(team.organization_id))
            .filter(Member::user_id.eq(actor.organization_user_id()))
            .exists()
            .await?;
        if !is_org_member {
            return Err(OrganizationError::NotAMember.into());
        }

        let pending = TeamMember::query()
            .filter(TeamMember::team_id.eq(team.id))
            .order_by(TeamMember::created_at.asc())
            .paginate(per_page);

        match page {
            Some(p) => pending.page(p).await,
            None => pending.await,
        }
    }

    /// Adds an existing organization member (`user_id`) to `team_id`. Requires `team:update`.
    pub async fn add_team_member<U: OrganizationUser>(
        &self,
        actor: &U,
        team_id: Uuid,
        user_id: impl Into<UserId>,
    ) -> laravel::Result<TeamMember> {
        let config = laravel::config();
        let org_config = config.section::<OrganizationConfig>();
        ensure_teams_enabled(org_config)?;

        let team = find_team(team_id).await?;
        let org = find_organization(OrganizationIdentifier::Id(team.organization_id)).await?;
        let actor_id = actor.organization_user_id();
        require_member_action(&actor_id, org.id, OrganizationAction::TeamUpdate).await?;

        let target_user_id = user_id.into();
        target_user_id.validate_for_active_schema()?;

        // Target user must already belong to the parent organization.
        let target_is_org_member = Member::query()
            .filter(Member::organization_id.eq(org.id))
            .filter(Member::user_id.eq(&target_user_id))
            .exists()
            .await?;
        if !target_is_org_member {
            return Err(OrganizationError::NotAMember.into());
        }

        let already = TeamMember::query()
            .filter(TeamMember::team_id.eq(team.id))
            .filter(TeamMember::user_id.eq(&target_user_id))
            .exists()
            .await?;
        if already {
            return Err(OrganizationError::AlreadyATeamMember.into());
        }

        let registry = laravel::container::resolve::<OrganizationRegistry>().await?;
        let limit = match &registry.resolvers().maximum_members_per_team {
            Some(resolver) => resolver(org.clone(), team.clone()).await?,
            None => org_config.maximum_members_per_team,
        };
        if let Some(max_members) = limit {
            let current = TeamMember::query()
                .filter(TeamMember::team_id.eq(team.id))
                .count()
                .await?;
            if current >= max_members {
                return Err(OrganizationError::TeamMemberLimitReached.into());
            }
        }

        db::transaction(async |_| -> laravel::Result<TeamMember> {
            let tm = create!(TeamMember {
                team_id: team.id,
                user_id: &target_user_id,
                created_at: laravel::now(),
            })
            .await?;

            event::dispatch(TeamMemberAdded {
                organization: org.clone(),
                team: team.clone(),
                team_member: tm.clone(),
                actor_user_id: Some(actor_id.clone()),
            })
            .await?;

            Ok(tm)
        })
        .await
    }

    /// Removes `user_id` from `team_id`. Requires `team:update`.
    pub async fn remove_team_member<U: OrganizationUser>(
        &self,
        actor: &U,
        team_id: Uuid,
        user_id: impl Into<UserId>,
    ) -> laravel::Result<TeamMember> {
        let user_id = user_id.into();
        user_id.validate_for_active_schema()?;
        let config = laravel::config();
        ensure_teams_enabled(config.section::<OrganizationConfig>())?;

        let team = find_team(team_id).await?;
        let org = find_organization(OrganizationIdentifier::Id(team.organization_id)).await?;
        let actor_id = actor.organization_user_id();
        require_member_action(&actor_id, org.id, OrganizationAction::TeamUpdate).await?;

        let tm = TeamMember::query()
            .filter(TeamMember::team_id.eq(team.id))
            .filter(TeamMember::user_id.eq(&user_id))
            .first()
            .await?
            .ok_or(OrganizationError::TeamMemberNotFound)?;

        db::transaction(async |_| -> laravel::Result<TeamMember> {
            tm.clone().delete().await?;

            event::dispatch(TeamMemberRemoved {
                organization: org.clone(),
                team: team.clone(),
                team_member: tm.clone(),
                actor_user_id: actor_id.clone(),
            })
            .await?;

            Ok(tm)
        })
        .await
    }
}

fn ensure_teams_enabled(config: &OrganizationConfig) -> Result<(), OrganizationError> {
    if !config.teams_enabled {
        return Err(OrganizationError::TeamsDisabled);
    }
    Ok(())
}

async fn find_team(team_id: Uuid) -> laravel::Result<Team> {
    Team::find(team_id)
        .await?
        .ok_or_else(|| OrganizationError::TeamNotFound.into())
}
