use crate::models::{Invitation, Member, Organization, OrganizationRole, Team, TeamMember};
use crate::user::UserId;

/// Dispatched after a new [`Organization`] and its creator [`Member`] are created.
#[derive(Clone, Debug)]
pub struct OrganizationCreated {
    pub organization: Organization,
    pub member: Member,
    pub creator_user_id: UserId,
}

/// Dispatched after an [`Organization`] is updated.
#[derive(Clone, Debug)]
pub struct OrganizationUpdated {
    pub organization: Organization,
    pub actor_user_id: UserId,
}

/// Dispatched after an [`Organization`] is deleted.
#[derive(Clone, Debug)]
pub struct OrganizationDeleted {
    pub organization: Organization,
    pub actor_user_id: UserId,
}

/// Dispatched after a [`Member`] is added to an organization (directly or via invitation).
#[derive(Clone, Debug)]
pub struct MemberAdded {
    pub organization: Organization,
    pub member: Member,
    pub actor_user_id: Option<UserId>,
}

/// Dispatched after a [`Member`] is removed from an organization by an admin/owner.
#[derive(Clone, Debug)]
pub struct MemberRemoved {
    pub organization: Organization,
    pub member: Member,
    pub actor_user_id: UserId,
}

/// Dispatched after a [`Member`]'s role string is updated.
#[derive(Clone, Debug)]
pub struct MemberRoleUpdated {
    pub organization: Organization,
    pub member: Member,
    pub previous_role: String,
    pub actor_user_id: UserId,
}

/// Dispatched after a [`Member`] voluntarily leaves an organization.
#[derive(Clone, Debug)]
pub struct MemberLeft {
    pub organization: Organization,
    pub member: Member,
}

/// Dispatched after a dynamic [`OrganizationRole`] is created.
#[derive(Clone, Debug)]
pub struct DynamicRoleCreated {
    pub role: OrganizationRole,
    pub actor_user_id: UserId,
}

/// Dispatched after a dynamic [`OrganizationRole`] is updated.
#[derive(Clone, Debug)]
pub struct DynamicRoleUpdated {
    pub role: OrganizationRole,
    pub previous_name: String,
    pub actor_user_id: UserId,
}

/// Dispatched after a dynamic [`OrganizationRole`] is deleted.
#[derive(Clone, Debug)]
pub struct DynamicRoleDeleted {
    pub role: OrganizationRole,
    pub actor_user_id: UserId,
}

/// Dispatched after an [`Invitation`] is created.
///
/// Includes the plaintext `token` (never stored in the database), optional acceptance `url`
/// (from [`OrganizationRegistry::invitation_url`](crate::OrganizationRegistry::invitation_url)),
/// and `expires_in_hours` so listeners can send custom invitation mailables when
/// `OrganizationConfig::send_default_invitation_email` is `false`.
#[derive(Clone, Debug)]
pub struct InvitationCreated {
    pub organization: Organization,
    pub invitation: Invitation,
    pub token: String,
    pub url: Option<String>,
    pub inviter_user_id: UserId,
    pub inviter_email: String,
    pub inviter_name: Option<String>,
    pub expires_in_hours: u64,
}

/// Dispatched after an [`Invitation`] is accepted and the recipient becomes a [`Member`].
#[derive(Clone, Debug)]
pub struct InvitationAccepted {
    pub organization: Organization,
    pub invitation: Invitation,
    pub member: Member,
    pub accepted_via_token: bool,
}

/// Dispatched after an [`Invitation`] is rejected by the recipient.
#[derive(Clone, Debug)]
pub struct InvitationRejected {
    pub organization: Organization,
    pub invitation: Invitation,
    pub user_id: UserId,
}

/// Dispatched after an [`Invitation`] is canceled by an organization member.
#[derive(Clone, Debug)]
pub struct InvitationCanceled {
    pub organization: Organization,
    pub invitation: Invitation,
    pub actor_user_id: UserId,
}

/// Dispatched after a [`Team`] is created.
#[derive(Clone, Debug)]
pub struct TeamCreated {
    pub organization: Organization,
    pub team: Team,
    pub actor_user_id: UserId,
}

/// Dispatched after a [`Team`] is updated.
#[derive(Clone, Debug)]
pub struct TeamUpdated {
    pub organization: Organization,
    pub team: Team,
    pub actor_user_id: UserId,
}

/// Dispatched after a [`Team`] is deleted.
#[derive(Clone, Debug)]
pub struct TeamDeleted {
    pub organization: Organization,
    pub team: Team,
    pub actor_user_id: UserId,
}

/// Dispatched after a [`TeamMember`] is added to a [`Team`].
#[derive(Clone, Debug)]
pub struct TeamMemberAdded {
    pub organization: Organization,
    pub team: Team,
    pub team_member: TeamMember,
    pub actor_user_id: Option<UserId>,
}

/// Dispatched after a [`TeamMember`] is removed from a [`Team`].
#[derive(Clone, Debug)]
pub struct TeamMemberRemoved {
    pub organization: Organization,
    pub team: Team,
    pub team_member: TeamMember,
    pub actor_user_id: UserId,
}
