mod common;

use laravel::auth::Access;
use laravel::model::create;
use laravel::prelude::*;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use laravel_rust_organization::{
    AccessControl, AddMemberInput, CreateOrganizationInput, DefaultOrganizationAuthorizer,
    Invitation, InvitationStatus, Member, MemberAccessPolicy, MemberManager, Organization,
    OrganizationAction, OrganizationAuthorizer, OrganizationConfig, OrganizationError,
    OrganizationManager, OrganizationPolicy, OrganizationRolePolicy, PermissionRequest,
    RegistersOrganizations, RoleManager, TeamManager, TeamPolicy, UpdateOrganizationInput,
};
use serde_json::json;

#[test]
fn static_access_control_defaults_and_multi_role_union() {
    let mut ac = AccessControl::with_defaults();

    // Owner can delete org; admin cannot; member cannot update org.
    assert!(ac.check_role_permission(
        "owner",
        PermissionRequest::one("organization", "delete").as_map()
    ));
    assert!(!ac.check_role_permission(
        "admin",
        PermissionRequest::one("organization", "delete").as_map()
    ));
    assert!(ac.check_role_permission(
        "admin",
        PermissionRequest::one("organization", "update").as_map()
    ));
    assert!(!ac.check_role_permission(
        "member",
        PermissionRequest::one("organization", "update").as_map()
    ));

    // Custom resource + custom role + multi-role union.
    ac.resource("project", ["create", "share", "update", "delete"])
        .define_role(
            "project_creator",
            PermissionRequest::new().allow("project", ["create"]),
        )
        .define_role(
            "project_sharer",
            PermissionRequest::new().allow("project", ["share"]),
        );

    let both = PermissionRequest::new()
        .allow("project", ["create", "share"])
        .into_map();
    assert!(!ac.check_role_permission("project_creator", &both));
    assert!(ac.check_role_permission("project_creator,project_sharer", &both));
}

#[laravel::test]
async fn boot_check_rejects_invalid_static_role_permissions() {
    let result = common::configure()
        .with_services(|app| {
            app.organizations().access_control(|ac| {
                // "invoice" was never declared as a resource!
                ac.define_role("billing", PermissionRequest::one("invoice", "create"));
            });
        })
        .create()
        .boot()
        .await;

    assert!(result.is_err());
}

#[laravel::test]
async fn dynamic_access_control_full_lifecycle() -> laravel::Result<()> {
    let app = common::configure()
        .with_config(|config, _| {
            let tenant = config.section_mut::<OrganizationConfig>();
            tenant.dynamic_access_control_enabled = true;
            tenant.maximum_roles_per_organization = Some(2);
        })
        .with_services(|app| {
            app.organizations().access_control(|ac| {
                ac.resource("project", ["create", "share", "update", "delete"]);
            });
        })
        .create();

    app.scope(async || -> laravel::Result<()> {
        let owner = common::create_verified_user("Owner", "owner@example.com").await?;
        let alice = common::create_verified_user("Alice", "alice@example.com").await?;
        let outsider = common::create_verified_user("Outsider", "outsider@example.com").await?;

        let org = create!(Organization {
            name: "Acme",
            slug: "acme",
        })
        .await?;

        create!(Member {
            organization_id: org.id,
            user_id: owner.id.to_string(),
            role: "owner",
        })
        .await?;

        let roles = app.resolve::<RoleManager>().await;

        // Reserved role name rejected.
        let err = roles
            .create_role(
                &owner,
                org.id,
                "admin",
                PermissionRequest::one("project", "create"),
            )
            .await
            .unwrap_err();
        assert!(matches!(
            err.downcast_ref::<OrganizationError>(),
            Some(OrganizationError::ReservedRoleName(_))
        ));

        // Unknown permission rejected.
        let err = roles
            .create_role(
                &owner,
                org.id,
                "bad_role",
                PermissionRequest::one("project", "nuke"),
            )
            .await
            .unwrap_err();
        assert!(matches!(
            err.downcast_ref::<OrganizationError>(),
            Some(OrganizationError::UnknownPermission { .. })
        ));

        // Create a valid dynamic role.
        let editor = roles
            .create_role(
                &owner,
                org.id,
                "editor",
                PermissionRequest::new().allow("project", ["create", "update"]),
            )
            .await?;

        // Assign dynamic role to Alice and a pending invitation.
        let alice_member = create!(Member {
            organization_id: org.id,
            user_id: alice.id.to_string(),
            role: "member,editor",
        })
        .await?;

        let pending_inv = create!(Invitation {
            organization_id: org.id,
            email: "invitee@example.com",
            role: "editor",
            status: InvitationStatus::Pending,
            token_hash: "tok_hash_m2",
            inviter_id: owner.id.to_string(),
            expires_at: laravel::now() + 2.days(),
        })
        .await?;

        // Alice can create/update projects via dynamic role, but cannot delete.
        assert!(
            roles
                .has_permission(
                    &alice,
                    org.id,
                    PermissionRequest::new().allow("project", ["create", "update"])
                )
                .await?
        );
        assert!(
            !roles
                .has_permission(&alice, org.id, PermissionRequest::one("project", "delete"))
                .await?
        );

        // Outsider has no permission.
        assert!(
            !roles
                .has_permission(
                    &outsider,
                    org.id,
                    PermissionRequest::one("project", "create")
                )
                .await?
        );

        // Enforce maximum_roles_per_organization = 2.
        roles
            .create_role(&owner, org.id, "viewer", PermissionRequest::new())
            .await?;

        let err = roles
            .create_role(&owner, org.id, "third", PermissionRequest::new())
            .await
            .unwrap_err();
        assert!(matches!(
            err.downcast_ref::<OrganizationError>(),
            Some(OrganizationError::RoleLimitReached)
        ));

        // Rename "editor" -> "content_editor" and grant "share"; cascades to member & pending invitation.
        let updated = roles
            .update_role(
                &owner,
                org.id,
                editor.id,
                Some("content_editor"),
                Some(
                    PermissionRequest::new()
                        .allow("project", ["create", "update", "share"])
                        .into_map(),
                ),
            )
            .await?;
        assert_eq!(updated.role, "content_editor");

        let reloaded_member = Member::find_or_fail(alice_member.id).await?;
        assert_eq!(reloaded_member.roles(), vec!["member", "content_editor"]);

        let reloaded_inv = Invitation::find_or_fail(pending_inv.id).await?;
        assert_eq!(reloaded_inv.roles(), vec!["content_editor"]);

        assert!(
            roles
                .has_permission(&alice, org.id, PermissionRequest::one("project", "share"))
                .await?
        );

        // List & get roles.
        let all_roles = roles.list_roles(&owner, org.id).await?;
        assert_eq!(all_roles.len(), 2);
        let fetched = roles.get_role(&owner, org.id, "content_editor").await?;
        assert_eq!(fetched.id, editor.id);

        // Delete role revokes Alice's dynamic permissions.
        roles.delete_role(&owner, org.id, "content_editor").await?;
        assert!(
            !roles
                .has_permission(&alice, org.id, PermissionRequest::one("project", "share"))
                .await?
        );

        Ok(())
    })
    .await?;

    Ok(())
}

#[laravel::test(app = common::create_app)]
async fn dynamic_access_control_disabled_by_default(app: Application) -> laravel::Result<()> {
    let owner = common::create_verified_user("Owner", "owner2@example.com").await?;
    let org = create!(Organization {
        name: "Disabled Org",
        slug: "disabled-org",
    })
    .await?;
    create!(Member {
        organization_id: org.id,
        user_id: owner.id.to_string(),
        role: "owner",
    })
    .await?;

    let roles = app.resolve::<RoleManager>().await;
    let err = roles
        .create_role(&owner, org.id, "custom", PermissionRequest::new())
        .await
        .unwrap_err();
    assert!(matches!(
        err.downcast_ref::<OrganizationError>(),
        Some(OrganizationError::DynamicAccessControlDisabled)
    ));

    // Policy also denies when dynamic AC is disabled.
    assert!(!owner.can(OrganizationRolePolicy::create, &org).await?);

    Ok(())
}

#[laravel::input]
#[validate(authorize(OrganizationPolicy::update::<common::User>, route))]
pub struct RenameOrganization {
    #[validate(required, max_length(100))]
    pub name: String,
}

async fn rename_org_handler(
    organization: Organization,
    Valid(input): Valid<RenameOrganization>,
) -> Json<serde_json::Value> {
    Json(json!({ "slug": organization.slug, "new_name": input.name }))
}

#[laravel::test]
async fn policies_work_directly_and_via_validated_form_authorization() -> laravel::Result<()> {
    let app = common::configure()
        .with_routing(|routing, _| {
            routing.api(|route| {
                route.put("/orgs/{organization}", rename_org_handler);
            });
        })
        .create();

    let (admin, member_user, outsider) = app
        .scope(async || -> laravel::Result<_> {
            let owner = common::create_verified_user("Owner", "pol-owner@example.com").await?;
            let admin = common::create_verified_user("Admin", "pol-admin@example.com").await?;
            let member_user =
                common::create_verified_user("Member", "pol-member@example.com").await?;
            let outsider =
                common::create_verified_user("Outsider", "pol-outsider@example.com").await?;

            let org = create!(Organization {
                name: "Policy Org",
                slug: "policy-org",
            })
            .await?;

            let owner_member = create!(Member {
                organization_id: org.id,
                user_id: owner.id.to_string(),
                role: "owner",
            })
            .await?;
            create!(Member {
                organization_id: org.id,
                user_id: admin.id.to_string(),
                role: "admin",
            })
            .await?;
            let regular_member = create!(Member {
                organization_id: org.id,
                user_id: member_user.id.to_string(),
                role: "member",
            })
            .await?;

            // Direct user policy checks
            assert!(owner.can(OrganizationPolicy::delete, &org).await?);
            assert!(!admin.can(OrganizationPolicy::delete, &org).await?);
            assert!(admin.can(OrganizationPolicy::update, &org).await?);
            assert!(!member_user.can(OrganizationPolicy::update, &org).await?);
            assert!(member_user.can(OrganizationPolicy::view, &org).await?);
            assert!(!outsider.can(OrganizationPolicy::view, &org).await?);

            // Direct Member #[policy] checks
            assert!(
                owner_member
                    .can(MemberAccessPolicy::delete_organization, ())
                    .await?
            );
            assert!(
                !regular_member
                    .can(MemberAccessPolicy::update_organization, ())
                    .await?
            );

            Ok((admin, member_user, outsider))
        })
        .await?;

    // HTTP route with #[validate(authorize(OrganizationPolicy::update, route))]
    // 1) Outsider receives 404 (deny_as_not_found — hides tenant existence!)
    app.put("/api/orgs/policy-org")
        .acting_as(&outsider)
        .json(json!({ "name": "Hacked" }))
        .await
        .assert_not_found();

    // 2) Regular member receives 403 (forbidden)
    app.put("/api/orgs/policy-org")
        .acting_as(&member_user)
        .json(json!({ "name": "No Perms" }))
        .await
        .assert_forbidden();

    // 3) Admin succeeds
    app.put("/api/orgs/policy-org")
        .acting_as(&admin)
        .json(json!({ "name": "Renamed By Admin" }))
        .await
        .assert_ok()
        .assert_json_path("new_name", "Renamed By Admin");

    Ok(())
}

struct ExtendedAuthorizer;

impl OrganizationAuthorizer for ExtendedAuthorizer {
    async fn authorize(
        &self,
        member: &Member,
        action: OrganizationAction,
    ) -> laravel::Result<Access> {
        // Extend default behavior: allow static "billing" role to update organization settings.
        if action == OrganizationAction::OrganizationUpdate && member.has_role("billing") {
            return Ok(Access::allow());
        }

        // Override default admin behavior: only owners may delete teams.
        if action == OrganizationAction::TeamDelete && !member.is_owner() {
            return Ok(Access::deny("Only organization owners may delete teams."));
        }

        // Delegate everything else to default owner/admin rules.
        DefaultOrganizationAuthorizer
            .authorize(member, action)
            .await
    }
}

#[laravel::test]
async fn custom_organization_authorizer_overrides_and_extends_defaults() -> laravel::Result<()> {
    let app = common::configure()
        .with_config(|config, _| {
            config.section_mut::<OrganizationConfig>().teams_enabled = true;
        })
        .with_services(|app| {
            app.organizations()
                .static_roles(["billing"])
                .authorizer(ExtendedAuthorizer);
        })
        .create();

    app.scope(async || -> laravel::Result<()> {
        let owner = common::create_verified_user("Owner", "ext-owner@example.com").await?;
        let admin = common::create_verified_user("Admin", "ext-admin@example.com").await?;
        let billing = common::create_verified_user("Billing", "ext-billing@example.com").await?;

        let orgs = app.resolve::<OrganizationManager>().await;
        let members = app.resolve::<MemberManager>().await;
        let teams = app.resolve::<TeamManager>().await;

        let (org, _) = orgs
            .create(&owner, CreateOrganizationInput::new("Ext Org", "ext-org"))
            .await?;

        members
            .add_member(org.id, AddMemberInput::new(admin.id.to_string(), "admin"))
            .await?;
        members
            .add_member(
                org.id,
                AddMemberInput::new(billing.id.to_string(), "billing"),
            )
            .await?;

        // Billing role can now update org via both OrganizationPolicy AND OrganizationManager!
        assert!(billing.can(OrganizationPolicy::update, &org).await?);
        assert!(!billing.can(OrganizationPolicy::delete, &org).await?);
        let updated = orgs
            .update(
                &billing,
                org.id,
                UpdateOrganizationInput::new().name("Billing Updated"),
            )
            .await?;
        assert_eq!(updated.name, "Billing Updated");

        // Admin can still create teams (inherited from DefaultOrganizationAuthorizer),
        // but CANNOT delete teams due to our override!
        let team = teams.create_team(&admin, org.id, "Ops").await?;
        assert!(!admin.can(TeamPolicy::delete, &team).await?);
        let err = teams.remove_team(&admin, team.id).await.unwrap_err();
        assert!(matches!(
            err.downcast_ref::<OrganizationError>(),
            Some(OrganizationError::InsufficientPermissions)
        ));

        // Owner still retains full privileges and deletes the team cleanly.
        assert!(owner.can(TeamPolicy::delete, &team).await?);
        teams.remove_team(&owner, team.id).await?;

        Ok(())
    })
    .await
}

#[laravel::test]
async fn authorize_with_closure_works_without_box_pin() -> laravel::Result<()> {
    let app = common::configure()
        .with_services(|app| {
            app.organizations()
                .static_roles(["billing"])
                .authorize_with(async |member, action| {
                    if action == OrganizationAction::OrganizationUpdate
                        && member.has_role("billing")
                    {
                        return Ok(Access::allow());
                    }
                    DefaultOrganizationAuthorizer
                        .authorize(&member, action)
                        .await
                });
        })
        .create();

    app.scope(async || -> laravel::Result<()> {
        let owner = common::create_verified_user("Owner", "cw-owner@example.com").await?;
        let billing = common::create_verified_user("Billing", "cw-billing@example.com").await?;

        let orgs = app.resolve::<OrganizationManager>().await;
        let members = app.resolve::<MemberManager>().await;

        let (org, _) = orgs
            .create(
                &owner,
                CreateOrganizationInput::new("Closure Org", "closure-org"),
            )
            .await?;
        members
            .add_member(
                org.id,
                AddMemberInput::new(billing.id.to_string(), "billing"),
            )
            .await?;

        assert!(billing.can(OrganizationPolicy::update, &org).await?);
        assert!(!billing.can(OrganizationPolicy::delete, &org).await?);
        assert!(owner.can(OrganizationPolicy::delete, &org).await?);

        Ok(())
    })
    .await
}
