# Dynamic Limits, Events & Errors

Override static configuration limits dynamically per tenant, react to lifecycle mutations via native Laravel events, and handle structured `OrganizationError` responses.

## Dynamic Limits

Register async limit callbacks on `app.organizations()` inside `.with_services(...)` to compute per-user, per-organization, or per-team limits at runtime (for example, based on a billing plan). Returning `Ok(None)` means unlimited.

```rust
use laravel::Application;
use laravel_rust_organization::RegistersOrganizations;

Application::configure().with_services(|app| {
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
});
```

## Domain Events

All mutations dispatch native Laravel events from `laravel_rust_organization::events`:

| Domain | Events |
| --- | --- |
| Organizations | `OrganizationCreated`, `OrganizationUpdated`, `OrganizationDeleted` |
| Members | `MemberAdded`, `MemberRoleUpdated`, `MemberRemoved`, `MemberLeft` |
| Invitations | `InvitationCreated`, `InvitationAccepted`, `InvitationRejected`, `InvitationCanceled` |
| Teams | `TeamCreated`, `TeamUpdated`, `TeamDeleted`, `TeamMemberAdded`, `TeamMemberRemoved` |
| Dynamic Roles | `DynamicRoleCreated`, `DynamicRoleUpdated`, `DynamicRoleDeleted` |

Listen to them in `.with_events(...)`:

```rust
use laravel::Application;
use laravel::event::Event;
use laravel_rust_organization::events::{MemberAdded, OrganizationCreated};

Application::configure().with_events(|events, _| {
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

## Domain Errors (`OrganizationError`)

Every `OrganizationError` variant carries:

- An HTTP status code via `#[derive(laravel::errors::Status)]` (`400`, `401`, `403`, `404`, `409`, `410`, or `422`).
- A stable snake_case machine-readable code via `error.code()` (for example, `"organization_slug_taken"`, `"insufficient_permissions"`, `"invitation_expired"`).
- A localized message via `error.translated_message()` (see [Localization](localization.md)), while `Display` (`error.to_string()`) retains English for logs and backtraces.

`OrganizationServiceProvider` automatically suppresses exception reporting (`dont_report::<OrganizationError>()`) and registers a JSON renderer for requests where `request.wants_json()` is true:

```json
{
    "error": "organization_slug_taken",
    "message": "Organization slug `acme` is already taken."
}
```

Because application `.with_errors(...)` callbacks run after service providers, you can override the renderer for `OrganizationError` in your application whenever you need a custom error envelope.

---

[Back to README](../README.md)
