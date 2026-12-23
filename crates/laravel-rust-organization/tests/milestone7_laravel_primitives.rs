#![allow(missing_docs)]

mod common;

use laravel::auth::Authenticate;
use laravel::feature::{HasFeatures, flag};
use laravel::prelude::*;
use laravel::testing::prelude::*;
use laravel_rust_organization::{
    ActiveOrganization, CreateOrganizationInput, Invitation, InvitationStatus, Member,
    MemberManager, Organization, OrganizationConfig, OrganizationManager,
    RequireActiveOrganization, RequireOrganizationFeature, RequireTeamFeature,
    RequireTeamOrOrganizationFeature, Team, TeamMember,
};
use serde_json::json;

#[flag]
fn org_ai_assistant(org: &Organization) -> bool {
    org.metadata
        .as_ref()
        .and_then(|m| m.get("plan"))
        .and_then(|v| v.as_str())
        == Some("enterprise")
}

#[flag]
fn team_deploy_previews(team: &Team) -> bool {
    team.name == "Platform"
}

#[flag]
fn org_beta_editor(_org: &Organization) -> bool {
    false
}

#[flag]
fn team_beta_editor(_team: &Team) -> bool {
    false
}

#[laravel::test(app = common::create_app)]
async fn factories_relationships_eager_loading_and_sql_pagination(
    app: Application,
) -> laravel::Result<()> {
    let owner = common::create_verified_user("Owner", "m7-owner@example.com").await?;

    // Auto-slug via laravel::str::Str::slug().
    let orgs = app.resolve::<OrganizationManager>().await;
    let (auto_org, _) = orgs
        .create(
            &owner,
            CreateOrganizationInput::from_name("My Super Company!"),
        )
        .await?;
    assert_eq!(auto_org.slug, "my-super-company");

    // Model factories with relations & states.
    let org = Organization::factory()
        .with_logo("https://cdn.test/logo.svg")
        .with_metadata(json!({ "plan": "pro" }))
        .create()
        .await?;

    let owner_member = Member::factory()
        .owner()
        .for_user(&owner)
        .for_(Member::organization, &org)
        .create()
        .await?;
    assert!(owner_member.is_owner());

    // Create 4 more real users & members via factory for pagination testing (total = 5).
    for i in 1..=4 {
        let extra = common::create_verified_user(
            &format!("Member {i}"),
            &format!("fac-member-{i}@example.com"),
        )
        .await?;
        Member::factory()
            .for_user(&extra)
            .for_(Member::organization, &org)
            .create()
            .await?;
    }

    let teams = Team::factory()
        .count(2)
        .for_(Team::organization, &org)
        .create()
        .await?;

    TeamMember::factory()
        .for_user(&owner)
        .for_(TeamMember::team, &teams[0])
        .create()
        .await?;

    let expired_inv = Invitation::factory()
        .expired()
        .with_role("admin")
        .for_(Invitation::organization, &org)
        .create()
        .await?;
    assert_eq!(expired_inv.status, InvitationStatus::Pending);
    assert!(!expired_inv.is_active(laravel::now().into()));

    // Eager loading & relation queries.
    let loaded = Organization::query()
        .with(Organization::members)
        .with(Organization::teams)
        .with_count(Organization::teams)
        .find_or_fail(org.id)
        .await?;
    assert_eq!(loaded.members.len(), 5);
    assert_eq!(loaded.teams.len(), 2);

    let parent_org = teams[0].organization().first_or_fail().await?;
    assert_eq!(parent_org.id, org.id);

    // Native SQL pagination via MemberManager::paginate.
    let members = app.resolve::<MemberManager>().await;
    let page1 = members
        .paginate(&owner, org.id, 2, Some(1), None, false)
        .await?;
    assert_eq!(page1.total(), 5);
    assert_eq!(page1.items().len(), 2);
    assert_eq!(page1.last_page(), 3);

    let page3 = members
        .paginate(&owner, org.id, 2, Some(3), None, false)
        .await?;
    assert_eq!(page3.items().len(), 1);

    Ok(())
}

async fn context_echo(org: ActiveOrganization) -> Json<serde_json::Value> {
    let ctx_org_id: Option<String> = laravel::context::get("organization_id");
    let ctx_org_slug: Option<String> = laravel::context::get("organization_slug");
    let ctx_team_id: Option<String> = laravel::context::get("team_id");

    Json(json!({
        "org_id": org.id.to_string(),
        "ctx_org_id": ctx_org_id,
        "ctx_org_slug": ctx_org_slug,
        "ctx_team_id": ctx_team_id,
    }))
}

async fn ok_feature() -> Json<serde_json::Value> {
    Json(json!({ "enabled": true }))
}

#[laravel::test]
async fn org_and_team_feature_flags_and_request_context_propagation() -> laravel::Result<()> {
    let app = common::configure()
        .with_config(|config, _| {
            config.section_mut::<OrganizationConfig>().teams_enabled = true;
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.middleware(Authenticate).group(|route| {
                    route
                        .get("/ctx", context_echo)
                        .middleware(RequireActiveOrganization);

                    route
                        .get("/ai", ok_feature)
                        .middleware(RequireOrganizationFeature::new(org_ai_assistant));

                    route
                        .get("/previews", ok_feature)
                        .middleware(RequireTeamFeature::new(team_deploy_previews));

                    route.get("/beta-editor", ok_feature).middleware(
                        RequireTeamOrOrganizationFeature::new(team_beta_editor, org_beta_editor),
                    );
                });
            });
        })
        .create();

    let (user, free_org, ent_org, platform_team, sales_team) = app
        .scope(async || -> laravel::Result<_> {
            let user = common::create_verified_user("User", "ff-user@example.com").await?;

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
                .for_user(&user)
                .for_(Member::organization, &free_org)
                .create()
                .await?;
            Member::factory()
                .owner()
                .for_user(&user)
                .for_(Member::organization, &ent_org)
                .create()
                .await?;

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
                .for_user(&user)
                .for_(TeamMember::team, &platform_team)
                .create()
                .await?;
            TeamMember::factory()
                .for_user(&user)
                .for_(TeamMember::team, &sales_team)
                .create()
                .await?;

            // Direct HasFeatures API checks on Organization & Team.
            assert!(!free_org.features().active(org_ai_assistant).await?);
            assert!(ent_org.features().active(org_ai_assistant).await?);
            assert!(
                platform_team
                    .features()
                    .active(team_deploy_previews)
                    .await?
            );
            assert!(!sales_team.features().active(team_deploy_previews).await?);

            Ok((user, free_org, ent_org, platform_team, sales_team))
        })
        .await?;

    // 1. Verify laravel::context propagation during HTTP requests.
    app.get("/ctx")
        .acting_as(&user)
        .header("accept", "application/json")
        .header("x-organization-id", free_org.id.to_string())
        .header("x-team-id", platform_team.id.to_string())
        .await
        .assert_ok()
        .assert_json_path("ctx_org_id", free_org.id.to_string())
        .assert_json_path("ctx_org_slug", free_org.slug.clone())
        .assert_json_path("ctx_team_id", platform_team.id.to_string());

    // 2. RequireOrganizationFeature blocks free_org and allows ent_org.
    app.get("/ai")
        .acting_as(&user)
        .header("accept", "application/json")
        .header("x-organization-id", free_org.id.to_string())
        .await
        .assert_forbidden()
        .assert_json_path("error", "feature_inactive");

    app.get("/ai")
        .acting_as(&user)
        .header("accept", "application/json")
        .header("x-organization-id", ent_org.id.to_string())
        .await
        .assert_ok()
        .assert_json_path("enabled", true);

    // 3. RequireTeamFeature allows Platform team and blocks Sales team.
    app.get("/previews")
        .acting_as(&user)
        .header("accept", "application/json")
        .header("x-organization-id", free_org.id.to_string())
        .header("x-team-id", platform_team.id.to_string())
        .await
        .assert_ok();

    app.get("/previews")
        .acting_as(&user)
        .header("accept", "application/json")
        .header("x-organization-id", free_org.id.to_string())
        .header("x-team-id", sales_team.id.to_string())
        .await
        .assert_forbidden()
        .assert_json_path("error", "feature_inactive");

    // 4. Cascading RequireTeamOrOrganizationFeature:
    //    - Initially off for both teams.
    app.get("/beta-editor")
        .acting_as(&user)
        .header("accept", "application/json")
        .header("x-organization-id", free_org.id.to_string())
        .header("x-team-id", platform_team.id.to_string())
        .await
        .assert_forbidden();

    //    - Activate on Platform team only -> Platform gets access, Sales still blocked!
    app.scope(async || -> laravel::Result<()> {
        platform_team.features().activate(team_beta_editor).await?;
        Ok(())
    })
    .await?;

    app.get("/beta-editor")
        .acting_as(&user)
        .header("accept", "application/json")
        .header("x-organization-id", free_org.id.to_string())
        .header("x-team-id", platform_team.id.to_string())
        .await
        .assert_ok();

    app.get("/beta-editor")
        .acting_as(&user)
        .header("accept", "application/json")
        .header("x-organization-id", free_org.id.to_string())
        .header("x-team-id", sales_team.id.to_string())
        .await
        .assert_forbidden();

    //    - Now activate on the whole Organization -> Sales ALSO gets access via fallback!
    app.scope(async || -> laravel::Result<()> {
        free_org.features().activate(org_beta_editor).await?;
        Ok(())
    })
    .await?;

    app.get("/beta-editor")
        .acting_as(&user)
        .header("accept", "application/json")
        .header("x-organization-id", free_org.id.to_string())
        .header("x-team-id", sales_team.id.to_string())
        .await
        .assert_ok();

    Ok(())
}
