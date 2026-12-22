use laravel::errors::{Errors, Status};
use laravel::lang;
use laravel::prelude::*;
use serde_json::json;

/// Domain errors returned by `laravel-rust-organization` services, middleware, and extractors.
///
/// Each variant carries an HTTP status code via `#[derive(Status)]` and a stable machine-readable
/// [`code`](Self::code) rendered for JSON clients.
#[derive(Debug, thiserror::Error, Status)]
pub enum OrganizationError {
    #[error("Authentication is required.")]
    #[status(401)]
    Unauthenticated,

    #[error("You have reached the maximum number of organizations.")]
    #[status(403)]
    OrganizationLimitReached,

    #[error("Organization slug `{0}` is already taken.")]
    #[status(409)]
    SlugTaken(String),

    #[error("Organization slug `{0}` is invalid.")]
    #[status(422)]
    InvalidSlug(String),

    #[error("Organization not found.")]
    #[status(404)]
    OrganizationNotFound,

    #[error("No active organization is selected.")]
    #[status(403)]
    NoActiveOrganization,

    #[error("You are not a member of this organization.")]
    #[status(403)]
    NotAMember,

    #[error("Member not found.")]
    #[status(404)]
    MemberNotFound,

    #[error("User is already a member of this organization.")]
    #[status(409)]
    AlreadyAMember,

    #[error("This organization has reached its membership limit.")]
    #[status(403)]
    MembershipLimitReached,

    #[error("You do not have permission to perform this action.")]
    #[status(403)]
    InsufficientPermissions,

    #[error("Cannot remove or demote the last owner of an organization.")]
    #[status(400)]
    LastOwnerCannotBeRemoved,

    #[error("Only an organization owner may assign or modify the owner role.")]
    #[status(403)]
    OwnerRoleEscalationDenied,

    #[error("Unknown role `{0}`.")]
    #[status(422)]
    UnknownRole(String),

    #[error("Role `{0}` already exists in this organization.")]
    #[status(409)]
    RoleAlreadyExists(String),

    #[error("Role `{0}` is reserved and cannot be created or modified dynamically.")]
    #[status(422)]
    ReservedRoleName(String),

    #[error("Role `{0}` not found.")]
    #[status(404)]
    RoleNotFound(String),

    #[error(
        "Role `{0}` is currently assigned to members or active invitations and cannot be deleted."
    )]
    #[status(409)]
    RoleInUse(String),

    #[error("Unknown permission `{resource}:{action}`.")]
    #[status(422)]
    UnknownPermission { resource: String, action: String },

    #[error("Dynamic access control is disabled.")]
    #[status(403)]
    DynamicAccessControlDisabled,

    #[error("This organization has reached its maximum number of dynamic roles.")]
    #[status(403)]
    RoleLimitReached,

    #[error("Invitation not found.")]
    #[status(404)]
    InvitationNotFound,

    #[error("An active invitation already exists for `{0}`.")]
    #[status(409)]
    InvitationAlreadyExists(String),

    #[error("This invitation has expired.")]
    #[status(410)]
    InvitationExpired,

    #[error("This invitation is no longer pending.")]
    #[status(409)]
    InvitationNotPending,

    #[error("This invitation belongs to a different email address.")]
    #[status(403)]
    InvitationEmailMismatch,

    #[error("You have reached the maximum number of pending invitations.")]
    #[status(403)]
    InvitationLimitReached,

    #[error("You must verify your email address before performing this invitation action.")]
    #[status(403)]
    EmailVerificationRequired,

    #[error("Teams are disabled.")]
    #[status(403)]
    TeamsDisabled,

    #[error("Team not found.")]
    #[status(404)]
    TeamNotFound,

    #[error("This organization has reached its maximum number of teams.")]
    #[status(403)]
    TeamLimitReached,

    #[error("This team has reached its maximum number of members.")]
    #[status(403)]
    TeamMemberLimitReached,

    #[error("Cannot remove the last remaining team in this organization.")]
    #[status(400)]
    CannotRemoveLastTeam,

    #[error("User is already a member of this team.")]
    #[status(409)]
    AlreadyATeamMember,

    #[error("User is not a member of this team.")]
    #[status(404)]
    TeamMemberNotFound,

    #[error("Feature `{0}` is not active for this tenant.")]
    #[status(403)]
    FeatureInactive(String),

    #[error("Invalid user identifier: {0}")]
    #[status(422)]
    InvalidUserId(String),
}

impl OrganizationError {
    /// Returns a stable machine-readable error code for JSON API clients.
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Unauthenticated => "unauthenticated",
            Self::OrganizationLimitReached => "organization_limit_reached",
            Self::SlugTaken(_) => "organization_slug_taken",
            Self::InvalidSlug(_) => "invalid_organization_slug",
            Self::OrganizationNotFound => "organization_not_found",
            Self::NoActiveOrganization => "no_active_organization",
            Self::NotAMember => "not_a_member",
            Self::MemberNotFound => "member_not_found",
            Self::AlreadyAMember => "already_a_member",
            Self::MembershipLimitReached => "membership_limit_reached",
            Self::InsufficientPermissions => "insufficient_permissions",
            Self::LastOwnerCannotBeRemoved => "last_owner_cannot_be_removed",
            Self::OwnerRoleEscalationDenied => "owner_role_escalation_denied",
            Self::UnknownRole(_) => "unknown_role",
            Self::RoleAlreadyExists(_) => "role_already_exists",
            Self::ReservedRoleName(_) => "reserved_role_name",
            Self::RoleNotFound(_) => "role_not_found",
            Self::RoleInUse(_) => "role_in_use",
            Self::UnknownPermission { .. } => "unknown_permission",
            Self::DynamicAccessControlDisabled => "dynamic_access_control_disabled",
            Self::RoleLimitReached => "role_limit_reached",
            Self::InvitationNotFound => "invitation_not_found",
            Self::InvitationAlreadyExists(_) => "invitation_already_exists",
            Self::InvitationExpired => "invitation_expired",
            Self::InvitationNotPending => "invitation_not_pending",
            Self::InvitationEmailMismatch => "invitation_email_mismatch",
            Self::InvitationLimitReached => "invitation_limit_reached",
            Self::EmailVerificationRequired => "email_verification_required",
            Self::TeamsDisabled => "teams_disabled",
            Self::TeamNotFound => "team_not_found",
            Self::TeamLimitReached => "team_limit_reached",
            Self::TeamMemberLimitReached => "team_member_limit_reached",
            Self::CannotRemoveLastTeam => "cannot_remove_last_team",
            Self::AlreadyATeamMember => "already_a_team_member",
            Self::TeamMemberNotFound => "team_member_not_found",
            Self::FeatureInactive(_) => "feature_inactive",
            Self::InvalidUserId(_) => "invalid_user_id",
        }
    }

    /// Returns this error's message translated into the active application locale via
    /// [`laravel::lang::get!`].
    ///
    /// Falls back to the English wording when no translation is defined for the current locale.
    ///
    /// # Panics
    ///
    /// Panics if called outside a running Laravel application context.
    pub fn translated_message(&self) -> String {
        match self {
            Self::Unauthenticated => lang::get!("Authentication is required."),
            Self::OrganizationLimitReached => {
                lang::get!("You have reached the maximum number of organizations.")
            }
            Self::SlugTaken(slug) => {
                lang::get!("Organization slug `:slug` is already taken.", slug = slug)
            }
            Self::InvalidSlug(slug) => {
                lang::get!("Organization slug `:slug` is invalid.", slug = slug)
            }
            Self::OrganizationNotFound => lang::get!("Organization not found."),
            Self::NoActiveOrganization => lang::get!("No active organization is selected."),
            Self::NotAMember => lang::get!("You are not a member of this organization."),
            Self::MemberNotFound => lang::get!("Member not found."),
            Self::AlreadyAMember => lang::get!("User is already a member of this organization."),
            Self::MembershipLimitReached => {
                lang::get!("This organization has reached its membership limit.")
            }
            Self::InsufficientPermissions => {
                lang::get!("You do not have permission to perform this action.")
            }
            Self::LastOwnerCannotBeRemoved => {
                lang::get!("Cannot remove or demote the last owner of an organization.")
            }
            Self::OwnerRoleEscalationDenied => {
                lang::get!("Only an organization owner may assign or modify the owner role.")
            }
            Self::UnknownRole(role) => lang::get!("Unknown role `:role`.", role = role),
            Self::RoleAlreadyExists(role) => lang::get!(
                "Role `:role` already exists in this organization.",
                role = role
            ),
            Self::ReservedRoleName(role) => lang::get!(
                "Role `:role` is reserved and cannot be created or modified dynamically.",
                role = role
            ),
            Self::RoleNotFound(role) => lang::get!("Role `:role` not found.", role = role),
            Self::RoleInUse(role) => lang::get!(
                "Role `:role` is currently assigned to members or active invitations and cannot be deleted.",
                role = role
            ),
            Self::UnknownPermission { resource, action } => lang::get!(
                "Unknown permission `:resource::action`.",
                resource = resource,
                action = action
            ),
            Self::DynamicAccessControlDisabled => {
                lang::get!("Dynamic access control is disabled.")
            }
            Self::RoleLimitReached => {
                lang::get!("This organization has reached its maximum number of dynamic roles.")
            }
            Self::InvitationNotFound => lang::get!("Invitation not found."),
            Self::InvitationAlreadyExists(email) => lang::get!(
                "An active invitation already exists for `:email`.",
                email = email
            ),
            Self::InvitationExpired => lang::get!("This invitation has expired."),
            Self::InvitationNotPending => lang::get!("This invitation is no longer pending."),
            Self::InvitationEmailMismatch => {
                lang::get!("This invitation belongs to a different email address.")
            }
            Self::InvitationLimitReached => {
                lang::get!("You have reached the maximum number of pending invitations.")
            }
            Self::EmailVerificationRequired => lang::get!(
                "You must verify your email address before performing this invitation action."
            ),
            Self::TeamsDisabled => lang::get!("Teams are disabled."),
            Self::TeamNotFound => lang::get!("Team not found."),
            Self::TeamLimitReached => {
                lang::get!("This organization has reached its maximum number of teams.")
            }
            Self::TeamMemberLimitReached => {
                lang::get!("This team has reached its maximum number of members.")
            }
            Self::CannotRemoveLastTeam => {
                lang::get!("Cannot remove the last remaining team in this organization.")
            }
            Self::AlreadyATeamMember => lang::get!("User is already a member of this team."),
            Self::TeamMemberNotFound => lang::get!("User is not a member of this team."),
            Self::FeatureInactive(feature) => lang::get!(
                "Feature `:feature` is not active for this tenant.",
                feature = feature
            ),
            Self::InvalidUserId(reason) => {
                lang::get!("Invalid user identifier: :reason", reason = reason)
            }
        }
    }
}

/// Registers default reporting suppression and structured JSON error rendering for [`OrganizationError`].
pub(crate) fn register_error_handling(errors: &mut Errors) {
    errors.dont_report::<OrganizationError>();

    errors.render(|error: &OrganizationError, request, status| {
        if !request.wants_json() {
            return None;
        }

        let body = json!({
            "error": error.code(),
            "message": error.translated_message(),
        });

        Some((status, Json(body)).into_response())
    });
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn all_error_variants_have_unique_snake_case_codes_and_messages() {
        let variants: Vec<OrganizationError> = vec![
            OrganizationError::Unauthenticated,
            OrganizationError::OrganizationLimitReached,
            OrganizationError::SlugTaken("acme".into()),
            OrganizationError::InvalidSlug("bad slug".into()),
            OrganizationError::OrganizationNotFound,
            OrganizationError::NoActiveOrganization,
            OrganizationError::NotAMember,
            OrganizationError::MemberNotFound,
            OrganizationError::AlreadyAMember,
            OrganizationError::MembershipLimitReached,
            OrganizationError::InsufficientPermissions,
            OrganizationError::LastOwnerCannotBeRemoved,
            OrganizationError::OwnerRoleEscalationDenied,
            OrganizationError::UnknownRole("ghost".into()),
            OrganizationError::RoleAlreadyExists("billing".into()),
            OrganizationError::ReservedRoleName("owner".into()),
            OrganizationError::RoleNotFound("billing".into()),
            OrganizationError::RoleInUse("billing".into()),
            OrganizationError::UnknownPermission {
                resource: "invoice".into(),
                action: "void".into(),
            },
            OrganizationError::DynamicAccessControlDisabled,
            OrganizationError::RoleLimitReached,
            OrganizationError::InvitationNotFound,
            OrganizationError::InvitationAlreadyExists("a@b.com".into()),
            OrganizationError::InvitationExpired,
            OrganizationError::InvitationNotPending,
            OrganizationError::InvitationEmailMismatch,
            OrganizationError::InvitationLimitReached,
            OrganizationError::EmailVerificationRequired,
            OrganizationError::TeamsDisabled,
            OrganizationError::TeamNotFound,
            OrganizationError::TeamLimitReached,
            OrganizationError::TeamMemberLimitReached,
            OrganizationError::CannotRemoveLastTeam,
            OrganizationError::AlreadyATeamMember,
            OrganizationError::TeamMemberNotFound,
            OrganizationError::FeatureInactive("ai".into()),
            OrganizationError::InvalidUserId("expected u64".into()),
        ];

        let mut seen = HashSet::new();
        for err in &variants {
            let code = err.code();
            assert!(!code.is_empty(), "empty code for {err:?}");
            assert!(
                code.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'),
                "non-snake_case code `{code}`"
            );
            assert!(seen.insert(code), "duplicate error code `{code}`");
            assert!(!err.to_string().is_empty(), "empty display for {err:?}");
        }
        assert_eq!(seen.len(), 37);
    }
}
