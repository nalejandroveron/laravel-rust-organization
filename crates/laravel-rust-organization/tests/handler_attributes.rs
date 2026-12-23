#![allow(missing_docs)]

mod common;

use common::User;
use laravel::auth::{Authenticate, RequestGuard};
use laravel::feature::{HasFeatures, flag};
use laravel::prelude::*;
use laravel::testing::prelude::*;
use laravel_rust_organization::{
    ActiveMember, ActiveOrganization, ActiveTeam, AddMemberInput, CreateOrganizationInput, Member,
    MemberManager, Organization, OrganizationConfig, OrganizationContext, OrganizationManager,
    PermissionRequest, ROLE_OWNER, RegistersOrganizations, RoleManager, Team, TeamMember,
};
use serde_json::json;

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

#[flag]
fn attr_org_ai_assistant(org: &Organization) -> bool {
    org.metadata
        .as_ref()
        .and_then(|m| m.get("plan"))
        .and_then(|v| v.as_str())
        == Some("enterprise")
}

#[flag]
fn attr_team_deploy_previews(team: &Team) -> bool {
    team.name == "Platform"
}

#[flag]
fn attr_org_beta_editor(_org: &Organization) -> bool {
    false
}

#[flag]
fn attr_team_beta_editor(_team: &Team) -> bool {
    false
}

#[laravel_rust_organization::resolve_organization]
async fn attr_optional_tenant(tenant: Option<OrganizationContext>) -> Json<serde_json::Value> {
    Json(json!({
        "has_tenant": tenant.is_some(),
        "org": tenant.map(|t| t.organization.slug),
    }))
}

#[laravel_rust_organization::require_active_organization]
async fn attr_active_workspace(
    org: ActiveOrganization,
    member: ActiveMember,
    team: Option<ActiveTeam>,
) -> Json<serde_json::Value> {
    let ctx_org_id: Option<String> = laravel::context::get("organization_id");
    Json(json!({
        "org": org.slug,
        "role": member.role,
        "team": team.map(|t| t.name.clone()),
        "ctx_org_id": ctx_org_id,
    }))
}

#[laravel_rust_organization::require_role::one(ROLE_OWNER)]
async fn attr_owner_only() -> Json<serde_json::Value> {
    Json(json!({ "ok": "owner" }))
}

#[laravel_rust_organization::require_role::any(["owner", "billing"])]
async fn attr_billing_roles(org: ActiveOrganization) -> Json<serde_json::Value> {
    Json(json!({ "billing_org": org.slug }))
}

#[laravel_rust_organization::require_permission::one("project", "publish")]
async fn attr_publish_project(
    org: ActiveOrganization,
    Json(payload): Json<serde_json::Value>,
) -> Json<serde_json::Value> {
    Json(json!({ "org": org.slug, "title": payload["title"] }))
}

#[laravel_rust_organization::require_permission::all([
    ("project", ["create", "publish"]),
    ("team", "read"),
])]
async fn attr_all_permissions_tuples(org: ActiveOrganization) -> Json<serde_json::Value> {
    Json(json!({ "org": org.slug, "all": "tuples" }))
}

#[laravel_rust_organization::require_permission::all(
    PermissionRequest::new().allow("project", ["create", "publish"])
)]
async fn attr_all_permissions_expr(org: ActiveOrganization) -> Json<serde_json::Value> {
    Json(json!({ "org": org.slug, "all": "expr" }))
}

#[laravel_rust_organization::require_organization_feature(attr_org_ai_assistant)]
async fn attr_org_feature(org: ActiveOrganization) -> Json<serde_json::Value> {
    Json(json!({ "ai": true, "org": org.slug }))
}

#[laravel_rust_organization::require_team_feature(attr_team_deploy_previews)]
async fn attr_team_feature(team: ActiveTeam) -> Json<serde_json::Value> {
    Json(json!({ "previews": true, "team": team.name }))
}

#[laravel_rust_organization::require_team_or_organization_feature(
    attr_team_beta_editor,
    attr_org_beta_editor
)]
async fn attr_cascading_feature() -> Json<serde_json::Value> {
    Json(json!({ "beta_editor": true }))
}

#[laravel_rust_organization::require_role::any(["owner", "publisher"])]
#[laravel_rust_organization::require_permission::one("project", "publish")]
#[laravel_rust_organization::require_organization_feature(attr_org_ai_assistant)]
async fn attr_stacked_guards(
    org: ActiveOrganization,
    member: ActiveMember,
) -> Json<serde_json::Value> {
    Json(json!({
        "org": org.slug,
        "role": member.role,
        "stacked": true,
    }))
}

#[laravel::test]
async fn handler_attributes_enforce_tenant_roles_and_permissions() -> laravel::Result<()> {
    let app = common::configure()
        .with_config(|config, _| {
            let tenant = config.section_mut::<OrganizationConfig>();
            tenant.teams_enabled = true;
            tenant.dynamic_access_control_enabled = true;
        })
        .with_services(|app| {
            app.singleton(async |_| Ok(EmailBearerGuard));
            app.organizations().access_control(|ac| {
                ac.resource("project", ["create", "publish"])
                    .resource("team", ["create", "read", "update", "delete"])
                    .define_role("billing", PermissionRequest::new());
            });
        })
        .with_routing(|routing, _| {
            routing.api(|route| {
                route
                    .middleware(Authenticate::via::<EmailBearerGuard>())
                    .group(|route| {
                        route.get("/optional", attr_optional_tenant);
                        route.get("/workspace", attr_active_workspace);
                        route.get("/orgs/{organization}/workspace", attr_active_workspace);
                        route.get("/owner-only", attr_owner_only);
                        route.get("/billing", attr_billing_roles);
                        route.post("/projects/publish", attr_publish_project);
                        route.get("/projects/all-tuples", attr_all_permissions_tuples);
                        route.get("/projects/all-expr", attr_all_permissions_expr);
                    });
            });
        })
        .create();

    let (org, owner, billing, publisher, lead_publisher, viewer, outsider) = app
        .scope(async || -> laravel::Result<_> {
            let owner = common::create_verified_user("Owner", "attr-owner@example.com").await?;
            let billing =
                common::create_verified_user("Billing", "attr-billing@example.com").await?;
            let publisher =
                common::create_verified_user("Publisher", "attr-pub@example.com").await?;
            let lead_publisher =
                common::create_verified_user("Lead", "attr-lead@example.com").await?;
            let viewer = common::create_verified_user("Viewer", "attr-viewer@example.com").await?;
            let outsider =
                common::create_verified_user("Outsider", "attr-outsider@example.com").await?;

            let orgs = app.resolve::<OrganizationManager>().await;
            let members = app.resolve::<MemberManager>().await;
            let roles = app.resolve::<RoleManager>().await;

            let (org, _) = orgs
                .create(&owner, CreateOrganizationInput::new("Attr Org", "attr-org"))
                .await?;

            roles
                .create_role(
                    &owner,
                    org.id,
                    "publisher",
                    PermissionRequest::one("project", "publish"),
                )
                .await?;
            roles
                .create_role(
                    &owner,
                    org.id,
                    "lead_publisher",
                    PermissionRequest::new()
                        .allow("project", ["create", "publish"])
                        .allow("team", ["read"]),
                )
                .await?;

            members
                .add_member(org.id, AddMemberInput::new(billing.id, "billing"))
                .await?;
            members
                .add_member(org.id, AddMemberInput::new(publisher.id, "publisher"))
                .await?;
            members
                .add_member(
                    org.id,
                    AddMemberInput::new(lead_publisher.id, "lead_publisher"),
                )
                .await?;
            members
                .add_member(org.id, AddMemberInput::new(viewer.id, "member"))
                .await?;

            // Verify annotated handlers still resolve cleanly with laravel::url::route(..).
            assert!(laravel::url::route(attr_billing_roles, ())?.ends_with("/api/billing"));

            Ok((
                org,
                owner,
                billing,
                publisher,
                lead_publisher,
                viewer,
                outsider,
            ))
        })
        .await?;

    // 1. #[resolve_organization]: passes through when absent, resolves when present.
    app.get("/api/optional")
        .header("accept", "application/json")
        .header("authorization", format!("Bearer {}", viewer.email))
        .await
        .assert_ok()
        .assert_json_path("has_tenant", false);

    app.get("/api/optional")
        .header("accept", "application/json")
        .header("authorization", format!("Bearer {}", viewer.email))
        .header("x-organization-id", org.id.to_string())
        .await
        .assert_ok()
        .assert_json_path("has_tenant", true)
        .assert_json_path("org", "attr-org");

    // 2. #[require_active_organization]: blocks without org, resolves header + route param + context.
    app.get("/api/workspace")
        .header("accept", "application/json")
        .header("authorization", format!("Bearer {}", viewer.email))
        .await
        .assert_forbidden()
        .assert_json_path("error", "no_active_organization");

    app.get("/api/workspace")
        .header("accept", "application/json")
        .header("authorization", format!("Bearer {}", viewer.email))
        .header("x-organization-id", org.id.to_string())
        .await
        .assert_ok()
        .assert_json_path("org", "attr-org")
        .assert_json_path("role", "member")
        .assert_json_path("ctx_org_id", org.id.to_string());

    app.get("/api/orgs/attr-org/workspace")
        .header("accept", "application/json")
        .header("authorization", format!("Bearer {}", viewer.email))
        .await
        .assert_ok()
        .assert_json_path("org", "attr-org");

    app.get("/api/orgs/attr-org/workspace")
        .header("accept", "application/json")
        .header("authorization", format!("Bearer {}", outsider.email))
        .await
        .assert_not_found()
        .assert_json_path("error", "organization_not_found");

    // 3. #[require_role::one(ROLE_OWNER)] (zero-arg handler)
    app.get("/api/owner-only")
        .header("accept", "application/json")
        .header("authorization", format!("Bearer {}", billing.email))
        .header("x-organization-id", org.id.to_string())
        .await
        .assert_forbidden()
        .assert_json_path("error", "insufficient_permissions");

    app.get("/api/owner-only")
        .header("accept", "application/json")
        .header("authorization", format!("Bearer {}", owner.email))
        .header("x-organization-id", org.id.to_string())
        .await
        .assert_ok()
        .assert_json_path("ok", "owner");

    // 4. #[require_role::any(["owner", "billing"])]
    app.get("/api/billing")
        .header("accept", "application/json")
        .header("authorization", format!("Bearer {}", viewer.email))
        .header("x-organization-id", org.id.to_string())
        .await
        .assert_forbidden()
        .assert_json_path("error", "insufficient_permissions");

    for allowed_user in [&owner, &billing] {
        app.get("/api/billing")
            .header("accept", "application/json")
            .header("authorization", format!("Bearer {}", allowed_user.email))
            .header("x-organization-id", org.id.to_string())
            .await
            .assert_ok()
            .assert_json_path("billing_org", "attr-org");
    }

    // 5. #[require_permission::one("project", "publish")] runs before JSON body extraction!
    app.post("/api/projects/publish")
        .header("accept", "application/json")
        .header("authorization", format!("Bearer {}", viewer.email))
        .header("x-organization-id", org.id.to_string())
        .body("not-valid-json")
        .await
        .assert_forbidden()
        .assert_json_path("error", "insufficient_permissions");

    app.post("/api/projects/publish")
        .header("accept", "application/json")
        .header("authorization", format!("Bearer {}", publisher.email))
        .header("x-organization-id", org.id.to_string())
        .json(json!({ "title": "Launch" }))
        .await
        .assert_ok()
        .assert_json_path("org", "attr-org")
        .assert_json_path("title", "Launch");

    // 6. #[require_permission::all(..)] (both tuple list and PermissionRequest expr)
    for path in ["/api/projects/all-tuples", "/api/projects/all-expr"] {
        // `publisher` only has `project:publish`, missing `project:create` -> 403!
        app.get(path)
            .header("accept", "application/json")
            .header("authorization", format!("Bearer {}", publisher.email))
            .header("x-organization-id", org.id.to_string())
            .await
            .assert_forbidden()
            .assert_json_path("error", "insufficient_permissions");

        // `lead_publisher` has `project:create`, `project:publish`, and `team:read` -> 200!
        app.get(path)
            .header("accept", "application/json")
            .header("authorization", format!("Bearer {}", lead_publisher.email))
            .header("x-organization-id", org.id.to_string())
            .await
            .assert_ok()
            .assert_json_path("org", "attr-org");
    }

    Ok(())
}

#[laravel::test]
async fn handler_attributes_enforce_feature_flags_and_stacked_guards() -> laravel::Result<()> {
    let app = common::configure()
        .with_config(|config, _| {
            let tenant = config.section_mut::<OrganizationConfig>();
            tenant.teams_enabled = true;
            tenant.dynamic_access_control_enabled = true;
        })
        .with_services(|app| {
            app.organizations().access_control(|ac| {
                ac.resource("project", ["publish"]);
            });
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.middleware(Authenticate).group(|route| {
                    route.get("/ai", attr_org_feature);
                    route.get("/previews", attr_team_feature);
                    route.get("/beta-editor", attr_cascading_feature);
                    route.get("/stacked", attr_stacked_guards);
                });
            });
        })
        .create();

    let (owner, publisher, viewer, free_org, ent_org, platform_team, sales_team) = app
        .scope(async || -> laravel::Result<_> {
            let owner = common::create_verified_user("Owner", "attr-ff-owner@example.com").await?;
            let publisher = common::create_verified_user("Pub", "attr-ff-pub@example.com").await?;
            let viewer =
                common::create_verified_user("Viewer", "attr-ff-viewer@example.com").await?;

            let free_org = Organization::factory()
                .with_metadata(json!({ "plan": "free" }))
                .create()
                .await?;
            let ent_org = Organization::factory()
                .with_metadata(json!({ "plan": "enterprise" }))
                .create()
                .await?;

            Member::factory()
                .owner()
                .for_user(&owner)
                .for_(Member::organization, &free_org)
                .create()
                .await?;
            Member::factory()
                .owner()
                .for_user(&owner)
                .for_(Member::organization, &ent_org)
                .create()
                .await?;

            let roles = app.resolve::<RoleManager>().await;
            let members = app.resolve::<MemberManager>().await;
            for org in [&free_org, &ent_org] {
                roles
                    .create_role(
                        &owner,
                        org.id,
                        "publisher",
                        PermissionRequest::one("project", "publish"),
                    )
                    .await?;
                members
                    .add_member(org.id, AddMemberInput::new(publisher.id, "publisher"))
                    .await?;
                members
                    .add_member(org.id, AddMemberInput::new(viewer.id, "member"))
                    .await?;
            }

            let platform_team = Team::factory()
                .for_(Team::organization, &free_org)
                .state(|t, _| t.name("Platform"))
                .create()
                .await?;
            let sales_team = Team::factory()
                .for_(Team::organization, &free_org)
                .state(|t, _| t.name("Sales"))
                .create()
                .await?;

            TeamMember::factory()
                .for_user(&owner)
                .for_(TeamMember::team, &platform_team)
                .create()
                .await?;
            TeamMember::factory()
                .for_user(&owner)
                .for_(TeamMember::team, &sales_team)
                .create()
                .await?;

            Ok((
                owner,
                publisher,
                viewer,
                free_org,
                ent_org,
                platform_team,
                sales_team,
            ))
        })
        .await?;

    // 1. #[require_organization_feature(attr_org_ai_assistant)]
    app.get("/ai")
        .acting_as(&owner)
        .header("accept", "application/json")
        .header("x-organization-id", free_org.id.to_string())
        .await
        .assert_forbidden()
        .assert_json_path("error", "feature_inactive");

    app.get("/ai")
        .acting_as(&owner)
        .header("accept", "application/json")
        .header("x-organization-id", ent_org.id.to_string())
        .await
        .assert_ok()
        .assert_json_path("ai", true);

    // 2. #[require_team_feature(attr_team_deploy_previews)]
    app.get("/previews")
        .acting_as(&owner)
        .header("accept", "application/json")
        .header("x-organization-id", free_org.id.to_string())
        .await
        .assert_not_found()
        .assert_json_path("error", "team_not_found");

    app.get("/previews")
        .acting_as(&owner)
        .header("accept", "application/json")
        .header("x-organization-id", free_org.id.to_string())
        .header("x-team-id", sales_team.id.to_string())
        .await
        .assert_forbidden()
        .assert_json_path("error", "feature_inactive");

    app.get("/previews")
        .acting_as(&owner)
        .header("accept", "application/json")
        .header("x-organization-id", free_org.id.to_string())
        .header("x-team-id", platform_team.id.to_string())
        .await
        .assert_ok()
        .assert_json_path("team", "Platform");

    // 3. #[require_team_or_organization_feature(attr_team_beta_editor, attr_org_beta_editor)]
    app.get("/beta-editor")
        .acting_as(&owner)
        .header("accept", "application/json")
        .header("x-organization-id", free_org.id.to_string())
        .header("x-team-id", platform_team.id.to_string())
        .await
        .assert_forbidden()
        .assert_json_path("error", "feature_inactive");

    app.scope(async || -> laravel::Result<()> {
        platform_team
            .features()
            .activate(attr_team_beta_editor)
            .await?;
        Ok(())
    })
    .await?;

    app.get("/beta-editor")
        .acting_as(&owner)
        .header("accept", "application/json")
        .header("x-organization-id", free_org.id.to_string())
        .header("x-team-id", platform_team.id.to_string())
        .await
        .assert_ok();

    app.get("/beta-editor")
        .acting_as(&owner)
        .header("accept", "application/json")
        .header("x-organization-id", free_org.id.to_string())
        .header("x-team-id", sales_team.id.to_string())
        .await
        .assert_forbidden();

    app.scope(async || -> laravel::Result<()> {
        free_org.features().activate(attr_org_beta_editor).await?;
        Ok(())
    })
    .await?;

    app.get("/beta-editor")
        .acting_as(&owner)
        .header("accept", "application/json")
        .header("x-organization-id", free_org.id.to_string())
        .header("x-team-id", sales_team.id.to_string())
        .await
        .assert_ok();

    // 4. Stacked guards: role -> permission -> org feature (executes top-to-bottom).
    // Viewer on free_org fails the FIRST guard (role) -> insufficient_permissions (not feature_inactive!).
    app.get("/stacked")
        .acting_as(&viewer)
        .header("accept", "application/json")
        .header("x-organization-id", free_org.id.to_string())
        .await
        .assert_forbidden()
        .assert_json_path("error", "insufficient_permissions");

    // Publisher on free_org passes role + permission, fails THIRD guard (feature) -> feature_inactive!
    app.get("/stacked")
        .acting_as(&publisher)
        .header("accept", "application/json")
        .header("x-organization-id", free_org.id.to_string())
        .await
        .assert_forbidden()
        .assert_json_path("error", "feature_inactive");

    // Publisher on ent_org passes all 3 stacked guards!
    app.get("/stacked")
        .acting_as(&publisher)
        .header("accept", "application/json")
        .header("x-organization-id", ent_org.id.to_string())
        .await
        .assert_ok()
        .assert_json_path("role", "publisher")
        .assert_json_path("stacked", true);

    Ok(())
}
