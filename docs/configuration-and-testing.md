# Configuration, Factories & Testing

Reference for all `OrganizationConfig` environment variables, `#[factory]` builders, and testing utilities.

## Configuration Reference

Every `OrganizationConfig` field can be set via environment variables or overridden in code via `.with_config(|config, _| { config.section_mut::<OrganizationConfig>()... })`:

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

## Model Factories & Relationships

All package models ship with `#[factory]` builders and typed relationships (`Organization::members`, `Organization::teams`, `Organization::invitations`, `Organization::roles`):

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

let team = Team::factory()
    .for_(Team::organization, &org)
    .create()
    .await?;

let invite = Invitation::factory()
    .with_role("admin")
    .for_(Invitation::organization, &org)
    .create()
    .await?;
```

## Running the Test Suite

```shell
cargo test --workspace --all-targets
cargo test --workspace --doc
```

---

[Back to README](../README.md)
