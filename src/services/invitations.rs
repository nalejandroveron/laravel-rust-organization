use laravel::db;
use laravel::event;
use laravel::mail::{self, Address};
use laravel::model::{create, update};
use laravel::str::Uuid;
use laravel::time::ToSpan;

use crate::access::{ROLE_OWNER, validate_roles_exist};
use crate::config::OrganizationConfig;
use crate::errors::OrganizationError;
use crate::events::{
    InvitationAccepted, InvitationCanceled, InvitationCreated, InvitationRejected, MemberAdded,
};
use crate::hooks::CreateInvitationHookData;
use crate::mail::{
    InvitationMailData, OrganizationInvitationEmail, generate_invitation_token,
    hash_invitation_token,
};
use crate::models::{
    Invitation, InvitationStatus, Member, Team, TeamMember, format_roles, parse_roles,
};
use crate::policies::{OrganizationAction, authorize_member_action};
use crate::registry::OrganizationRegistry;
use crate::services::organizations::{
    OrganizationIdentifier, find_organization, require_member_action,
};
use crate::user::{OrganizationUser, normalize_email, user_has_verified_email};

/// Input payload for [`InvitationManager::invite`].
#[derive(Clone, Debug)]
pub struct CreateInvitationInput {
    pub email: String,
    pub roles: Option<Vec<String>>,
    pub team_id: Option<Uuid>,
    /// If `true` and a pending invitation already exists for the same email, cancels/replaces it
    /// and sends a fresh invitation.
    pub resend: bool,
}

impl CreateInvitationInput {
    pub fn new(email: impl Into<String>) -> Self {
        Self {
            email: email.into(),
            roles: None,
            team_id: None,
            resend: false,
        }
    }

    pub fn role(mut self, role: impl Into<String>) -> Self {
        self.roles = Some(vec![role.into()]);
        self
    }

    pub fn roles<I, S>(mut self, roles: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.roles = Some(roles.into_iter().map(Into::into).collect());
        self
    }

    pub fn team_id(mut self, team_id: Uuid) -> Self {
        self.team_id = Some(team_id);
        self
    }

    pub fn resend(mut self, resend: bool) -> Self {
        self.resend = resend;
        self
    }
}

/// Identifies an invitation either by its public [`Uuid`] ID or by its secret plaintext `token`.
#[derive(Clone, Debug)]
pub enum InvitationLookup {
    Id(Uuid),
    Token(String),
}

impl From<Uuid> for InvitationLookup {
    fn from(id: Uuid) -> Self {
        Self::Id(id)
    }
}

impl InvitationLookup {
    pub fn token(token: impl Into<String>) -> Self {
        Self::Token(token.into())
    }
}

/// Returned by [`InvitationManager::invite`], carrying both the persisted [`Invitation`] and the
/// one-time plaintext acceptance `token` (not stored in the database).
#[derive(Clone, Debug)]
pub struct CreatedInvitation {
    pub invitation: Invitation,
    pub token: String,
}

/// Service managing organization invitations, email verification checks, token hashing, and mail.
#[derive(Clone, Default)]
pub struct InvitationManager;

impl InvitationManager {
    pub fn new() -> Self {
        Self
    }

    /// Creates and optionally emails an invitation to join `organization_id`.
    ///
    /// Requires `invitation:create` permission on `inviter`.
    pub async fn invite<U: OrganizationUser>(
        &self,
        inviter: &U,
        organization_id: Uuid,
        input: CreateInvitationInput,
    ) -> laravel::Result<CreatedInvitation> {
        let org = find_organization(OrganizationIdentifier::Id(organization_id)).await?;
        let inviter_id = inviter.organization_user_id();
        let inviter_member = require_member_action(
            &inviter_id,
            organization_id,
            OrganizationAction::InvitationCreate,
        )
        .await?;

        let config = laravel::config();
        let org_config = config.section::<OrganizationConfig>();
        let registry = laravel::container::resolve::<OrganizationRegistry>().await?;

        let initial_roles = input
            .roles
            .unwrap_or_else(|| vec![org_config.default_member_role.clone()]);

        let expires_at: laravel::time::Timestamp =
            (laravel::now() + (org_config.invitation_expires_in_secs as i64).seconds()).into();

        let mut hook_data = CreateInvitationHookData {
            email: normalize_email(&input.email),
            roles: initial_roles,
            team_id: input.team_id,
            expires_at,
        };

        for hook in &registry.hooks().before_create_invitation {
            hook_data = hook(hook_data, org.clone()).await?;
        }

        let email = normalize_email(&hook_data.email);
        let formatted_roles = format_roles(&hook_data.roles);
        let role_refs = parse_roles(&formatted_roles);
        validate_roles_exist(
            registry.access_control_ref(),
            org_config,
            organization_id,
            &role_refs,
        )
        .await?;

        // Only owners may invite someone with the `owner` role.
        if role_refs.contains(&ROLE_OWNER) && !inviter_member.is_owner() {
            return Err(OrganizationError::OwnerRoleEscalationDenied.into());
        }

        // Validate optional team_id.
        if let Some(team_id) = hook_data.team_id {
            if !org_config.teams_enabled {
                return Err(OrganizationError::TeamsDisabled.into());
            }
            let team = Team::query()
                .filter(Team::id.eq(team_id))
                .filter(Team::organization_id.eq(organization_id))
                .first()
                .await?
                .ok_or(OrganizationError::TeamNotFound)?;

            let team_limit = match &registry.hooks().maximum_members_per_team {
                Some(resolver) => resolver(org.clone(), team.clone()).await?,
                None => org_config.maximum_members_per_team,
            };
            if let Some(max_team_members) = team_limit {
                let current_count = TeamMember::query()
                    .filter(TeamMember::team_id.eq(team.id))
                    .count()
                    .await?;
                if current_count >= max_team_members {
                    return Err(OrganizationError::TeamMemberLimitReached.into());
                }
            }
        }

        // Check existing pending invitations for (organization_id, email).
        let now: laravel::time::Timestamp = laravel::now().into();
        let existing_pending = Invitation::query()
            .filter(Invitation::organization_id.eq(organization_id))
            .filter(Invitation::email.eq(&email))
            .filter(Invitation::status.eq(InvitationStatus::Pending))
            .get()
            .await?;

        let active_existing: Vec<Invitation> = existing_pending
            .into_iter()
            .filter(|inv| inv.expires_at > now)
            .collect();

        let should_cancel_existing =
            org_config.cancel_pending_invitations_on_reinvite || input.resend;

        if !active_existing.is_empty() && !should_cancel_existing {
            return Err(OrganizationError::InvitationAlreadyExists(email).into());
        }

        // Enforce inviter pending invitation limit.
        let inv_limit = match &registry.hooks().invitation_limit {
            Some(resolver) => resolver(inviter_id.clone(), org.clone()).await?,
            None => org_config.invitation_limit,
        };
        if let Some(max_invites) = inv_limit {
            let current_pending = Invitation::query()
                .filter(Invitation::organization_id.eq(organization_id))
                .filter(Invitation::inviter_id.eq(&inviter_id))
                .filter(Invitation::status.eq(InvitationStatus::Pending))
                .count()
                .await?;
            // Account for existing ones we are about to cancel if re-inviting.
            let canceling_by_inviter = if should_cancel_existing {
                active_existing
                    .iter()
                    .filter(|inv| inv.inviter_id == inviter_id)
                    .count() as u64
            } else {
                0
            };
            if current_pending.saturating_sub(canceling_by_inviter) >= max_invites {
                return Err(OrganizationError::InvitationLimitReached.into());
            }
        }

        let (plaintext_token, token_hash) = generate_invitation_token();
        let inviter_email = inviter.organization_email().to_owned();
        let inviter_name = inviter.organization_display_name().map(str::to_owned);

        let invitation = db::transaction(async |_| -> laravel::Result<Invitation> {
            if should_cancel_existing {
                for mut old in active_existing.clone() {
                    update!(old {
                        status: InvitationStatus::Canceled,
                    })
                    .await?;
                }
            }

            let created = create!(Invitation {
                organization_id,
                email: &email,
                role: &formatted_roles,
                status: InvitationStatus::Pending,
                token_hash: &token_hash,
                team_id: hook_data.team_id,
                inviter_id: &inviter_id,
                expires_at: hook_data.expires_at,
            })
            .await?;

            event::dispatch(InvitationCreated {
                organization: org.clone(),
                invitation: created.clone(),
                token: plaintext_token.clone(),
                inviter_user_id: inviter_id.clone(),
                inviter_email: inviter_email.clone(),
                inviter_name: inviter_name.clone(),
            })
            .await?;

            Ok(created)
        })
        .await?;

        let url = registry.build_invitation_url(&org, &invitation, &plaintext_token);
        let expires_in_hours = (org_config.invitation_expires_in_secs / 3600).max(1);

        if let Some(custom_sender) = &registry.hooks().send_invitation_email {
            custom_sender(InvitationMailData {
                organization: org.clone(),
                invitation: invitation.clone(),
                token: plaintext_token.clone(),
                url,
                inviter_user_id: inviter_id.clone(),
                inviter_email,
                inviter_name,
                expires_in_hours,
            })
            .await?;
        } else if org_config.send_default_invitation_email {
            let mailable = OrganizationInvitationEmail {
                invitation_id: invitation.id,
                organization_id: org.id,
                organization_name: org.name.clone(),
                organization_slug: org.slug.clone(),
                email: invitation.email.clone(),
                role: invitation.role.clone(),
                inviter_email,
                inviter_name,
                token: plaintext_token.clone(),
                url,
                expires_in_hours,
            };

            mail::to(Address::new(&invitation.email))
                .queue(mailable)
                .await?;
        }

        Ok(CreatedInvitation {
            invitation,
            token: plaintext_token,
        })
    }

    /// Accepts a pending invitation by ID or secret token, adding `user` to the organization (and
    /// optional team).
    pub async fn accept<U: OrganizationUser>(
        &self,
        user: &U,
        lookup: impl Into<InvitationLookup>,
    ) -> laravel::Result<(Invitation, Member)> {
        let lookup = lookup.into();
        let accepted_via_token = matches!(lookup, InvitationLookup::Token(_));
        let mut invitation = find_invitation(lookup).await?;
        let org = find_organization(OrganizationIdentifier::Id(invitation.organization_id)).await?;

        let config = laravel::config();
        let org_config = config.section::<OrganizationConfig>();
        let registry = laravel::container::resolve::<OrganizationRegistry>().await?;

        if org_config.require_email_verification_on_invitation && !user_has_verified_email(user) {
            return Err(OrganizationError::EmailVerificationRequired.into());
        }

        if normalize_email(user.organization_email()) != invitation.email {
            return Err(OrganizationError::InvitationEmailMismatch.into());
        }

        if invitation.status != InvitationStatus::Pending {
            return Err(OrganizationError::InvitationNotPending.into());
        }

        if invitation.expires_at <= laravel::now().into() {
            return Err(OrganizationError::InvitationExpired.into());
        }

        let user_id = user.organization_user_id();
        let already = Member::query()
            .filter(Member::organization_id.eq(org.id))
            .filter(Member::user_id.eq(&user_id))
            .exists()
            .await?;
        if already {
            return Err(OrganizationError::AlreadyAMember.into());
        }

        // Enforce membership limit.
        let limit = match &registry.hooks().membership_limit {
            Some(resolver) => resolver(org.clone()).await?,
            None => org_config.membership_limit,
        };
        if let Some(max_members) = limit {
            let current = Member::query()
                .filter(Member::organization_id.eq(org.id))
                .count()
                .await?;
            if current >= max_members {
                return Err(OrganizationError::MembershipLimitReached.into());
            }
        }

        // Check team membership limit if invitation targets a team.
        let target_team = if let Some(team_id) = invitation.team_id {
            if org_config.teams_enabled {
                let team = Team::query()
                    .filter(Team::id.eq(team_id))
                    .filter(Team::organization_id.eq(org.id))
                    .first()
                    .await?;

                if let Some(team) = team {
                    let team_limit = match &registry.hooks().maximum_members_per_team {
                        Some(resolver) => resolver(org.clone(), team.clone()).await?,
                        None => org_config.maximum_members_per_team,
                    };
                    if let Some(max_team_members) = team_limit {
                        let current_team_count = TeamMember::query()
                            .filter(TeamMember::team_id.eq(team.id))
                            .count()
                            .await?;
                        if current_team_count >= max_team_members {
                            return Err(OrganizationError::TeamMemberLimitReached.into());
                        }
                    }
                    Some(team)
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };

        for hook in &registry.hooks().before_accept_invitation {
            hook(invitation.clone(), org.clone()).await?;
        }

        db::transaction(async |_| -> laravel::Result<(Invitation, Member)> {
            update!(invitation {
                status: InvitationStatus::Accepted,
            })
            .await?;

            let member = create!(Member {
                organization_id: org.id,
                user_id: &user_id,
                role: &invitation.role,
            })
            .await?;

            if let Some(team) = &target_team {
                let already_in_team = TeamMember::query()
                    .filter(TeamMember::team_id.eq(team.id))
                    .filter(TeamMember::user_id.eq(&user_id))
                    .exists()
                    .await?;
                if !already_in_team {
                    create!(TeamMember {
                        team_id: team.id,
                        user_id: &user_id,
                        created_at: laravel::now(),
                    })
                    .await?;
                }
            }

            event::dispatch(MemberAdded {
                organization: org.clone(),
                member: member.clone(),
                actor_user_id: Some(invitation.inviter_id.clone()),
            })
            .await?;

            event::dispatch(InvitationAccepted {
                organization: org.clone(),
                invitation: invitation.clone(),
                member: member.clone(),
                accepted_via_token,
            })
            .await?;

            Ok((invitation, member))
        })
        .await
    }

    /// Rejects a pending invitation as the invited recipient (by ID or secret token).
    pub async fn reject<U: OrganizationUser>(
        &self,
        user: &U,
        lookup: impl Into<InvitationLookup>,
    ) -> laravel::Result<Invitation> {
        let mut invitation = find_invitation(lookup.into()).await?;
        let org = find_organization(OrganizationIdentifier::Id(invitation.organization_id)).await?;

        let config = laravel::config();
        let org_config = config.section::<OrganizationConfig>();
        let registry = laravel::container::resolve::<OrganizationRegistry>().await?;

        if org_config.require_email_verification_on_invitation && !user_has_verified_email(user) {
            return Err(OrganizationError::EmailVerificationRequired.into());
        }

        if normalize_email(user.organization_email()) != invitation.email {
            return Err(OrganizationError::InvitationEmailMismatch.into());
        }

        if invitation.status != InvitationStatus::Pending {
            return Err(OrganizationError::InvitationNotPending.into());
        }

        if invitation.expires_at <= laravel::now().into() {
            return Err(OrganizationError::InvitationExpired.into());
        }

        for hook in &registry.hooks().before_reject_invitation {
            hook(invitation.clone(), org.clone()).await?;
        }

        let user_id = user.organization_user_id();
        db::transaction(async |_| -> laravel::Result<Invitation> {
            update!(invitation {
                status: InvitationStatus::Rejected,
            })
            .await?;

            event::dispatch(InvitationRejected {
                organization: org.clone(),
                invitation: invitation.clone(),
                user_id: user_id.clone(),
            })
            .await?;

            Ok(invitation)
        })
        .await
    }

    /// Cancels a pending invitation as an organization member with `invitation:cancel` permission.
    pub async fn cancel<U: OrganizationUser>(
        &self,
        actor: &U,
        invitation_id: Uuid,
    ) -> laravel::Result<Invitation> {
        let mut invitation = find_invitation(InvitationLookup::Id(invitation_id)).await?;
        let org = find_organization(OrganizationIdentifier::Id(invitation.organization_id)).await?;
        let actor_id = actor.organization_user_id();

        require_member_action(&actor_id, org.id, OrganizationAction::InvitationCancel).await?;

        if invitation.status != InvitationStatus::Pending {
            return Err(OrganizationError::InvitationNotPending.into());
        }

        let registry = laravel::container::resolve::<OrganizationRegistry>().await?;
        for hook in &registry.hooks().before_cancel_invitation {
            hook(invitation.clone(), org.clone()).await?;
        }

        db::transaction(async |_| -> laravel::Result<Invitation> {
            update!(invitation {
                status: InvitationStatus::Canceled,
            })
            .await?;

            event::dispatch(InvitationCanceled {
                organization: org.clone(),
                invitation: invitation.clone(),
                actor_user_id: actor_id.clone(),
            })
            .await?;

            Ok(invitation)
        })
        .await
    }

    /// Retrieves a single invitation by ID or secret token.
    ///
    /// Accessible either to:
    /// - The invited recipient (matching email, obeying `require_email_verification_on_invitation`), OR
    /// - An organization member holding `invitation:create` (respecting creator-role visibility).
    pub async fn get<U: OrganizationUser>(
        &self,
        user: &U,
        lookup: impl Into<InvitationLookup>,
    ) -> laravel::Result<Invitation> {
        let invitation = find_invitation(lookup.into()).await?;
        let config = laravel::config();
        let org_config = config.section::<OrganizationConfig>();

        // 1. Recipient check.
        if normalize_email(user.organization_email()) == invitation.email {
            if org_config.require_email_verification_on_invitation && !user_has_verified_email(user)
            {
                return Err(OrganizationError::EmailVerificationRequired.into());
            }
            return Ok(invitation);
        }

        // 2. Org admin/member with `InvitationCreate` permission check.
        if let Some(member) = Member::for_user(user, invitation.organization_id).await? {
            let can_list = authorize_member_action(&member, OrganizationAction::InvitationCreate)
                .await?
                .allowed();

            if can_list {
                let grants_creator = invitation
                    .roles()
                    .iter()
                    .any(|r| *r == org_config.creator_role);
                if !grants_creator || member.has_role(&org_config.creator_role) {
                    return Ok(invitation);
                }
            }
        }

        Err(OrganizationError::InvitationNotFound.into())
    }

    /// Lists invitations for `organization_id`.
    ///
    /// Matches Better Auth: requires `invitation:create` permission, and hides invitations that
    /// grant `creator_role` unless the caller holds `creator_role`.
    pub async fn list_for_organization<U: OrganizationUser>(
        &self,
        actor: &U,
        organization_id: Uuid,
    ) -> laravel::Result<Vec<Invitation>> {
        let actor_id = actor.organization_user_id();
        let member = require_member_action(
            &actor_id,
            organization_id,
            OrganizationAction::InvitationCreate,
        )
        .await?;

        let config = laravel::config();
        let org_config = config.section::<OrganizationConfig>();

        let mut list = Invitation::query()
            .filter(Invitation::organization_id.eq(organization_id))
            .order_by(Invitation::created_at.desc())
            .get()
            .await?;

        if !member.has_role(&org_config.creator_role) {
            list.retain(|inv| !inv.roles().iter().any(|r| *r == org_config.creator_role));
        }

        Ok(list)
    }

    /// Lists all active (pending, non-expired) invitations addressed to `user`'s email.
    ///
    /// **Always** enforces [`user_has_verified_email`] (matching Better Auth's
    /// CVE-2026-53514 enumeration protection).
    pub async fn list_for_user<U: OrganizationUser>(
        &self,
        user: &U,
    ) -> laravel::Result<Vec<Invitation>> {
        if !user_has_verified_email(user) {
            return Err(OrganizationError::EmailVerificationRequired.into());
        }

        self.list_for_email(user.organization_email()).await
    }

    /// Server-side query listing all active (pending, non-expired) invitations for `email`.
    pub async fn list_for_email(&self, email: &str) -> laravel::Result<Vec<Invitation>> {
        let normalized = normalize_email(email);
        let now: laravel::time::Timestamp = laravel::now().into();
        let pending = Invitation::query()
            .filter(Invitation::email.eq(normalized))
            .filter(Invitation::status.eq(InvitationStatus::Pending))
            .order_by(Invitation::created_at.desc())
            .get()
            .await?;

        Ok(pending
            .into_iter()
            .filter(|inv| inv.expires_at > now)
            .collect())
    }
}

async fn find_invitation(lookup: InvitationLookup) -> laravel::Result<Invitation> {
    let found = match lookup {
        InvitationLookup::Id(id) => Invitation::find(id).await?,
        InvitationLookup::Token(plaintext) => {
            let hash = hash_invitation_token(&plaintext);
            Invitation::query()
                .filter(Invitation::token_hash.eq(hash))
                .first()
                .await?
        }
    };

    found.ok_or_else(|| OrganizationError::InvitationNotFound.into())
}
