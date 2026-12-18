use std::marker::PhantomData;

use laravel::feature::{Feature, HasFeatures};
use laravel::http::{Middleware, Next, Request, Response};

use crate::errors::OrganizationError;
use crate::middleware::ensure_active_organization;
use crate::models::{Organization, Team};
use crate::user::OrganizationUser;

/// Route middleware requiring an [`Organization`]-scoped [`laravel::feature::flag`] to be active
/// for the request's active organization.
///
/// Automatically resolves the active tenant if [`ResolveOrganization`](crate::ResolveOrganization) did not run
/// earlier in the middleware stack.
///
/// ```no_run
/// # use laravel::routing::Router;
/// # use laravel::feature::flag;
/// # use laravel_rust_organization::{Organization, RequireOrganizationFeature, OrganizationUser};
/// # #[flag] pub fn ai_assistant(_org: &Organization) -> bool { false }
/// # async fn handler() -> &'static str { "ok" }
/// fn routes<U: OrganizationUser>(route: &mut Router) {
///     route
///         .get("/ai", handler)
///         .middleware(RequireOrganizationFeature::<U, _>::new(ai_assistant));
/// }
/// ```
pub struct RequireOrganizationFeature<U: OrganizationUser, F: Feature<Scope = Organization>> {
    feature: F,
    _user: PhantomData<fn() -> U>,
}

impl<U: OrganizationUser, F: Feature<Scope = Organization>> Clone
    for RequireOrganizationFeature<U, F>
{
    fn clone(&self) -> Self {
        Self::new(self.feature)
    }
}

impl<U: OrganizationUser, F: Feature<Scope = Organization>> RequireOrganizationFeature<U, F> {
    pub const fn new(feature: F) -> Self {
        Self {
            feature,
            _user: PhantomData,
        }
    }
}

impl<U: OrganizationUser, F: Feature<Scope = Organization>> Middleware
    for RequireOrganizationFeature<U, F>
{
    async fn handle(&self, mut request: Request, next: Next) -> laravel::Result<Response> {
        let context = ensure_active_organization::<U>(&mut request).await?;

        if !context.organization.features().active(self.feature).await? {
            return Err(OrganizationError::FeatureInactive(F::NAME.to_owned()).into());
        }

        Ok(next.run(request).await)
    }
}

/// Route middleware requiring a [`Team`]-scoped [`laravel::feature::flag`] to be active for the
/// request's active team.
pub struct RequireTeamFeature<U: OrganizationUser, F: Feature<Scope = Team>> {
    feature: F,
    _user: PhantomData<fn() -> U>,
}

impl<U: OrganizationUser, F: Feature<Scope = Team>> Clone for RequireTeamFeature<U, F> {
    fn clone(&self) -> Self {
        Self::new(self.feature)
    }
}

impl<U: OrganizationUser, F: Feature<Scope = Team>> RequireTeamFeature<U, F> {
    pub const fn new(feature: F) -> Self {
        Self {
            feature,
            _user: PhantomData,
        }
    }
}

impl<U: OrganizationUser, F: Feature<Scope = Team>> Middleware for RequireTeamFeature<U, F> {
    async fn handle(&self, mut request: Request, next: Next) -> laravel::Result<Response> {
        let context = ensure_active_organization::<U>(&mut request).await?;
        let Some(team) = context.team.as_ref() else {
            return Err(OrganizationError::TeamNotFound.into());
        };

        if !team.features().active(self.feature).await? {
            return Err(OrganizationError::FeatureInactive(F::NAME.to_owned()).into());
        }

        Ok(next.run(request).await)
    }
}

/// Cascading tenant feature-flag middleware: checks the active [`Team`] flag first (if a team is
/// active), and falls back to the active [`Organization`] flag otherwise.
///
/// Useful for progressive B2B SaaS rollouts—enable a feature for a single beta team or for an
/// entire company.
pub struct RequireTeamOrOrganizationFeature<
    U: OrganizationUser,
    TF: Feature<Scope = Team>,
    OF: Feature<Scope = Organization>,
> {
    team_feature: TF,
    org_feature: OF,
    _user: PhantomData<fn() -> U>,
}

impl<U: OrganizationUser, TF: Feature<Scope = Team>, OF: Feature<Scope = Organization>> Clone
    for RequireTeamOrOrganizationFeature<U, TF, OF>
{
    fn clone(&self) -> Self {
        Self::new(self.team_feature, self.org_feature)
    }
}

impl<U: OrganizationUser, TF: Feature<Scope = Team>, OF: Feature<Scope = Organization>>
    RequireTeamOrOrganizationFeature<U, TF, OF>
{
    pub const fn new(team_feature: TF, org_feature: OF) -> Self {
        Self {
            team_feature,
            org_feature,
            _user: PhantomData,
        }
    }
}

impl<U: OrganizationUser, TF: Feature<Scope = Team>, OF: Feature<Scope = Organization>> Middleware
    for RequireTeamOrOrganizationFeature<U, TF, OF>
{
    async fn handle(&self, mut request: Request, next: Next) -> laravel::Result<Response> {
        let context = ensure_active_organization::<U>(&mut request).await?;

        if !context
            .feature_active_with_fallback(self.team_feature, self.org_feature)
            .await?
        {
            return Err(OrganizationError::FeatureInactive(OF::NAME.to_owned()).into());
        }

        Ok(next.run(request).await)
    }
}
