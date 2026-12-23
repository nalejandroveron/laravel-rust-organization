# Organizations & Memberships

Manage organizations, slugs, and memberships with `OrganizationManager` and `MemberManager`.

## User Model Integration (`OrganizationUser`)

`OrganizationUser` requires `Authenticatable + Model`. When `OrganizationServiceProvider::<User>` runs, it inspects your `User` table, primary key column, and key type (`u64`, `i64`, `Uuid`, `Ulid`, or `String`) to:

- Create matching foreign keys during migrations (`ON DELETE CASCADE` on `members` and `team_members`, `ON DELETE SET NULL` on `invitations.inviter_id`).
- Derive `organization_user_id()` automatically without manual conversion boilerplate.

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

`organization_display_name` defaults to `None` if omitted, and is used to personalize invitation emails when present.

## Organizations (`OrganizationManager`)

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

### Key Behaviors

- **Slug normalization & validation**: slugs are normalized via `validate_and_normalize_slug` and enforced unique at the database level (`SlugTaken` / `InvalidSlug`).
- **Creator membership**: creating an organization automatically adds the creator with `OrganizationConfig::creator_role` (default `"owner"`).
- **Per-user limits**: respects `OrganizationConfig::organization_limit` or a dynamic `organization_limit(...)` hook on `app.organizations()`.

## Memberships (`MemberManager`)

Use `MemberManager` for server-side additions, paginated membership queries, multi-role updates, member removal, and voluntary departures.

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

### Invariants Enforced Automatically

- **Owner escalation guard**: only an organization `owner` may assign, modify, or remove the `owner` role (`OwnerRoleEscalationDenied`).
- **Last-owner protection**: the final remaining `owner` cannot be removed, demoted, or leave (`LastOwnerCannotBeRemoved`).
- **Membership limits**: enforces `OrganizationConfig::membership_limit` or a dynamic `membership_limit(...)` hook (`MembershipLimitReached`).

---

[Back to README](../README.md)
