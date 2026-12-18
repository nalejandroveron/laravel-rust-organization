mod common;

use std::sync::{Arc, Mutex};

use laravel::event::Event;
use laravel::testing::prelude::*;
use laravel_rust_organization::events::{
    MemberRoleUpdated, OrganizationCreated, OrganizationDeleted,
};
use laravel_rust_organization::{
    AddMemberInput, CreateOrganizationInput, ListMembersQuery, Member, MemberManager,
    OrganizationConfig, OrganizationError, OrganizationManager, RegistersOrganizations,
    UpdateOrganizationInput,
};
use serde_json::json;

#[laravel::test(app = common::create_app)]
async fn organization_crud_and_slug_validation(app: Application) -> laravel::Result<()> {
    let owner = common::create_verified_user("Owner", "m3-owner@example.com").await?;
    let admin = common::create_verified_user("Admin", "m3-admin@example.com").await?;
    let regular = common::create_verified_user("Regular", "m3-reg@example.com").await?;
    let outsider = common::create_verified_user("Outsider", "m3-out@example.com").await?;

    let orgs = app.resolve::<OrganizationManager>().await;
    let members = app.resolve::<MemberManager>().await;

    assert!(orgs.check_slug("acme-corp").await?);
    assert!(orgs.check_slug("bad--slug").await.is_err());

    let (org, creator_member) = orgs
        .create(
            &owner,
            CreateOrganizationInput::new("Acme Corp", "Acme-Corp")
                .logo("https://acme.test/logo.png")
                .metadata(json!({ "tier": "enterprise" })),
        )
        .await?;

    assert_eq!(org.slug, "acme-corp");
    assert_eq!(creator_member.role, "owner");
    assert!(!orgs.check_slug("acme-corp").await?);

    // Duplicate slug rejected with SlugTaken.
    let err = orgs
        .create(&owner, CreateOrganizationInput::new("Dup", "acme-corp"))
        .await
        .unwrap_err();
    assert!(matches!(
        err.downcast_ref::<OrganizationError>(),
        Some(OrganizationError::SlugTaken(_))
    ));

    // Add admin & regular member.
    members
        .add_member(org.id, AddMemberInput::new(admin.id.to_string(), "admin"))
        .await?;
    members
        .add_member(
            org.id,
            AddMemberInput::new(regular.id.to_string(), "member"),
        )
        .await?;

    // Member can fetch org; outsider gets OrganizationNotFound.
    let fetched = orgs.get(&regular, "acme-corp").await?;
    assert_eq!(fetched.id, org.id);

    let err = orgs.get(&outsider, org.id).await.unwrap_err();
    assert!(matches!(
        err.downcast_ref::<OrganizationError>(),
        Some(OrganizationError::OrganizationNotFound)
    ));

    // list_for_user returns owner's organizations.
    let user_orgs = orgs.list_for_user(&owner).await?;
    assert_eq!(user_orgs.len(), 1);

    // Regular member cannot update; admin can update.
    let err = orgs
        .update(
            &regular,
            org.id,
            UpdateOrganizationInput::new().name("Nope"),
        )
        .await
        .unwrap_err();
    assert!(matches!(
        err.downcast_ref::<OrganizationError>(),
        Some(OrganizationError::InsufficientPermissions)
    ));

    let updated = orgs
        .update(
            &admin,
            org.id,
            UpdateOrganizationInput::new()
                .name("Acme Labs")
                .slug("acme-labs"),
        )
        .await?;
    assert_eq!(updated.name, "Acme Labs");
    assert_eq!(updated.slug, "acme-labs");

    // Admin cannot delete; owner can delete (and members cascade).
    let err = orgs.delete(&admin, org.id).await.unwrap_err();
    assert!(matches!(
        err.downcast_ref::<OrganizationError>(),
        Some(OrganizationError::InsufficientPermissions)
    ));

    orgs.delete(&owner, org.id).await?;
    assert_eq!(
        Member::query()
            .filter(Member::organization_id.eq(org.id))
            .count()
            .await?,
        0
    );

    Ok(())
}

#[laravel::test(app = common::create_app)]
async fn member_role_escalation_and_last_owner_invariants(app: Application) -> laravel::Result<()> {
    let owner = common::create_verified_user("Owner", "inv-owner@example.com").await?;
    let admin = common::create_verified_user("Admin", "inv-admin@example.com").await?;
    let bob = common::create_verified_user("Bob", "inv-bob@example.com").await?;

    let orgs = app.resolve::<OrganizationManager>().await;
    let members = app.resolve::<MemberManager>().await;

    let (org, owner_member) = orgs
        .create(
            &owner,
            CreateOrganizationInput::new("Guard Org", "guard-org"),
        )
        .await?;
    let admin_member = members
        .add_member(org.id, AddMemberInput::new(admin.id.to_string(), "admin"))
        .await?;
    let bob_member = members
        .add_member(org.id, AddMemberInput::new(bob.id.to_string(), "member"))
        .await?;

    // Admin cannot promote Bob to owner.
    let err = members
        .update_member_role(&admin, org.id, bob_member.id, vec!["owner".to_owned()])
        .await
        .unwrap_err();
    assert!(matches!(
        err.downcast_ref::<OrganizationError>(),
        Some(OrganizationError::OwnerRoleEscalationDenied)
    ));

    // Admin cannot remove owner.
    let err = members
        .remove_member(&admin, org.id, owner_member.id)
        .await
        .unwrap_err();
    assert!(matches!(
        err.downcast_ref::<OrganizationError>(),
        Some(OrganizationError::OwnerRoleEscalationDenied)
    ));

    // Last owner cannot be demoted or leave.
    let err = members
        .update_member_role(&owner, org.id, owner_member.id, vec!["admin".to_owned()])
        .await
        .unwrap_err();
    assert!(matches!(
        err.downcast_ref::<OrganizationError>(),
        Some(OrganizationError::LastOwnerCannotBeRemoved)
    ));

    let err = members.leave(&owner, org.id).await.unwrap_err();
    assert!(matches!(
        err.downcast_ref::<OrganizationError>(),
        Some(OrganizationError::LastOwnerCannotBeRemoved)
    ));

    // Owner promotes admin -> owner; now original owner CAN leave.
    let promoted = members
        .update_member_role(
            &owner,
            org.id,
            admin_member.id,
            vec!["owner".to_owned(), "admin".to_owned()],
        )
        .await?;
    assert!(promoted.is_owner());
    assert_eq!(promoted.roles(), vec!["owner", "admin"]);

    members.leave(&owner, org.id).await?;
    assert!(members.get_member(&owner, org.id).await.is_err());

    // Pagination + role filter check.
    let only_owners = members
        .list(
            &admin,
            org.id,
            ListMembersQuery {
                role_filter: Some("owner".to_owned()),
                ..Default::default()
            },
        )
        .await?;
    assert_eq!(only_owners.total, 1);
    assert_eq!(only_owners.members[0].user_id, admin.id.to_string());

    // remove_user_from_all cleans up Bob.
    let removed_count = members.remove_user_from_all(&bob.id.to_string()).await?;
    assert_eq!(removed_count, 1);

    Ok(())
}

#[laravel::test]
async fn hooks_dynamic_limits_and_events_work_together() -> laravel::Result<()> {
    let seen_events = Arc::new(Mutex::new(Vec::<String>::new()));
    let ev_created = seen_events.clone();
    let ev_role = seen_events.clone();
    let ev_deleted = seen_events.clone();

    let app = common::configure()
        .with_config(|config, _| {
            config.section_mut::<OrganizationConfig>().membership_limit = Some(2);
        })
        .with_services(|app| {
            app.organizations()
                // Reject orgs whose name contains "forbidden" and stamp metadata on others.
                .before_create_organization(|input, _user_id| {
                    Box::pin(async move {
                        if input.name.contains("forbidden") {
                            return Err(OrganizationError::HookRejected(
                                "Forbidden organization name".to_owned(),
                            )
                            .into());
                        }
                        input.metadata = Some(json!({ "stamped_by_hook": true }));
                        Ok(())
                    })
                })
                // Dynamic organization limit: max 1 org per user.
                .organization_limit(|_user_id| async { Ok(Some(1)) });
        })
        .with_events(move |events, _| {
            let ev_created = ev_created.clone();
            events.listen(move |event: Event<OrganizationCreated>| {
                let ev_created = ev_created.clone();
                async move {
                    ev_created
                        .lock()
                        .unwrap()
                        .push(format!("created:{}", event.organization.slug));
                    Ok(())
                }
            });

            let ev_role = ev_role.clone();
            events.listen(move |event: Event<MemberRoleUpdated>| {
                let ev_role = ev_role.clone();
                async move {
                    ev_role.lock().unwrap().push(format!(
                        "role:{}->{}",
                        event.previous_role, event.member.role
                    ));
                    Ok(())
                }
            });

            let ev_deleted = ev_deleted.clone();
            events.listen(move |event: Event<OrganizationDeleted>| {
                let ev_deleted = ev_deleted.clone();
                async move {
                    ev_deleted
                        .lock()
                        .unwrap()
                        .push(format!("deleted:{}", event.organization.slug));
                    Ok(())
                }
            });
        })
        .create();

    app.scope(async || -> laravel::Result<()> {
        let owner = common::create_verified_user("Owner", "hk-owner@example.com").await?;
        let u2 = common::create_verified_user("U2", "hk-u2@example.com").await?;
        let u3 = common::create_verified_user("U3", "hk-u3@example.com").await?;

        let orgs = app.resolve::<OrganizationManager>().await;
        let members = app.resolve::<MemberManager>().await;

        // Hook aborts forbidden name.
        let err = orgs
            .create(
                &owner,
                CreateOrganizationInput::new("a forbidden org", "forb"),
            )
            .await
            .unwrap_err();
        assert!(matches!(
            err.downcast_ref::<OrganizationError>(),
            Some(OrganizationError::HookRejected(_))
        ));

        // Hook stamps metadata on valid org.
        let (org, _) = orgs
            .create(&owner, CreateOrganizationInput::new("Alpha", "alpha"))
            .await?;
        assert_eq!(org.metadata, Some(json!({ "stamped_by_hook": true })));

        // Dynamic organization_limit blocks 2nd org.
        let err = orgs
            .create(&owner, CreateOrganizationInput::new("Beta", "beta"))
            .await
            .unwrap_err();
        assert!(matches!(
            err.downcast_ref::<OrganizationError>(),
            Some(OrganizationError::OrganizationLimitReached)
        ));

        // Membership limit = 2: 2nd member allowed, 3rd blocked.
        let m2 = members
            .add_member(org.id, AddMemberInput::new(u2.id.to_string(), "member"))
            .await?;
        let err = members
            .add_member(org.id, AddMemberInput::new(u3.id.to_string(), "member"))
            .await
            .unwrap_err();
        assert!(matches!(
            err.downcast_ref::<OrganizationError>(),
            Some(OrganizationError::MembershipLimitReached)
        ));

        members
            .update_member_role(&owner, org.id, m2.id, vec!["admin".to_owned()])
            .await?;

        orgs.delete(&owner, org.id).await?;

        Ok(())
    })
    .await?;

    let recorded = seen_events.lock().unwrap().clone();
    assert_eq!(
        recorded,
        vec![
            "created:alpha".to_owned(),
            "role:member->admin".to_owned(),
            "deleted:alpha".to_owned(),
        ]
    );

    Ok(())
}
