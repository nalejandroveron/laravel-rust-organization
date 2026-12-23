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
    Pending,
    Accepted,
    Rejected,
    Canceled,
}

/// A pending or resolved invitation for an email address to join an organization (and optional team).
#[model]
pub struct Invitation {
    pub id: Uuid,
    pub organization_id: Uuid,
    pub email: String,
    /// Comma-separated role names to grant upon acceptance.
    pub role: String,
    pub status: InvitationStatus,
    /// SHA-256 hex digest of the opaque invitation secret delivered in the invitation email.
    /// Hidden from serialization so admin listings never expose the acceptance capability.
    #[serde(skip)]
    pub token_hash: String,
    pub team_id: Option<Uuid>,
    pub inviter_id: Option<UserId>,
    pub expires_at: Timestamp,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,

    #[belongs_to]
    pub organization: BelongsTo<Organization>,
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

    pub fn accepted(self) -> Self {
        self.state(|inv, _| inv.status(InvitationStatus::Accepted))
    }

    pub fn rejected(self) -> Self {
        self.state(|inv, _| inv.status(InvitationStatus::Rejected))
    }

    pub fn canceled(self) -> Self {
        self.state(|inv, _| inv.status(InvitationStatus::Canceled))
    }

    pub fn expired(self) -> Self {
        self.state(|inv, _| inv.expires_at(laravel::now() - 1.hours()))
    }

    pub fn with_role(self, role: impl Into<String>) -> Self {
        let role = role.into();
        self.state(move |inv, _| inv.role(role.clone()))
    }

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
