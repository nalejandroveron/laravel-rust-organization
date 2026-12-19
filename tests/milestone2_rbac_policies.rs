mod common;

use laravel::auth::{Access, policy};
use laravel::model::create;
use laravel::prelude::*;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use laravel_rust_organization::{
    AccessControl, AddMemberInput, CreateOrganizationInput, Invitation, InvitationStatus, Member,
    MemberManager, Organization, OrganizationAction, OrganizationConfig, OrganizationError,
    OrganizationManager, OrganizationPolicy, OrganizationRolePolicy, OrganizationUser,
    PermissionRequest, RegistersOrganizations, RoleManager, TeamManager, TeamPolicy,
    UpdateOrganizationInput, authorize_member_action,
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
            user_id: owner.organization_user_id(),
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
            user_id: alice.organization_user_id(),
            role: "member,editor",
        })
        .await?;

        let pending_inv = create!(Invitation {
            organization_id: org.id,
            email: "invitee@example.com",
            role: "editor",
            status: InvitationStatus::Pending,
            token_hash: "tok_hash_m2",
            inviter_id: Some(owner.organization_user_id()),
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

        // Paginate & get roles.
        let all_roles = roles.paginate_roles(&owner, org.id, 10, Some(1)).await?;
        assert_eq!(all_roles.total(), 2);
        let fetched = roles.get_role(&owner, org.id, "content_editor").await?;
        assert_eq!(fetched.id, editor.id);

        // Deleting a role while assigned to a member fails with RoleInUse.
        let err = roles
            .delete_role(&owner, org.id, "content_editor")
            .await
            .unwrap_err();
        assert!(matches!(
            err.downcast_ref::<OrganizationError>(),
            Some(OrganizationError::RoleInUse(name)) if name == "content_editor"
        ));

        // Remove the role from Alice; deletion still fails because the pending invitation uses it.
        let members = app.resolve::<MemberManager>().await;
        members
            .update_member_role(&owner, org.id, alice_member.id, vec!["member".to_owned()])
            .await?;
        let err = roles
            .delete_role(&owner, org.id, "content_editor")
            .await
            .unwrap_err();
        assert!(matches!(
            err.downcast_ref::<OrganizationError>(),
            Some(OrganizationError::RoleInUse(name)) if name == "content_editor"
        ));

        // Cancel the pending invitation -> now deletion succeeds and Alice lacks the permission.
        let mut inv_to_cancel = Invitation::find_or_fail(pending_inv.id).await?;
        laravel::model::update!(inv_to_cancel {
            status: InvitationStatus::Canceled,
        })
        .await?;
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
        user_id: owner.organization_user_id(),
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
                user_id: owner.organization_user_id(),
                role: "owner",
            })
            .await?;
            create!(Member {
                organization_id: org.id,
                user_id: admin.organization_user_id(),
                role: "admin",
            })
            .await?;
            let regular_member = create!(Member {
                organization_id: org.id,
                user_id: member_user.organization_user_id(),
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

            // Direct Member permission / action checks
            assert!(
                authorize_member_action(&owner_member, OrganizationAction::OrganizationDelete)
                    .await?
                    .allowed()
            );
            assert!(
                !regular_member
                    .has_permission("organization", "update")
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

#[laravel::test]
async fn access_control_customizations_govern_policies_services_and_member_helpers()
-> laravel::Result<()> {
    let app = common::configure()
        .with_config(|config, _| {
            config.section_mut::<OrganizationConfig>().teams_enabled = true;
        })
        .with_services(|app| {
            app.organizations().access_control(|ac| {
                // Extend default roles: let "billing" update organization settings.
                ac.define_role("billing", PermissionRequest::one("organization", "update"))
                    // Tighten default admin behavior: only owners may delete teams.
                    .revoke_from_role("admin", PermissionRequest::one("team", "delete"));
            });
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

        let admin_member = members
            .add_member(org.id, AddMemberInput::new(admin.id, "admin"))
            .await?;
        let billing_member = members
            .add_member(
                org.id,
                AddMemberInput::new(billing.id, "billing"),
            )
            .await?;

        // Single source of truth: policies, Member::has_permission, and managers all agree.
        assert!(billing.can(OrganizationPolicy::update, &org).await?);
        assert!(
            billing_member
                .has_permission("organization", "update")
                .await?
        );
        assert!(!billing.can(OrganizationPolicy::delete, &org).await?);
        let updated = orgs
            .update(
                &billing,
                org.id,
                UpdateOrganizationInput::new().name("Billing Updated"),
            )
            .await?;
        assert_eq!(updated.name, "Billing Updated");

        // Admin retains team:create, but CANNOT delete teams across policy, helper, or manager.
        let team = teams.create_team(&admin, org.id, "Ops").await?;
        assert!(!admin.can(TeamPolicy::delete, &team).await?);
        assert!(!admin_member.has_permission("team", "delete").await?);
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

struct AppOrganizationPolicy;

#[policy]
impl AppOrganizationPolicy {
    pub async fn update(user: &common::User, org: &Organization) -> laravel::Result<Access> {
        let access = OrganizationPolicy::update(user, org).await?;
        if !access.allowed() {
            return Ok(access);
        }

        let frozen = org
            .metadata
            .as_ref()
            .and_then(|meta| meta.get("frozen"))
            .and_then(|val| val.as_bool())
            .unwrap_or(false);
        if frozen {
            return Ok(Access::deny("Frozen organizations cannot be modified."));
        }

        Ok(Access::allow())
    }
}

#[laravel::test]
async fn custom_laravel_policy_refines_static_rbac_with_contextual_rules() -> laravel::Result<()> {
    let app = common::configure()
        .with_services(|app| {
            app.organizations().access_control(|ac| {
                ac.define_role("billing", PermissionRequest::one("organization", "update"));
            });
        })
        .create();

    app.scope(async || -> laravel::Result<()> {
        let owner = common::create_verified_user("Owner", "refine-owner@example.com").await?;
        let billing = common::create_verified_user("Billing", "refine-billing@example.com").await?;
        let outsider =
            common::create_verified_user("Outsider", "refine-outsider@example.com").await?;

        let orgs = app.resolve::<OrganizationManager>().await;
        let members = app.resolve::<MemberManager>().await;

        let (active_org, _) = orgs
            .create(
                &owner,
                CreateOrganizationInput::new("Active Org", "active-org"),
            )
            .await?;
        let (frozen_org, _) = orgs
            .create(
                &owner,
                CreateOrganizationInput::new("Frozen Org", "frozen-org")
                    .metadata(json!({ "frozen": true })),
            )
            .await?;
        members
            .add_member(
                active_org.id,
                AddMemberInput::new(billing.id, "billing"),
            )
            .await?;
        members
            .add_member(
                frozen_org.id,
                AddMemberInput::new(billing.id, "billing"),
            )
            .await?;

        // Static RBAC grants billing access on the active org.
        assert!(
            billing
                .can(AppOrganizationPolicy::update, &active_org)
                .await?
        );
        // Contextual policy refinement blocks both billing and owner on the frozen org.
        assert!(
            !billing
                .can(AppOrganizationPolicy::update, &frozen_org)
                .await?
        );
        assert!(
            !owner
                .can(AppOrganizationPolicy::update, &frozen_org)
                .await?
        );
        // Non-member still gets 404 from OrganizationPolicy::update.
        let outsider_access = AppOrganizationPolicy::update(&outsider, &active_org).await?;
        assert_eq!(outsider_access, Access::deny_as_not_found());

        Ok(())
    })
    .await
}
