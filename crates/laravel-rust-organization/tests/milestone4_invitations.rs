#![allow(missing_docs)]

mod common;

use laravel::mail;
use laravel::model::update;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use laravel_rust_organization::{
    AddMemberInput, CreateInvitationInput, CreateOrganizationInput, Invitation, InvitationLookup,
    InvitationManager, InvitationStatus, MemberManager, OrganizationConfig, OrganizationError,
    OrganizationInvitationEmail, OrganizationManager, RegistersOrganizations,
};

#[laravel::test]
async fn invite_mail_token_and_unregistered_signup_accept_flow() -> laravel::Result<()> {
    let app = common::configure()
        .with_services(|app| {
            app.organizations().invitation_url(|org, _inv, token| {
                format!("https://app.test/orgs/{}/accept?token={token}", org.slug)
            });
        })
        .create();

    app.scope(async || -> laravel::Result<()> {
        let mailer = mail::fake();
        let owner = common::create_verified_user("Owner", "m4-owner@example.com").await?;

        let orgs = app.resolve::<OrganizationManager>().await;
        let invitations = app.resolve::<InvitationManager>().await;

        let (org, _) = orgs
            .create(
                &owner,
                CreateOrganizationInput::new("Invite Org", "invite-org"),
            )
            .await?;

        // Invite an email address that has NO user account yet.
        let created = invitations
            .invite(
                &owner,
                org.id,
                CreateInvitationInput::new("NewUser@Example.com").role("admin"),
            )
            .await?;

        assert_eq!(created.invitation.email, "newuser@example.com");
        assert_eq!(created.invitation.status, InvitationStatus::Pending);

        // Verify email was queued with the acceptance URL & token, and renders cleanly.
        let queued = mailer.queued::<OrganizationInvitationEmail>();
        assert_eq!(queued.len(), 1);
        assert_eq!(queued[0].mailable().token, created.token);
        let expected_url = format!(
            "https://app.test/orgs/invite-org/accept?token={}",
            created.token
        );
        assert_eq!(
            queued[0].mailable().url.as_deref(),
            Some(expected_url.as_str())
        );

        let rendered = mail::render(queued[0].mailable().clone())?;
        let html = rendered
            .html()
            .expect("invitation email should render HTML");
        let text = rendered
            .text()
            .expect("invitation email should render plain text");
        assert!(
            html.contains("<h1>You&#039;ve been invited to join Invite Org</h1>")
                || html.contains("<h1>You&#x27;ve been invited to join Invite Org</h1>")
                || html.contains("<h1>You've been invited to join Invite Org</h1>"),
            "{html}"
        );
        assert!(
            html.contains("Owner invited you to join Invite Org as admin."),
            "{html}"
        );
        assert!(
            html.contains(&format!(r#"href="{expected_url}""#)),
            "{html}"
        );
        assert!(html.contains("Accept invitation"), "{html}");
        assert!(html.contains("class=\"subcopy\""), "{html}");
        assert!(
            !html.contains("# You've") && !html.contains("**Owner**"),
            "{html}"
        );
        assert!(
            text.contains(&format!("Accept invitation: {expected_url}")),
            "{text}"
        );
        assert!(text.contains("48 hours"), "{text}");

        // Now the invited person signs up (email NOT verified yet).
        let newcomer = common::create_unverified_user("Newcomer", "newuser@example.com").await?;

        // Matching Better Auth CVE-2026-53514 protection:
        // Unverified users CANNOT enumerate pending invitations by email!
        let err = invitations.list_for_user(&newcomer).await.unwrap_err();
        assert!(matches!(
            err.downcast_ref::<OrganizationError>(),
            Some(OrganizationError::EmailVerificationRequired)
        ));

        // However, with default `require_email_verification_on_invitation = false`,
        // accepting directly with the secret emailed token succeeds immediately!
        let (accepted_inv, member) = invitations
            .accept(&newcomer, InvitationLookup::token(&created.token))
            .await?;
        assert_eq!(accepted_inv.status, InvitationStatus::Accepted);
        assert_eq!(member.role, "admin");
        assert_eq!(member.user_id, newcomer.id.into());

        // Accepting the same invitation twice fails with InvitationNotPending.
        let err = invitations
            .accept(&newcomer, InvitationLookup::token(&created.token))
            .await
            .unwrap_err();
        assert!(matches!(
            err.downcast_ref::<OrganizationError>(),
            Some(OrganizationError::InvitationNotPending)
        ));

        Ok(())
    })
    .await
}

#[laravel::test]
async fn strict_email_verification_blocks_unverified_accept_reject_and_get() -> laravel::Result<()>
{
    let app = common::configure()
        .with_config(|config, _| {
            config
                .section_mut::<OrganizationConfig>()
                .require_email_verification_on_invitation = true;
            config
                .section_mut::<OrganizationConfig>()
                .send_default_invitation_email = false;
        })
        .create();

    app.scope(async || -> laravel::Result<()> {
        let owner = common::create_verified_user("Owner", "strict-owner@example.com").await?;
        let mut bob = common::create_unverified_user("Bob", "strict-bob@example.com").await?;

        let orgs = app.resolve::<OrganizationManager>().await;
        let invitations = app.resolve::<InvitationManager>().await;

        let (org, _) = orgs
            .create(&owner, CreateOrganizationInput::new("Strict", "strict"))
            .await?;

        let created = invitations
            .invite(
                &owner,
                org.id,
                CreateInvitationInput::new("strict-bob@example.com"),
            )
            .await?;

        // Unverified Bob is blocked on get, reject, and accept.
        for err in [
            invitations
                .get(&bob, created.invitation.id)
                .await
                .unwrap_err(),
            invitations
                .reject(&bob, created.invitation.id)
                .await
                .unwrap_err(),
            invitations
                .accept(&bob, InvitationLookup::token(&created.token))
                .await
                .unwrap_err(),
        ] {
            assert!(matches!(
                err.downcast_ref::<OrganizationError>(),
                Some(OrganizationError::EmailVerificationRequired)
            ));
        }

        // Once Bob verifies his email, listing and accepting both succeed.
        update!(bob {
            email_verified_at: Some(laravel::now()),
        })
        .await?;

        let pending = invitations.list_for_user(&bob).await?;
        assert_eq!(pending.len(), 1);

        let (inv, member) = invitations.accept(&bob, created.invitation.id).await?;
        assert_eq!(inv.status, InvitationStatus::Accepted);
        assert_eq!(member.user_id, bob.id.into());

        Ok(())
    })
    .await
}

#[laravel::test(app = common::create_app)]
async fn invitation_reinvite_cancel_reject_expiry_and_visibility(
    app: Application,
) -> laravel::Result<()> {
    let _mailer = mail::fake();

    let owner = common::create_verified_user("Owner", "vis-owner@example.com").await?;
    let admin = common::create_verified_user("Admin", "vis-admin@example.com").await?;
    let carol = common::create_verified_user("Carol", "vis-carol@example.com").await?;
    let dave = common::create_verified_user("Dave", "vis-dave@example.com").await?;

    let orgs = app.resolve::<OrganizationManager>().await;
    let members = app.resolve::<MemberManager>().await;
    let invitations = app.resolve::<InvitationManager>().await;

    let (org, _) = orgs
        .create(&owner, CreateOrganizationInput::new("Vis Org", "vis-org"))
        .await?;
    members
        .add_member(org.id, AddMemberInput::new(admin.id, "admin"))
        .await?;

    // Admin cannot invite someone as owner.
    let err = invitations
        .invite(
            &admin,
            org.id,
            CreateInvitationInput::new("vis-carol@example.com").role("owner"),
        )
        .await
        .unwrap_err();
    assert!(matches!(
        err.downcast_ref::<OrganizationError>(),
        Some(OrganizationError::OwnerRoleEscalationDenied)
    ));

    // Owner invites Carol as owner, and Dave as member.
    let carol_inv = invitations
        .invite(
            &owner,
            org.id,
            CreateInvitationInput::new("vis-carol@example.com").role("owner"),
        )
        .await?;
    let dave_inv = invitations
        .invite(
            &owner,
            org.id,
            CreateInvitationInput::new("vis-dave@example.com").role("member"),
        )
        .await?;

    // Admin paginating invitations does NOT see the owner-role invitation (Better Auth rule).
    let admin_visible = invitations
        .paginate_for_organization(&admin, org.id, 10, Some(1))
        .await?;
    assert_eq!(admin_visible.total(), 1);
    assert_eq!(admin_visible.items()[0].email, "vis-dave@example.com");

    // Owner sees both.
    let owner_visible = invitations
        .paginate_for_organization(&owner, org.id, 10, Some(1))
        .await?;
    assert_eq!(owner_visible.total(), 2);

    // Duplicate invite without resend fails; with resend cancels old and issues new token.
    let err = invitations
        .invite(
            &owner,
            org.id,
            CreateInvitationInput::new("vis-dave@example.com"),
        )
        .await
        .unwrap_err();
    assert!(matches!(
        err.downcast_ref::<OrganizationError>(),
        Some(OrganizationError::InvitationAlreadyExists(_))
    ));

    let resent = invitations
        .invite(
            &owner,
            org.id,
            CreateInvitationInput::new("vis-dave@example.com").resend(true),
        )
        .await?;
    assert_ne!(resent.invitation.id, dave_inv.invitation.id);
    assert_eq!(
        Invitation::find_or_fail(dave_inv.invitation.id)
            .await?
            .status,
        InvitationStatus::Canceled
    );

    // Wrong email cannot accept Carol's invitation.
    let err = invitations
        .accept(&dave, InvitationLookup::token(&carol_inv.token))
        .await
        .unwrap_err();
    assert!(matches!(
        err.downcast_ref::<OrganizationError>(),
        Some(OrganizationError::InvitationEmailMismatch)
    ));

    // Carol rejects her invitation.
    let rejected = invitations.reject(&carol, carol_inv.invitation.id).await?;
    assert_eq!(rejected.status, InvitationStatus::Rejected);

    // Expired invitation cannot be accepted.
    let mut exp = resent.invitation.clone();
    update!(exp {
        expires_at: laravel::now() - 1.hours(),
    })
    .await?;

    let err = invitations.accept(&dave, exp.id).await.unwrap_err();
    assert!(matches!(
        err.downcast_ref::<OrganizationError>(),
        Some(OrganizationError::InvitationExpired)
    ));

    // Admin cancels an active invitation.
    let extra = invitations
        .invite(
            &admin,
            org.id,
            CreateInvitationInput::new("cancel-me@example.com"),
        )
        .await?;
    let canceled = invitations.cancel(&admin, extra.invitation.id).await?;
    assert_eq!(canceled.status, InvitationStatus::Canceled);

    Ok(())
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
struct BrandedInviteEmail {
    pub workspace: String,
    pub secret_token: String,
    pub accept_url: Option<String>,
    pub expires_in_hours: u64,
}

impl laravel::mail::Mailable for BrandedInviteEmail {
    fn build(&self) -> laravel::Result<laravel::mail::Message> {
        Ok(laravel::mail::Message::new()
            .subject(format!("Welcome to {}!", self.workspace))
            .text(format!(
                "Use token: {} ({:?})",
                self.secret_token, self.accept_url
            )))
    }
}

#[laravel::test]
async fn custom_invitation_email_via_invitation_created_event() -> laravel::Result<()> {
    let app = common::configure()
        .with_config(|config, _| {
            config
                .section_mut::<OrganizationConfig>()
                .send_default_invitation_email = false;
        })
        .with_services(|app| {
            app.organizations().invitation_url(|org, _inv, token| {
                format!("https://branded.test/{}/join/{token}", org.slug)
            });
        })
        .with_events(|events, _| {
            events.listen(
                |event: laravel::event::Event<
                    laravel_rust_organization::events::InvitationCreated,
                >| async move {
                    mail::to(laravel::mail::Address::new(&event.invitation.email))
                        .queue(BrandedInviteEmail {
                            workspace: event.organization.name.clone(),
                            secret_token: event.token.clone(),
                            accept_url: event.url.clone(),
                            expires_in_hours: event.expires_in_hours,
                        })
                        .await
                },
            );
        })
        .create();

    app.scope(async || -> laravel::Result<()> {
        let mailer = mail::fake();
        let owner = common::create_verified_user("Owner", "brand-owner@example.com").await?;

        let orgs = app.resolve::<OrganizationManager>().await;
        let invitations = app.resolve::<InvitationManager>().await;

        let (org, _) = orgs
            .create(
                &owner,
                CreateOrganizationInput::new("Branded Studio", "branded-studio"),
            )
            .await?;

        let created = invitations
            .invite(
                &owner,
                org.id,
                CreateInvitationInput::new("guest@example.com"),
            )
            .await?;

        // Default mailable was NOT queued; our InvitationCreated listener queued BrandedInviteEmail!
        assert!(mailer.queued::<OrganizationInvitationEmail>().is_empty());
        let custom = mailer.queued::<BrandedInviteEmail>();
        assert_eq!(custom.len(), 1);
        assert_eq!(custom[0].mailable().workspace, "Branded Studio");
        assert_eq!(custom[0].mailable().secret_token, created.token);
        assert_eq!(
            custom[0].mailable().accept_url.as_deref(),
            Some(format!("https://branded.test/branded-studio/join/{}", created.token).as_str())
        );
        assert_eq!(custom[0].mailable().expires_in_hours, 48);

        Ok(())
    })
    .await
}

#[laravel::test]
async fn expired_invitations_do_not_count_against_invitation_limit() -> laravel::Result<()> {
    let app = common::configure()
        .with_config(|config, _| {
            config.section_mut::<OrganizationConfig>().invitation_limit = Some(1);
        })
        .create();

    app.scope(async || -> laravel::Result<()> {
        let _mailer = mail::fake();
        let owner = common::create_verified_user("Owner", "exp-lim-owner@example.com").await?;

        let orgs = app.resolve::<OrganizationManager>().await;
        let invitations = app.resolve::<InvitationManager>().await;

        let (org, _) = orgs
            .create(
                &owner,
                CreateOrganizationInput::new("Limit Org", "limit-org"),
            )
            .await?;

        let first = invitations
            .invite(
                &owner,
                org.id,
                CreateInvitationInput::new("first@example.com"),
            )
            .await?;

        // While first is active, a second invite hits InvitationLimitReached.
        let err = invitations
            .invite(
                &owner,
                org.id,
                CreateInvitationInput::new("second@example.com"),
            )
            .await
            .unwrap_err();
        assert!(matches!(
            err.downcast_ref::<OrganizationError>(),
            Some(OrganizationError::InvitationLimitReached)
        ));

        // Expire the first invitation (remains Pending in DB).
        let mut first_inv = first.invitation;
        update!(first_inv {
            expires_at: laravel::now() - 1.hours(),
        })
        .await?;

        // Now a new invitation succeeds because expired invitations don't count toward the limit.
        let second = invitations
            .invite(
                &owner,
                org.id,
                CreateInvitationInput::new("second@example.com"),
            )
            .await?;
        assert_eq!(second.invitation.email, "second@example.com");

        Ok(())
    })
    .await
}

#[laravel::test(app = common::create_app)]
#[allow(clippy::unused_async)]
async fn default_invitation_email_renders_without_url_or_inviter_name() -> laravel::Result<()> {
    let email = OrganizationInvitationEmail {
        invitation_id: laravel::str::uuid(),
        organization_id: laravel::str::uuid(),
        organization_name: "Solo Corp".to_owned(),
        organization_slug: "solo-corp".to_owned(),
        email: "invitee@example.com".to_owned(),
        role: "member".to_owned(),
        inviter_email: "owner@example.com".to_owned(),
        inviter_name: None,
        token: "tok-no-url".to_owned(),
        url: None,
        expires_in_hours: 1,
    };

    let rendered = mail::render(email)?;
    let html = rendered.html().expect("HTML body");
    let text = rendered.text().expect("plain text body");

    assert!(
        html.contains("You have been invited to join Solo Corp as member."),
        "{html}"
    );
    assert!(html.contains("expires in 1 hour."), "{html}");
    assert!(!html.contains("Accept invitation"), "{html}");
    assert!(!html.contains("class=\"subcopy\""), "{html}");
    assert!(text.contains("expires in 1 hour."), "{text}");
    assert!(!text.contains("Accept invitation"), "{text}");

    Ok(())
}
