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
    /// Request has no authenticated user.
    #[error("Authentication is required.")]
    #[status(401)]
    Unauthenticated,

    /// User has reached their maximum allowed number of organizations.
    #[error("You have reached the maximum number of organizations.")]
    #[status(403)]
    OrganizationLimitReached,

    /// Requested organization slug is already in use.
    #[error("Organization slug `{0}` is already taken.")]
    #[status(409)]
    SlugTaken(String),

    /// Provided organization slug failed format validation.
    #[error("Organization slug `{0}` is invalid.")]
    #[status(422)]
    InvalidSlug(String),

    /// Requested organization does not exist (or is hidden from the caller).
    #[error("Organization not found.")]
    #[status(404)]
    OrganizationNotFound,

    /// No active organization is selected on the request or session.
    #[error("No active organization is selected.")]
    #[status(403)]
    NoActiveOrganization,

    /// Authenticated user does not belong to the target organization.
    #[error("You are not a member of this organization.")]
    #[status(403)]
    NotAMember,

    /// Requested membership record could not be found.
    #[error("Member not found.")]
    #[status(404)]
    MemberNotFound,

    /// Target user already belongs to the organization.
    #[error("User is already a member of this organization.")]
    #[status(409)]
    AlreadyAMember,

    /// Organization has reached its configured membership limit.
    #[error("This organization has reached its membership limit.")]
    #[status(403)]
    MembershipLimitReached,

    /// Active member lacks the role or permission required for the operation.
    #[error("You do not have permission to perform this action.")]
    #[status(403)]
    InsufficientPermissions,

    /// Removing or demoting the target member would leave the organization without any owner.
    #[error("Cannot remove or demote the last owner of an organization.")]
    #[status(400)]
    LastOwnerCannotBeRemoved,

    /// A non-owner attempted to assign, modify, or remove the owner role.
    #[error("Only an organization owner may assign or modify the owner role.")]
    #[status(403)]
    OwnerRoleEscalationDenied,

    /// Referenced role name is not registered statically or dynamically.
    #[error("Unknown role `{0}`.")]
    #[status(422)]
    UnknownRole(String),

    /// A dynamic role with the given name already exists in the organization.
    #[error("Role `{0}` already exists in this organization.")]
    #[status(409)]
    RoleAlreadyExists(String),

    /// Role name is reserved (built-in, static, or invalid) and cannot be managed dynamically.
    #[error("Role `{0}` is reserved and cannot be created or modified dynamically.")]
    #[status(422)]
    ReservedRoleName(String),

    /// Requested dynamic role could not be found in the organization.
    #[error("Role `{0}` not found.")]
    #[status(404)]
    RoleNotFound(String),

    /// Dynamic role is still assigned to members or pending invitations and cannot be deleted.
    #[error(
        "Role `{0}` is currently assigned to members or active invitations and cannot be deleted."
    )]
    #[status(409)]
    RoleInUse(String),

    /// Referenced `(resource, action)` permission is not declared in [`AccessControl`](crate::AccessControl).
    #[error("Unknown permission `{resource}:{action}`.")]
    #[status(422)]
    UnknownPermission {
        /// Undeclared or mismatched resource name.
        resource: String,
        /// Undeclared action name on `resource`.
        action: String,
    },

    /// Dynamic access control is disabled in [`OrganizationConfig`](crate::OrganizationConfig).
    #[error("Dynamic access control is disabled.")]
    #[status(403)]
    DynamicAccessControlDisabled,

    /// Organization has reached its configured dynamic role limit.
    #[error("This organization has reached its maximum number of dynamic roles.")]
    #[status(403)]
    RoleLimitReached,

    /// Requested invitation does not exist.
    #[error("Invitation not found.")]
    #[status(404)]
    InvitationNotFound,

    /// An active pending invitation already exists for the given email address.
    #[error("An active invitation already exists for `{0}`.")]
    #[status(409)]
    InvitationAlreadyExists(String),

    /// Invitation has passed its expiration timestamp.
    #[error("This invitation has expired.")]
    #[status(410)]
    InvitationExpired,

    /// Invitation has already been accepted, rejected, or canceled.
    #[error("This invitation is no longer pending.")]
    #[status(409)]
    InvitationNotPending,

    /// Authenticated user's email does not match the invitation's recipient email.
    #[error("This invitation belongs to a different email address.")]
    #[status(403)]
    InvitationEmailMismatch,

    /// Inviter has reached their configured pending invitation limit.
    #[error("You have reached the maximum number of pending invitations.")]
    #[status(403)]
    InvitationLimitReached,

    /// User must verify their email address before performing the invitation action.
    #[error("You must verify your email address before performing this invitation action.")]
    #[status(403)]
    EmailVerificationRequired,

    /// Teams feature is disabled in [`OrganizationConfig`](crate::OrganizationConfig).
    #[error("Teams are disabled.")]
    #[status(403)]
    TeamsDisabled,

    /// Requested team does not exist (or is not active).
    #[error("Team not found.")]
    #[status(404)]
    TeamNotFound,

    /// Organization has reached its configured maximum number of teams.
    #[error("This organization has reached its maximum number of teams.")]
    #[status(403)]
    TeamLimitReached,

    /// Team has reached its configured maximum number of members.
    #[error("This team has reached its maximum number of members.")]
    #[status(403)]
    TeamMemberLimitReached,

    /// Organization configuration forbids removing the last remaining team.
    #[error("Cannot remove the last remaining team in this organization.")]
    #[status(400)]
    CannotRemoveLastTeam,

    /// Target user is already a member of the team.
    #[error("User is already a member of this team.")]
    #[status(409)]
    AlreadyATeamMember,

    /// Target user is not a member of the team.
    #[error("User is not a member of this team.")]
    #[status(404)]
    TeamMemberNotFound,

    /// Required tenant feature flag is not active.
    #[error("Feature `{0}` is not active for this tenant.")]
    #[status(403)]
    FeatureInactive(String),

    /// User identifier could not be parsed or converted for the configured user key schema.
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
