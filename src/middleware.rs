use std::marker::PhantomData;

use laravel::http::{Middleware, Next, Request, Response};
use laravel::str::Uuid;

use crate::access::{PermissionRequest, member_has_permission};
use crate::config::OrganizationConfig;
use crate::context::{ActiveOrganizationManager, OrganizationContext};
use crate::errors::OrganizationError;
use crate::models::{Member, Organization, PermissionMap, Team, TeamMember};
use crate::registry::OrganizationRegistry;
use crate::user::OrganizationUser;

/// Middleware that resolves the active [`Organization`], [`Member`], and optional [`Team`] for
/// authenticated requests and inserts a [`OrganizationContext`] into request extensions.
///
/// Resolution precedence:
/// 1. Route parameter (`OrganizationConfig::active_org_route_param`, matching UUID or slug)
/// 2. Request headers (`OrganizationConfig::active_org_header` / `OrganizationConfig::active_org_slug_header`)
/// 3. Laravel `Session` (`OrganizationConfig::session_active_org_key`, when session middleware is active)
///
/// Guests and authenticated users with no active organization pass through untouched (use
/// [`RequireActiveOrganization`] to enforce that an active organization is present).
pub struct ResolveOrganization<U: OrganizationUser> {
    _user: PhantomData<fn() -> U>,
}

impl<U: OrganizationUser> Clone for ResolveOrganization<U> {
    fn clone(&self) -> Self {
        Self::new()
    }
}

impl<U: OrganizationUser> Default for ResolveOrganization<U> {
    fn default() -> Self {
        Self::new()
    }
}

impl<U: OrganizationUser> ResolveOrganization<U> {
    pub const fn new() -> Self {
        Self { _user: PhantomData }
    }
}

impl<U: OrganizationUser> Middleware for ResolveOrganization<U> {
    async fn handle(&self, mut request: Request, next: Next) -> laravel::Result<Response> {
        resolve_into_request::<U>(&mut request).await?;
        Ok(next.run(request).await)
    }
}

/// Middleware that guarantees the request has an authenticated user AND a resolved
/// [`OrganizationContext`]. Automatically runs tenant resolution if [`ResolveOrganization`] did not already
/// run earlier in the pipeline.
pub struct RequireActiveOrganization<U: OrganizationUser> {
    _user: PhantomData<fn() -> U>,
}

impl<U: OrganizationUser> Clone for RequireActiveOrganization<U> {
    fn clone(&self) -> Self {
        Self::new()
    }
}

impl<U: OrganizationUser> Default for RequireActiveOrganization<U> {
    fn default() -> Self {
        Self::new()
    }
}

impl<U: OrganizationUser> RequireActiveOrganization<U> {
    pub const fn new() -> Self {
        Self { _user: PhantomData }
    }
}

impl<U: OrganizationUser> Middleware for RequireActiveOrganization<U> {
    async fn handle(&self, mut request: Request, next: Next) -> laravel::Result<Response> {
        ensure_active_organization::<U>(&mut request).await?;
        Ok(next.run(request).await)
    }
}

/// Middleware that requires the active organization member to hold at least one of the listed roles.
pub struct RequireRole<U: OrganizationUser> {
    roles: Vec<String>,
    _user: PhantomData<fn() -> U>,
}

impl<U: OrganizationUser> Clone for RequireRole<U> {
    fn clone(&self) -> Self {
        Self {
            roles: self.roles.clone(),
            _user: PhantomData,
        }
    }
}

impl<U: OrganizationUser> RequireRole<U> {
    /// Requires the active member to hold `role`.
    pub fn one(role: impl Into<String>) -> Self {
        Self {
            roles: vec![role.into()],
            _user: PhantomData,
        }
    }

    /// Requires the active member to hold at least one of `roles`.
    pub fn any<I, S>(roles: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            roles: roles.into_iter().map(Into::into).collect(),
            _user: PhantomData,
        }
    }
}

impl<U: OrganizationUser> Middleware for RequireRole<U> {
    async fn handle(&self, mut request: Request, next: Next) -> laravel::Result<Response> {
        let context = ensure_active_organization::<U>(&mut request).await?;
        let allowed = context
            .member
            .has_any_role(self.roles.iter().map(String::as_str));

        if !allowed {
            return Err(OrganizationError::InsufficientPermissions.into());
        }

        Ok(next.run(request).await)
    }
}

/// Middleware that requires the active organization member to satisfy every `(resource, action)`
/// in the required [`PermissionMap`] (evaluating both static and dynamic roles).
pub struct RequirePermission<U: OrganizationUser> {
    required: PermissionMap,
    _user: PhantomData<fn() -> U>,
}

impl<U: OrganizationUser> Clone for RequirePermission<U> {
    fn clone(&self) -> Self {
        Self {
            required: self.required.clone(),
            _user: PhantomData,
        }
    }
}

impl<U: OrganizationUser> RequirePermission<U> {
    /// Requires a single `(resource, action)` permission.
    pub fn one(resource: impl Into<String>, action: impl Into<String>) -> Self {
        Self::all(PermissionRequest::one(resource, action))
    }

    /// Requires every `(resource, action)` declared in `permissions`.
    pub fn all(permissions: impl Into<PermissionMap>) -> Self {
        Self {
            required: permissions.into(),
            _user: PhantomData,
        }
    }
}

impl<U: OrganizationUser> Middleware for RequirePermission<U> {
    async fn handle(&self, mut request: Request, next: Next) -> laravel::Result<Response> {
        let context = ensure_active_organization::<U>(&mut request).await?;
        let registry = laravel::container::resolve::<OrganizationRegistry>().await?;
        let config = laravel::config();
        let org_config = config.section::<OrganizationConfig>();

        let allowed = member_has_permission(
            registry.access_control_ref(),
            org_config,
            &context.member,
            &self.required,
        )
        .await?;

        if !allowed {
            return Err(OrganizationError::InsufficientPermissions.into());
        }

        Ok(next.run(request).await)
    }
}

pub(crate) async fn ensure_active_organization<U: OrganizationUser>(
    request: &mut Request,
) -> laravel::Result<OrganizationContext> {
    if let Some(existing) = request.extension::<OrganizationContext>().cloned() {
        return Ok(existing);
    }

    let Some(_user) = request.user::<U>().await? else {
        return Err(OrganizationError::Unauthenticated.into());
    };

    resolve_into_request::<U>(request).await?;

    request
        .extension::<OrganizationContext>()
        .cloned()
        .ok_or_else(|| OrganizationError::NoActiveOrganization.into())
}

enum OrgSource {
    RouteParam(String),
    HeaderId(String),
    HeaderSlug(String),
    SessionId(String),
}

async fn resolve_into_request<U: OrganizationUser>(request: &mut Request) -> laravel::Result<()> {
    if request.extension::<OrganizationContext>().is_some() {
        return Ok(());
    }

    let Some(user) = request.user::<U>().await? else {
        return Ok(());
    };

    let config = laravel::config();
    let org_config = config.section::<OrganizationConfig>();

    // Determine organization source by precedence: route param -> headers -> session.
    let source = if let Some(param) = request.route(&org_config.active_org_route_param) {
        Some(OrgSource::RouteParam(param.to_owned()))
    } else if let Some(header_id) = request.header(org_config.active_org_header.as_str()) {
        let trimmed = header_id.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(OrgSource::HeaderId(trimmed.to_owned()))
        }
    } else if let Some(header_slug) = request.header(org_config.active_org_slug_header.as_str()) {
        let trimmed = header_slug.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(OrgSource::HeaderSlug(trimmed.to_owned()))
        }
    } else if let Ok(session) = request.session() {
        if let Some(session_id) = session.get::<String>(&org_config.session_active_org_key) {
            Some(OrgSource::SessionId(session_id))
        } else if org_config.auto_set_active_org_on_login
            && !session.exists(&org_config.session_active_org_key)
        {
            ActiveOrganizationManager::new()
                .auto_select_initial_organization(&user, session)
                .await?
                .map(|org| OrgSource::SessionId(org.id.to_string()))
        } else {
            None
        }
    } else {
        None
    };

    let Some(source) = source else {
        return Ok(());
    };

    let user_id = user.organization_user_id();

    let (org, member) = match source {
        OrgSource::RouteParam(raw) => {
            let org = find_org_by_id_or_slug(&raw)
                .await?
                .ok_or(OrganizationError::OrganizationNotFound)?;
            let member = find_active_member(org.id, &user_id)
                .await?
                .ok_or(OrganizationError::OrganizationNotFound)?;
            (org, member)
        }
        OrgSource::HeaderId(raw) => {
            let org_id = raw
                .parse::<Uuid>()
                .map_err(|_| OrganizationError::OrganizationNotFound)?;
            let org = Organization::find(org_id)
                .await?
                .ok_or(OrganizationError::OrganizationNotFound)?;
            let member = find_active_member(org.id, &user_id)
                .await?
                .ok_or(OrganizationError::NotAMember)?;
            (org, member)
        }
        OrgSource::HeaderSlug(raw) => {
            let org = Organization::query()
                .filter(Organization::slug.eq(raw.to_ascii_lowercase()))
                .first()
                .await?
                .ok_or(OrganizationError::OrganizationNotFound)?;
            let member = find_active_member(org.id, &user_id)
                .await?
                .ok_or(OrganizationError::NotAMember)?;
            (org, member)
        }
        OrgSource::SessionId(raw) => {
            let resolved = match raw.parse::<Uuid>() {
                Ok(org_id) => match Organization::find(org_id).await? {
                    Some(org) => find_active_member(org.id, &user_id)
                        .await?
                        .map(|member| (org, member)),
                    None => None,
                },
                Err(_) => None,
            };

            match resolved {
                Some(pair) => pair,
                None => {
                    // Clear stale or revoked session reference gracefully.
                    if let Ok(session) = request.session() {
                        session.forget(&org_config.session_active_org_key);
                        session.forget(&org_config.session_active_team_key);
                    }
                    return Ok(());
                }
            }
        }
    };

    // Resolve optional active team (header takes precedence over session).
    let team = if org_config.teams_enabled {
        resolve_active_team(request, org_config, org.id, &user_id).await?
    } else {
        None
    };

    // Propagate active tenant metadata into Laravel's request/log/job context.
    laravel::context::add("organization_id", org.id.to_string());
    laravel::context::add("organization_slug", org.slug.clone());
    if let Some(active_team) = &team {
        laravel::context::add("team_id", active_team.id.to_string());
    }

    request.extensions_mut().insert(OrganizationContext {
        organization: org,
        member,
        team,
    });

    Ok(())
}

async fn resolve_active_team(
    request: &Request,
    config: &OrganizationConfig,
    organization_id: Uuid,
    user_id: &str,
) -> laravel::Result<Option<Team>> {
    if let Some(raw_header) = request.header(config.active_team_header.as_str()) {
        let trimmed = raw_header.trim();
        if !trimmed.is_empty() {
            let team_id = trimmed
                .parse::<Uuid>()
                .map_err(|_| OrganizationError::TeamNotFound)?;
            let team = Team::query()
                .filter(Team::id.eq(team_id))
                .filter(Team::organization_id.eq(organization_id))
                .first()
                .await?
                .ok_or(OrganizationError::TeamNotFound)?;
            let is_member = TeamMember::query()
                .filter(TeamMember::team_id.eq(team.id))
                .filter(TeamMember::user_id.eq(user_id))
                .exists()
                .await?;
            if !is_member {
                return Err(OrganizationError::TeamMemberNotFound.into());
            }
            return Ok(Some(team));
        }
    }

    if let Ok(session) = request.session()
        && let Some(raw_id) = session.get::<String>(&config.session_active_team_key)
    {
        let valid_team = match raw_id.parse::<Uuid>() {
            Ok(team_id) => match Team::query()
                .filter(Team::id.eq(team_id))
                .filter(Team::organization_id.eq(organization_id))
                .first()
                .await?
            {
                Some(team) => {
                    let is_member = TeamMember::query()
                        .filter(TeamMember::team_id.eq(team.id))
                        .filter(TeamMember::user_id.eq(user_id))
                        .exists()
                        .await?;
                    is_member.then_some(team)
                }
                None => None,
            },
            Err(_) => None,
        };

        if valid_team.is_none() {
            session.forget(&config.session_active_team_key);
        }

        return Ok(valid_team);
    }

    Ok(None)
}

async fn find_org_by_id_or_slug(raw: &str) -> laravel::Result<Option<Organization>> {
    if let Ok(id) = raw.parse::<Uuid>()
        && let Some(org) = Organization::find(id).await?
    {
        return Ok(Some(org));
    }

    Organization::query()
        .filter(Organization::slug.eq(raw.trim().to_ascii_lowercase()))
        .first()
        .await
}

async fn find_active_member(
    organization_id: Uuid,
    user_id: &str,
) -> laravel::Result<Option<Member>> {
    Member::query()
        .filter(Member::organization_id.eq(organization_id))
        .filter(Member::user_id.eq(user_id))
        .first()
        .await
}
