use std::ops::Deref;

use laravel::axum::extract::{FromRequestParts, OptionalFromRequestParts};
use laravel::axum::http::request::Parts;
use laravel::feature::{Feature, HasFeatures};
use laravel::http::Request;
use laravel::session::Session;
use laravel::str::Uuid;
use serde::Serialize;

use crate::config::OrganizationConfig;
use crate::errors::OrganizationError;
use crate::models::{Member, Organization, PermissionMap, Team, TeamMember};
use crate::registry::OrganizationRegistry;
use crate::services::organizations::{OrganizationIdentifier, find_organization};
use crate::user::{OrganizationUser, UserId};

/// Resolved active tenant state for the current HTTP request.
///
/// Can be extracted directly in handlers as `OrganizationContext` or `Option<OrganizationContext>`
/// after [`ResolveOrganization`](crate::ResolveOrganization) or
/// [`RequireActiveOrganization`](crate::RequireActiveOrganization) runs.
#[derive(Clone, Debug, Serialize)]
pub struct OrganizationContext {
    /// Active organization for the request.
    pub organization: Organization,
    /// Authenticated user's membership record in [`Self::organization`].
    pub member: Member,
    /// Optional active team within [`Self::organization`].
    pub team: Option<Team>,
}

impl OrganizationContext {
    /// Returns `true` if the active [`Member`] holds the given `role`.
    pub fn has_role(&self, role: &str) -> bool {
        self.member.has_role(role)
    }

    /// Checks whether the active [`Member`] holds `(resource, action)` permission (static + dynamic).
    pub async fn has_permission(&self, resource: &str, action: &str) -> laravel::Result<bool> {
        self.member.has_permission(resource, action).await
    }

    /// Evaluates whether the active [`Member`] satisfies every `(resource, action)` in `required`
    /// (static + dynamic).
    pub async fn has_permissions(
        &self,
        required: impl Into<PermissionMap>,
    ) -> laravel::Result<bool> {
        self.member.has_permissions(required).await
    }

    /// Checks a [`Team`] feature flag first (when a team is active), falling back to an
    /// [`Organization`] feature flag if the team flag is inactive or no team is active.
    pub async fn feature_active_with_fallback<TF, OF>(
        &self,
        team_feature: TF,
        org_feature: OF,
    ) -> laravel::Result<bool>
    where
        TF: Feature<Scope = Team>,
        OF: Feature<Scope = Organization>,
    {
        if let Some(team) = self.team.as_ref()
            && team.features().active(team_feature).await?
        {
            return Ok(true);
        }
        self.organization.features().active(org_feature).await
    }
}

impl<S: Send + Sync> FromRequestParts<S> for OrganizationContext {
    type Rejection = laravel::Error;

    #[allow(clippy::unused_async_trait_impl)]
    async fn from_request_parts(parts: &mut Parts, _state: &S) -> laravel::Result<Self> {
        parts
            .extensions
            .get::<Self>()
            .cloned()
            .ok_or_else(|| OrganizationError::NoActiveOrganization.into())
    }
}

impl<S: Send + Sync> OptionalFromRequestParts<S> for OrganizationContext {
    type Rejection = laravel::Error;

    #[allow(clippy::unused_async_trait_impl)]
    async fn from_request_parts(parts: &mut Parts, _state: &S) -> laravel::Result<Option<Self>> {
        Ok(parts.extensions.get::<Self>().cloned())
    }
}

/// Extension methods for reading the resolved [`OrganizationContext`] from a `&Request`
/// (e.g., inside Inertia `share` middleware or custom request handlers).
pub trait RequestOrganizationExt {
    /// Returns the resolved [`OrganizationContext`] attached to the request, if any.
    fn organization_context(&self) -> Option<&OrganizationContext>;

    /// Returns the active [`Organization`] from the resolved context, if any.
    fn active_organization(&self) -> Option<&Organization> {
        self.organization_context().map(|ctx| &ctx.organization)
    }

    /// Returns the active [`Member`] from the resolved context, if any.
    fn active_member(&self) -> Option<&Member> {
        self.organization_context().map(|ctx| &ctx.member)
    }

    /// Returns the active [`Team`] from the resolved context, if any.
    fn active_team(&self) -> Option<&Team> {
        self.organization_context()
            .and_then(|ctx| ctx.team.as_ref())
    }
}

impl RequestOrganizationExt for Request {
    fn organization_context(&self) -> Option<&OrganizationContext> {
        self.extension::<OrganizationContext>()
    }
}

/// Handler extractor yielding the active [`Organization`]. Supports `Option<ActiveOrganization>`.
#[derive(Clone, Debug)]
pub struct ActiveOrganization(pub Organization);

impl Deref for ActiveOrganization {
    type Target = Organization;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl<S: Send + Sync> FromRequestParts<S> for ActiveOrganization {
    type Rejection = laravel::Error;

    #[allow(clippy::unused_async_trait_impl)]
    async fn from_request_parts(parts: &mut Parts, _state: &S) -> laravel::Result<Self> {
        parts
            .extensions
            .get::<OrganizationContext>()
            .map(|ctx| Self(ctx.organization.clone()))
            .ok_or_else(|| OrganizationError::NoActiveOrganization.into())
    }
}

impl<S: Send + Sync> OptionalFromRequestParts<S> for ActiveOrganization {
    type Rejection = laravel::Error;

    #[allow(clippy::unused_async_trait_impl)]
    async fn from_request_parts(parts: &mut Parts, _state: &S) -> laravel::Result<Option<Self>> {
        Ok(parts
            .extensions
            .get::<OrganizationContext>()
            .map(|ctx| Self(ctx.organization.clone())))
    }
}

/// Handler extractor yielding the active [`Member`]. Supports `Option<ActiveMember>`.
#[derive(Clone, Debug)]
pub struct ActiveMember(pub Member);

impl Deref for ActiveMember {
    type Target = Member;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl<S: Send + Sync> FromRequestParts<S> for ActiveMember {
    type Rejection = laravel::Error;

    #[allow(clippy::unused_async_trait_impl)]
    async fn from_request_parts(parts: &mut Parts, _state: &S) -> laravel::Result<Self> {
        parts
            .extensions
            .get::<OrganizationContext>()
            .map(|ctx| Self(ctx.member.clone()))
            .ok_or_else(|| OrganizationError::NoActiveOrganization.into())
    }
}

impl<S: Send + Sync> OptionalFromRequestParts<S> for ActiveMember {
    type Rejection = laravel::Error;

    #[allow(clippy::unused_async_trait_impl)]
    async fn from_request_parts(parts: &mut Parts, _state: &S) -> laravel::Result<Option<Self>> {
        Ok(parts
            .extensions
            .get::<OrganizationContext>()
            .map(|ctx| Self(ctx.member.clone())))
    }
}

/// Handler extractor yielding the active [`Team`]. Supports `Option<ActiveTeam>`.
#[derive(Clone, Debug)]
pub struct ActiveTeam(pub Team);

impl Deref for ActiveTeam {
    type Target = Team;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl<S: Send + Sync> FromRequestParts<S> for ActiveTeam {
    type Rejection = laravel::Error;

    #[allow(clippy::unused_async_trait_impl)]
    async fn from_request_parts(parts: &mut Parts, _state: &S) -> laravel::Result<Self> {
        parts
            .extensions
            .get::<OrganizationContext>()
            .and_then(|ctx| ctx.team.clone())
            .map(Self)
            .ok_or_else(|| OrganizationError::TeamNotFound.into())
    }
}

impl<S: Send + Sync> OptionalFromRequestParts<S> for ActiveTeam {
    type Rejection = laravel::Error;

    #[allow(clippy::unused_async_trait_impl)]
    async fn from_request_parts(parts: &mut Parts, _state: &S) -> laravel::Result<Option<Self>> {
        Ok(parts
            .extensions
            .get::<OrganizationContext>()
            .and_then(|ctx| ctx.team.clone())
            .map(Self))
    }
}

/// Service managing session-backed active organization and active team selection
/// (mirroring Better Auth's `setActiveOrganization` and `setActiveTeam`).
#[derive(Clone, Default)]
pub struct ActiveOrganizationManager;

impl ActiveOrganizationManager {
    /// Creates a new [`ActiveOrganizationManager`] instance.
    pub fn new() -> Self {
        Self
    }

    /// Sets or unsets (`None`) the active organization in `session` for `user`.
    ///
    /// Switching organizations automatically clears any previously selected active team.
    /// Explicitly passing `None` stores JSON `null` under the session key so `auto_set_active_org_on_login`
    /// will not immediately override an explicit unset.
    pub async fn set_active_organization<U: OrganizationUser>(
        &self,
        user: &U,
        session: &Session,
        target: Option<OrganizationIdentifier>,
    ) -> laravel::Result<Option<Organization>> {
        self.set_active_organization_for_user_id(&user.organization_user_id(), session, target)
            .await
    }

    pub(crate) async fn set_active_organization_for_user_id(
        &self,
        user_id: &UserId,
        session: &Session,
        target: Option<OrganizationIdentifier>,
    ) -> laravel::Result<Option<Organization>> {
        let config = laravel::config();
        let org_config = config.section::<OrganizationConfig>();

        let Some(identifier) = target else {
            session.put(&org_config.session_active_org_key, Option::<String>::None);
            session.forget(&org_config.session_active_team_key);
            return Ok(None);
        };

        let org = find_organization(identifier).await?;
        let is_member = Member::query()
            .filter(Member::organization_id.eq(org.id))
            .filter(Member::user_id.eq(user_id))
            .exists()
            .await?;

        if !is_member {
            return Err(OrganizationError::NotAMember.into());
        }

        let previous: Option<String> = session.get(&org_config.session_active_org_key);
        let next_id = org.id.to_string();
        if previous.as_deref() != Some(next_id.as_str()) {
            session.forget(&org_config.session_active_team_key);
        }

        session.put(&org_config.session_active_org_key, next_id);

        Ok(Some(org))
    }

    /// Retrieves the active organization from `session`, verifying that `user` is still a member.
    /// Clears stale session data if the organization was deleted or membership was revoked.
    pub async fn get_active_organization<U: OrganizationUser>(
        &self,
        user: &U,
        session: &Session,
    ) -> laravel::Result<Option<Organization>> {
        self.get_active_organization_for_user_id(&user.organization_user_id(), session)
            .await
    }

    pub(crate) async fn get_active_organization_for_user_id(
        &self,
        user_id: &UserId,
        session: &Session,
    ) -> laravel::Result<Option<Organization>> {
        let config = laravel::config();
        let org_config = config.section::<OrganizationConfig>();

        let Some(raw_id) = session.get::<String>(&org_config.session_active_org_key) else {
            return Ok(None);
        };

        let Ok(org_id) = raw_id.parse::<Uuid>() else {
            session.forget(&org_config.session_active_org_key);
            session.forget(&org_config.session_active_team_key);
            return Ok(None);
        };

        let Some(org) = Organization::find(org_id).await? else {
            session.forget(&org_config.session_active_org_key);
            session.forget(&org_config.session_active_team_key);
            return Ok(None);
        };

        let is_member = Member::query()
            .filter(Member::organization_id.eq(org.id))
            .filter(Member::user_id.eq(user_id))
            .exists()
            .await?;

        if !is_member {
            session.forget(&org_config.session_active_org_key);
            session.forget(&org_config.session_active_team_key);
            return Ok(None);
        }

        Ok(Some(org))
    }

    /// Sets or unsets (`None`) the active team in `session` for `user`.
    ///
    /// Requires `teams_enabled = true`, verifies `user` belongs to the team, and synchronizes the
    /// active organization in `session` if unset (or rejects if the team belongs to a different org).
    pub async fn set_active_team<U: OrganizationUser>(
        &self,
        user: &U,
        session: &Session,
        team_id: Option<Uuid>,
    ) -> laravel::Result<Option<Team>> {
        let config = laravel::config();
        let org_config = config.section::<OrganizationConfig>();

        if !org_config.teams_enabled {
            return Err(OrganizationError::TeamsDisabled.into());
        }

        let Some(team_id) = team_id else {
            session.forget(&org_config.session_active_team_key);
            return Ok(None);
        };

        let team = Team::find(team_id)
            .await?
            .ok_or(OrganizationError::TeamNotFound)?;

        let user_id = user.organization_user_id();
        let is_org_member = Member::query()
            .filter(Member::organization_id.eq(team.organization_id))
            .filter(Member::user_id.eq(&user_id))
            .exists()
            .await?;
        if !is_org_member {
            return Err(OrganizationError::NotAMember.into());
        }

        let is_team_member = TeamMember::query()
            .filter(TeamMember::team_id.eq(team.id))
            .filter(TeamMember::user_id.eq(&user_id))
            .exists()
            .await?;
        if !is_team_member {
            return Err(OrganizationError::TeamMemberNotFound.into());
        }

        // Ensure active org matches the team's organization.
        session.put(
            &org_config.session_active_org_key,
            team.organization_id.to_string(),
        );
        session.put(&org_config.session_active_team_key, team.id.to_string());

        Ok(Some(team))
    }

    /// Retrieves the active team from `session`, verifying membership and clearing stale entries.
    pub async fn get_active_team<U: OrganizationUser>(
        &self,
        user: &U,
        session: &Session,
    ) -> laravel::Result<Option<Team>> {
        let config = laravel::config();
        let org_config = config.section::<OrganizationConfig>();

        if !org_config.teams_enabled {
            return Ok(None);
        }

        let Some(raw_id) = session.get::<String>(&org_config.session_active_team_key) else {
            return Ok(None);
        };

        let Ok(team_id) = raw_id.parse::<Uuid>() else {
            session.forget(&org_config.session_active_team_key);
            return Ok(None);
        };

        let Some(team) = Team::find(team_id).await? else {
            session.forget(&org_config.session_active_team_key);
            return Ok(None);
        };

        let is_team_member = TeamMember::query()
            .filter(TeamMember::team_id.eq(team.id))
            .filter(TeamMember::user_id.eq(user.organization_user_id()))
            .exists()
            .await?;

        if !is_team_member {
            session.forget(&org_config.session_active_team_key);
            return Ok(None);
        }

        Ok(Some(team))
    }

    /// Resolves and stores the user's initial active organization in `session` if none has been
    /// selected yet (using `OrganizationRegistry::initial_active_organization` or falling back to their
    /// earliest membership).
    pub async fn auto_select_initial_organization<U: OrganizationUser>(
        &self,
        user: &U,
        session: &Session,
    ) -> laravel::Result<Option<Organization>> {
        self.auto_select_initial_organization_for_user_id(&user.organization_user_id(), session)
            .await
    }

    pub(crate) async fn auto_select_initial_organization_for_user_id(
        &self,
        user_id: &UserId,
        session: &Session,
    ) -> laravel::Result<Option<Organization>> {
        let config = laravel::config();
        let org_config = config.section::<OrganizationConfig>();

        // If key already exists (even as explicit `null`), respect the user's current state.
        if session.exists(&org_config.session_active_org_key) {
            return self
                .get_active_organization_for_user_id(user_id, session)
                .await;
        }

        let registry = laravel::container::resolve::<OrganizationRegistry>().await?;

        let candidate_id = match &registry.resolvers().initial_active_organization {
            Some(resolver) => resolver(user_id.clone()).await?,
            None => Member::query()
                .filter(Member::user_id.eq(user_id))
                .order_by(Member::created_at.asc())
                .first()
                .await?
                .map(|m| m.organization_id),
        };

        let Some(org_id) = candidate_id else {
            return Ok(None);
        };

        match self
            .set_active_organization_for_user_id(
                user_id,
                session,
                Some(OrganizationIdentifier::Id(org_id)),
            )
            .await
        {
            Ok(org) => Ok(org),
            Err(_) => Ok(None),
        }
    }
}
