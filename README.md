# `laravel-rust-organization`

Headless organizations, teams, invitations, feature flags, and policy-driven authorization for **Laravel for Rust** (`laravel-rust` 0.4), inspired by the Better Auth Organization plugin.

## Features

- **Organizations**: Create, update, delete, slug validation & uniqueness, metadata JSON, hydrated full view, per-user limits.
- **Memberships**: Multi-role comma-separated roles (`owner`, `admin`, `member`, custom static + dynamic roles), role escalation guards, last-owner protection, native SQL pagination & exact-role filtering via `Paginator<Member>`.
- **Declarative RBAC + Laravel Policies**: Single-source-of-truth `AccessControl` (merge custom resources, extend or revoke default `owner`/`admin`/`member` role permissions, or define custom static roles) paired with native `OrganizationPolicy`, `MemberPolicy`, `InvitationPolicy`, `TeamPolicy`, `OrganizationRolePolicy`, and `Member` helpers (`is_owner()`, `is_admin()`, `has_role()`, `has_permission()`). Refine RBAC rules in your own `#[policy]` structs for model- and context-specific logic.
- **Optional Dynamic Access Control**: Enable `dynamic_access_control_enabled = true` to let organizations create/rename/delete custom roles at runtime in the `organization_roles` table.
- **Invitations & Custom Mailables**: Separate CSPRNG secret token (`token_hash` hidden via `#[serde(skip)]`) + default queued `OrganizationInvitationEmail` mailable (overridable via `resources/views/vendor/organization/mail/invitation.html`, or disable the default mailable via `send_default_invitation_email = false` and listen to the `InvitationCreated` Laravel event to send your own `Mailable`). Matches Better Auth's verification rules: `require_email_verification_on_invitation` defaults to `false` for opaque tokens (unregistered invitees can sign up & accept immediately), while `list_for_user` always enforces `laravel::auth::has_verified_email`.
- **Teams**: Sub-teams within organizations, team-scoped invitations, `maximum_teams`, `maximum_members_per_team`, and `allow_removing_all_teams`.
- **Feature Flags for Organizations & Teams**: Implements `laravel::feature::HasFeatures` on both `Organization` and `Team`, with route middleware (`RequireOrganizationFeature`, `RequireTeamFeature`, and cascading `RequireTeamOrOrganizationFeature` team→org fallback) and `OrganizationContext::feature_active_with_fallback`.
- **Laravel Primitives Throughout**: Typed `#[has_many]` / `#[belongs_to]` model relationships, `#[factory]` model factories (`Organization::factory()`, `Member::factory()`, `Team::factory()`, `Invitation::factory()`, `OrganizationRole::factory()`), automatic `laravel::context` propagation (`organization_id`, `organization_slug`, `team_id`), native SQL `Paginator<Member>`, and `laravel::str` slug/random token helpers.
- **Multi-Strategy Active Organization Context**: Resolves active organization & team from route parameters (`{organization}`), stateless API headers (`X-Organization-Id`, `X-Organization-Slug`, `X-Team-Id`), or Laravel `Session`, with automatic stale/revoked session cleanup and zero-generic route middleware.

## Quick Start

### 1. Implement `OrganizationUser` on your `User` model

```rust
use laravel_rust_organization::OrganizationUser;

impl OrganizationUser for User {
    fn organization_user_id(&self) -> String {
        self.id.to_string()
    }

    fn organization_email(&self) -> &str {
        &self.email
    }

    fn organization_display_name(&self) -> Option<&str> {
        Some(&self.name)
    }
}
```

### 2. Register `OrganizationServiceProvider<User>` and Customize RBAC / Mail in `src/app.rs`

```rust
use laravel::Application;
use laravel::event::Event;
use laravel::mail::{self, Address};
use laravel_rust_organization::events::InvitationCreated;
use laravel_rust_organization::{
    OrganizationConfig, OrganizationServiceProvider, PermissionRequest, RegistersOrganizations,
};

Application::configure()
    .with_providers(|providers| {
        providers.add(OrganizationServiceProvider::<User>::new());
    })
    .with_config(|config, _| {
        let org = config.section_mut::<OrganizationConfig>();
        org.teams_enabled = true;
        // Optional: disable the default mailable if sending your own via InvitationCreated.
        org.send_default_invitation_email = false;
    })
    .with_services(|app| {
        app.organizations()
            .access_control(|ac| {
                // Declare app-specific resource permissions and merge them into existing roles.
                ac.resource("project", ["create", "update", "delete"])
                    .extend_role(
                        "admin",
                        PermissionRequest::new().allow("project", ["create", "update"]),
                    )
                    // Tighten default admin behavior: only owners may delete teams.
                    .revoke_from_role("admin", PermissionRequest::one("team", "delete"))
                    // Add a custom static role that can also update organization settings.
                    .define_role("billing", PermissionRequest::one("organization", "update"));
            })
            .invitation_url(|org, inv, token| {
                format!("https://app.example.com/{}/invites/{}/{}", org.slug, inv.id, token)
            });
    })
    .with_events(|events, _| {
        events.listen(|event: Event<InvitationCreated>| async move {
            mail::to(Address::new(&event.invitation.email))
                .queue(MyCustomInviteEmail::from(&*event))
                .await
        });
    });
```

### 3. Refine RBAC With Laravel `#[policy]` Structs

Use `AccessControl` for role-level permissions, and standard `#[policy]` structs for model- or context-specific rules (such as ownership, archived state, or wrapping built-in policies like `OrganizationPolicy`):

```rust
use laravel::auth::{Access, policy};
use laravel_rust_organization::Member;

pub struct ProjectPolicy;

#[policy]
impl ProjectPolicy {
    pub async fn update(user: &User, project: &Project) -> laravel::Result<Access> {
        let Some(member) = Member::for_user(user, project.organization_id).await? else {
            return Ok(Access::deny_as_not_found());
        };

        if project.archived {
            return Ok(Access::deny("Archived projects cannot be edited."));
        }

        if project.created_by == user.id || member.has_permission("project", "update").await? {
            Ok(Access::allow())
        } else {
            Ok(Access::deny("You cannot update this project."))
        }
    }
}
```

### 4. Protect Routes & Extract Active Organization State

```rust
use laravel::auth::Authenticate;
use laravel::prelude::*;
use laravel_rust_organization::{
    ActiveMember, ActiveOrganization, ActiveTeam, OrganizationContext, RequireActiveOrganization,
    RequireRole,
};

route.middleware(Authenticate).group(|route| {
    route
        .get("/workspace", show_workspace)
        .middleware(RequireActiveOrganization);

    route
        .get("/billing", show_billing)
        .middleware(RequireRole::any(["owner", "billing"]));
});

pub async fn show_workspace(
    org: ActiveOrganization,
    member: ActiveMember,
    team: Option<ActiveTeam>,
) -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "organization": org.slug,
        "roles": member.roles(),
        "team": team.map(|t| t.name.clone()),
    }))
}

// Or extract the full context directly (`OrganizationContext` / `Option<OrganizationContext>`):
pub async fn show_context(ctx: OrganizationContext) -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "organization": ctx.organization.slug,
        "roles": ctx.member.roles(),
    }))
}
```

### 5. Feature Flags for Organizations & Teams

Both `Organization` and `Team` implement `laravel::feature::HasFeatures`, so you can define native `#[laravel::feature::flag]` functions and enforce them in handlers or routes:

```rust
use laravel::feature::{HasFeatures, flag};
use laravel_rust_organization::{
    Organization, RequireOrganizationFeature, RequireTeamFeature,
    RequireTeamOrOrganizationFeature, Team,
};

#[flag]
pub fn ai_assistant(org: &Organization) -> bool {
    org.metadata.as_ref().and_then(|m| m["plan"].as_str()) == Some("enterprise")
}

#[flag]
pub fn team_beta_editor(_team: &Team) -> bool {
    false
}

#[flag]
pub fn org_beta_editor(_org: &Organization) -> bool {
    false
}

// Guard routes by company flag, team flag, or cascading team -> company fallback:
route.get("/ai", ai_handler)
    .middleware(RequireOrganizationFeature::new(ai_assistant));

route.get("/editor", editor_handler)
    .middleware(RequireTeamOrOrganizationFeature::new(
        team_beta_editor,
        org_beta_editor,
    ));
```

## Testing

```shell
cargo test
```

## License

Licensed under the [MIT License](LICENSE).
