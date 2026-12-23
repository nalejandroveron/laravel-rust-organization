use laravel::axum::http::request::Parts;
use laravel::feature::{Feature, HasFeatures};
use laravel::http::{Middleware, Next, Request, Response};

use crate::errors::OrganizationError;
use crate::middleware::{PartsRequest, ensure_active_organization};
use crate::models::{Organization, Team};

/// Route middleware requiring an [`Organization`]-scoped [`laravel::feature::flag`] to be active
/// for the request's active organization.
///
/// Automatically resolves the active tenant if [`ResolveOrganization`](crate::ResolveOrganization) did not run
/// earlier in the middleware stack.
///
/// ```no_run
/// # use laravel::routing::Router;
/// # use laravel::feature::flag;
/// # use laravel_rust_organization::{Organization, RequireOrganizationFeature};
/// # #[flag] pub fn ai_assistant(_org: &Organization) -> bool { false }
/// # async fn handler() -> &'static str { "ok" }
/// fn routes(route: &mut Router) {
///     route
///         .get("/ai", handler)
///         .middleware(RequireOrganizationFeature::new(ai_assistant));
/// }
/// ```
pub struct RequireOrganizationFeature<F: Feature<Scope = Organization>> {
    feature: F,
}

impl<F: Feature<Scope = Organization>> Clone for RequireOrganizationFeature<F> {
    fn clone(&self) -> Self {
        Self::new(self.feature)
    }
}

impl<F: Feature<Scope = Organization>> RequireOrganizationFeature<F> {
    /// Creates middleware requiring `feature` to be active on the request's active [`Organization`].
    pub const fn new(feature: F) -> Self {
        Self { feature }
    }
}

impl<F: Feature<Scope = Organization>> Middleware for RequireOrganizationFeature<F> {
    async fn handle(&self, mut request: Request, next: Next) -> laravel::Result<Response> {
        check_organization_feature(&mut request, self.feature).await?;
        Ok(next.run(request).await)
    }
}

/// Route middleware requiring a [`Team`]-scoped [`laravel::feature::flag`] to be active for the
/// request's active team.
pub struct RequireTeamFeature<F: Feature<Scope = Team>> {
    feature: F,
}

impl<F: Feature<Scope = Team>> Clone for RequireTeamFeature<F> {
    fn clone(&self) -> Self {
        Self::new(self.feature)
    }
}

impl<F: Feature<Scope = Team>> RequireTeamFeature<F> {
    /// Creates middleware requiring `feature` to be active on the request's active [`Team`].
    pub const fn new(feature: F) -> Self {
        Self { feature }
    }
}

impl<F: Feature<Scope = Team>> Middleware for RequireTeamFeature<F> {
    async fn handle(&self, mut request: Request, next: Next) -> laravel::Result<Response> {
        check_team_feature(&mut request, self.feature).await?;
        Ok(next.run(request).await)
    }
}

/// Cascading tenant feature-flag middleware: checks the active [`Team`] flag first (if a team is
/// active), and falls back to the active [`Organization`] flag otherwise.
///
/// Useful for progressive B2B SaaS rollouts—enable a feature for a single beta team or for an
/// entire company.
pub struct RequireTeamOrOrganizationFeature<
    TF: Feature<Scope = Team>,
    OF: Feature<Scope = Organization>,
> {
    team_feature: TF,
    org_feature: OF,
}

impl<TF: Feature<Scope = Team>, OF: Feature<Scope = Organization>> Clone
    for RequireTeamOrOrganizationFeature<TF, OF>
{
    fn clone(&self) -> Self {
        Self::new(self.team_feature, self.org_feature)
    }
}

impl<TF: Feature<Scope = Team>, OF: Feature<Scope = Organization>>
    RequireTeamOrOrganizationFeature<TF, OF>
{
    /// Creates middleware checking `team_feature` on the active [`Team`] and falling back to
    /// `org_feature` on the active [`Organization`].
    pub const fn new(team_feature: TF, org_feature: OF) -> Self {
        Self {
            team_feature,
            org_feature,
        }
    }
}

impl<TF: Feature<Scope = Team>, OF: Feature<Scope = Organization>> Middleware
    for RequireTeamOrOrganizationFeature<TF, OF>
{
    async fn handle(&self, mut request: Request, next: Next) -> laravel::Result<Response> {
        check_team_or_organization_feature(&mut request, self.team_feature, self.org_feature)
            .await?;
        Ok(next.run(request).await)
    }
}

async fn check_organization_feature<F: Feature<Scope = Organization>>(
    request: &mut Request,
    feature: F,
) -> laravel::Result<()> {
    let context = ensure_active_organization(request).await?;

    if !context.organization.features().active(feature).await? {
        return Err(OrganizationError::FeatureInactive(F::NAME.to_owned()).into());
    }

    Ok(())
}

async fn check_team_feature<F: Feature<Scope = Team>>(
    request: &mut Request,
    feature: F,
) -> laravel::Result<()> {
    let context = ensure_active_organization(request).await?;
    let Some(team) = context.team.as_ref() else {
        return Err(OrganizationError::TeamNotFound.into());
    };

    if !team.features().active(feature).await? {
        return Err(OrganizationError::FeatureInactive(F::NAME.to_owned()).into());
    }

    Ok(())
}

async fn check_team_or_organization_feature<
    TF: Feature<Scope = Team>,
    OF: Feature<Scope = Organization>,
>(
    request: &mut Request,
    team_feature: TF,
    org_feature: OF,
) -> laravel::Result<()> {
    let context = ensure_active_organization(request).await?;

    if !context
        .feature_active_with_fallback(team_feature, org_feature)
        .await?
    {
        return Err(OrganizationError::FeatureInactive(OF::NAME.to_owned()).into());
    }

    Ok(())
}

/// Internal helper invoked by `#[laravel_rust_organization::require_organization_feature(..)]`.
#[doc(hidden)]
pub async fn __check_organization_feature<F: Feature<Scope = Organization>>(
    parts: &mut Parts,
    feature: F,
) -> laravel::Result<()> {
    let mut req = PartsRequest::new(parts);
    check_organization_feature(req.request_mut(), feature).await
}

/// Internal helper invoked by `#[laravel_rust_organization::require_team_feature(..)]`.
#[doc(hidden)]
pub async fn __check_team_feature<F: Feature<Scope = Team>>(
    parts: &mut Parts,
    feature: F,
) -> laravel::Result<()> {
    let mut req = PartsRequest::new(parts);
    check_team_feature(req.request_mut(), feature).await
}

/// Internal helper invoked by
/// `#[laravel_rust_organization::require_team_or_organization_feature(..)]`.
#[doc(hidden)]
pub async fn __check_team_or_organization_feature<
    TF: Feature<Scope = Team>,
    OF: Feature<Scope = Organization>,
>(
    parts: &mut Parts,
    team_feature: TF,
    org_feature: OF,
) -> laravel::Result<()> {
    let mut req = PartsRequest::new(parts);
    check_team_or_organization_feature(req.request_mut(), team_feature, org_feature).await
}
