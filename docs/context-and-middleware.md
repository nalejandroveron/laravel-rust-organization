# Active Context & Middleware

Middleware resolves the active organization and optional team for each request, attaches typed extractors, and propagates active IDs into `laravel::context`.

## Resolution Precedence

Active tenant context is resolved in the following order:

1. **Route parameter**: `{organization}` (matches either UUID or slug; configurable via `ORGANIZATION_ACTIVE_ORG_ROUTE_PARAM`).
2. **Request headers**: `X-Organization-Id`, `X-Organization-Slug`, and `X-Team-Id` (configurable via `ORGANIZATION_ACTIVE_*_HEADER`).
3. **Laravel `Session`**: managed via `ActiveOrganizationManager`, with automatic cleanup if a stored organization or team has been deleted or the user's membership was revoked.

Resolved IDs are also added to `laravel::context` (`organization_id`, `organization_slug`, `team_id`) for structured logging and downstream services.

## Middleware & Extractors

All route middleware types are non-generic in `User` (because `OrganizationServiceProvider::<User>` registers the request user resolver automatically):

| Middleware | Behavior |
| --- | --- |
| `ResolveOrganization` | Resolves active organization/team if present; passes through when absent (extract `Option<OrganizationContext>`). |
| `RequireActiveOrganization` | Resolves and requires an active organization, returning `NoActiveOrganization` (`403`) if none is selected. |
| `RequireRole` | Requires an active organization and verifies the member holds a matching role (`RequireRole::one(...)` / `RequireRole::any(...)`). |
| `RequirePermission` | Requires an active organization and verifies static + dynamic RBAC permissions (`RequirePermission::one(...)` / `RequirePermission::all(...)`). |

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

## Handler Attribute Macros

Every middleware also has a handler attribute macro so you can co-locate tenant, role, and permission guards directly on async route handlers:

| Middleware | Handler Attribute |
| --- | --- |
| `ResolveOrganization` | `#[laravel_rust_organization::resolve_organization]` |
| `RequireActiveOrganization` | `#[laravel_rust_organization::require_active_organization]` |
| `RequireRole::one("owner")` | `#[laravel_rust_organization::require_role::one("owner")]` |
| `RequireRole::any(["owner", "billing"])` | `#[laravel_rust_organization::require_role::any(["owner", "billing"])]` |
| `RequirePermission::one("project", "create")` | `#[laravel_rust_organization::require_permission::one("project", "create")]` |
| `RequirePermission::all(...)` | `#[laravel_rust_organization::require_permission::all([("project", ["create", "update"])])]` |

```rust
use laravel::prelude::*;
use laravel_rust_organization::{ActiveMember, ActiveOrganization, OrganizationContext};

#[laravel_rust_organization::resolve_organization]
pub async fn dashboard(ctx: Option<OrganizationContext>) -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "organization": ctx.map(|c| c.organization.slug),
    }))
}

#[laravel_rust_organization::require_role::any(["owner", "billing"])]
pub async fn show_billing(org: ActiveOrganization) -> Json<serde_json::Value> {
    Json(serde_json::json!({ "organization": org.slug }))
}

#[laravel_rust_organization::require_permission::one("project", "create")]
pub async fn create_project(
    org: ActiveOrganization,
    member: ActiveMember,
    Json(payload): Json<serde_json::Value>,
) -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "organization": org.slug,
        "role": member.role,
        "payload": payload,
    }))
}
```

- Guards run left-to-right **before** the handler's extractors and body parsing, automatically resolving `OrganizationContext` if route middleware did not already run (and reusing it with no extra queries if it did).
- Multiple attributes can be stacked on the same handler and execute top-to-bottom.
- `#[require_permission::all(...)]` accepts declarative `(resource, actions)` lists (`[("project", ["create", "update"]), ("team", "read")]`) as well as any expression implementing `Into<PermissionMap>` (such as `PermissionRequest::new().allow(...)`).
- Use route `.middleware(...)` when protecting an entire route group, when earlier middleware (such as Inertia `share`) needs `request.organization_context()`, or when you need `route:list` / `.without_middleware::<...>()` visibility.

## Session Switching & Auto-Selection

- Call `ActiveOrganizationManager::set_active_organization` or `set_active_team` to switch or clear (`None`) the active workspace in the session.
- Set `OrganizationConfig::auto_set_active_org_on_login = true` (`ORGANIZATION_AUTO_SET_ACTIVE_ORG_ON_LOGIN=true`) to automatically select an initial organization in the session when a user has no active organization selected yet.

---

[Back to README](../README.md)
