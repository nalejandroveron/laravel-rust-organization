//! Headless multi-tenancy, organizations, teams, invitations, feature flags, and policy-driven
//! authorization for **Laravel for Rust** (`laravel-rust`).

pub mod access;
pub mod config;
pub mod context;
pub mod errors;
pub mod events;
pub mod features;
pub mod mail;
pub mod middleware;
pub mod models;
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
pub use mail::{OrganizationInvitationEmail, generate_invitation_token, hash_invitation_token};
pub use middleware::{
    RequireActiveOrganization, RequirePermission, RequireRole, ResolveOrganization,
};
pub use models::{
    Invitation, InvitationFactory, InvitationStatus, Member, MemberFactory, Organization,
    OrganizationFactory, OrganizationRole, OrganizationRoleFactory, PermissionMap, Team,
    TeamFactory, TeamMember, TeamMemberFactory, format_roles, parse_roles,
};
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
