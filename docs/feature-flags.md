# Feature Flags

Both `Organization` and `Team` implement `laravel::feature::HasFeatures`, supporting native Laravel `#[flag]` definitions, direct checks in handlers, and route middleware — including cascading team → organization fallback.

## Defining Tenant Flags

```rust
use laravel::feature::flag;
use laravel_rust_organization::{Organization, Team};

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
```

## Protecting Routes with Feature Middleware & Handler Attributes

| Middleware | Handler Attribute | Scope |
| --- | --- | --- |
| `RequireOrganizationFeature::new(flag)` | `#[laravel_rust_organization::require_organization_feature(flag)]` | Requires `flag` to be active on the active `Organization`. |
| `RequireTeamFeature::new(flag)` | `#[laravel_rust_organization::require_team_feature(flag)]` | Requires `flag` to be active on the active `Team`. |
| `RequireTeamOrOrganizationFeature::new(team_flag, org_flag)` | `#[laravel_rust_organization::require_team_or_organization_feature(team_flag, org_flag)]` | Passes when `team_flag` is active on the active `Team` **or** `org_flag` is active on the active `Organization`. |

When a required feature is inactive, the middleware or handler attribute fails with `OrganizationError::FeatureInactive` (`403`).

```rust
use laravel_rust_organization::{
    RequireOrganizationFeature, RequireTeamFeature, RequireTeamOrOrganizationFeature,
};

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
```

Or annotate handlers directly (stackable with `#[require_role::*]` and `#[require_permission::*]`):

```rust
use laravel_rust_organization::{ActiveOrganization, ActiveTeam};

#[laravel_rust_organization::require_organization_feature(ai_assistant)]
pub async fn ai_handler(org: ActiveOrganization) -> String {
    format!("AI enabled for {}", org.slug)
}

#[laravel_rust_organization::require_team_feature(team_beta_editor)]
pub async fn team_beta_handler(team: ActiveTeam) -> String {
    format!("Beta enabled for {}", team.name)
}

#[laravel_rust_organization::require_team_or_organization_feature(team_beta_editor, org_beta_editor)]
pub async fn editor_handler() -> &'static str {
    "enabled"
}
```

## Direct Checks in Handlers

Use `HasFeatures` directly on `Organization` / `Team`, or call `OrganizationContext::feature_active_with_fallback`:

```rust
use laravel::feature::HasFeatures;
use laravel_rust_organization::OrganizationContext;

pub async fn editor(ctx: OrganizationContext) -> laravel::Result<&'static str> {
    let active = ctx
        .feature_active_with_fallback(team_beta_editor, org_beta_editor)
        .await?;

    if !active {
        return Err(laravel::abort(403));
    }

    Ok("enabled")
}
```

---

[Back to README](../README.md)
