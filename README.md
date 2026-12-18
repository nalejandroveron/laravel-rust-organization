# `laravel-rust-organization`

Headless organizations, teams, invitations, feature flags, and policy-driven authorization for **Laravel for Rust** (`laravel-rust` 0.4), inspired by the Better Auth Organization plugin.

## Features

- **Organizations**: Create, update, delete, slug validation & uniqueness, metadata JSON, hydrated full view, per-user limits.
- **Memberships**: Multi-role comma-separated roles (`owner`, `admin`, `member`, custom static + dynamic roles), role escalation guards, last-owner protection, member pagination & role filtering.
- **Laravel Policy–First Authorization**: Native `OrganizationPolicy`, `MemberPolicy`, `InvitationPolicy`, `TeamPolicy`, `OrganizationRolePolicy`, and `MemberAccessPolicy`, backed by an overridable `OrganizationAuthorizer` trait (so you can extend or override default `owner`/`admin` rules in plain Rust) plus `Member` helpers (`is_owner()`, `is_admin()`, `has_role()`, `has_permission()`).
- **Optional Dynamic Access Control**: Enable `dynamic_access_control_enabled = true` to let organizations create/rename/delete custom roles at runtime in the `organization_roles` table.
- **Invitations & Custom Mailables**: Separate CSPRNG secret token (`token_hash` hidden via `#[serde(skip)]`) + default queued `OrganizationInvitationEmail` mailable (overridable via `resources/views/vendor/organization/mail/invitation.html` OR completely replaced with your own `Mailable` via `app.organizations().send_invitation_email(...)`). Matches Better Auth's verification rules: `require_email_verification_on_invitation` defaults to `false` for opaque tokens (unregistered invitees can sign up & accept immediately), while `list_for_user` always enforces `laravel::auth::has_verified_email`.
- **Teams**: Sub-teams within organizations, team-scoped invitations, `maximum_teams`, `maximum_members_per_team`, and `allow_removing_all_teams`.
- **Feature Flags for Organizations & Teams**: Implements `laravel::feature::HasFeatures` on both `Organization` and `Team`, with route middleware (`RequireOrganizationFeature`, `RequireTeamFeature`, and cascading `RequireTeamOrOrganizationFeature` team→org fallback) and `OrganizationContext` helpers.
- **Laravel Primitives Throughout**: Typed `#[has_many]` / `#[belongs_to]` model relationships, `#[factory]` model factories (`Organization::factory()`, `Member::factory()`, `Team::factory()`, `Invitation::factory()`, `OrganizationRole::factory()`), automatic `laravel::context` propagation (`organization_id`, `organization_slug`, `team_id`), native SQL `Paginator<Member>`, and `laravel::str` slug/random token helpers.
- **Multi-Strategy Active Organization Context**: Resolves active organization & team from route parameters (`{organization}`), stateless API headers (`X-Organization-Id`, `X-Organization-Slug`, `X-Team-Id`), or Laravel `Session`, with automatic stale/revoked session cleanup.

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

### 2. Register `OrganizationServiceProvider<User>` and Customize Policies / Mail in `src/app.rs`

```rust
use laravel::Application;
use laravel::auth::Access;
use laravel::mail::{self, Address};
use laravel_rust_organization::{
    BoxFuture, DefaultOrganizationAuthorizer, Member, OrganizationAction,
    OrganizationAuthorizer, OrganizationConfig, OrganizationServiceProvider,
    RegistersOrganizations,
};

pub struct AppOrganizationAuthorizer;

impl OrganizationAuthorizer for AppOrganizationAuthorizer {
    fn authorize<'a>(
        &'a self,
        member: &'a Member,
        action: OrganizationAction,
    ) -> BoxFuture<'a, laravel::Result<Access>> {
        Box::pin(async move {
            // Extend default roles: let "billing" update organization settings.
            if action == OrganizationAction::OrganizationUpdate && member.has_role("billing") {
                return Ok(Access::allow());
            }

            // Tighten default admin behavior: only owners may delete teams.
            if action == OrganizationAction::TeamDelete && !member.is_owner() {
                return Ok(Access::deny("Only owners may delete teams."));
            }

            // Inherit default owner/admin + dynamic RBAC rules for everything else.
            DefaultOrganizationAuthorizer.authorize(member, action).await
        })
    }
}

Application::configure()
    .with_providers(|providers| {
        providers.add(OrganizationServiceProvider::<User>::new());
    })
    .with_config(|config, _| {
        config.section_mut::<OrganizationConfig>().teams_enabled = true;
    })
    .with_services(|app| {
        app.organizations()
            .static_roles(["billing"])
            .authorizer(AppOrganizationAuthorizer)
            .send_invitation_email(|data| async move {
                mail::to(Address::new(&data.invitation.email))
                    .queue(MyCustomInviteEmail::from(data))
                    .await
            });
    });
```

### 3. Write Domain Policies Using `Member` & Laravel `#[policy]`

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

        if member.is_owner() || member.is_admin() || member.has_permission("project", "update").await? {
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
    ActiveMember, ActiveOrganization, ActiveTeam, RequireActiveOrganization, RequireRole,
};

route.middleware(Authenticate).group(|route| {
    route
        .get("/workspace", show_workspace)
        .middleware(RequireActiveOrganization::<User>::new());

    route
        .get("/billing", show_billing)
        .middleware(RequireRole::<User>::any(["owner", "billing"]));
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
    .middleware(RequireOrganizationFeature::<User, _>::new(ai_assistant));

route.get("/editor", editor_handler)
    .middleware(RequireTeamOrOrganizationFeature::<User, _, _>::new(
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
