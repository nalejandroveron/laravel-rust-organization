# `laravel-rust-organization`

Headless organizations, memberships, teams, invitations, feature flags, and policy-driven RBAC for **Laravel for Rust** (`laravel-rust` 0.5).

## Installation

```toml
[dependencies]
laravel-rust-organization = "0.6.0"
```

---

## Setup

### 1. Implement `OrganizationUser` on your `User` model

`OrganizationUser` requires `Authenticatable + Model`, so `OrganizationServiceProvider::<User>` automatically inspects your `User` table, primary key column, and key type (`u64`, `i64`, `Uuid`, `Ulid`, or `String`) to create matching foreign keys (`ON DELETE CASCADE` on `members` and `team_members`, `ON DELETE SET NULL` on `invitations.inviter_id`) and derive `organization_user_id()` automatically.

```rust
use laravel_rust_organization::OrganizationUser;

impl OrganizationUser for User {
    fn organization_email(&self) -> &str {
        &self.email
    }

    fn organization_display_name(&self) -> Option<String> {
        Some(self.name.clone())
    }
}
```

### 2. Register the service provider in `src/app.rs`

Register `OrganizationServiceProvider::<User>::new()` once. Migrations, error rendering, views, translations, the `organization:lang:publish` console command, page discovery, managers, default configuration (loaded from `ORGANIZATION_*` environment variables), and request user resolution for middleware are wired automatically.

```rust
use laravel::Application;
use laravel_rust_organization::OrganizationServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(OrganizationServiceProvider::<User>::new());
});
```

### 3. Mark your invitation page *(optional)*

If your application sends organization invitations, mark the route handler that shows the invitation acceptance screen with `#[laravel_rust_organization::page(accept_invitation)]` — mirroring `#[laravel::auth::page(reset_password)]`. `OrganizationServiceProvider` automatically discovers marked handlers in the `"app"` crate, so no extra registration is needed:

```rust
use laravel::routing::{Params, Router};

#[laravel_rust_organization::page(accept_invitation)]
pub async fn show_invitation(Params(token): Params<String>) -> String {
    format!("Accept invitation {token}")
}

pub fn routes(route: &mut Router) {
    route.get("/invitations/{token}", show_invitation);
}
```

### 4. Override configuration *(optional)*

All settings work out of the box with defaults and can be configured via `ORGANIZATION_*` environment variables (see [Configuration](#configuration)). To override defaults in code — for example, to enable teams or dynamic roles — chain `.with_config(...)`:

```rust
use laravel::Application;
use laravel_rust_organization::OrganizationConfig;

Application::configure().with_config(|config, _| {
    let org = config.section_mut::<OrganizationConfig>();
    org.teams_enabled = true;
    org.dynamic_access_control_enabled = true;
});
```

---

## Organizations

Inject `OrganizationManager` in handlers or resolve it from the container to create, fetch, update, list, or delete organizations.

```rust
use laravel::prelude::*;
use laravel_rust_organization::{
    CreateOrganizationInput, OrganizationManager, UpdateOrganizationInput,
};
use serde_json::json;

pub async fn create_org(
    user: Authenticated<User>,
    orgs: Inject<OrganizationManager>,
) -> laravel::Result<Json<serde_json::Value>> {
    // Derive slug from name via `from_name`, or pass an explicit slug via `new(name, slug)`.
    let (org, creator_member) = orgs
        .create(
            &*user,
            CreateOrganizationInput::from_name("Acme Corp")
                .logo("https://cdn.example.com/acme.png")
                .metadata(json!({ "plan": "pro" })),
        )
        .await?;

    // Check slug availability, fetch by ID or slug, or list organizations for the user.
    let available = orgs.check_slug("acme-corp").await?;
    let loaded = orgs.get(&*user, "acme-corp").await?;
    let mine = orgs.list_for_user(&*user).await?;

    // Update or delete (enforces `organization:update` / `organization:delete` via AccessControl).
    let updated = orgs
        .update(&*user, org.id, UpdateOrganizationInput::new().name("Acme Labs"))
        .await?;

    Ok(Json(json!({
        "org": updated,
        "role": creator_member.role,
        "total_orgs": mine.len(),
        "slug_available": available,
        "loaded_id": loaded.id,
    })))
}
```

---

## Memberships

Use `MemberManager` for membership queries (SQL `Paginator<Member>` with optional exact-role filtering), multi-role updates, removal, and leaving. Role escalation (only owners can assign/remove `owner`) and last-owner protection are enforced automatically.

```rust
use laravel::prelude::*;
use laravel_rust_organization::{AddMemberInput, MemberIdentifier, MemberManager};

// Server-side direct addition (supports multiple roles and an optional team_id).
let member = members
    .add_member(
        org.id,
        AddMemberInput::new(alice.id, "member")
            .roles(["admin", "billing"]),
    )
    .await?;

// Fetch a member by ID or paginate with optional exact-role filter and sort direction.
let fetched = members.get(&owner, org.id, member.id).await?;
let page = members
    .paginate(&owner, org.id, 25, Some(1), Some("admin"), false)
    .await?;

// Update roles, remove a member (by MemberId or UserId), or leave voluntarily.
members
    .update_member_role(&owner, org.id, member.id, vec!["member".into()])
    .await?;
members
    .remove_member(&owner, org.id, MemberIdentifier::MemberId(member.id))
    .await?;
members.leave(&alice, org.id).await?;

// Explicit membership cleanup utility (deleting a User also cascades automatically via FK).
members.remove_user_from_all(alice.id).await?;
```

---

## Access Control & Laravel Policies

`AccessControl` is the single RBAC source of truth for static roles (`owner`, `admin`, `member`, plus custom roles) and governs all package policies, managers, `Member::has_permission`, and `RequirePermission` middleware.

### Customize static roles & permissions

```rust
use laravel::Application;
use laravel_rust_organization::{PermissionRequest, RegistersOrganizations};

Application::configure().with_services(|app| {
    app.organizations().access_control(|ac| {
        // Declare app-specific resource permissions.
        ac.resource("project", ["create", "update", "delete"])
            // Merge new permissions into an existing default role.
            .extend_role(
                "admin",
                PermissionRequest::new().allow("project", ["create", "update"]),
            )
            // Tighten a default role without rewriting it.
            .revoke_from_role("admin", PermissionRequest::one("team", "delete"))
            // Define a custom static role (can include built-in org permissions).
            .define_role("billing", PermissionRequest::one("organization", "update"));
    });
});
```

### Refine RBAC with Laravel `#[policy]` structs

Use standard `#[policy]` structs for model- or context-specific rules (such as ownership, archived state, or wrapping built-in policies like `OrganizationPolicy`, `MemberPolicy`, `InvitationPolicy`, `TeamPolicy`, and `OrganizationRolePolicy`):

```rust
use laravel::auth::{Access, policy};
use laravel_rust_organization::{Member, Organization, OrganizationPolicy};

pub struct ProjectPolicy;

#[policy]
impl ProjectPolicy {
    pub async fn update(user: &User, project: &Project) -> laravel::Result<Access> {
        let Some(member) = Member::for_user(user, project.organization_id).await? else {
            return Ok(Access::deny_as_not_found()); // 404 hides cross-tenant existence
        };

        if project.archived {
            return Ok(Access::deny("Archived projects cannot be edited."));
        }

        if project.created_by == user.id || member.has_permission("project", "update").await? {
            Ok(Access::allow())
        } else {
            Ok(Access::deny("Missing project:update permission."))
        }
    }
}

pub struct AppOrganizationPolicy;

#[policy]
impl AppOrganizationPolicy {
    pub async fn delete(user: &User, org: &Organization) -> laravel::Result<Access> {
        let access = OrganizationPolicy::delete(user, org).await?;
        if !access.allowed() {
            return Ok(access);
        }
        // Add app-specific checks here...
        Ok(Access::allow())
    }
}
```

Apply policies in handlers or declaratively on `#[laravel::input]` structs:

```rust
// Imperatively in a handler:
user.authorize(ProjectPolicy::update, &project).await?;

// Declaratively on a form/request input:
#[laravel::input]
#[validate(authorize(OrganizationPolicy::update::<User>, route))]
pub struct UpdateOrgRequest {
    #[validate(required, max_length(100))]
    pub name: String,
}
```

---

## Dynamic Roles

Enable `OrganizationConfig::dynamic_access_control_enabled = true` to let organizations manage custom roles at runtime in the `organization_roles` table via `RoleManager`. Permissions must be declared in `AccessControl::resource(...)`.

```rust
use laravel_rust_organization::{PermissionRequest, RoleManager};

// Create, update (renaming automatically updates members & pending invitations), and delete:
let role = roles
    .create_role(
        &owner,
        org.id,
        "publisher",
        PermissionRequest::one("project", "update"),
    )
    .await?;

roles
    .update_role(
        &owner,
        org.id,
        "publisher",
        Some("lead_publisher"),
        Some(
            PermissionRequest::new()
                .allow("project", ["create", "update"])
                .into_map(),
        ),
    )
    .await?;

let fetched = roles.get_role(&owner, org.id, "lead_publisher").await?;
let page = roles.paginate_roles(&owner, org.id, 25, Some(1)).await?;

let allowed = roles
    .has_permission(&alice, org.id, PermissionRequest::one("project", "create"))
    .await?;

roles.delete_role(&owner, org.id, role.id).await?;
```

---

## Invitations & Custom Mail

`InvitationManager` issues a one-time 64-character CSPRNG token (only its SHA-256 hash is persisted, and `token_hash` is hidden via `#[serde(skip)]`) and queues the default `OrganizationInvitationEmail` mailable.

```rust
use laravel_rust_organization::{CreateInvitationInput, InvitationLookup, InvitationManager};

// Send an invitation (optionally specifying roles, team_id, or resend = true).
let created = invitations
    .invite(
        &owner,
        org.id,
        CreateInvitationInput::new("bob@example.com")
            .role("admin")
            .team_id(eng_team.id)
            .resend(true),
    )
    .await?;

// Recipient accepts or rejects using the secret token (or invitation UUID).
let (accepted, member) = invitations
    .accept(&bob, InvitationLookup::token(&created.token))
    .await?;

// Fetch by ID/token, paginate org invitations, or manage lifecycle:
let fetched = invitations.get(&owner, created.invitation.id).await?;
let org_invites = invitations
    .paginate_for_organization(&owner, org.id, 25, Some(1))
    .await?;
let pending = invitations.list_for_user(&bob).await?; // requires verified email
invitations.reject(&bob, InvitationLookup::token(&created.token)).await?;
invitations.cancel(&owner, created.invitation.id).await?;
```

### Marking the invitation acceptance page *(recommended)*

Just like `#[laravel::auth::page(reset_password)]`, annotate the route handler that renders your invitation acceptance screen with `#[laravel_rust_organization::page(accept_invitation)]`:

```rust
use laravel::routing::{Params, Router};

#[laravel_rust_organization::page(accept_invitation)]
pub async fn show_invitation(Params(token): Params<String>) -> laravel::inertia::Page {
    laravel::inertia::render("invitations/Accept", laravel::inertia::props! { token })
}

// routes/web.rs
pub fn routes(route: &mut Router) {
    route.get("/invitations/{token}", show_invitation);
}
```

- The attribute does not alter your handler, so you route it and link to it as usual.
- `OrganizationServiceProvider` discovers the `"app"` crate automatically — no extra `src/app.rs` wiring is required. (If your marked handler lives in another crate, such as a workspace package or integration test, call `app.organizations().discover(env!("CARGO_CRATE_NAME"))` in `with_services`, matching `auth.discover(...)`.)
- Links are built with `laravel::url::route` using the current request origin or `APP_URL`: a route with `{token}` fills the path segment (`/invitations/<token>`), and a route without `{token}` receives `?token=<token>` in the query string.
- Application boot validates the marked handler early, failing if two handlers are marked `accept_invitation` or if no route uses it.

### Customizing invitation email templates & custom URLs

The default `OrganizationInvitationEmail` extends `laravel::mail.message`, uses `laravel::mail.components`, and localizes its subject and body via `laravel::lang` (see [Localization](#localization) to translate or adjust wording via `lang/<locale>.json`). To customize the layout without writing a custom mailable, place an override view at `resources/views/vendor/organization/mail/invitation.html`.

If you need a custom acceptance URL shape (for example, an external SPA URL or embedding `org.slug` / `invitation.id`) — or want to send your own mailable via the `InvitationCreated` event — register `invitation_url(...)` (which overrides the marked page when set) and optionally disable the default email:

```rust
use laravel::Application;
use laravel::event::Event;
use laravel::mail::{self, Address};
use laravel_rust_organization::events::InvitationCreated;
use laravel_rust_organization::{OrganizationConfig, RegistersOrganizations};

Application::configure()
    .with_config(|config, _| {
        config
            .section_mut::<OrganizationConfig>()
            .send_default_invitation_email = false;
    })
    .with_services(|app| {
        // Optional escape hatch when a marked #[page(accept_invitation)] route isn't enough.
        app.organizations().invitation_url(|org, inv, token| {
            format!("https://app.example.com/{}/invites/{}/{}", org.slug, inv.id, token)
        });
    })
    .with_events(|events, _| {
        events.listen(|event: Event<InvitationCreated>| async move {
            // `event` carries organization, invitation, plaintext `token`, `url`, and `expires_in_hours`.
            mail::to(Address::new(&event.invitation.email))
                .queue(MyCustomInviteEmail::from(&*event))
                .await
        });
    });
```

---

## Teams

Enable `OrganizationConfig::teams_enabled = true` to manage sub-teams and team memberships with `TeamManager`.

```rust
use laravel_rust_organization::TeamManager;

let team = teams.create_team(&owner, org.id, "Platform").await?;
teams.add_team_member(&owner, team.id, alice.id).await?;
teams.update_team(&owner, team.id, "Core Platform").await?;

let fetched = teams.get_team(&alice, team.id).await?;
let org_teams = teams.paginate_teams(&alice, org.id, 25, Some(1)).await?;
let team_members = teams.paginate_team_members(&alice, team.id, 25, Some(1)).await?;
let my_teams = teams.list_user_teams_in_organization(&alice, org.id).await?;

teams.remove_team_member(&owner, team.id, alice.id).await?;
teams.remove_team(&owner, team.id).await?;
```

---

## Active Context & Middleware

Middleware resolves the active organization and optional team by precedence:
1. Route parameter (`{organization}`, matching UUID or slug)
2. Request headers (`X-Organization-Id`, `X-Organization-Slug`, `X-Team-Id`)
3. Laravel `Session` (managed via `ActiveOrganizationManager`, with automatic stale/revoked cleanup)

Active IDs are also added to `laravel::context` (`organization_id`, `organization_slug`, `team_id`). All route middlewares are non-generic in `User`:

```rust
use laravel::auth::Authenticate;
use laravel::prelude::*;
use laravel_rust_organization::{
    ActiveMember, ActiveOrganization, ActiveOrganizationManager, ActiveTeam,
    OrganizationContext, OrganizationIdentifier, RequireActiveOrganization, RequirePermission,
    RequireRole, ResolveOrganization,
};

route.middleware(Authenticate).group(|route| {
    // Optional resolution (extract `Option<OrganizationContext>`).
    route
        .get("/dashboard", dashboard)
        .middleware(ResolveOrganization);

    // Require an active organization.
    route
        .get("/workspace", show_workspace)
        .middleware(RequireActiveOrganization);

    // Gate by role or permission (static + dynamic).
    route
        .get("/billing", show_billing)
        .middleware(RequireRole::any(["owner", "billing"]));

    route
        .post("/orgs/{organization}/projects", create_project)
        .middleware(RequirePermission::one("project", "create"));

    // Switch active organization in session.
    route.post("/workspace/switch/{slug}", switch_org);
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

pub async fn dashboard(ctx: Option<OrganizationContext>) -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "organization": ctx.map(|c| c.organization.slug),
    }))
}

pub async fn switch_org(
    user: Authenticated<User>,
    session: Session,
    active: Inject<ActiveOrganizationManager>,
    Params(slug): Params<String>,
) -> laravel::Result<Json<serde_json::Value>> {
    let org = active
        .set_active_organization(&*user, &session, Some(OrganizationIdentifier::Slug(slug)))
        .await?;
    Ok(Json(serde_json::json!({ "active": org.map(|o| o.slug) })))
}
```

---

## Feature Flags

Both `Organization` and `Team` implement `laravel::feature::HasFeatures`, supporting native `#[flag]` definitions, direct checks, and route middleware (including cascading team → organization fallback):

```rust
use laravel::feature::{HasFeatures, flag};
use laravel_rust_organization::{
    Organization, OrganizationContext, RequireOrganizationFeature, RequireTeamFeature,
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

// Route middleware:
route
    .get("/ai", ai_handler)
    .middleware(RequireOrganizationFeature::new(ai_assistant));

route
    .get("/team-beta", team_beta_handler)
    .middleware(RequireTeamFeature::new(team_beta_editor));

route
    .get("/editor", editor_handler)
    .middleware(RequireTeamOrOrganizationFeature::new(
        team_beta_editor,
        org_beta_editor,
    ));

// Direct checks in handlers:
let active = ctx
    .feature_active_with_fallback(team_beta_editor, org_beta_editor)
    .await?;
```

---

## Dynamic Limits & Events

Override static config limits per user/organization/team (for example, based on billing plan) on `app.organizations()`, and react to mutations with native Laravel events in `laravel_rust_organization::events`:

```rust
use laravel::Application;
use laravel::event::Event;
use laravel_rust_organization::events::{MemberAdded, OrganizationCreated};
use laravel_rust_organization::RegistersOrganizations;

Application::configure()
    .with_services(|app| {
        app.organizations()
            .organization_limit(|_user_id| async { Ok(Some(5)) })
            .membership_limit(|org| async move {
                let is_enterprise = org
                    .metadata
                    .as_ref()
                    .and_then(|m| m["plan"].as_str())
                    == Some("enterprise");
                Ok(if is_enterprise { None } else { Some(25) })
            })
            .maximum_teams(|_org| async { Ok(Some(10)) })
            .maximum_members_per_team(|_org, _team| async { Ok(Some(50)) });
    })
    .with_events(|events, _| {
        events.listen(|event: Event<OrganizationCreated>| async move {
            tracing::info!(slug = %event.organization.slug, "organization created");
            Ok(())
        });
        events.listen(|event: Event<MemberAdded>| async move {
            tracing::info!(user = %event.member.user_id, "member joined");
            Ok(())
        });
    });
```

---

## Localization

`laravel-rust-organization` integrates with Laravel for Rust 0.5's localization system (`laravel::lang`):

- **Invitation emails** translate their subject, body, CTA button, expiry pluralization (`trans_choice`), and subcopy in the active locale. To invite a recipient in a specific language (independent of the inviter's current request locale), chain `.locale(...)` on `CreateInvitationInput`:

  ```rust
  invitations
      .invite(
          &owner,
          org.id,
          CreateInvitationInput::new("mateo@example.com")
              .role("admin")
              .locale("es"),
      )
      .await?;
  ```

- **JSON error responses** render `OrganizationError::translated_message()` in the active request locale (while `Display` keeps English for logs and backtraces).
- **Bundled package translations**: `OrganizationServiceProvider` registers the crate's embedded `lang/` directory (currently shipping Spanish `lang/es.json`) via `app.translations(...)`. Your application's own `lang/<locale>.json` files always take precedence over package translations, and package locales never alter `request.preferred_locale()` negotiation.
- **Publishing keys for a new language**: run the included console command to merge every translatable message key from `laravel-rust-organization` into your application's `lang/<locale>.json` without overwriting existing translations:

  ```shell
  laravel organization:lang:publish fr
  ```

---

## Model Factories

All models ship with `#[factory]` builders and typed relationships (`Organization::members`, `Organization::teams`, `Organization::invitations`, `Organization::roles`):

```rust
use laravel_rust_organization::{Invitation, Member, Organization, Team};

let org = Organization::factory()
    .with_metadata(serde_json::json!({ "plan": "enterprise" }))
    .create()
    .await?;

let owner = Member::factory()
    .owner()
    .for_user(&user)
    .for_(Member::organization, &org)
    .create()
    .await?;

let team = Team::factory().for_(Team::organization, &org).create().await?;
let invite = Invitation::factory().with_role("admin").for_(Invitation::organization, &org).create().await?;
```

---

## Testing

```shell
cargo test
```

---

## Configuration

Every [`OrganizationConfig`](src/config.rs) option can be set via environment variables or overridden in `.with_config(|config, _| { config.section_mut::<OrganizationConfig>()... })`:

| Environment variable | `OrganizationConfig` field | Default | Description |
| --- | --- | --- | --- |
| `ORGANIZATION_LIMIT` | `organization_limit` | *unlimited* (`None`) | Maximum number of organizations a single user may create. |
| `ORGANIZATION_CREATOR_ROLE` | `creator_role` | `"owner"` | Role assigned to the user who creates an organization. |
| `ORGANIZATION_DEFAULT_MEMBER_ROLE` | `default_member_role` | `"member"` | Default role assigned to newly invited or added members when unspecified. |
| `ORGANIZATION_MEMBERSHIP_LIMIT` | `membership_limit` | `100` | Maximum number of members allowed per organization. |
| `ORGANIZATION_INVITATION_EXPIRES_IN` | `invitation_expires_in_secs` | `172800` (48h) | Lifetime of newly created invitations in seconds. |
| `ORGANIZATION_CANCEL_PENDING_INVITATIONS_ON_REINVITE` | `cancel_pending_invitations_on_reinvite` | `false` | Automatically cancel previous pending invitations when re-inviting the same email. |
| `ORGANIZATION_INVITATION_LIMIT` | `invitation_limit` | `100` | Maximum number of pending invitations a user may send. |
| `ORGANIZATION_REQUIRE_EMAIL_VERIFICATION_ON_INVITATION` | `require_email_verification_on_invitation` | `false` | Require a verified email to read, accept, or reject an invitation (listing own pending invitations by email always requires verification). |
| `ORGANIZATION_SEND_DEFAULT_INVITATION_EMAIL` | `send_default_invitation_email` | `true` | Automatically queue the default `OrganizationInvitationEmail` mailable when creating invitations. |
| `ORGANIZATION_TEAMS_ENABLED` | `teams_enabled` | `false` | Enable sub-teams inside organizations (`TeamManager`). |
| `ORGANIZATION_MAXIMUM_TEAMS` | `maximum_teams` | *unlimited* (`None`) | Maximum number of teams per organization. |
| `ORGANIZATION_MAXIMUM_MEMBERS_PER_TEAM` | `maximum_members_per_team` | *unlimited* (`None`) | Maximum number of members per team. |
| `ORGANIZATION_ALLOW_REMOVING_ALL_TEAMS` | `allow_removing_all_teams` | `true` | Allow removing the last remaining team in an organization. |
| `ORGANIZATION_DYNAMIC_ACCESS_CONTROL_ENABLED` | `dynamic_access_control_enabled` | `false` | Enable runtime database-backed Dynamic Access Control (`organization_roles` / `RoleManager`). |
| `ORGANIZATION_MAXIMUM_ROLES_PER_ORGANIZATION` | `maximum_roles_per_organization` | *unlimited* (`None`) | Maximum number of dynamic roles per organization. |
| `ORGANIZATION_ACTIVE_ORG_HEADER` | `active_org_header` | `"x-organization-id"` | HTTP header used to resolve the active organization by ID on stateless/API requests. |
| `ORGANIZATION_ACTIVE_ORG_SLUG_HEADER` | `active_org_slug_header` | `"x-organization-slug"` | HTTP header used to resolve the active organization by slug on stateless/API requests. |
| `ORGANIZATION_ACTIVE_TEAM_HEADER` | `active_team_header` | `"x-team-id"` | HTTP header used to resolve the active team on stateless/API requests. |
| `ORGANIZATION_ACTIVE_ORG_ROUTE_PARAM` | `active_org_route_param` | `"organization"` | Route parameter inspected when resolving the active organization from URL segments. |
| `ORGANIZATION_SESSION_ACTIVE_ORG_KEY` | `session_active_org_key` | `"organization.active_organization_id"` | Session key storing the active organization ID on `web` routes. |
| `ORGANIZATION_SESSION_ACTIVE_TEAM_KEY` | `session_active_team_key` | `"organization.active_team_id"` | Session key storing the active team ID on `web` routes. |
| `ORGANIZATION_AUTO_SET_ACTIVE_ORG_ON_LOGIN` | `auto_set_active_org_on_login` | `false` | Automatically set an active organization in the session when a user logs in. |

---

## License

Licensed under the [MIT License](LICENSE).
