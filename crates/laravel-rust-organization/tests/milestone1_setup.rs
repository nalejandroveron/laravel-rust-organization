#![allow(missing_docs)]

mod common;

use std::collections::{BTreeMap, BTreeSet};

use laravel::auth::has_verified_email;
use laravel::model::create;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use laravel_rust_organization::{
    Invitation, InvitationStatus, Member, Organization, OrganizationConfig, OrganizationError,
    OrganizationRole, OrganizationUser, PermissionMap, Team, TeamMember,
};
use serde_json::json;

#[laravel::test(app = common::create_app)]
async fn migrations_run_and_all_six_models_persist(_app: Application) -> laravel::Result<()> {
    let user = common::create_verified_user("Alice", "alice@example.com").await?;
    let unverified = common::create_unverified_user("Bob", "bob@example.com").await?;

    assert!(has_verified_email(&user));
    assert!(!has_verified_email(&unverified));

    let org = create!(Organization {
        name: "Acme Corp",
        slug: "acme",
        logo: Some("https://example.com/logo.png".to_owned()),
        metadata: Some(json!({ "plan": "pro" })),
    })
    .await?;

    let member = create!(Member {
        organization_id: org.id,
        user_id: user.organization_user_id(),
        role: "owner,billing",
    })
    .await?;
    assert!(member.is_owner());
    assert_eq!(member.roles(), vec!["owner", "billing"]);

    let team = create!(Team {
        name: "Engineering",
        organization_id: org.id,
    })
    .await?;

    let team_member = create!(TeamMember {
        team_id: team.id,
        user_id: user.organization_user_id(),
        created_at: laravel::now(),
    })
    .await?;
    assert_eq!(team_member.team_id, team.id);

    let invitation = create!(Invitation {
        organization_id: org.id,
        email: "bob@example.com",
        role: "member",
        status: InvitationStatus::Pending,
        token_hash: "deadbeef_secret_hash",
        team_id: Some(team.id),
        inviter_id: Some(user.organization_user_id()),
        expires_at: laravel::now() + 2.days(),
    })
    .await?;

    // Verify token_hash is never exposed when serializing Invitation to JSON.
    let serialized = serde_json::to_value(&invitation)?;
    assert!(serialized.get("token_hash").is_none());
    assert_eq!(serialized["status"], "pending");

    let mut permissions: PermissionMap = BTreeMap::new();
    permissions.insert(
        "project".to_owned(),
        BTreeSet::from(["create".to_owned(), "update".to_owned()]),
    );

    let role = create!(OrganizationRole {
        organization_id: org.id,
        role: "editor",
        permission: permissions.clone(),
    })
    .await?;
    assert_eq!(*role.permission, permissions);

    Ok(())
}

#[laravel::test]
async fn config_can_be_overridden_via_env_and_rust() -> laravel::Result<()> {
    let app = common::configure()
        .with_envs([
            ("ORGANIZATION_TEAMS_ENABLED", "true"),
            ("ORGANIZATION_MEMBERSHIP_LIMIT", "250"),
        ])
        .with_config(|config, _| {
            config
                .section_mut::<OrganizationConfig>()
                .dynamic_access_control_enabled = true;
        })
        .create();

    app.boot().await?;
    let cfg = app.config().section::<OrganizationConfig>();

    assert!(cfg.teams_enabled);
    assert!(cfg.dynamic_access_control_enabled);
    assert_eq!(cfg.membership_limit, Some(250));
    assert!(!cfg.require_email_verification_on_invitation);

    Ok(())
}

#[laravel::test]
async fn boot_check_rejects_empty_creator_role() {
    let result = common::configure()
        .with_config(|config, _| {
            config.section_mut::<OrganizationConfig>().creator_role = "   ".to_owned();
        })
        .create()
        .boot()
        .await;

    assert!(result.is_err());
}

#[laravel::test]
async fn domain_errors_render_structured_json() -> laravel::Result<()> {
    let app = common::configure()
        .with_routing(|routing, _| {
            routing.api(|route| {
                route.get("/test-error", async || -> laravel::Result<&'static str> {
                    Err(OrganizationError::SlugTaken("acme".to_owned()).into())
                });
            });
        })
        .create();

    app.get("/api/test-error")
        .header("accept", "application/json")
        .await
        .assert_status(409)
        .assert_json_path("error", "organization_slug_taken");

    Ok(())
}
