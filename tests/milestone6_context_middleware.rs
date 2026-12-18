mod common;

use common::User;
use laravel::auth::{Authenticate, RequestGuard};
use laravel::prelude::*;
use laravel::testing::prelude::*;
use laravel_rust_organization::{
    ActiveContext, ActiveMember, ActiveOrganization, ActiveOrganizationManager, ActiveTeam,
    AddMemberInput, CreateOrganizationInput, MemberManager, OrganizationConfig,
    OrganizationIdentifier, OrganizationManager, PermissionRequest, RegistersOrganizations,
    RequireActiveOrganization, RequirePermission, RequireRole, ResolveOrganization, RoleManager,
    TeamManager,
};
use serde_json::json;

/// Simple stateless API guard authenticating requests via `Authorization: Bearer <user_email>`.
#[derive(Clone, Default)]
struct EmailBearerGuard;

impl RequestGuard for EmailBearerGuard {
    type User = User;

    async fn user(&self, request: &mut Request) -> laravel::Result<Option<User>> {
        let Some(token) = request.bearer_token() else {
            return Ok(None);
        };
        User::first_where(User::email.eq(token)).await
    }
}

async fn web_set_active_org(
    user: Authenticated<User>,
    session: Session,
    active: Inject<ActiveOrganizationManager>,
    Params(slug): Params<String>,
) -> laravel::Result<Json<serde_json::Value>> {
    let target = if slug == "none" {
        None
    } else {
        Some(OrganizationIdentifier::Slug(slug))
    };
    let org = active
        .set_active_organization(&*user, &session, target)
        .await?;
    Ok(Json(json!({ "active": org.map(|o| o.slug) })))
}

async fn web_set_active_team(
    user: Authenticated<User>,
    session: Session,
    active: Inject<ActiveOrganizationManager>,
    Params(team_id): Params<String>,
) -> laravel::Result<Json<serde_json::Value>> {
    let team_uuid = team_id.parse().ok();
    let team = active.set_active_team(&*user, &session, team_uuid).await?;
    Ok(Json(json!({ "team": team.map(|t| t.name) })))
}

async fn whoami_tenant(
    org: ActiveOrganization,
    member: ActiveMember,
    team: Option<ActiveTeam>,
) -> Json<serde_json::Value> {
    Json(json!({
        "org": org.slug,
        "role": member.role,
        "team": team.map(|t| t.name.clone()),
    }))
}

async fn optional_tenant(tenant: Option<ActiveContext>) -> Json<serde_json::Value> {
    Json(json!({
        "has_tenant": tenant.is_some(),
        "org": tenant.map(|t| t.organization.slug.clone()),
    }))
}

#[laravel::test]
async fn web_session_active_org_team_and_revocation_cleanup() -> laravel::Result<()> {
    let app = common::configure()
        .with_config(|config, _| {
            config.section_mut::<OrganizationConfig>().teams_enabled = true;
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.middleware(Authenticate).group(|route| {
                    route.post("/switch-org/{slug}", web_set_active_org);
                    route.post("/switch-team/{team_id}", web_set_active_team);

                    route
                        .get("/optional", optional_tenant)
                        .middleware(ResolveOrganization::<User>::new());

                    route
                        .get("/workspace", whoami_tenant)
                        .middleware(RequireActiveOrganization::<User>::new());
                });
            });
        })
        .create();

    let (owner, alice, org1, org2, eng_team) = app
        .scope(async || -> laravel::Result<_> {
            let owner = common::create_verified_user("Owner", "m6-web-owner@example.com").await?;
            let alice = common::create_verified_user("Alice", "m6-web-alice@example.com").await?;

            let orgs = app.resolve::<OrganizationManager>().await;
            let members = app.resolve::<MemberManager>().await;
            let teams = app.resolve::<TeamManager>().await;

            let (org1, _) = orgs
                .create(&owner, CreateOrganizationInput::new("Org One", "org-one"))
                .await?;
            let (org2, _) = orgs
                .create(&owner, CreateOrganizationInput::new("Org Two", "org-two"))
                .await?;

            members
                .add_member(org1.id, AddMemberInput::new(alice.id.to_string(), "member"))
                .await?;
            members
                .add_member(org2.id, AddMemberInput::new(alice.id.to_string(), "admin"))
                .await?;

            let eng = teams.create_team(&owner, org1.id, "Engineering").await?;
            teams
                .add_team_member(&owner, eng.id, alice.id.to_string())
                .await?;

            Ok((owner, alice, org1, org2, eng))
        })
        .await?;

    // Before selecting an org: optional returns null, required returns 403 no_active_organization.
    app.get("/optional")
        .acting_as(&alice)
        .header("accept", "application/json")
        .await
        .assert_ok()
        .assert_json_path("has_tenant", false);

    app.get("/workspace")
        .acting_as(&alice)
        .header("accept", "application/json")
        .await
        .assert_forbidden()
        .assert_json_path("error", "no_active_organization");

    // Select org-one and Engineering team in session.
    let res = app
        .post("/switch-org/org-one")
        .acting_as(&alice)
        .header("accept", "application/json")
        .await;
    res.assert_ok().assert_json_path("active", "org-one");

    let res = app
        .post(format!("/switch-team/{}", eng_team.id))
        .acting_as(&alice)
        .with_cookies_from(&res)
        .header("accept", "application/json")
        .await;
    res.assert_ok().assert_json_path("team", "Engineering");

    // Workspace sees org-one + Engineering team.
    let res = app
        .get("/workspace")
        .acting_as(&alice)
        .with_cookies_from(&res)
        .header("accept", "application/json")
        .await;
    res.assert_ok()
        .assert_json_path("org", "org-one")
        .assert_json_path("role", "member")
        .assert_json_path("team", "Engineering");

    // Switch to org-two -> active team clears automatically!
    let res = app
        .post("/switch-org/org-two")
        .acting_as(&alice)
        .with_cookies_from(&res)
        .header("accept", "application/json")
        .await;
    res.assert_ok().assert_json_path("active", "org-two");

    let res = app
        .get("/workspace")
        .acting_as(&alice)
        .with_cookies_from(&res)
        .header("accept", "application/json")
        .await;
    res.assert_ok()
        .assert_json_path("org", "org-two")
        .assert_json_path("role", "admin")
        .assert_json_path("team", serde_json::Value::Null);

    // Revoke Alice from org-two -> next request detects revocation, clears session, and denies!
    app.scope(async || -> laravel::Result<()> {
        let members = app.resolve::<MemberManager>().await;
        members.leave(&alice, org2.id).await?;
        let _ = (&owner, &org1);
        Ok(())
    })
    .await?;

    app.get("/workspace")
        .acting_as(&alice)
        .with_cookies_from(&res)
        .header("accept", "application/json")
        .await
        .assert_forbidden()
        .assert_json_path("error", "no_active_organization");

    Ok(())
}

#[laravel::test]
async fn auto_select_initial_org_and_explicit_unset() -> laravel::Result<()> {
    let app = common::configure()
        .with_config(|config, _| {
            config
                .section_mut::<OrganizationConfig>()
                .auto_set_active_org_on_login = true;
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.middleware(Authenticate).group(|route| {
                    route.post("/switch-org/{slug}", web_set_active_org);
                    route
                        .get("/optional", optional_tenant)
                        .middleware(ResolveOrganization::<User>::new());
                });
            });
        })
        .create();

    let owner = app
        .scope(async || -> laravel::Result<_> {
            let owner = common::create_verified_user("Auto", "auto@example.com").await?;
            let orgs = app.resolve::<OrganizationManager>().await;
            orgs.create(
                &owner,
                CreateOrganizationInput::new("First Org", "first-org"),
            )
            .await?;
            Ok(owner)
        })
        .await?;

    // First request auto-selects "first-org".
    let res = app
        .get("/optional")
        .acting_as(&owner)
        .header("accept", "application/json")
        .await;
    res.assert_ok()
        .assert_json_path("has_tenant", true)
        .assert_json_path("org", "first-org");

    // Explicitly unsetting active org persists `null` so next request stays unset!
    let res = app
        .post("/switch-org/none")
        .acting_as(&owner)
        .with_cookies_from(&res)
        .header("accept", "application/json")
        .await;
    res.assert_ok();

    app.get("/optional")
        .acting_as(&owner)
        .with_cookies_from(&res)
        .header("accept", "application/json")
        .await
        .assert_ok()
        .assert_json_path("has_tenant", false);

    Ok(())
}

#[laravel::test]
async fn stateless_api_headers_route_param_role_and_dynamic_permission_middleware()
-> laravel::Result<()> {
    let app = common::configure()
        .with_config(|config, _| {
            let tenant = config.section_mut::<OrganizationConfig>();
            tenant.teams_enabled = true;
            tenant.dynamic_access_control_enabled = true;
        })
        .with_services(|app| {
            app.singleton(async |_| Ok(EmailBearerGuard));
            app.organizations().access_control(|ac| {
                ac.resource("project", ["create", "publish"]);
            });
        })
        .with_routing(|routing, _| {
            routing.api(|route| {
                route
                    .middleware(Authenticate::via::<EmailBearerGuard>())
                    .group(|route| {
                        // Header-based active org + team resolution
                        route
                            .get("/tenant", whoami_tenant)
                            .middleware(RequireActiveOrganization::<User>::new());

                        // Route-param resolution (precedence over headers)
                        route
                            .get("/orgs/{organization}/info", whoami_tenant)
                            .middleware(RequireActiveOrganization::<User>::new());

                        // Role-gated endpoint
                        route
                            .get("/admin-only", whoami_tenant)
                            .middleware(RequireRole::<User>::any(["owner", "admin"]));

                        // Dynamic permission-gated endpoint
                        route
                            .post("/projects/publish", whoami_tenant)
                            .middleware(RequirePermission::<User>::one("project", "publish"));
                    });
            });
        })
        .create();

    let (org, eng, owner, publisher, viewer, outsider) = app
        .scope(async || -> laravel::Result<_> {
            let owner = common::create_verified_user("Owner", "api-owner@example.com").await?;
            let publisher = common::create_verified_user("Pub", "api-pub@example.com").await?;
            let viewer = common::create_verified_user("Viewer", "api-viewer@example.com").await?;
            let outsider = common::create_verified_user("Out", "api-out@example.com").await?;

            let orgs = app.resolve::<OrganizationManager>().await;
            let members = app.resolve::<MemberManager>().await;
            let roles = app.resolve::<RoleManager>().await;
            let teams = app.resolve::<TeamManager>().await;

            let (org, _) = orgs
                .create(&owner, CreateOrganizationInput::new("API Org", "api-org"))
                .await?;

            roles
                .create_role(
                    &owner,
                    org.id,
                    "publisher",
                    PermissionRequest::one("project", "publish"),
                )
                .await?;

            members
                .add_member(
                    org.id,
                    AddMemberInput::new(publisher.id.to_string(), "publisher"),
                )
                .await?;
            members
                .add_member(org.id, AddMemberInput::new(viewer.id.to_string(), "member"))
                .await?;

            let eng = teams.create_team(&owner, org.id, "Core").await?;
            teams
                .add_team_member(&owner, eng.id, publisher.id.to_string())
                .await?;

            Ok((org, eng, owner, publisher, viewer, outsider))
        })
        .await?;

    // 1. Stateless header resolution (X-Organization-Id + X-Team-Id) via Bearer RequestGuard
    app.get("/api/tenant")
        .header("accept", "application/json")
        .header("authorization", format!("Bearer {}", publisher.email))
        .header("x-organization-id", org.id.to_string())
        .header("x-team-id", eng.id.to_string())
        .await
        .assert_ok()
        .assert_json_path("org", "api-org")
        .assert_json_path("role", "publisher")
        .assert_json_path("team", "Core");

    // 2. X-Organization-Slug header works too
    app.get("/api/tenant")
        .header("accept", "application/json")
        .header("authorization", format!("Bearer {}", owner.email))
        .header("x-organization-slug", "api-org")
        .await
        .assert_ok()
        .assert_json_path("role", "owner");

    // 3. Outsider passing X-Organization-Id gets 403 not_a_member
    app.get("/api/tenant")
        .header("accept", "application/json")
        .header("authorization", format!("Bearer {}", outsider.email))
        .header("x-organization-id", org.id.to_string())
        .await
        .assert_forbidden()
        .assert_json_path("error", "not_a_member");

    // 4. Route param `{organization}` resolves by slug (outsider gets 404 to hide existence)
    app.get("/api/orgs/api-org/info")
        .header("accept", "application/json")
        .header("authorization", format!("Bearer {}", viewer.email))
        .await
        .assert_ok()
        .assert_json_path("org", "api-org");

    app.get("/api/orgs/api-org/info")
        .header("accept", "application/json")
        .header("authorization", format!("Bearer {}", outsider.email))
        .await
        .assert_not_found()
        .assert_json_path("error", "organization_not_found");

    // 5. RequireRole allows owner, blocks regular viewer
    app.get("/api/admin-only")
        .header("accept", "application/json")
        .header("authorization", format!("Bearer {}", viewer.email))
        .header("x-organization-id", org.id.to_string())
        .await
        .assert_forbidden()
        .assert_json_path("error", "insufficient_permissions");

    app.get("/api/admin-only")
        .header("accept", "application/json")
        .header("authorization", format!("Bearer {}", owner.email))
        .header("x-organization-id", org.id.to_string())
        .await
        .assert_ok();

    // 6. RequirePermission evaluates dynamic DB role ("publisher")!
    app.post("/api/projects/publish")
        .header("accept", "application/json")
        .header("authorization", format!("Bearer {}", viewer.email))
        .header("x-organization-id", org.id.to_string())
        .await
        .assert_forbidden()
        .assert_json_path("error", "insufficient_permissions");

    app.post("/api/projects/publish")
        .header("accept", "application/json")
        .header("authorization", format!("Bearer {}", publisher.email))
        .header("x-organization-id", org.id.to_string())
        .await
        .assert_ok()
        .assert_json_path("role", "publisher");

    Ok(())
}
