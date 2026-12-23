#![allow(missing_docs)]

mod common;

use std::sync::{Arc, Mutex};

use laravel::event::Event;
use laravel::mail;
use laravel::routing::Params;
use laravel::testing::prelude::*;
use laravel_rust_organization::events::InvitationCreated;
use laravel_rust_organization::{
    CreateInvitationInput, CreateOrganizationInput, InvitationManager, OrganizationInvitationEmail,
    OrganizationManager, RegistersOrganizations,
};

#[laravel_rust_organization::page(accept_invitation)]
async fn show_invitation(Params(token): Params<String>) -> String {
    format!("accept:{token}")
}

#[laravel::test]
async fn marked_accept_invitation_page_generates_path_url_and_renders_email() -> laravel::Result<()>
{
    let seen_event_url: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let seen_event_url_listener = Arc::clone(&seen_event_url);

    let app = common::configure()
        .with_envs([("APP_URL", "https://acme.test")])
        .with_services(|app| {
            // Integration tests compile under their file crate name rather than `"app"`.
            // Calling discover twice also verifies idempotency.
            app.organizations()
                .discover(env!("CARGO_CRATE_NAME"))
                .discover(env!("CARGO_CRATE_NAME"));
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/invitations/{token}", show_invitation);
            });
        })
        .with_events(|events, _| {
            events.listen(move |event: Event<InvitationCreated>| {
                let slot = Arc::clone(&seen_event_url_listener);
                async move {
                    *slot.lock().unwrap() = event.url.clone();
                    Ok(())
                }
            });
        })
        .create();

    let created_token = app
        .scope(async || -> laravel::Result<String> {
            let mailer = mail::fake();
            let owner = common::create_verified_user("Owner", "page-owner@example.com").await?;

            let orgs = app.resolve::<OrganizationManager>().await;
            let invitations = app.resolve::<InvitationManager>().await;

            let (org, _) = orgs
                .create(
                    &owner,
                    CreateOrganizationInput::new("Acme Labs", "acme-labs"),
                )
                .await?;

            let created = invitations
                .invite(
                    &owner,
                    org.id,
                    CreateInvitationInput::new("invitee@example.com").role("admin"),
                )
                .await?;

            let expected_url = format!("https://acme.test/invitations/{}", created.token);
            assert_eq!(
                seen_event_url.lock().unwrap().as_deref(),
                Some(expected_url.as_str())
            );

            let queued = mailer.queued::<OrganizationInvitationEmail>();
            assert_eq!(queued.len(), 1);
            assert_eq!(
                queued[0].mailable().url.as_deref(),
                Some(expected_url.as_str())
            );

            let rendered = mail::render(queued[0].mailable().clone())?;
            let html = rendered.html().expect("HTML body");
            let text = rendered.text().expect("plain text body");
            assert!(
                html.contains(&format!(r#"href="{expected_url}""#)),
                "{html}"
            );
            assert!(
                text.contains(&format!("Accept invitation: {expected_url}")),
                "{text}"
            );

            Ok(created.token)
        })
        .await?;

    // Verify the generated route actually resolves to the marked handler.
    let response = app.get(format!("/invitations/{created_token}")).await;
    response.assert_ok();
    assert_eq!(response.text(), format!("accept:{created_token}"));

    Ok(())
}

#[laravel::test]
async fn marked_accept_invitation_page_falls_back_to_query_param_when_route_has_no_token_segment()
-> laravel::Result<()> {
    let app = common::configure()
        .with_envs([("APP_URL", "https://acme.test")])
        .with_services(|app| {
            app.organizations().discover(env!("CARGO_CRATE_NAME"));
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/invitations/accept", show_invitation);
            });
        })
        .create();

    app.scope(async || -> laravel::Result<()> {
        let mailer = mail::fake();
        let owner = common::create_verified_user("Owner", "query-owner@example.com").await?;

        let orgs = app.resolve::<OrganizationManager>().await;
        let invitations = app.resolve::<InvitationManager>().await;

        let (org, _) = orgs
            .create(
                &owner,
                CreateOrganizationInput::new("Query Org", "query-org"),
            )
            .await?;

        let created = invitations
            .invite(
                &owner,
                org.id,
                CreateInvitationInput::new("query-guest@example.com"),
            )
            .await?;

        let expected_url = format!(
            "https://acme.test/invitations/accept?token={}",
            created.token
        );
        let queued = mailer.queued::<OrganizationInvitationEmail>();
        assert_eq!(queued.len(), 1);
        assert_eq!(
            queued[0].mailable().url.as_deref(),
            Some(expected_url.as_str())
        );

        Ok(())
    })
    .await
}

#[laravel::test]
async fn explicit_invitation_url_overrides_marked_page() -> laravel::Result<()> {
    let app = common::configure()
        .with_envs([("APP_URL", "https://acme.test")])
        .with_services(|app| {
            app.organizations()
                .discover(env!("CARGO_CRATE_NAME"))
                .invitation_url(|org, _inv, token| {
                    format!("https://spa.acme.test/{}/join/{token}", org.slug)
                });
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/invitations/{token}", show_invitation);
            });
        })
        .create();

    app.scope(async || -> laravel::Result<()> {
        let mailer = mail::fake();
        let owner = common::create_verified_user("Owner", "override-owner@example.com").await?;

        let orgs = app.resolve::<OrganizationManager>().await;
        let invitations = app.resolve::<InvitationManager>().await;

        let (org, _) = orgs
            .create(
                &owner,
                CreateOrganizationInput::new("Override Org", "override-org"),
            )
            .await?;

        let created = invitations
            .invite(
                &owner,
                org.id,
                CreateInvitationInput::new("override-guest@example.com"),
            )
            .await?;

        let expected_url = format!("https://spa.acme.test/override-org/join/{}", created.token);
        let queued = mailer.queued::<OrganizationInvitationEmail>();
        assert_eq!(queued.len(), 1);
        assert_eq!(
            queued[0].mailable().url.as_deref(),
            Some(expected_url.as_str())
        );

        Ok(())
    })
    .await
}

#[laravel::test]
async fn boot_fails_when_marked_page_has_no_registered_route() {
    let app = common::configure()
        .with_services(|app| {
            app.organizations().discover(env!("CARGO_CRATE_NAME"));
        })
        .create();

    let err = app.boot().await.unwrap_err();
    let message = format!("{err:#}");
    assert!(
        message.contains("#[laravel_rust_organization::page(accept_invitation)]"),
        "{message}"
    );
    assert!(message.contains("show_invitation"), "{message}");
}

#[laravel::test]
async fn boot_fails_when_marked_page_route_requires_unknown_parameters() {
    let app = common::configure()
        .with_services(|app| {
            app.organizations().discover(env!("CARGO_CRATE_NAME"));
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/orgs/{org}/invitations/{token}", show_invitation);
            });
        })
        .create();

    let err = app.boot().await.unwrap_err();
    let message = format!("{err:#}");
    assert!(
        message.contains("#[laravel_rust_organization::page(accept_invitation)]"),
        "{message}"
    );
    assert!(message.contains("org"), "{message}");
}

async fn conflicting_first() -> &'static str {
    "first"
}

async fn conflicting_second() -> &'static str {
    "second"
}

laravel_rust_organization::__inventory::submit! {
    laravel_rust_organization::__Page {
        crate_name: "conflicting_org_pages",
        register: |orgs| {
            orgs.__page(
                laravel_rust_organization::__PageKind::AcceptInvitation,
                conflicting_first,
                "tests/invitation_page.rs:first",
            );
        },
    }
}

laravel_rust_organization::__inventory::submit! {
    laravel_rust_organization::__Page {
        crate_name: "conflicting_org_pages",
        register: |orgs| {
            orgs.__page(
                laravel_rust_organization::__PageKind::AcceptInvitation,
                conflicting_second,
                "tests/invitation_page.rs:second",
            );
        },
    }
}

#[laravel::test]
async fn boot_fails_when_two_handlers_are_marked_accept_invitation() {
    let app = common::configure()
        .with_services(|app| {
            app.organizations().discover("conflicting_org_pages");
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/first/{token}", conflicting_first);
                route.get("/second/{token}", conflicting_second);
            });
        })
        .create();

    let err = app.boot().await.unwrap_err();
    let message = format!("{err:#}");
    assert!(message.contains("conflicting_first"), "{message}");
    assert!(message.contains("conflicting_second"), "{message}");
    assert!(
        message.contains("are both marked `#[laravel_rust_organization::page(accept_invitation)]`"),
        "{message}"
    );
}
