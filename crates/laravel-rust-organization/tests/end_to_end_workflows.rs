#![allow(missing_docs)]

mod common;

use common::User;
use laravel::auth::Authenticate;
use laravel::feature::{HasFeatures, flag};
use laravel::mail;
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::testing::prelude::*;
use laravel_rust_organization::{
    ActiveMember, ActiveOrganization, ActiveOrganizationManager, ActiveTeam, CreateInvitationInput,
    CreateOrganizationInput, InvitationLookup, InvitationManager, MemberManager, Organization,
    OrganizationConfig, OrganizationContext, OrganizationError, OrganizationIdentifier,
    OrganizationInvitationEmail, OrganizationManager, PermissionRequest, RegistersOrganizations,
    RequestOrganizationExt, RequireActiveOrganization, RequirePermission, RequireRole,
    RequireTeamFeature, RequireTeamOrOrganizationFeature, RoleIdentifier, RoleManager, Team,
    TeamManager,
};
use serde_json::json;

#[flag]
#[allow(clippy::unnecessary_wraps)]
fn org_seat_limit(org: &Organization) -> Option<u32> {
    match org
        .metadata
        .as_ref()
        .and_then(|m| m.get("plan"))
        .and_then(|v| v.as_str())
    {
        Some("enterprise") => Some(500),
        _ => Some(10),
    }
}

#[flag]
#[allow(clippy::unnecessary_wraps)]
fn team_deploy_env(team: &Team) -> Option<String> {
    if team.name == "Core" {
        Some("canary".to_owned())
    } else {
        Some("stable".to_owned())
    }
}

#[flag]
fn team_beta_billing(_team: &Team) -> bool {
    false
}

#[flag]
fn org_beta_billing(_org: &Organization) -> bool {
    false
}

#[laravel::input]
#[validate(authenticated)]
struct CreateOrgPayload {
    #[validate(required)]
    name: String,
    #[validate(required)]
    slug: String,
}

#[laravel::input]
#[validate(authenticated)]
struct InvitePayload {
    #[validate(required)]
    email: String,
    #[validate(required)]
    role: String,
    team_id: Option<String>,
}

#[laravel::input]
#[validate(authenticated)]
struct AcceptPayload {
    #[validate(required)]
    token: String,
}

#[laravel::input]
#[validate(authenticated)]
struct SwitchOrgPayload {
    #[validate(required)]
    organization_id: String,
    team_id: Option<String>,
}

async fn http_create_org(
    user: Authenticated<User>,
    orgs: Inject<OrganizationManager>,
    Valid(payload): Valid<CreateOrgPayload>,
) -> laravel::Result<Json<serde_json::Value>> {
    let (org, member) = orgs
        .create(
            &*user,
            CreateOrganizationInput::new(payload.name, payload.slug),
        )
        .await?;

    Ok(Json(json!({
        "organization_id": org.id.to_string(),
        "slug": org.slug,
        "role": member.role,
    })))
}

async fn http_invite_member(
    user: Authenticated<User>,
    org: ActiveOrganization,
    invitations: Inject<InvitationManager>,
    Valid(payload): Valid<InvitePayload>,
) -> laravel::Result<Json<serde_json::Value>> {
    let mut input = CreateInvitationInput::new(payload.email).role(payload.role);
    if let Some(team_id) = payload.team_id {
        input = input.team_id(team_id.parse::<Uuid>().unwrap());
    }
    let created = invitations.invite(&*user, org.id, input).await?;

    Ok(Json(json!({
        "invitation_id": created.invitation.id.to_string(),
        "token": created.token,
    })))
}

async fn http_accept_invite(
    user: Authenticated<User>,
    invitations: Inject<InvitationManager>,
    Valid(payload): Valid<AcceptPayload>,
) -> laravel::Result<Json<serde_json::Value>> {
    let (inv, member) = invitations
        .accept(&*user, InvitationLookup::token(payload.token))
        .await?;

    Ok(Json(json!({
        "organization_id": inv.organization_id.to_string(),
        "member_id": member.id.to_string(),
        "role": member.role,
    })))
}

async fn http_switch_workspace(
    user: Authenticated<User>,
    session: Session,
    active: Inject<ActiveOrganizationManager>,
    Valid(payload): Valid<SwitchOrgPayload>,
) -> laravel::Result<Json<serde_json::Value>> {
    let org_id: Uuid = payload.organization_id.parse().unwrap();
    let org = active
        .set_active_organization(&*user, &session, Some(OrganizationIdentifier::Id(org_id)))
        .await?;
    let team = match payload.team_id {
        Some(tid) => {
            active
                .set_active_team(&*user, &session, Some(tid.parse::<Uuid>().unwrap()))
                .await?
        }
        None => None,
    };

    Ok(Json(json!({
        "organization": org.map(|o| o.slug),
        "team": team.map(|t| t.name),
    })))
}

async fn http_workspace_summary(
    tenant: OrganizationContext,
    org: ActiveOrganization,
    member: ActiveMember,
    team: Option<ActiveTeam>,
    request: Request,
) -> laravel::Result<Json<serde_json::Value>> {
    let ext_slug = request.active_organization().map(|o| o.slug.clone());
    let ext_role = request.active_member().map(|m| m.role.clone());
    let ext_team = request.active_team().map(|t| t.name.clone());
    let can_invoice = tenant.has_permission("invoice", "create").await?;

    Ok(Json(json!({
        "org_slug": org.slug,
        "member_role": member.role,
        "team_name": team.map(|t| t.name.clone()),
        "ext_slug": ext_slug,
        "ext_role": ext_role,
        "ext_team": ext_team,
        "tenant_org_matches": tenant.organization.id == org.id,
        "tenant_member_matches": tenant.member.id == member.id,
        "can_invoice": can_invoice,
    })))
}

async fn http_create_invoice(
    Params(_organization): Params<String>,
    org: ActiveOrganization,
    member: ActiveMember,
) -> Json<serde_json::Value> {
    Json(json!({
        "organization": org.slug,
        "created_by_role": member.role,
    }))
}

async fn http_feature_values(
    tenant: OrganizationContext,
) -> laravel::Result<Json<serde_json::Value>> {
    let seat_limit = tenant.organization.features().value(org_seat_limit).await?;
    let deploy_env = match tenant.team.as_ref() {
        Some(team) => Some(team.features().value(team_deploy_env).await?),
        None => None,
    };
    let team_beta = match tenant.team.as_ref() {
        Some(team) => team.features().active(team_beta_billing).await?,
        None => false,
    };
    let fallback_beta = tenant
        .feature_active_with_fallback(team_beta_billing, org_beta_billing)
        .await?;

    Ok(Json(json!({
        "seat_limit": seat_limit,
        "deploy_env": deploy_env,
        "team_beta": team_beta,
        "fallback_beta": fallback_beta,
    })))
}

async fn http_ok_flag() -> Json<serde_json::Value> {
    Json(json!({ "ok": true }))
}

#[laravel::test]
async fn saas_onboarding_invite_accept_switch_and_cross_tenant_isolation() -> laravel::Result<()> {
    let app = common::configure()
        .with_config(|config, _| {
            let tenant = config.section_mut::<OrganizationConfig>();
            tenant.teams_enabled = true;
            tenant.dynamic_access_control_enabled = true;
        })
        .with_services(|app| {
            app.organizations()
                .access_control(|ac| {
                    ac.resource("invoice", ["create", "read"]);
                })
                .invitation_url(|org, inv, token| {
                    format!("https://saas.test/{}/accept/{}/{}", org.slug, inv.id, token)
                });
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.middleware(Authenticate).group(|route| {
                    route.post("/orgs", http_create_org);
                    route.post("/invitations/accept", http_accept_invite);
                    route.post("/workspace/switch", http_switch_workspace);

                    route
                        .post("/orgs/{organization}/invitations", http_invite_member)
                        .middleware(RequireRole::any(["owner", "admin"]));

                    route
                        .get("/workspace", http_workspace_summary)
                        .middleware(RequireActiveOrganization);

                    route
                        .post("/orgs/{organization}/invoices", http_create_invoice)
                        .middleware(RequirePermission::one("invoice", "create"));
                });
            });
        })
        .create();

    let (owner, invitee) = app
        .scope(async || -> laravel::Result<_> {
            let owner = common::create_verified_user("Owner", "e2e-owner@example.com").await?;
            // Unverified newly registered user (matches Better Auth default opaque token flow).
            let invitee = common::create_unverified_user("Alice", "e2e-alice@example.com").await?;
            Ok((owner, invitee))
        })
        .await?;

    let mail_fake = app.scope(async || mail::fake()).await;

    // 1. Owner creates two organizations via HTTP.
    let acme_res = app
        .post("/orgs")
        .acting_as(&owner)
        .json(json!({ "name": "Acme Inc", "slug": "acme-inc" }))
        .await;
    acme_res.assert_ok();
    let acme_body: serde_json::Value = acme_res.json();
    let acme_id: Uuid = acme_body["organization_id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();

    let other_res = app
        .post("/orgs")
        .acting_as(&owner)
        .json(json!({ "name": "Other Co", "slug": "other-co" }))
        .await;
    other_res.assert_ok();
    let other_body: serde_json::Value = other_res.json();
    let other_id: Uuid = other_body["organization_id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();

    // 2. Owner creates a team and a dynamic role in Org A.
    let (core_team, billing_role) = app
        .scope(async || -> laravel::Result<_> {
            let teams = laravel::container::resolve::<TeamManager>().await?;
            let roles = laravel::container::resolve::<RoleManager>().await?;
            let team = teams.create_team(&owner, acme_id, "Core").await?;
            let role = roles
                .create_role(
                    &owner,
                    acme_id,
                    "billing_clerk",
                    PermissionRequest::one("invoice", "create"),
                )
                .await?;
            Ok((team, role))
        })
        .await?;

    // 3. Owner invites Alice to Org A + Core team with dynamic role via HTTP.
    let invite_res = app
        .post("/orgs/acme-inc/invitations")
        .acting_as(&owner)
        .json(json!({
            "email": "e2e-alice@example.com",
            "role": "billing_clerk",
            "team_id": core_team.id,
        }))
        .await;
    invite_res.assert_ok();
    let invite_body: serde_json::Value = invite_res.json();
    let token = invite_body["token"].as_str().unwrap().to_owned();

    // Verify invitation mailable was queued with the acceptance URL.
    let queued = mail_fake.queued::<OrganizationInvitationEmail>();
    assert_eq!(queued.len(), 1);
    assert_eq!(queued[0].mailable().email, "e2e-alice@example.com");
    assert_eq!(queued[0].mailable().token, token);
    assert!(queued[0].mailable().url.as_deref().is_some_and(|u| {
        u.starts_with("https://saas.test/acme-inc/accept/") && u.ends_with(&token)
    }));

    // 4. Alice accepts the invitation via HTTP using the plaintext token.
    app.post("/invitations/accept")
        .acting_as(&invitee)
        .json(json!({ "token": token }))
        .await
        .assert_ok()
        .assert_json_path("organization_id", acme_id.to_string())
        .assert_json_path("role", "billing_clerk");

    // 5. Alice switches active workspace + team in session and reads /workspace.
    let switch_res = app
        .post("/workspace/switch")
        .acting_as(&invitee)
        .json(json!({
            "organization_id": acme_id,
            "team_id": core_team.id,
        }))
        .await;
    switch_res
        .assert_ok()
        .assert_json_path("organization", "acme-inc")
        .assert_json_path("team", "Core");

    app.get("/workspace")
        .acting_as(&invitee)
        .with_cookies_from(&switch_res)
        .header("accept", "application/json")
        .await
        .assert_ok()
        .assert_json_path("org_slug", "acme-inc")
        .assert_json_path("member_role", "billing_clerk")
        .assert_json_path("team_name", "Core")
        .assert_json_path("ext_slug", "acme-inc")
        .assert_json_path("ext_role", "billing_clerk")
        .assert_json_path("ext_team", "Core")
        .assert_json_path("tenant_org_matches", true)
        .assert_json_path("tenant_member_matches", true)
        .assert_json_path("can_invoice", true);

    // 6. Cross-tenant isolation:
    //    - Alice CAN create invoices in Org A (dynamic permission).
    app.post("/orgs/acme-inc/invoices")
        .acting_as(&invitee)
        .header("accept", "application/json")
        .await
        .assert_ok()
        .assert_json_path("organization", "acme-inc")
        .assert_json_path("created_by_role", "billing_clerk");

    //    - Alice CANNOT probe Org B via route param (404 organization_not_found).
    app.post("/orgs/other-co/invoices")
        .acting_as(&invitee)
        .header("accept", "application/json")
        .await
        .assert_not_found()
        .assert_json_path("error", "organization_not_found");

    //    - Alice CANNOT access Org B via X-Organization-Id header (403 not_a_member).
    app.get("/workspace")
        .acting_as(&invitee)
        .header("accept", "application/json")
        .header("x-organization-id", other_id.to_string())
        .await
        .assert_forbidden()
        .assert_json_path("error", "not_a_member");

    //    - Alice CANNOT invite members (RequireRole owner/admin denies billing_clerk).
    app.post("/orgs/acme-inc/invitations")
        .acting_as(&invitee)
        .header("accept", "application/json")
        .json(json!({ "email": "nobody@example.com", "role": "member" }))
        .await
        .assert_forbidden()
        .assert_json_path("error", "insufficient_permissions");

    // 7. Dynamic role rename cascades to Alice's membership and keeps permissions intact.
    app.scope(async || -> laravel::Result<()> {
        let roles = laravel::container::resolve::<RoleManager>().await?;
        roles
            .update_role(
                &owner,
                acme_id,
                RoleIdentifier::Id(billing_role.id),
                Some("finance_ops"),
                None,
            )
            .await?;
        Ok(())
    })
    .await?;

    app.post("/orgs/acme-inc/invoices")
        .acting_as(&invitee)
        .header("accept", "application/json")
        .await
        .assert_ok()
        .assert_json_path("created_by_role", "finance_ops");

    // 8. Deleting a dynamic role while assigned fails with RoleInUse; reassigning Alice revokes
    //    her invoice permission and allows deleting the role cleanly.
    app.scope(async || -> laravel::Result<()> {
        let roles = laravel::container::resolve::<RoleManager>().await?;
        let members = laravel::container::resolve::<MemberManager>().await?;

        let err = roles
            .delete_role(
                &owner,
                acme_id,
                RoleIdentifier::Name("finance_ops".to_owned()),
            )
            .await
            .unwrap_err();
        assert!(matches!(
            err.downcast_ref::<OrganizationError>(),
            Some(OrganizationError::RoleInUse(name)) if name == "finance_ops"
        ));

        let alice_member = members.get_member(&invitee, acme_id).await?;
        members
            .update_member_role(&owner, acme_id, alice_member.id, vec!["member".to_owned()])
            .await?;

        roles
            .delete_role(
                &owner,
                acme_id,
                RoleIdentifier::Name("finance_ops".to_owned()),
            )
            .await?;
        Ok(())
    })
    .await?;

    app.post("/orgs/acme-inc/invoices")
        .acting_as(&invitee)
        .header("accept", "application/json")
        .await
        .assert_forbidden()
        .assert_json_path("error", "insufficient_permissions");

    // 9. Alice can leave Org A, while the sole owner cannot.
    app.scope(async || -> laravel::Result<()> {
        let members = laravel::container::resolve::<MemberManager>().await?;
        members.leave(&invitee, acme_id).await?;

        let err = members.leave(&owner, acme_id).await.unwrap_err();
        assert!(matches!(
            err.downcast_ref::<OrganizationError>(),
            Some(OrganizationError::LastOwnerCannotBeRemoved)
        ));
        Ok(())
    })
    .await?;

    Ok(())
}

#[laravel::test]
async fn feature_flags_typed_values_and_no_team_fallback_journey() -> laravel::Result<()> {
    let app = common::configure()
        .with_config(|config, _| {
            config.section_mut::<OrganizationConfig>().teams_enabled = true;
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.middleware(Authenticate).group(|route| {
                    route
                        .get("/feature-values", http_feature_values)
                        .middleware(RequireActiveOrganization);

                    route
                        .get("/team-only-flag", http_ok_flag)
                        .middleware(RequireTeamFeature::new(team_beta_billing));

                    route.get("/cascading-billing", http_ok_flag).middleware(
                        RequireTeamOrOrganizationFeature::new(team_beta_billing, org_beta_billing),
                    );
                });
            });
        })
        .create();

    let (user, ent_org, core_team) = app
        .scope(async || -> laravel::Result<_> {
            let user = common::create_verified_user("User", "ff-typed@example.com").await?;
            let ent_org = Organization::factory()
                .with_metadata(json!({ "plan": "enterprise" }))
                .create()
                .await?;
            laravel_rust_organization::Member::factory()
                .owner()
                .for_user(&user)
                .for_(laravel_rust_organization::Member::organization, &ent_org)
                .create()
                .await?;
            let core_team = Team::factory()
                .for_(Team::organization, &ent_org)
                .state(|t, _| t.name("Core"))
                .create()
                .await?;
            laravel_rust_organization::TeamMember::factory()
                .for_user(&user)
                .for_(laravel_rust_organization::TeamMember::team, &core_team)
                .create()
                .await?;
            Ok((user, ent_org, core_team))
        })
        .await?;

    // Without an active team: org_feature_value returns 500, team_feature_value returns null,
    // RequireTeamFeature returns 404 team_not_found, and RequireTeamOrOrganizationFeature falls back to org flag.
    app.get("/feature-values")
        .acting_as(&user)
        .header("accept", "application/json")
        .header("x-organization-id", ent_org.id.to_string())
        .await
        .assert_ok()
        .assert_json_path("seat_limit", 500)
        .assert_json_path("deploy_env", serde_json::Value::Null)
        .assert_json_path("team_beta", false)
        .assert_json_path("fallback_beta", false);

    app.get("/team-only-flag")
        .acting_as(&user)
        .header("accept", "application/json")
        .header("x-organization-id", ent_org.id.to_string())
        .await
        .assert_not_found()
        .assert_json_path("error", "team_not_found");

    app.get("/cascading-billing")
        .acting_as(&user)
        .header("accept", "application/json")
        .header("x-organization-id", ent_org.id.to_string())
        .await
        .assert_forbidden()
        .assert_json_path("error", "feature_inactive");

    // Activate org_beta_billing -> RequireTeamOrOrganizationFeature allows even with NO active team!
    app.scope(async || -> laravel::Result<()> {
        ent_org.features().activate(org_beta_billing).await?;
        Ok(())
    })
    .await?;

    app.get("/cascading-billing")
        .acting_as(&user)
        .header("accept", "application/json")
        .header("x-organization-id", ent_org.id.to_string())
        .await
        .assert_ok()
        .assert_json_path("ok", true);

    // With Core team active: typed team_feature_value resolves to "canary".
    app.get("/feature-values")
        .acting_as(&user)
        .header("accept", "application/json")
        .header("x-organization-id", ent_org.id.to_string())
        .header("x-team-id", core_team.id.to_string())
        .await
        .assert_ok()
        .assert_json_path("seat_limit", 500)
        .assert_json_path("deploy_env", "canary")
        .assert_json_path("team_beta", false)
        .assert_json_path("fallback_beta", true);

    Ok(())
}
