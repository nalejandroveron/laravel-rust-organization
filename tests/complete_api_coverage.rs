mod common;

use common::User;
use laravel::auth::{Access, Authenticate};
use laravel::prelude::*;
use laravel::testing::prelude::*;
use laravel_rust_organization::{
    ActiveMember, ActiveOrganization, ActiveOrganizationManager, ActiveTeam, AddMemberInput,
    CreateInvitationInput, CreateOrganizationInput, Invitation, InvitationManager,
    InvitationPolicy, InvitationStatus, Member, MemberManager, MemberPolicy, OrganizationAction,
    OrganizationConfig, OrganizationContext, OrganizationIdentifier, OrganizationManager,
    OrganizationPolicy, OrganizationRole, OrganizationRolePolicy, PermissionRequest,
    RequireActiveOrganization, ResolveOrganization, RoleManager, Team, TeamManager, TeamPolicy,
    authorize_member_action, hash_invitation_token,
};
use serde_json::json;

fn assert_forbidden(access: &Access) {
    assert!(!access.allowed(), "expected 403 denial, got allowed");
    assert_ne!(
        access,
        &Access::deny_as_not_found(),
        "expected 403 denial, got 404"
    );
}

fn assert_not_found_access(access: &Access) {
    assert_eq!(access, &Access::deny_as_not_found());
}

#[laravel::test(app = common::create_app)]
async fn all_six_policies_cover_disabled_guards_roles_and_outsider_404(
    app: Application,
) -> laravel::Result<()> {
    let owner = common::create_verified_user("Owner", "pol-owner@example.com").await?;
    let admin = common::create_verified_user("Admin", "pol-admin@example.com").await?;
    let member_user = common::create_verified_user("Member", "pol-member@example.com").await?;
    let outsider = common::create_verified_user("Outsider", "pol-outsider@example.com").await?;

    let orgs = app.resolve::<OrganizationManager>().await;
    let members = app.resolve::<MemberManager>().await;
    let invitations = app.resolve::<InvitationManager>().await;

    let (org, owner_member) = orgs
        .create(
            &owner,
            CreateOrganizationInput::new("Policy Org", "policy-org"),
        )
        .await?;
    let admin_member = members
        .add_member(org.id, AddMemberInput::new(admin.id.to_string(), "admin"))
        .await?;
    let regular_member = members
        .add_member(
            org.id,
            AddMemberInput::new(member_user.id.to_string(), "member"),
        )
        .await?;

    // Organization::member_for & Member::has_permission helpers.
    let looked_up = org.member_for(&admin).await?.expect("admin member");
    assert!(looked_up.is_admin());
    assert!(!looked_up.is_owner());
    assert!(looked_up.has_permission("organization", "update").await?);
    assert!(!looked_up.has_permission("organization", "delete").await?);
    assert!(
        owner_member
            .has_permissions(
                PermissionRequest::new()
                    .allow("organization", ["update", "delete"])
                    .allow("member", ["create", "delete"])
            )
            .await?
    );
    assert!(org.member_for(&outsider).await?.is_none());

    // Create a pending invitation and seed a team + dynamic role via factories for policy checks.
    let created_inv = invitations
        .invite(
            &owner,
            org.id,
            CreateInvitationInput::new("someone@example.com"),
        )
        .await?;
    let team = Team::factory()
        .for_(Team::organization, &org)
        .create()
        .await?;
    let dyn_role = OrganizationRole::factory()
        .for_(OrganizationRole::organization, &org)
        .with_permissions(PermissionRequest::one("organization", "update"))
        .create()
        .await?;

    // OrganizationPolicy
    assert!(
        OrganizationPolicy::view(&member_user, &org)
            .await?
            .allowed()
    );
    assert_not_found_access(&OrganizationPolicy::view(&outsider, &org).await?);
    assert!(OrganizationPolicy::update(&admin, &org).await?.allowed());
    assert_forbidden(&OrganizationPolicy::update(&member_user, &org).await?);
    assert!(OrganizationPolicy::delete(&owner, &org).await?.allowed());
    assert_forbidden(&OrganizationPolicy::delete(&admin, &org).await?);

    // MemberPolicy
    assert!(MemberPolicy::view_any(&member_user, &org).await?.allowed());
    assert_not_found_access(&MemberPolicy::view_any(&outsider, &org).await?);
    assert!(MemberPolicy::create(&admin, &org).await?.allowed());
    assert_forbidden(&MemberPolicy::create(&member_user, &org).await?);
    assert!(
        MemberPolicy::update(&admin, &regular_member)
            .await?
            .allowed()
    );
    assert!(
        MemberPolicy::delete(&owner, &regular_member)
            .await?
            .allowed()
    );
    assert_forbidden(&MemberPolicy::delete(&member_user, &admin_member).await?);

    // InvitationPolicy
    assert!(InvitationPolicy::view_any(&admin, &org).await?.allowed());
    assert_forbidden(&InvitationPolicy::view_any(&member_user, &org).await?);
    assert!(InvitationPolicy::create(&admin, &org).await?.allowed());
    assert!(
        InvitationPolicy::cancel(&admin, &created_inv.invitation)
            .await?
            .allowed()
    );
    assert_forbidden(&InvitationPolicy::cancel(&member_user, &created_inv.invitation).await?);
    assert_not_found_access(&InvitationPolicy::cancel(&outsider, &created_inv.invitation).await?);

    // TeamPolicy denies everything when teams_enabled = false (default).
    assert_forbidden(&TeamPolicy::view_any(&owner, &org).await?);
    assert_forbidden(&TeamPolicy::create(&owner, &org).await?);
    assert_forbidden(&TeamPolicy::update(&owner, &team).await?);
    assert_forbidden(&TeamPolicy::delete(&owner, &team).await?);

    // OrganizationRolePolicy denies everything when dynamic_access_control_enabled = false (default).
    assert_forbidden(&OrganizationRolePolicy::view_any(&owner, &org).await?);
    assert_forbidden(&OrganizationRolePolicy::create(&owner, &org).await?);
    assert_forbidden(&OrganizationRolePolicy::update(&owner, &dyn_role).await?);
    assert_forbidden(&OrganizationRolePolicy::delete(&owner, &dyn_role).await?);

    // authorize_member_action & Member::has_permission checks
    assert!(
        authorize_member_action(&owner_member, OrganizationAction::OrganizationUpdate)
            .await?
            .allowed()
    );
    assert!(
        authorize_member_action(&owner_member, OrganizationAction::OrganizationDelete)
            .await?
            .allowed()
    );
    assert!(
        authorize_member_action(&admin_member, OrganizationAction::OrganizationUpdate)
            .await?
            .allowed()
    );
    assert!(
        !authorize_member_action(&admin_member, OrganizationAction::OrganizationDelete)
            .await?
            .allowed()
    );
    assert!(admin_member.has_permission("member", "update").await?);
    assert!(admin_member.has_permission("invitation", "create").await?);
    assert!(admin_member.has_permission("invitation", "cancel").await?);
    assert!(admin_member.has_permission("team", "update").await?);
    assert!(admin_member.has_permission("ac", "update").await?);
    assert!(!regular_member.has_permission("member", "update").await?);

    Ok(())
}

#[laravel::test]
async fn team_and_role_policies_allow_when_enabled() -> laravel::Result<()> {
    let app = common::configure()
        .with_config(|config, _| {
            let tenant = config.section_mut::<OrganizationConfig>();
            tenant.teams_enabled = true;
            tenant.dynamic_access_control_enabled = true;
        })
        .create();

    app.scope(async || -> laravel::Result<()> {
        let owner = common::create_verified_user("Owner", "en-owner@example.com").await?;
        let member_user = common::create_verified_user("Member", "en-member@example.com").await?;
        let outsider = common::create_verified_user("Outsider", "en-out@example.com").await?;

        let orgs = laravel::container::resolve::<OrganizationManager>().await?;
        let members = laravel::container::resolve::<MemberManager>().await?;
        let teams = laravel::container::resolve::<TeamManager>().await?;
        let roles = laravel::container::resolve::<RoleManager>().await?;

        let (org, _) = orgs
            .create(
                &owner,
                CreateOrganizationInput::new("Enabled Org", "enabled-org"),
            )
            .await?;
        members
            .add_member(
                org.id,
                AddMemberInput::new(member_user.id.to_string(), "member"),
            )
            .await?;
        let team = teams.create_team(&owner, org.id, "Ops").await?;
        let role = roles
            .create_role(
                &owner,
                org.id,
                "viewer",
                PermissionRequest::one("organization", "update"),
            )
            .await?;

        assert!(TeamPolicy::view_any(&member_user, &org).await?.allowed());
        assert_not_found_access(&TeamPolicy::view_any(&outsider, &org).await?);
        assert!(TeamPolicy::create(&owner, &org).await?.allowed());
        assert_forbidden(&TeamPolicy::create(&member_user, &org).await?);
        assert!(TeamPolicy::update(&owner, &team).await?.allowed());
        assert!(TeamPolicy::delete(&owner, &team).await?.allowed());

        assert!(
            OrganizationRolePolicy::view_any(&owner, &org)
                .await?
                .allowed()
        );
        assert_forbidden(&OrganizationRolePolicy::view_any(&member_user, &org).await?);
        assert!(
            OrganizationRolePolicy::create(&owner, &org)
                .await?
                .allowed()
        );
        assert!(
            OrganizationRolePolicy::update(&owner, &role)
                .await?
                .allowed()
        );
        assert!(
            OrganizationRolePolicy::delete(&owner, &role)
                .await?
                .allowed()
        );
        assert_not_found_access(&OrganizationRolePolicy::delete(&outsider, &role).await?);

        Ok(())
    })
    .await
}

async fn optional_extractors_handler(
    tenant: Option<OrganizationContext>,
    org: Option<ActiveOrganization>,
    member: Option<ActiveMember>,
    team: Option<ActiveTeam>,
) -> Json<serde_json::Value> {
    Json(json!({
        "has_tenant": tenant.is_some(),
        "has_org": org.is_some(),
        "has_member": member.is_some(),
        "has_team": team.is_some(),
    }))
}

async fn require_team_extractor(team: ActiveTeam) -> Json<serde_json::Value> {
    Json(json!({ "team": team.name }))
}

async fn require_org_handler(org: ActiveOrganization) -> Json<serde_json::Value> {
    Json(json!({ "org": org.slug }))
}

#[laravel::test]
async fn extractors_guest_passthrough_header_errors_and_html_fallback() -> laravel::Result<()> {
    let app = common::configure()
        .with_config(|config, _| {
            config.section_mut::<OrganizationConfig>().teams_enabled = true;
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                // Public route with ResolveOrganization passes guests through with None extractors.
                route
                    .get("/public-optional", optional_extractors_handler)
                    .middleware(ResolveOrganization);

                // Route with RequireActiveOrganization (without Authenticate) returns 401 for guests.
                route
                    .get("/protected-org", require_org_handler)
                    .middleware(RequireActiveOrganization);

                route.middleware(Authenticate).group(|route| {
                    route
                        .get("/team-required", require_team_extractor)
                        .middleware(RequireActiveOrganization);
                });
            });
        })
        .create();

    let (user, org, other_team) = app
        .scope(async || -> laravel::Result<_> {
            let user = common::create_verified_user("User", "ext-user@example.com").await?;
            let orgs = laravel::container::resolve::<OrganizationManager>().await?;
            let teams = laravel::container::resolve::<TeamManager>().await?;
            let (org, _) = orgs
                .create(&user, CreateOrganizationInput::new("Ext Org", "ext-org"))
                .await?;
            // Team created, user NOT added as team member.
            let team = teams.create_team(&user, org.id, "Unjoined").await?;
            Ok((user, org, team))
        })
        .await?;

    // 1. Guest passthrough on ResolveOrganization.
    app.get("/public-optional")
        .header("accept", "application/json")
        .await
        .assert_ok()
        .assert_json_path("has_tenant", false)
        .assert_json_path("has_org", false)
        .assert_json_path("has_member", false)
        .assert_json_path("has_team", false);

    // 2. Guest hitting RequireActiveOrganization gets 401 unauthenticated.
    app.get("/protected-org")
        .header("accept", "application/json")
        .await
        .assert_unauthorized()
        .assert_json_path("error", "unauthenticated");

    // 3. Authenticated user with no active org gets 403 no_active_organization.
    app.get("/protected-org")
        .acting_as(&user)
        .header("accept", "application/json")
        .await
        .assert_forbidden()
        .assert_json_path("error", "no_active_organization");

    // 4. Invalid UUID in X-Organization-Id returns 404 organization_not_found.
    app.get("/protected-org")
        .acting_as(&user)
        .header("accept", "application/json")
        .header("x-organization-id", "not-a-uuid")
        .await
        .assert_not_found()
        .assert_json_path("error", "organization_not_found");

    // 5. ActiveTeam extractor without active team returns 404 team_not_found.
    app.get("/team-required")
        .acting_as(&user)
        .header("accept", "application/json")
        .header("x-organization-id", org.id.to_string())
        .await
        .assert_not_found()
        .assert_json_path("error", "team_not_found");

    // 6. Invalid X-Team-Id header returns 404 team_not_found.
    app.get("/team-required")
        .acting_as(&user)
        .header("accept", "application/json")
        .header("x-organization-id", org.id.to_string())
        .header("x-team-id", "invalid-uuid")
        .await
        .assert_not_found()
        .assert_json_path("error", "team_not_found");

    // 7. X-Team-Id for a team user is not a member of returns 404 team_member_not_found.
    app.get("/team-required")
        .acting_as(&user)
        .header("accept", "application/json")
        .header("x-organization-id", org.id.to_string())
        .header("x-team-id", other_team.id.to_string())
        .await
        .assert_not_found()
        .assert_json_path("error", "team_member_not_found");

    // 8. Non-JSON HTML request still yields the status code without JSON error envelope.
    app.get("/protected-org")
        .header("accept", "text/html")
        .await
        .assert_unauthorized();

    Ok(())
}

async fn session_cleanup_probe(
    user: Authenticated<User>,
    session: Session,
    active: Inject<ActiveOrganizationManager>,
) -> laravel::Result<Json<serde_json::Value>> {
    let org_cfg = laravel::config().section::<OrganizationConfig>().clone();

    // Seed corrupted UUIDs into session and confirm get_active_* clears them gracefully.
    session.put(&org_cfg.session_active_org_key, "corrupted-uuid");
    session.put(&org_cfg.session_active_team_key, "corrupted-team");
    let got_org = active.get_active_organization(&*user, &session).await?;
    let got_team = active.get_active_team(&*user, &session).await?;

    Ok(Json(json!({
        "org_none": got_org.is_none(),
        "team_none": got_team.is_none(),
        "org_key_cleared": !session.exists(&org_cfg.session_active_org_key),
        "team_key_cleared": !session.exists(&org_cfg.session_active_team_key),
    })))
}

#[laravel::test]
async fn session_cleanup_full_org_member_queries_remove_all_and_factories() -> laravel::Result<()> {
    let app = common::configure()
        .with_config(|config, _| {
            let tenant = config.section_mut::<OrganizationConfig>();
            tenant.teams_enabled = true;
            tenant.dynamic_access_control_enabled = true;
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route
                    .get("/session-probe", session_cleanup_probe)
                    .middleware(Authenticate);
            });
        })
        .create();

    let user = app
        .scope(async || -> laravel::Result<User> {
            let owner = common::create_verified_user("Owner", "cov-owner@example.com").await?;
            let admin = common::create_verified_user("Admin", "cov-admin@example.com").await?;
            let member = common::create_verified_user("Member", "cov-member@example.com").await?;

            let orgs = laravel::container::resolve::<OrganizationManager>().await?;
            let members = laravel::container::resolve::<MemberManager>().await?;
            let invitations = laravel::container::resolve::<InvitationManager>().await?;
            let teams = laravel::container::resolve::<TeamManager>().await?;
            let roles = laravel::container::resolve::<RoleManager>().await?;

            // check_slug before & after creation.
            assert!(orgs.check_slug("cov-org").await?);
            let (org, _) = orgs
                .create(
                    &owner,
                    CreateOrganizationInput::new("Coverage Org", "cov-org"),
                )
                .await?;
            assert!(!orgs.check_slug("cov-org").await?);

            members
                .add_member(org.id, AddMemberInput::new(admin.id.to_string(), "admin"))
                .await?;
            members
                .add_member(org.id, AddMemberInput::new(member.id.to_string(), "member"))
                .await?;

            teams.create_team(&owner, org.id, "Backend").await?;
            roles
                .create_role(
                    &owner,
                    org.id,
                    "auditor",
                    PermissionRequest::one("organization", "update"),
                )
                .await?;

            // Create both an owner-role invitation and a member-role invitation.
            invitations
                .invite(
                    &owner,
                    org.id,
                    CreateInvitationInput::new("future-owner@example.com").role("owner"),
                )
                .await?;
            invitations
                .invite(
                    &owner,
                    org.id,
                    CreateInvitationInput::new("future-member@example.com").role("member"),
                )
                .await?;

            // Per-resource get-by-ID and SQL pagination checks:
            let fetched_org = orgs
                .get(&owner, OrganizationIdentifier::Slug("cov-org".into()))
                .await?;
            assert_eq!(fetched_org.id, org.id);

            let owner_invs = invitations
                .paginate_for_organization(&owner, org.id, 10, Some(1))
                .await?;
            assert_eq!(owner_invs.total(), 2);

            // Admin sees member invitation, NOT owner invitation.
            let admin_invs = invitations
                .paginate_for_organization(&admin, org.id, 10, Some(1))
                .await?;
            assert_eq!(admin_invs.total(), 1);
            assert_eq!(admin_invs.items()[0].email, "future-member@example.com");

            // Regular member cannot list invitations.
            assert!(
                invitations
                    .paginate_for_organization(&member, org.id, 10, Some(1))
                    .await
                    .is_err()
            );

            // Teams & dynamic roles pagination + get by ID.
            let paged_teams = teams.paginate_teams(&owner, org.id, 10, Some(1)).await?;
            assert_eq!(paged_teams.total(), 1);
            let fetched_team = teams.get_team(&owner, paged_teams.items()[0].id).await?;
            assert_eq!(fetched_team.name, "Backend");

            let paged_roles = roles.paginate_roles(&owner, org.id, 10, Some(1)).await?;
            assert_eq!(paged_roles.total(), 1);

            // MemberManager::get by member_id + paginate with role_filter, sort_desc, and get_member_role.
            let admins_only = members
                .paginate(&owner, org.id, 10, Some(1), Some("admin"), false)
                .await?;
            assert_eq!(admins_only.total(), 1);
            let admin_member = members
                .get(&owner, org.id, admins_only.items()[0].id)
                .await?;
            assert_eq!(admin_member.user_id, admin.id.to_string());

            let paged = members
                .paginate(&owner, org.id, 1, Some(2), None, true)
                .await?;
            assert_eq!(paged.total(), 3);
            assert_eq!(paged.items().len(), 1);

            assert_eq!(
                members.get_member_role(&admin, org.id).await?,
                vec!["admin".to_owned()]
            );

            // MemberManager::remove_user_from_all cleans up a user's memberships across orgs.
            let removed_count = members.remove_user_from_all(&member.id.to_string()).await?;
            assert_eq!(removed_count, 1);
            assert!(members.get_member(&member, org.id).await.is_err());

            // Factory state coverage across Member, Invitation, and OrganizationRole.
            let admin_fac = Member::factory()
                .admin()
                .for_(Member::organization, &org)
                .create()
                .await?;
            assert!(admin_fac.is_admin());

            let accepted = Invitation::factory()
                .accepted()
                .with_plaintext_token("known-plaintext")
                .for_(Invitation::organization, &org)
                .create()
                .await?;
            assert_eq!(accepted.status, InvitationStatus::Accepted);
            assert_eq!(
                accepted.token_hash,
                hash_invitation_token("known-plaintext")
            );

            let rejected = Invitation::factory()
                .rejected()
                .for_(Invitation::organization, &org)
                .create()
                .await?;
            assert_eq!(rejected.status, InvitationStatus::Rejected);

            let canceled = Invitation::factory()
                .canceled()
                .for_(Invitation::organization, &org)
                .create()
                .await?;
            assert_eq!(canceled.status, InvitationStatus::Canceled);

            let role_fac = OrganizationRole::factory()
                .for_(OrganizationRole::organization, &org)
                .with_permissions(PermissionRequest::one("team", "create"))
                .create()
                .await?;
            assert!(role_fac.permission.0["team"].contains("create"));

            Ok(owner)
        })
        .await?;

    // Verify ActiveOrganizationManager cleans up corrupted session UUIDs.
    app.get("/session-probe")
        .acting_as(&user)
        .header("accept", "application/json")
        .await
        .assert_ok()
        .assert_json_path("org_none", true)
        .assert_json_path("team_none", true)
        .assert_json_path("org_key_cleared", true)
        .assert_json_path("team_key_cleared", true);

    Ok(())
}
