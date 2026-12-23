//! Headless multi-tenancy, organizations, teams, invitations, feature flags, and policy-driven
//! authorization for **Laravel for Rust** (`laravel-rust`).

/// Static and dynamic role-based access control (RBAC) primitives.
pub mod access;
/// Environment-backed configuration section (`OrganizationConfig`).
pub mod config;
/// Request tenant context, extractors, and session active-organization manager.
pub mod context;
/// Domain error types and HTTP/localized error responses.
pub mod errors;
/// Lifecycle events dispatched on organization, member, team, and invitation changes.
pub mod events;
/// Organization- and team-scoped feature flag middleware and guards.
pub mod features;
pub mod lang;
/// Invitation mailable and cryptographic token helpers.
pub mod mail;
/// HTTP middleware and handler guard helpers for resolving and authorizing tenants.
pub mod middleware;
/// Eloquent-style database models and factories for organizations, members, teams, invitations, and roles.
pub mod models;
mod pages;
/// Authorization policies for organizations, members, invitations, teams, and roles.
pub mod policies;
/// Laravel service provider registering migrations, translations, views, commands, and hooks.
pub mod provider;
/// Application registry for configuring users, access control, hooks, and pages.
pub mod registry;
/// High-level service managers for organizations, members, invitations, and teams.
pub mod services;
/// User model integration trait, typed foreign-key descriptors, and email normalization.
pub mod user;

pub use access::{
    AccessControl, PermissionRequest, ROLE_ADMIN, ROLE_MEMBER, ROLE_OWNER, RoleIdentifier,
    RoleManager,
};
pub use config::OrganizationConfig;
pub use context::{
    ActiveMember, ActiveOrganization, ActiveOrganizationManager, ActiveTeam, OrganizationContext,
    RequestOrganizationExt,
};
pub use errors::OrganizationError;
#[doc(hidden)]
pub use features::{
    __check_organization_feature, __check_team_feature, __check_team_or_organization_feature,
};
pub use features::{
    RequireOrganizationFeature, RequireTeamFeature, RequireTeamOrOrganizationFeature,
};
#[doc(hidden)]
pub use inventory as __inventory;
pub use lang::PublishTranslations;
/// Marks a route handler as a well-known organization page, mirroring `#[laravel::auth::page(..)]`.
///
/// The attribute leaves the handler untouched so you register and link to it as usual. Standard
/// Laravel for Rust apps (crate name `"app"`) are discovered automatically by
/// [`OrganizationServiceProvider`]; handlers in other crates (such as integration tests or
/// workspace packages) can opt in via
/// [`app.organizations().discover(env!("CARGO_CRATE_NAME"))`](OrganizationRegistry::discover).
///
/// Supported pages:
/// - `accept_invitation`: the route that organization invitation emails link to. The plaintext
///   invitation token is passed as the `{token}` route parameter (or `?token=...` query parameter
///   if the route URI has no `{token}` segment).
///
/// ```no_run
/// # use laravel::routing::{Params, Router};
/// #[laravel_rust_organization::page(accept_invitation)]
/// pub async fn show_invitation(Params(token): Params<String>) -> String {
///     format!("Accept invitation {token}")
/// }
///
/// pub fn routes(route: &mut Router) {
///     route.get("/invitations/{token}", show_invitation);
/// }
/// ```
pub use laravel_rust_organization_macros::page;
/// Handler attribute macro mirroring [`RequireActiveOrganization`].
///
/// Resolves and requires an authenticated user and active [`OrganizationContext`] before the
/// handler's extractors and body run.
pub use laravel_rust_organization_macros::require_active_organization;
/// Handler attribute macro mirroring [`RequireOrganizationFeature::new`].
///
/// Requires the given [`Organization`]-scoped `#[flag]` to be active on the active organization.
pub use laravel_rust_organization_macros::require_organization_feature;
/// Handler attribute macro mirroring [`RequireTeamFeature::new`].
///
/// Requires the given [`Team`]-scoped `#[flag]` to be active on the active team.
pub use laravel_rust_organization_macros::require_team_feature;
/// Handler attribute macro mirroring [`RequireTeamOrOrganizationFeature::new`].
///
/// Passes when the [`Team`]-scoped `#[flag]` is active on the active team, falling back to the
/// [`Organization`]-scoped `#[flag]` on the active organization.
pub use laravel_rust_organization_macros::require_team_or_organization_feature;
/// Handler attribute macro mirroring [`ResolveOrganization`].
///
/// Resolves the active [`OrganizationContext`] into request extensions if present, allowing
/// `Option<OrganizationContext>` / `Option<ActiveOrganization>` extraction without route
/// middleware.
pub use laravel_rust_organization_macros::resolve_organization;
pub use mail::{OrganizationInvitationEmail, generate_invitation_token, hash_invitation_token};
#[doc(hidden)]
pub use middleware::{
    __Guard, __GuardFuture, __Parts, __RequestGuard, __RequireActiveOrganizationGuard,
    __ResolveOrganizationGuard, __check_permission_all, __check_permission_one, __check_role_any,
    __check_role_one,
};
pub use middleware::{
    RequireActiveOrganization, RequirePermission, RequireRole, ResolveOrganization,
};

/// Handler attribute macros mirroring [`RequireRole::one`] and [`RequireRole::any`].
///
/// ```no_run
/// # use laravel_rust_organization::ActiveOrganization;
/// #[laravel_rust_organization::require_role::any(["owner", "billing"])]
/// pub async fn show_billing(org: ActiveOrganization) -> String {
///     org.slug.clone()
/// }
/// ```
pub mod require_role {
    /// Requires the active organization member to hold a single role (mirrors
    /// [`RequireRole::one`](crate::RequireRole::one)).
    pub use laravel_rust_organization_macros::require_role_one as one;

    /// Requires the active organization member to hold at least one of the listed roles (mirrors
    /// [`RequireRole::any`](crate::RequireRole::any)).
    pub use laravel_rust_organization_macros::require_role_any as any;
}

/// Handler attribute macros mirroring [`RequirePermission::one`] and [`RequirePermission::all`].
///
/// ```no_run
/// # use laravel_rust_organization::ActiveOrganization;
/// #[laravel_rust_organization::require_permission::one("project", "create")]
/// pub async fn create_project(org: ActiveOrganization) -> String {
///     org.slug.clone()
/// }
/// ```
pub mod require_permission {
    /// Requires the active organization member to hold a single `(resource, action)` permission
    /// (mirrors [`RequirePermission::one`](crate::RequirePermission::one)).
    pub use laravel_rust_organization_macros::require_permission_one as one;

    /// Requires the active organization member to satisfy every declared permission (mirrors
    /// [`RequirePermission::all`](crate::RequirePermission::all)).
    ///
    /// Accepts either declarative `(resource, actions)` entries (such as
    /// `[("project", ["create", "update"]), ("team", "read")]`) or any expression implementing
    /// `Into<PermissionMap>` (such as `PermissionRequest::new().allow(..)`).
    pub use laravel_rust_organization_macros::require_permission_all as all;
}
pub use models::{
    Invitation, InvitationFactory, InvitationStatus, Member, MemberFactory, Organization,
    OrganizationFactory, OrganizationRole, OrganizationRoleFactory, PermissionMap, Team,
    TeamFactory, TeamMember, TeamMemberFactory, format_roles, parse_roles,
};
#[doc(hidden)]
pub use pages::{__Page, __PageKind};
pub use policies::{
    InvitationPolicy, MemberPolicy, OrganizationAction, OrganizationPolicy, OrganizationRolePolicy,
    TeamPolicy, authorize_member_action,
};
pub use provider::OrganizationServiceProvider;
pub use registry::{OrganizationRegistry, RegistersOrganizations};
pub use services::{
    AddMemberInput, CreateInvitationInput, CreateOrganizationInput, CreatedInvitation,
    InvitationLookup, InvitationManager, MemberIdentifier, MemberManager, OrganizationIdentifier,
    OrganizationManager, TeamManager, UpdateOrganizationInput, validate_and_normalize_slug,
};
pub use user::{OrganizationUser, UserId, UserKeyKind, UserKeySchema, normalize_email};
