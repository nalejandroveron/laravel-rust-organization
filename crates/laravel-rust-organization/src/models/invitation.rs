use laravel::model::{BelongsTo, Faker, IntoCreate, create, factory, model};
use laravel::prelude::Enum;
use laravel::str::Uuid;
use laravel::time::{Timestamp, ToSpan};
use serde::{Deserialize, Serialize};

use super::member::parse_roles;
use super::{Organization, Team};
use crate::mail::hash_invitation_token;
use crate::user::UserId;

/// Lifecycle state of an organization [`Invitation`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum InvitationStatus {
    /// Invitation has been sent and is awaiting a response.
    Pending,
    /// Recipient accepted the invitation and joined the organization.
    Accepted,
    /// Recipient declined the invitation.
    Rejected,
    /// An organization member revoked the invitation before acceptance.
    Canceled,
}

/// A pending or resolved invitation for an email address to join an organization (and optional team).
#[model]
pub struct Invitation {
    /// Unique identifier for the invitation.
    pub id: Uuid,
    /// Organization the recipient is invited to join.
    pub organization_id: Uuid,
    /// Normalized recipient email address.
    pub email: String,
    /// Comma-separated role names to grant upon acceptance.
    pub role: String,
    /// Current lifecycle state of the invitation.
    pub status: InvitationStatus,
    /// SHA-256 hex digest of the opaque invitation secret delivered in the invitation email.
    /// Hidden from serialization so admin listings never expose the acceptance capability.
    #[serde(skip)]
    pub token_hash: String,
    /// Optional team the recipient will also be added to upon acceptance.
    pub team_id: Option<Uuid>,
    /// User ID of the member who created the invitation, if still present.
    pub inviter_id: Option<UserId>,
    /// Timestamp after which the invitation can no longer be accepted.
    pub expires_at: Timestamp,
    /// Timestamp when the invitation was created.
    pub created_at: Timestamp,
    /// Timestamp when the invitation was last updated.
    pub updated_at: Timestamp,

    /// Parent [`Organization`] relation.
    #[belongs_to]
    pub organization: BelongsTo<Organization>,
    /// Optional target [`Team`] relation.
    #[belongs_to]
    pub team: BelongsTo<Option<Team>>,
}

impl Invitation {
    /// Returns the list of role names granted by this invitation.
    pub fn roles(&self) -> Vec<&str> {
        parse_roles(&self.role)
    }

    /// Returns `true` if this invitation is still pending and has not expired as of `now`.
    pub fn is_active(&self, now: Timestamp) -> bool {
        self.status == InvitationStatus::Pending && self.expires_at > now
    }
}

/// Model factory for generating [`Invitation`] test records.
#[factory(Invitation)]
pub struct InvitationFactory;

impl InvitationFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<Invitation> {
        let token = laravel::str::random(64);
        create!(Invitation {
            organization: Organization::factory(),
            email: fake.unique().email().to_ascii_lowercase(),
            role: "member",
            status: InvitationStatus::Pending,
            token_hash: hash_invitation_token(&token),
            inviter_id: None,
            expires_at: laravel::now() + 2.days(),
        })
    }

    /// Marks the generated invitation as [`InvitationStatus::Accepted`].
    pub fn accepted(self) -> Self {
        self.state(|inv, _| inv.status(InvitationStatus::Accepted))
    }

    /// Marks the generated invitation as [`InvitationStatus::Rejected`].
    pub fn rejected(self) -> Self {
        self.state(|inv, _| inv.status(InvitationStatus::Rejected))
    }

    /// Marks the generated invitation as [`InvitationStatus::Canceled`].
    pub fn canceled(self) -> Self {
        self.state(|inv, _| inv.status(InvitationStatus::Canceled))
    }

    /// Sets `expires_at` to one hour in the past.
    pub fn expired(self) -> Self {
        self.state(|inv, _| inv.expires_at(laravel::now() - 1.hours()))
    }

    /// Sets the invitation's role string (supports comma-separated multi-roles).
    pub fn with_role(self, role: impl Into<String>) -> Self {
        let role = role.into();
        self.state(move |inv, _| inv.role(role.clone()))
    }

    /// Hashes `plaintext` and stores the resulting digest in `token_hash`.
    pub fn with_plaintext_token(self, plaintext: &str) -> Self {
        let digest = hash_invitation_token(plaintext);
        self.state(move |inv, _| inv.token_hash(digest.clone()))
    }

    /// Sets `inviter_id` from any [`OrganizationUser`](crate::OrganizationUser).
    pub fn invited_by<U: crate::user::OrganizationUser>(self, inviter: &U) -> Self {
        let inviter_id = inviter.organization_user_id();
        self.state(move |inv, _| inv.inviter_id(Some(inviter_id.clone())))
    }
}
