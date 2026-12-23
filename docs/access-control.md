# Access Control, Policies & Dynamic Roles

`AccessControl` is the single RBAC source of truth for static roles (`owner`, `admin`, `member`, plus custom roles) and governs all package policies, managers, `Member::has_permission`, and `RequirePermission` middleware.

## Customizing Static Roles & Permissions

Configure resources and roles inside `.with_services(...)` via `app.organizations().access_control(...)`:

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

Configuration is validated at boot — referencing undeclared resources/actions or configuring an unregistered `creator_role` / `default_member_role` fails startup early.

## Refining RBAC with Laravel `#[policy]` Structs

Built-in policies (`OrganizationPolicy`, `MemberPolicy`, `InvitationPolicy`, `TeamPolicy`, and `OrganizationRolePolicy`) enforce `AccessControl` permissions across package operations.

Combine them with standard Laravel `#[policy]` structs for model- or context-specific rules such as record ownership or archived state:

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

Apply policies imperatively in handlers or declaratively on `#[laravel::input]` structs:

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

## Dynamic Roles (`RoleManager`)

Enable `OrganizationConfig::dynamic_access_control_enabled = true` (or `ORGANIZATION_DYNAMIC_ACCESS_CONTROL_ENABLED=true`) to let organizations define and manage custom roles at runtime in the `organization_roles` table via `RoleManager`.

Permissions assigned to dynamic roles must be declared on `AccessControl::resource(...)`, and static role names are reserved so dynamic roles cannot shadow them (`ReservedRoleName`).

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

Deleting a dynamic role that is still assigned to any member or active pending invitation is rejected with `OrganizationError::RoleInUse`.

---

[Back to README](../README.md)
