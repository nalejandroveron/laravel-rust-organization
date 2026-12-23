# Teams

Enable `OrganizationConfig::teams_enabled = true` (or `ORGANIZATION_TEAMS_ENABLED=true`) to organize members into sub-teams within an organization using `TeamManager`.

When teams are disabled, all `TeamManager` operations fail with `OrganizationError::TeamsDisabled` (`403`).

## Managing Teams & Team Memberships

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

## Team Invitations & Member Additions

- Pass `.team_id(team.id)` on `CreateInvitationInput` to automatically add the invitee to that team upon acceptance.
- Pass `.team_id(team.id)` on `AddMemberInput` when adding a member directly through `MemberManager::add_member`.

## Limits & Safeguards

- **Maximum teams per organization**: configure `OrganizationConfig::maximum_teams` (`ORGANIZATION_MAXIMUM_TEAMS`) or override dynamically via `app.organizations().maximum_teams(...)`.
- **Maximum members per team**: configure `OrganizationConfig::maximum_members_per_team` (`ORGANIZATION_MAXIMUM_MEMBERS_PER_TEAM`) or override dynamically via `app.organizations().maximum_members_per_team(...)`.
- **Last-team protection**: set `OrganizationConfig::allow_removing_all_teams = false` (`ORGANIZATION_ALLOW_REMOVING_ALL_TEAMS=false`) to prevent removing the final team in an organization (`CannotRemoveLastTeam`).
- **Team-scoped feature flags**: `Team` implements `laravel::feature::HasFeatures`, supporting direct team flags and cascading team → organization fallbacks (see [Feature Flags](feature-flags.md)).

---

[Back to README](../README.md)
