#![allow(missing_docs)]

mod common;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use laravel::lang;
use laravel::mail;
use laravel::testing::prelude::*;
use laravel_rust_organization::{
    CreateInvitationInput, CreateOrganizationInput, InvitationManager, OrganizationError,
    OrganizationInvitationEmail, OrganizationManager, RegistersOrganizations,
};
use serde_json::{Map, Value, json};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempAppRoot {
    path: PathBuf,
}

impl TempAppRoot {
    fn new(name: &str, files: &[(&str, &str)]) -> Self {
        let id = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "laravel-rust-organization-i18n-{}-{}-{id}",
            std::process::id(),
            name
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("create temp test root");
        for (rel, content) in files {
            let file_path = path.join(rel);
            if let Some(parent) = file_path.parent() {
                std::fs::create_dir_all(parent).expect("create parent dir");
            }
            std::fs::write(&file_path, content).expect("write fixture file");
        }
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempAppRoot {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn configure_at(root: &Path) -> laravel::foundation::ApplicationBuilder {
    common::configure().for_testing(root)
}

#[tokio::test]
async fn english_translated_messages_match_display_for_all_error_variants() {
    let root = TempAppRoot::new("english-errors", &[]);
    let app = configure_at(root.path()).create();

    app.scope(async || {
        let variants: Vec<OrganizationError> = vec![
            OrganizationError::Unauthenticated,
            OrganizationError::OrganizationLimitReached,
            OrganizationError::SlugTaken("acme".into()),
            OrganizationError::InvalidSlug("bad slug".into()),
            OrganizationError::OrganizationNotFound,
            OrganizationError::NoActiveOrganization,
            OrganizationError::NotAMember,
            OrganizationError::MemberNotFound,
            OrganizationError::AlreadyAMember,
            OrganizationError::MembershipLimitReached,
            OrganizationError::InsufficientPermissions,
            OrganizationError::LastOwnerCannotBeRemoved,
            OrganizationError::OwnerRoleEscalationDenied,
            OrganizationError::UnknownRole("ghost".into()),
            OrganizationError::RoleAlreadyExists("billing".into()),
            OrganizationError::ReservedRoleName("owner".into()),
            OrganizationError::RoleNotFound("billing".into()),
            OrganizationError::RoleInUse("billing".into()),
            OrganizationError::UnknownPermission {
                resource: "invoice".into(),
                action: "void".into(),
            },
            OrganizationError::DynamicAccessControlDisabled,
            OrganizationError::RoleLimitReached,
            OrganizationError::InvitationNotFound,
            OrganizationError::InvitationAlreadyExists("a@b.com".into()),
            OrganizationError::InvitationExpired,
            OrganizationError::InvitationNotPending,
            OrganizationError::InvitationEmailMismatch,
            OrganizationError::InvitationLimitReached,
            OrganizationError::EmailVerificationRequired,
            OrganizationError::TeamsDisabled,
            OrganizationError::TeamNotFound,
            OrganizationError::TeamLimitReached,
            OrganizationError::TeamMemberLimitReached,
            OrganizationError::CannotRemoveLastTeam,
            OrganizationError::AlreadyATeamMember,
            OrganizationError::TeamMemberNotFound,
            OrganizationError::FeatureInactive("ai".into()),
            OrganizationError::InvalidUserId("expected u64".into()),
        ];

        for err in &variants {
            assert_eq!(err.translated_message(), err.to_string(), "for {err:?}");
        }
    })
    .await;
}

#[tokio::test]
async fn bundled_spanish_translations_apply_to_errors_and_app_overrides_win() {
    let root = TempAppRoot::new(
        "spanish-errors",
        &[(
            "lang/es.json",
            r#"{
                "Organization not found.": "No pudimos encontrar esa organización.",
                "Teams are disabled.": ""
            }"#,
        )],
    );

    let app = configure_at(root.path())
        .with_routing(|routing, _| {
            routing.api(|route| {
                route.get("/missing-org", async || -> laravel::Result<&'static str> {
                    lang::set_locale("es");
                    Err(OrganizationError::OrganizationNotFound.into())
                });
                route.get(
                    "/teams-disabled",
                    async || -> laravel::Result<&'static str> {
                        lang::set_locale("es");
                        Err(OrganizationError::TeamsDisabled.into())
                    },
                );
                route.get(
                    "/unknown-permission",
                    async || -> laravel::Result<&'static str> {
                        lang::set_locale("es");
                        Err(OrganizationError::UnknownPermission {
                            resource: "invoice".into(),
                            action: "void".into(),
                        }
                        .into())
                    },
                );
            });
        })
        .create();

    // App translation overrides bundled package translation.
    app.get("/api/missing-org")
        .header("accept", "application/json")
        .await
        .assert_status(404)
        .assert_json(json!({
            "error": "organization_not_found",
            "message": "No pudimos encontrar esa organización."
        }));

    // Empty string in app's lang/es.json falls back to bundled package Spanish translation.
    app.get("/api/teams-disabled")
        .header("accept", "application/json")
        .await
        .assert_status(403)
        .assert_json(json!({
            "error": "teams_disabled",
            "message": "Los equipos están deshabilitados."
        }));

    // Named placeholders (`:resource::action`) interpolate properly in Spanish.
    app.get("/api/unknown-permission")
        .header("accept", "application/json")
        .await
        .assert_status(422)
        .assert_json(json!({
            "error": "unknown_permission",
            "message": "Permiso desconocido `invoice:void`."
        }));
}

#[tokio::test]
async fn invitation_email_uses_recipient_locale_and_trans_choice_plurals() -> laravel::Result<()> {
    // No app `lang/` files at all: bundled `lang/es.json` from the package should still translate.
    let root = TempAppRoot::new("spanish-mail", &[]);
    let app = configure_at(root.path())
        .with_services(|app| {
            app.organizations().invitation_url(|org, _inv, token| {
                format!("https://app.test/orgs/{}/accept?token={token}", org.slug)
            });
        })
        .create();

    app.scope(async || -> laravel::Result<()> {
        let mailer = mail::fake();
        let owner = common::create_verified_user("Elena", "elena@example.com").await?;

        let orgs = app.resolve::<OrganizationManager>().await;
        let invitations = app.resolve::<InvitationManager>().await;

        let (org, _) = orgs
            .create(&owner, CreateOrganizationInput::new("Acme", "acme"))
            .await?;

        // Active request locale is English, but we invite a Spanish-speaking recipient.
        assert_eq!(lang::locale(), "en");
        let _created = invitations
            .invite(
                &owner,
                org.id,
                CreateInvitationInput::new("mateo@example.com")
                    .role("admin")
                    .locale("es"),
            )
            .await?;

        let queued = mailer.queued::<OrganizationInvitationEmail>();
        assert_eq!(queued.len(), 1);
        // Active request locale remains English, while the queued email was rendered in Spanish.
        assert_eq!(lang::locale(), "en");
        assert_eq!(queued[0].subject(), "Has sido invitado a unirte a Acme");
        let html = queued[0].html().expect("HTML body");
        assert!(html.contains(r#"<html lang="es">"#), "{html}");
        assert!(html.contains("Has sido invitado a unirte a Acme"), "{html}");
        assert!(
            html.contains("Elena te invitó a unirte a Acme como admin."),
            "{html}"
        );
        assert!(html.contains("Aceptar invitación"), "{html}");
        assert!(
            html.contains("Esta invitación vence en 48 horas."),
            "{html}"
        );
        assert!(
            html.contains("Si el botón no funciona, pega esta URL en tu navegador:"),
            "{html}"
        );

        // Verify singular hour form in Spanish (`1 hora`) and anonymous inviter fallback.
        lang::set_locale("es");
        let mut single_hour = queued[0].mailable().clone();
        single_hour.inviter_name = None;
        single_hour.expires_in_hours = 1;
        let rendered_singular = mail::render(single_hour)?;
        let html_singular = rendered_singular.html().expect("HTML body");
        assert!(
            html_singular.contains("Has sido invitado a unirte a Acme como admin."),
            "{html_singular}"
        );
        assert!(
            html_singular.contains("Esta invitación vence en 1 hora."),
            "{html_singular}"
        );

        // When no explicit `.locale(...)` is passed on `CreateInvitationInput`, the email inherits
        // the active request locale (currently `"es"`).
        let _inherited = invitations
            .invite(
                &owner,
                org.id,
                CreateInvitationInput::new("lucia@example.com").role("member"),
            )
            .await?;
        let queued = mailer.queued::<OrganizationInvitationEmail>();
        assert_eq!(queued.len(), 2);
        assert_eq!(queued[1].subject(), "Has sido invitado a unirte a Acme");
        assert!(
            queued[1]
                .html()
                .expect("HTML body")
                .contains(r#"<html lang="es">"#)
        );

        Ok(())
    })
    .await
}

#[tokio::test]
async fn publish_command_merges_keys_preserves_existing_and_validates_locale() {
    let root = TempAppRoot::new(
        "publish-cmd",
        &[(
            "lang/pt_BR.json",
            r#"{
                "Zebra": "Zebra",
                "Accept invitation": "Aceitar convite",
                "apple": "maçã"
            }"#,
        )],
    );

    let app = configure_at(root.path()).create();

    // Rejects invalid locale codes without creating files.
    for invalid in ["spanish", "../es"] {
        app.command(&format!("organization:lang:publish {invalid}"))
            .await
            .assert_exit_code(2)
            .assert_error_output_contains("expected a language code, such as `es` or `pt_BR`");
    }

    // Matches existing `pt_BR.json` regardless of case/hyphen spelling and keeps existing keys.
    app.command("organization:lang:publish pt-br")
        .await
        .assert_successful()
        .assert_error_output_contains("messages added to `lang/pt_BR.json`.");

    let json = std::fs::read_to_string(root.path().join("lang/pt_BR.json")).unwrap();
    let map: Map<String, Value> = serde_json::from_str(&json).unwrap();
    assert_eq!(map["Accept invitation"], "Aceitar convite");
    assert_eq!(map["Zebra"], "Zebra");
    assert_eq!(map["apple"], "maçã");
    assert_eq!(map["Organization not found."], "");
    assert_eq!(
        map["This invitation expires in :count hours. If you were not expecting this invitation, you can safely ignore this email."],
        json!({ "one": "", "other": "" })
    );
    assert!(map.keys().is_sorted_by_key(|k| k.to_lowercase()));

    // Running a second time is idempotent and adds zero keys.
    app.command("organization:lang:publish pt_BR")
        .await
        .assert_successful()
        .assert_error_output_contains("No messages to add to `lang/pt_BR.json`.");
    assert_eq!(
        std::fs::read_to_string(root.path().join("lang/pt_BR.json")).unwrap(),
        json
    );

    // Creates a brand-new language file when none exists yet.
    app.command("organization:lang:publish fr")
        .await
        .assert_successful()
        .assert_error_output_contains("messages added to `lang/fr.json`.");
    assert!(root.path().join("lang/fr.json").exists());

    // Publishing `es` produces valid JSON whose empty strings still fall back to bundled Spanish.
    app.command("organization:lang:publish es")
        .await
        .assert_successful();
    let reloaded = configure_at(root.path()).create();
    reloaded
        .scope(async || {
            lang::set_locale("es");
            assert_eq!(
                OrganizationError::OrganizationNotFound.translated_message(),
                "Organización no encontrada."
            );
        })
        .await;
}

#[tokio::test]
async fn bundled_package_translations_do_not_hijack_preferred_locale_negotiation() {
    let root = TempAppRoot::new("negotiation", &[]);
    let app = configure_at(root.path())
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/locale", async |request: laravel::http::Request| {
                    request.preferred_locale()
                });
            });
        })
        .create();

    // App has no `lang/es.json`, so `Accept-Language: es` still resolves to APP_LOCALE (`en`).
    let response = app.get("/locale").header("accept-language", "es").await;
    response.assert_ok();
    assert_eq!(response.text(), "en");
}
