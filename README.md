# `laravel-rust-organization`

Headless organizations, memberships, teams, invitations, feature flags, localization, and policy-driven RBAC for [`laravel-rust`](https://crates.io/crates/laravel-rust) 0.5 applications.

- **Zero-boilerplate user integration**: inspects your `Authenticatable + Model` `User` table and key type (`u64`, `i64`, `Uuid`, `Ulid`, or `String`) to generate matching foreign keys and cascading deletes automatically.
- **Policy-driven static & dynamic RBAC**: `AccessControl` governs built-in `#[policy]` structs, managers, and route middleware, with optional database-backed runtime roles (`RoleManager`).
- **Secure invitations & custom mail**: SHA-256 hashed 64-character tokens, `#[page(accept_invitation)]` route discovery, overridable mail views, and `InvitationCreated` events.
- **Multi-tenant context & feature flags**: route-param, header, and session resolution with typed extractors, `laravel::context` propagation, and `HasFeatures` on `Organization` and `Team`.
- **First-class Laravel 0.5 localization**: localized invitation emails (with per-recipient `.locale(...)`), translated JSON error responses, bundled `lang/es.json`, and `laravel organization:lang:publish <locale>`.

## Installation

Add `laravel-rust-organization` to your `Cargo.toml` (requires Rust 1.99+ and `laravel-rust` 0.5):

```toml
[dependencies]
laravel-rust-organization = "0.7.1"
```

Depends on `laravel-rust` with `default-features = false` (enabling only `database`), so your application chooses its own database driver and template/frontend stack.

## Quick Start

### 1. Implement `OrganizationUser` on your `User` model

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

### 2. Register `OrganizationServiceProvider` in `src/app.rs`

Migrations, error rendering, views, translations, the `organization:lang:publish` console command, page discovery, managers, default `ORGANIZATION_*` configuration, and middleware user resolution are wired automatically:

```rust
use laravel::Application;
use laravel_rust_organization::OrganizationServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(OrganizationServiceProvider::<User>::new());
});
```

### 3. Mark your invitation page *(optional)*

Annotate the route handler that renders your invitation acceptance screen with `#[laravel_rust_organization::page(accept_invitation)]` — mirroring `#[laravel::auth::page(reset_password)]`:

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

All settings work out of the box with `ORGANIZATION_*` environment variables (see [Configuration, Factories & Testing](docs/configuration-and-testing.md)) or can be customized in code:

```rust
use laravel::Application;
use laravel_rust_organization::OrganizationConfig;

Application::configure().with_config(|config, _| {
    let org = config.section_mut::<OrganizationConfig>();
    org.teams_enabled = true;
    org.dynamic_access_control_enabled = true;
});
```

## Documentation

| Guide | What It Covers |
| --- | --- |
| [Organizations & Memberships](docs/organizations-and-members.md) | `OrganizationUser` key-type introspection, `OrganizationManager` CRUD & slug validation, `MemberManager` pagination, multi-role updates, and owner/last-owner invariants |
| [Access Control, Policies & Dynamic Roles](docs/access-control.md) | `AccessControl` static roles & permissions, built-in and custom `#[policy]` structs, `#[validate(authorize(...))]`, and runtime Dynamic Roles (`RoleManager`) |
| [Invitations & Custom Mail](docs/invitations.md) | `InvitationManager` lifecycle, token hashing & verification safeguards, `#[page(accept_invitation)]` discovery, mail view overrides, `invitation_url(...)`, and `InvitationCreated` |
| [Teams](docs/teams.md) | Enabling sub-teams, `TeamManager` CRUD & memberships, team invitations, team limits, and last-team protection |
| [Active Context & Middleware](docs/context-and-middleware.md) | Route param / header / session resolution precedence, `ResolveOrganization`, `RequireActiveOrganization`, `RequireRole`, `RequirePermission`, handler attribute macros, extractors, and session switching |
| [Feature Flags](docs/feature-flags.md) | `HasFeatures` on `Organization` & `Team`, native `#[flag]` definitions, `RequireOrganizationFeature`, `RequireTeamFeature`, cascading team → org fallback, and handler attribute macros |
| [Dynamic Limits, Events & Errors](docs/limits-events-and-errors.md) | Per-tenant dynamic limit hooks on `app.organizations()`, domain events in `events`, and `OrganizationError` statuses, JSON codes, and custom error rendering |
| [Localization](docs/localization.md) | Laravel 0.5 `laravel::lang` integration, invitation email translations & `.locale(...)`, translated JSON errors, bundled `lang/es.json`, and `laravel organization:lang:publish` |
| [Configuration, Factories & Testing](docs/configuration-and-testing.md) | Complete `OrganizationConfig` & `ORGANIZATION_*` env reference, `#[factory]` builders & relationships, and running tests |

## License

Licensed under the [MIT License](LICENSE).
