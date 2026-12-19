mod common;

use laravel::mail;
use laravel::testing::prelude::*;
use laravel_rust_organization::{
    AddMemberInput, CreateInvitationInput, CreateOrganizationInput, InvitationLookup,
    InvitationManager, MemberManager, OrganizationConfig, OrganizationError, OrganizationManager,
    TeamManager,
};

#[laravel::test(app = common::create_app)]
async fn teams_disabled_by_default(app: Application) -> laravel::Result<()> {
    let owner = common::create_verified_user("Owner", "t-dis@example.com").await?;
    let orgs = app.resolve::<OrganizationManager>().await;
    let teams = app.resolve::<TeamManager>().await;

    let (org, _) = orgs
        .create(&owner, CreateOrganizationInput::new("No Teams", "no-teams"))
        .await?;

    let err = teams.create_team(&owner, org.id, "Core").await.unwrap_err();
    assert!(matches!(
        err.downcast_ref::<OrganizationError>(),
        Some(OrganizationError::TeamsDisabled)
    ));

    Ok(())
}

#[laravel::test]
async fn teams_full_lifecycle_limits_and_team_invitations() -> laravel::Result<()> {
    let app = common::configure()
        .with_config(|config, _| {
            let tenant = config.section_mut::<OrganizationConfig>();
            tenant.teams_enabled = true;
            tenant.maximum_teams = Some(2);
            tenant.maximum_members_per_team = Some(2);
            tenant.allow_removing_all_teams = false;
            tenant.send_default_invitation_email = false;
        })
        .create();

    app.scope(async || -> laravel::Result<()> {
        let _mailer = mail::fake();

        let owner = common::create_verified_user("Owner", "tm-owner@example.com").await?;
        let alice = common::create_verified_user("Alice", "tm-alice@example.com").await?;
        let bob = common::create_verified_user("Bob", "tm-bob@example.com").await?;
        let outsider = common::create_verified_user("Outsider", "tm-out@example.com").await?;

        let orgs = app.resolve::<OrganizationManager>().await;
        let members = app.resolve::<MemberManager>().await;
        let teams = app.resolve::<TeamManager>().await;
        let invitations = app.resolve::<InvitationManager>().await;

        let (org, _) = orgs
            .create(&owner, CreateOrganizationInput::new("Team Org", "team-org"))
            .await?;

        let eng = teams.create_team(&owner, org.id, "Engineering").await?;
        let design = teams.create_team(&owner, org.id, "Design").await?;

        // Enforce maximum_teams = 2.
        let err = teams
            .create_team(&owner, org.id, "Sales")
            .await
            .unwrap_err();
        assert!(matches!(
            err.downcast_ref::<OrganizationError>(),
            Some(OrganizationError::TeamLimitReached)
        ));

        // Update team name.
        let eng = teams
            .update_team(&owner, eng.id, "Platform Engineering")
            .await?;
        assert_eq!(eng.name, "Platform Engineering");

        // Cannot add non-org member to a team.
        let err = teams
            .add_team_member(&owner, eng.id, outsider.id.to_string())
            .await
            .unwrap_err();
        assert!(matches!(
            err.downcast_ref::<OrganizationError>(),
            Some(OrganizationError::NotAMember)
        ));

        // Add owner to eng team.
        teams
            .add_team_member(&owner, eng.id, owner.id.to_string())
            .await?;

        // Invite Alice targeting `eng` team; accepting adds her to both org and `eng` team!
        let alice_inv = invitations
            .invite(
                &owner,
                org.id,
                CreateInvitationInput::new("tm-alice@example.com")
                    .role("member")
                    .team_id(eng.id),
            )
            .await?;

        invitations
            .accept(&alice, InvitationLookup::token(&alice_inv.token))
            .await?;

        let alice_teams = teams.list_user_teams(&alice).await?;
        assert_eq!(alice_teams.len(), 1);
        assert_eq!(alice_teams[0].id, eng.id);

        // Now `eng` has 2 members (owner + alice) == maximum_members_per_team.
        // Adding Bob to `eng` fails with TeamMemberLimitReached!
        members
            .add_member(org.id, AddMemberInput::new(bob.id.to_string(), "member"))
            .await?;

        let err = teams
            .add_team_member(&owner, eng.id, bob.id.to_string())
            .await
            .unwrap_err();
        assert!(matches!(
            err.downcast_ref::<OrganizationError>(),
            Some(OrganizationError::TeamMemberLimitReached)
        ));

        // Get team by ID and paginate teams.
        let fetched_eng = teams.get_team(&owner, eng.id).await?;
        assert_eq!(fetched_eng.id, eng.id);
        let org_teams = teams.paginate_teams(&owner, org.id, 10, Some(1)).await?;
        assert_eq!(org_teams.total(), 2);

        // Removing Alice from the organization cascades removal from `eng` team!
        members.leave(&alice, org.id).await?;
        assert_eq!(
            teams
                .paginate_team_members(&owner, eng.id, 10, Some(1))
                .await?
                .total(),
            1
        );

        // Removing `design` succeeds (1 team left), then removing `eng` is blocked by
        // `allow_removing_all_teams = false`!
        teams.remove_team(&owner, design.id).await?;
        let err = teams.remove_team(&owner, eng.id).await.unwrap_err();
        assert!(matches!(
            err.downcast_ref::<OrganizationError>(),
            Some(OrganizationError::CannotRemoveLastTeam)
        ));

        Ok(())
    })
    .await
}
