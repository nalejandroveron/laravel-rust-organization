use crate::models::{Invitation, Member, Organization, OrganizationRole, Team, TeamMember};
use crate::user::UserId;

/// Dispatched after a new [`Organization`] and its creator [`Member`] are created.
#[derive(Clone, Debug)]
pub struct OrganizationCreated {
    /// Newly created organization.
    pub organization: Organization,
    /// Initial membership record for the creator.
    pub member: Member,
    /// User ID of the user who created the organization.
    pub creator_user_id: UserId,
}

/// Dispatched after an [`Organization`] is updated.
#[derive(Clone, Debug)]
pub struct OrganizationUpdated {
    /// Updated organization record.
    pub organization: Organization,
    /// User ID of the actor who performed the update.
    pub actor_user_id: UserId,
}

/// Dispatched after an [`Organization`] is deleted.
#[derive(Clone, Debug)]
pub struct OrganizationDeleted {
    /// Deleted organization snapshot.
    pub organization: Organization,
    /// User ID of the actor who deleted the organization.
    pub actor_user_id: UserId,
}

/// Dispatched after a [`Member`] is added to an organization (directly or via invitation).
#[derive(Clone, Debug)]
pub struct MemberAdded {
    /// Organization the member joined.
    pub organization: Organization,
    /// Newly created membership record.
    pub member: Member,
    /// Actor who added the member, or `None` for system/self-accepted additions.
    pub actor_user_id: Option<UserId>,
}

/// Dispatched after a [`Member`] is removed from an organization by an admin/owner.
#[derive(Clone, Debug)]
pub struct MemberRemoved {
    /// Organization the member was removed from.
    pub organization: Organization,
    /// Removed membership record snapshot.
    pub member: Member,
    /// User ID of the actor who removed the member.
    pub actor_user_id: UserId,
}

/// Dispatched after a [`Member`]'s role string is updated.
#[derive(Clone, Debug)]
pub struct MemberRoleUpdated {
    /// Organization containing the member.
    pub organization: Organization,
    /// Updated membership record.
    pub member: Member,
    /// Member's role string prior to the update.
    pub previous_role: String,
    /// User ID of the actor who updated the role.
    pub actor_user_id: UserId,
}

/// Dispatched after a [`Member`] voluntarily leaves an organization.
#[derive(Clone, Debug)]
pub struct MemberLeft {
    /// Organization the member left.
    pub organization: Organization,
    /// Removed membership record snapshot.
    pub member: Member,
}

/// Dispatched after a dynamic [`OrganizationRole`] is created.
#[derive(Clone, Debug)]
pub struct DynamicRoleCreated {
    /// Newly created dynamic role record.
    pub role: OrganizationRole,
    /// User ID of the actor who created the role.
    pub actor_user_id: UserId,
}

/// Dispatched after a dynamic [`OrganizationRole`] is updated.
#[derive(Clone, Debug)]
pub struct DynamicRoleUpdated {
    /// Updated dynamic role record.
    pub role: OrganizationRole,
    /// Role name prior to the update.
    pub previous_name: String,
    /// User ID of the actor who updated the role.
    pub actor_user_id: UserId,
}

/// Dispatched after a dynamic [`OrganizationRole`] is deleted.
#[derive(Clone, Debug)]
pub struct DynamicRoleDeleted {
    /// Deleted dynamic role snapshot.
    pub role: OrganizationRole,
    /// User ID of the actor who deleted the role.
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
    /// Organization the recipient is invited to join.
    pub organization: Organization,
    /// Persisted invitation record.
    pub invitation: Invitation,
    /// Plaintext invitation acceptance token (never persisted).
    pub token: String,
    /// Resolved invitation acceptance URL, if configured.
    pub url: Option<String>,
    /// User ID of the member who created the invitation.
    pub inviter_user_id: UserId,
    /// Email address of the inviter.
    pub inviter_email: String,
    /// Display name of the inviter, if available.
    pub inviter_name: Option<String>,
    /// Invitation lifetime in whole hours.
    pub expires_in_hours: u64,
}

/// Dispatched after an [`Invitation`] is accepted and the recipient becomes a [`Member`].
#[derive(Clone, Debug)]
pub struct InvitationAccepted {
    /// Organization joined by the invitee.
    pub organization: Organization,
    /// Updated invitation record (status set to accepted).
    pub invitation: Invitation,
    /// Newly created organization membership record.
    pub member: Member,
    /// Whether the invitation was accepted using its plaintext token rather than its ID.
    pub accepted_via_token: bool,
}

/// Dispatched after an [`Invitation`] is rejected by the recipient.
#[derive(Clone, Debug)]
pub struct InvitationRejected {
    /// Organization the invitation was for.
    pub organization: Organization,
    /// Updated invitation record (status set to rejected).
    pub invitation: Invitation,
    /// User ID of the recipient who rejected the invitation.
    pub user_id: UserId,
}

/// Dispatched after an [`Invitation`] is canceled by an organization member.
#[derive(Clone, Debug)]
pub struct InvitationCanceled {
    /// Organization the invitation belonged to.
    pub organization: Organization,
    /// Updated invitation record (status set to canceled).
    pub invitation: Invitation,
    /// User ID of the actor who canceled the invitation.
    pub actor_user_id: UserId,
}

/// Dispatched after a [`Team`] is created.
#[derive(Clone, Debug)]
pub struct TeamCreated {
    /// Organization owning the team.
    pub organization: Organization,
    /// Newly created team record.
    pub team: Team,
    /// User ID of the actor who created the team.
    pub actor_user_id: UserId,
}

/// Dispatched after a [`Team`] is updated.
#[derive(Clone, Debug)]
pub struct TeamUpdated {
    /// Organization owning the team.
    pub organization: Organization,
    /// Updated team record.
    pub team: Team,
    /// User ID of the actor who updated the team.
    pub actor_user_id: UserId,
}

/// Dispatched after a [`Team`] is deleted.
#[derive(Clone, Debug)]
pub struct TeamDeleted {
    /// Organization that owned the team.
    pub organization: Organization,
    /// Deleted team snapshot.
    pub team: Team,
    /// User ID of the actor who deleted the team.
    pub actor_user_id: UserId,
}

/// Dispatched after a [`TeamMember`] is added to a [`Team`].
#[derive(Clone, Debug)]
pub struct TeamMemberAdded {
    /// Organization owning the team.
    pub organization: Organization,
    /// Team the member was added to.
    pub team: Team,
    /// Newly created team membership record.
    pub team_member: TeamMember,
    /// Actor who added the team member, or `None` for automatic additions (e.g. invitation acceptance).
    pub actor_user_id: Option<UserId>,
}

/// Dispatched after a [`TeamMember`] is removed from a [`Team`].
#[derive(Clone, Debug)]
pub struct TeamMemberRemoved {
    /// Organization owning the team.
    pub organization: Organization,
    /// Team the member was removed from.
    pub team: Team,
    /// Removed team membership record snapshot.
    pub team_member: TeamMember,
    /// User ID of the actor who removed the team member.
    pub actor_user_id: UserId,
}
