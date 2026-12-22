//! Headless multi-tenancy, organizations, teams, invitations, feature flags, and policy-driven
//! authorization for **Laravel for Rust** (`laravel-rust`).

pub mod access;
pub mod config;
pub mod context;
pub mod errors;
pub mod events;
pub mod features;
pub mod lang;
pub mod mail;
pub mod middleware;
pub mod models;
mod pages;
pub mod policies;
pub mod provider;
pub mod registry;
pub mod services;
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
pub use mail::{OrganizationInvitationEmail, generate_invitation_token, hash_invitation_token};
pub use middleware::{
    RequireActiveOrganization, RequirePermission, RequireRole, ResolveOrganization,
};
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
