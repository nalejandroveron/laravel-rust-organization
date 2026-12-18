use laravel::db;
use laravel::event;
use laravel::model::{create, update};
use laravel::pagination::Paginator;
use laravel::str::Uuid;
use serde::Serialize;

use crate::access::{ROLE_OWNER, validate_roles_exist};
use crate::config::OrganizationConfig;
use crate::errors::OrganizationError;
use crate::events::{MemberAdded, MemberLeft, MemberRemoved, MemberRoleUpdated};
use crate::hooks::AddMemberInput;
use crate::models::{Member, Team, TeamMember, format_roles, parse_roles};
use crate::policies::OrganizationAction;
use crate::registry::OrganizationRegistry;
use crate::services::organizations::{
    OrganizationIdentifier, find_organization, require_member_action,
};
use crate::user::OrganizationUser;

/// Identifies a target member for removal (by `member.id` or `member.user_id`).
#[derive(Clone, Debug)]
pub enum MemberIdentifier {
    MemberId(Uuid),
    UserId(String),
}

impl From<Uuid> for MemberIdentifier {
    fn from(id: Uuid) -> Self {
        Self::MemberId(id)
    }
}

/// Query options for [`MemberManager::list`].
#[derive(Clone, Debug, Default)]
pub struct ListMembersQuery {
    pub limit: Option<u64>,
    pub offset: Option<u64>,
    pub role_filter: Option<String>,
    pub sort_desc: bool,
}

/// Paginated list of organization members.
#[derive(Clone, Debug, Serialize)]
pub struct MemberList {
    pub members: Vec<Member>,
    pub total: u64,
}

/// Service managing organization memberships, roles, limits, last-owner protection, and cleanup.
#[derive(Clone, Default)]
pub struct MemberManager;

impl MemberManager {
    pub fn new() -> Self {
        Self
    }

    /// Lists members of `organization_id` with optional role filter, sorting, and pagination.
    pub async fn list<U: OrganizationUser>(
        &self,
        actor: &U,
        organization_id: Uuid,
        query: ListMembersQuery,
    ) -> laravel::Result<MemberList> {
        let is_member = Member::query()
            .filter(Member::organization_id.eq(organization_id))
            .filter(Member::user_id.eq(actor.organization_user_id()))
            .exists()
            .await?;
        if !is_member {
            return Err(OrganizationError::NotAMember.into());
        }

        let mut all = if query.sort_desc {
            Member::query()
                .filter(Member::organization_id.eq(organization_id))
                .order_by(Member::created_at.desc())
                .get()
                .await?
        } else {
            Member::query()
                .filter(Member::organization_id.eq(organization_id))
                .order_by(Member::created_at.asc())
                .get()
                .await?
        };

        if let Some(role_filter) = query.role_filter.as_deref() {
            let trimmed = role_filter.trim();
            if !trimmed.is_empty() {
                all.retain(|member| member.has_role(trimmed));
            }
        }

        let total = all.len() as u64;
        let offset = query.offset.unwrap_or(0) as usize;
        let sliced = match query.limit {
            Some(limit) => all.into_iter().skip(offset).take(limit as usize).collect(),
            None => all.into_iter().skip(offset).collect(),
        };

        Ok(MemberList {
            members: sliced,
            total,
        })
    }

    /// Paginates members of `organization_id` using Laravel's native SQL [`Paginator<Member>`].
    pub async fn paginate<U: OrganizationUser>(
        &self,
        actor: &U,
        organization_id: Uuid,
        per_page: u64,
        page: Option<u64>,
        sort_desc: bool,
    ) -> laravel::Result<Paginator<Member>> {
        let is_member = Member::query()
            .filter(Member::organization_id.eq(organization_id))
            .filter(Member::user_id.eq(actor.organization_user_id()))
            .exists()
            .await?;
        if !is_member {
            return Err(OrganizationError::NotAMember.into());
        }

        let ordered = if sort_desc {
            Member::query()
                .filter(Member::organization_id.eq(organization_id))
                .order_by(Member::created_at.desc())
        } else {
            Member::query()
                .filter(Member::organization_id.eq(organization_id))
                .order_by(Member::created_at.asc())
        };

        let pending = ordered.paginate(per_page);
        match page {
            Some(p) => pending.page(p).await,
            None => pending.await,
        }
    }

    /// Returns `user`'s [`Member`] record inside `organization_id`.
    pub async fn get_member<U: OrganizationUser>(
        &self,
        user: &U,
        organization_id: Uuid,
    ) -> laravel::Result<Member> {
        Member::query()
            .filter(Member::organization_id.eq(organization_id))
            .filter(Member::user_id.eq(user.organization_user_id()))
            .first()
            .await?
            .ok_or_else(|| OrganizationError::NotAMember.into())
    }

    /// Returns the parsed role names held by `user` inside `organization_id`.
    pub async fn get_member_role<U: OrganizationUser>(
        &self,
        user: &U,
        organization_id: Uuid,
    ) -> laravel::Result<Vec<String>> {
        let member = self.get_member(user, organization_id).await?;
        Ok(member.roles().into_iter().map(str::to_owned).collect())
    }

    /// Server-side direct member addition (mirrors Better Auth's server-only `addMember`).
    ///
    /// Validates roles, enforces membership limits (and team member limits if `team_id` is set),
    /// runs `before_add_member` hooks, and dispatches [`MemberAdded`].
    pub async fn add_member(
        &self,
        organization_id: Uuid,
        mut input: AddMemberInput,
    ) -> laravel::Result<Member> {
        let org = find_organization(OrganizationIdentifier::Id(organization_id)).await?;
        let config = laravel::config();
        let org_config = config.section::<OrganizationConfig>();
        let registry = laravel::container::resolve::<OrganizationRegistry>().await?;

        for hook in &registry.hooks().before_add_member {
            input = hook(input, org.clone()).await?;
        }

        let formatted_roles = format_roles(&input.roles);
        let role_refs = parse_roles(&formatted_roles);
        validate_roles_exist(
            registry.access_control_ref(),
            org_config,
            organization_id,
            &role_refs,
        )
        .await?;

        let already = Member::query()
            .filter(Member::organization_id.eq(organization_id))
            .filter(Member::user_id.eq(&input.user_id))
            .exists()
            .await?;
        if already {
            return Err(OrganizationError::AlreadyAMember.into());
        }

        // Enforce membership limit.
        let limit = match &registry.hooks().membership_limit {
            Some(resolver) => resolver(org.clone()).await?,
            None => org_config.membership_limit,
        };
        if let Some(max_members) = limit {
            let current = Member::query()
                .filter(Member::organization_id.eq(organization_id))
                .count()
                .await?;
            if current >= max_members {
                return Err(OrganizationError::MembershipLimitReached.into());
            }
        }

        // Validate optional team_id and team member limit.
        let target_team = if let Some(team_id) = input.team_id {
            if !org_config.teams_enabled {
                return Err(OrganizationError::TeamsDisabled.into());
            }
            let team = Team::query()
                .filter(Team::id.eq(team_id))
                .filter(Team::organization_id.eq(organization_id))
                .first()
                .await?
                .ok_or(OrganizationError::TeamNotFound)?;

            let team_limit = match &registry.hooks().maximum_members_per_team {
                Some(resolver) => resolver(org.clone(), team.clone()).await?,
                None => org_config.maximum_members_per_team,
            };
            if let Some(max_team_members) = team_limit {
                let current_team_count = TeamMember::query()
                    .filter(TeamMember::team_id.eq(team.id))
                    .count()
                    .await?;
                if current_team_count >= max_team_members {
                    return Err(OrganizationError::TeamMemberLimitReached.into());
                }
            }

            Some(team)
        } else {
            None
        };

        db::transaction(async |_| -> laravel::Result<Member> {
            let member = create!(Member {
                organization_id,
                user_id: &input.user_id,
                role: &formatted_roles,
            })
            .await?;

            if let Some(team) = &target_team {
                create!(TeamMember {
                    team_id: team.id,
                    user_id: &input.user_id,
                    created_at: laravel::now(),
                })
                .await?;
            }

            event::dispatch(MemberAdded {
                organization: org.clone(),
                member: member.clone(),
                actor_user_id: None,
            })
            .await?;

            Ok(member)
        })
        .await
    }

    /// Updates `member_id`'s role(s). Requires `member:update`.
    ///
    /// Enforces:
    /// - Only an `owner` may assign or remove the `owner` role.
    /// - The last `owner` of an organization cannot be demoted.
    /// - All target roles must exist (static or dynamic).
    pub async fn update_member_role<U: OrganizationUser>(
        &self,
        actor: &U,
        organization_id: Uuid,
        member_id: Uuid,
        mut roles: Vec<String>,
    ) -> laravel::Result<Member> {
        let org = find_organization(OrganizationIdentifier::Id(organization_id)).await?;
        let actor_id = actor.organization_user_id();
        let actor_member =
            require_member_action(&actor_id, organization_id, OrganizationAction::MemberUpdate)
                .await?;

        let mut target = Member::query()
            .filter(Member::id.eq(member_id))
            .filter(Member::organization_id.eq(organization_id))
            .first()
            .await?
            .ok_or(OrganizationError::MemberNotFound)?;

        let registry = laravel::container::resolve::<OrganizationRegistry>().await?;
        for hook in &registry.hooks().before_update_member_role {
            roles = hook(target.clone(), roles, org.clone()).await?;
        }

        let formatted_roles = format_roles(&roles);
        let role_refs = parse_roles(&formatted_roles);
        let config = laravel::config();
        let org_config = config.section::<OrganizationConfig>();
        validate_roles_exist(
            registry.access_control_ref(),
            org_config,
            organization_id,
            &role_refs,
        )
        .await?;

        let was_owner = target.is_owner();
        let will_be_owner = role_refs.contains(&ROLE_OWNER);

        if (was_owner || will_be_owner) && !actor_member.is_owner() {
            return Err(OrganizationError::OwnerRoleEscalationDenied.into());
        }

        if was_owner && !will_be_owner && count_owners(organization_id).await? <= 1 {
            return Err(OrganizationError::LastOwnerCannotBeRemoved.into());
        }

        let previous_role = target.role.clone();

        db::transaction(async |_| -> laravel::Result<Member> {
            update!(target {
                role: &formatted_roles,
            })
            .await?;

            event::dispatch(MemberRoleUpdated {
                organization: org.clone(),
                member: target.clone(),
                previous_role: previous_role.clone(),
                actor_user_id: actor_id.clone(),
            })
            .await?;

            Ok(target)
        })
        .await
    }

    /// Removes a member from `organization_id`. Requires `member:delete`.
    ///
    /// Also removes the member from all teams within `organization_id`, blocks non-owners from
    /// removing an `owner`, and blocks removing the last `owner`.
    pub async fn remove_member<U: OrganizationUser>(
        &self,
        actor: &U,
        organization_id: Uuid,
        target: impl Into<MemberIdentifier>,
    ) -> laravel::Result<Member> {
        let org = find_organization(OrganizationIdentifier::Id(organization_id)).await?;
        let actor_id = actor.organization_user_id();
        let actor_member =
            require_member_action(&actor_id, organization_id, OrganizationAction::MemberDelete)
                .await?;

        let member = match target.into() {
            MemberIdentifier::MemberId(id) => {
                Member::query()
                    .filter(Member::id.eq(id))
                    .filter(Member::organization_id.eq(organization_id))
                    .first()
                    .await?
            }
            MemberIdentifier::UserId(uid) => {
                Member::query()
                    .filter(Member::user_id.eq(uid))
                    .filter(Member::organization_id.eq(organization_id))
                    .first()
                    .await?
            }
        }
        .ok_or(OrganizationError::MemberNotFound)?;

        if member.is_owner() {
            if !actor_member.is_owner() {
                return Err(OrganizationError::OwnerRoleEscalationDenied.into());
            }
            if count_owners(organization_id).await? <= 1 {
                return Err(OrganizationError::LastOwnerCannotBeRemoved.into());
            }
        }

        let registry = laravel::container::resolve::<OrganizationRegistry>().await?;
        for hook in &registry.hooks().before_remove_member {
            hook(member.clone(), org.clone()).await?;
        }

        db::transaction(async |_| -> laravel::Result<Member> {
            remove_user_from_org_teams(organization_id, &member.user_id).await?;
            member.clone().delete().await?;

            event::dispatch(MemberRemoved {
                organization: org.clone(),
                member: member.clone(),
                actor_user_id: actor_id.clone(),
            })
            .await?;

            Ok(member)
        })
        .await
    }

    /// Allows `user` to leave `organization_id` voluntarily. Blocks the last `owner` from leaving.
    pub async fn leave<U: OrganizationUser>(
        &self,
        user: &U,
        organization_id: Uuid,
    ) -> laravel::Result<Member> {
        let org = find_organization(OrganizationIdentifier::Id(organization_id)).await?;
        let member = self.get_member(user, organization_id).await?;

        if member.is_owner() && count_owners(organization_id).await? <= 1 {
            return Err(OrganizationError::LastOwnerCannotBeRemoved.into());
        }

        let registry = laravel::container::resolve::<OrganizationRegistry>().await?;
        for hook in &registry.hooks().before_remove_member {
            hook(member.clone(), org.clone()).await?;
        }

        db::transaction(async |_| -> laravel::Result<Member> {
            remove_user_from_org_teams(organization_id, &member.user_id).await?;
            member.clone().delete().await?;

            event::dispatch(MemberLeft {
                organization: org.clone(),
                member: member.clone(),
            })
            .await?;

            Ok(member)
        })
        .await
    }

    /// Removes all organization and team memberships for `user_id` (utility for host apps to call
    /// when deleting a `User` account, since `user_id` is stored as a portable `String`).
    pub async fn remove_user_from_all(&self, user_id: &str) -> laravel::Result<u64> {
        db::transaction(async |_| -> laravel::Result<u64> {
            let team_memberships = TeamMember::query()
                .filter(TeamMember::user_id.eq(user_id))
                .get()
                .await?;
            for tm in team_memberships {
                tm.delete().await?;
            }

            let memberships = Member::query()
                .filter(Member::user_id.eq(user_id))
                .get()
                .await?;
            let count = memberships.len() as u64;
            for m in memberships {
                m.delete().await?;
            }

            Ok(count)
        })
        .await
    }
}

pub(crate) async fn count_owners(organization_id: Uuid) -> laravel::Result<usize> {
    let members = Member::query()
        .filter(Member::organization_id.eq(organization_id))
        .get()
        .await?;
    Ok(members.into_iter().filter(|m| m.is_owner()).count())
}

pub(crate) async fn remove_user_from_org_teams(
    organization_id: Uuid,
    user_id: &str,
) -> laravel::Result<()> {
    let teams = Team::query()
        .filter(Team::organization_id.eq(organization_id))
        .get()
        .await?;
    for team in teams {
        let links = TeamMember::query()
            .filter(TeamMember::team_id.eq(team.id))
            .filter(TeamMember::user_id.eq(user_id))
            .get()
            .await?;
        for link in links {
            link.delete().await?;
        }
    }
    Ok(())
}
