use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use laravel::str::Uuid;
use laravel::time::Timestamp;

use crate::mail::InvitationMailData;
use crate::models::{Invitation, Member, Organization, Team, TeamMember};

/// Internal boxed `Send` future used for type-erased callbacks and traits.
pub(crate) type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Mutable payload passed to `before_create_organization` hooks.
#[derive(Clone, Debug)]
pub struct CreateOrganizationInput {
    pub name: String,
    pub slug: String,
    pub logo: Option<String>,
    pub metadata: Option<serde_json::Value>,
}

impl CreateOrganizationInput {
    pub fn new(name: impl Into<String>, slug: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            slug: slug.into(),
            logo: None,
            metadata: None,
        }
    }

    /// Creates an input whose `slug` is automatically derived from `name` via [`laravel::str::Str::slug`].
    pub fn from_name(name: impl Into<String>) -> Self {
        use laravel::str::Str;
        let name = name.into();
        let slug = name.slug();
        Self::new(name, slug)
    }

    pub fn logo(mut self, logo: impl Into<String>) -> Self {
        self.logo = Some(logo.into());
        self
    }

    pub fn metadata(mut self, metadata: serde_json::Value) -> Self {
        self.metadata = Some(metadata);
        self
    }
}

/// Mutable payload passed to `before_update_organization` hooks.
#[derive(Clone, Debug, Default)]
pub struct UpdateOrganizationInput {
    pub name: Option<String>,
    pub slug: Option<String>,
    /// `Some(Some(url))` sets logo, `Some(None)` clears logo, `None` leaves unchanged.
    pub logo: Option<Option<String>>,
    /// `Some(Some(val))` sets metadata, `Some(None)` clears metadata, `None` leaves unchanged.
    pub metadata: Option<Option<serde_json::Value>>,
}

impl UpdateOrganizationInput {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    pub fn slug(mut self, slug: impl Into<String>) -> Self {
        self.slug = Some(slug.into());
        self
    }

    pub fn logo(mut self, logo: Option<String>) -> Self {
        self.logo = Some(logo);
        self
    }

    pub fn metadata(mut self, metadata: Option<serde_json::Value>) -> Self {
        self.metadata = Some(metadata);
        self
    }
}

/// Mutable payload passed to `before_add_member` hooks and `MemberManager::add_member`.
#[derive(Clone, Debug)]
pub struct AddMemberInput {
    pub user_id: String,
    pub roles: Vec<String>,
    pub team_id: Option<Uuid>,
}

impl AddMemberInput {
    pub fn new(user_id: impl Into<String>, role: impl Into<String>) -> Self {
        Self {
            user_id: user_id.into(),
            roles: vec![role.into()],
            team_id: None,
        }
    }

    pub fn roles<I, S>(mut self, roles: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.roles = roles.into_iter().map(Into::into).collect();
        self
    }

    pub fn team_id(mut self, team_id: Uuid) -> Self {
        self.team_id = Some(team_id);
        self
    }
}

/// Mutable payload passed to `before_create_invitation` hooks.
#[derive(Clone, Debug)]
pub struct CreateInvitationHookData {
    pub email: String,
    pub roles: Vec<String>,
    pub team_id: Option<Uuid>,
    pub expires_at: Timestamp,
}

// Internal erased callback type aliases
pub(crate) type OrgLimitFn =
    Arc<dyn Fn(String) -> BoxFuture<'static, laravel::Result<Option<u64>>> + Send + Sync>;
pub(crate) type MembershipLimitFn =
    Arc<dyn Fn(Organization) -> BoxFuture<'static, laravel::Result<Option<u64>>> + Send + Sync>;
pub(crate) type InvitationLimitFn = Arc<
    dyn Fn(String, Organization) -> BoxFuture<'static, laravel::Result<Option<u64>>> + Send + Sync,
>;
pub(crate) type TeamLimitFn =
    Arc<dyn Fn(Organization) -> BoxFuture<'static, laravel::Result<Option<u64>>> + Send + Sync>;
pub(crate) type TeamMemberLimitFn = Arc<
    dyn Fn(Organization, Team) -> BoxFuture<'static, laravel::Result<Option<u64>>> + Send + Sync,
>;
pub(crate) type RoleLimitFn =
    Arc<dyn Fn(Organization) -> BoxFuture<'static, laravel::Result<Option<u64>>> + Send + Sync>;
pub(crate) type InitialActiveOrgFn =
    Arc<dyn Fn(String) -> BoxFuture<'static, laravel::Result<Option<Uuid>>> + Send + Sync>;
pub(crate) type SendInvitationEmailFn =
    Arc<dyn Fn(InvitationMailData) -> BoxFuture<'static, laravel::Result<()>> + Send + Sync>;

pub(crate) type BeforeCreateOrgHook = Arc<
    dyn Fn(
            CreateOrganizationInput,
            String,
        ) -> BoxFuture<'static, laravel::Result<CreateOrganizationInput>>
        + Send
        + Sync,
>;
pub(crate) type BeforeUpdateOrgHook = Arc<
    dyn Fn(
            UpdateOrganizationInput,
            Organization,
            Member,
        ) -> BoxFuture<'static, laravel::Result<UpdateOrganizationInput>>
        + Send
        + Sync,
>;
pub(crate) type BeforeDeleteOrgHook =
    Arc<dyn Fn(Organization, Member) -> BoxFuture<'static, laravel::Result<()>> + Send + Sync>;
pub(crate) type BeforeAddMemberHook = Arc<
    dyn Fn(AddMemberInput, Organization) -> BoxFuture<'static, laravel::Result<AddMemberInput>>
        + Send
        + Sync,
>;
pub(crate) type BeforeRemoveMemberHook =
    Arc<dyn Fn(Member, Organization) -> BoxFuture<'static, laravel::Result<()>> + Send + Sync>;
pub(crate) type BeforeUpdateMemberRoleHook = Arc<
    dyn Fn(Member, Vec<String>, Organization) -> BoxFuture<'static, laravel::Result<Vec<String>>>
        + Send
        + Sync,
>;
pub(crate) type BeforeCreateInvitationHook = Arc<
    dyn Fn(
            CreateInvitationHookData,
            Organization,
        ) -> BoxFuture<'static, laravel::Result<CreateInvitationHookData>>
        + Send
        + Sync,
>;
pub(crate) type BeforeInvitationActionHook =
    Arc<dyn Fn(Invitation, Organization) -> BoxFuture<'static, laravel::Result<()>> + Send + Sync>;
pub(crate) type BeforeCreateTeamHook =
    Arc<dyn Fn(String, Organization) -> BoxFuture<'static, laravel::Result<String>> + Send + Sync>;
pub(crate) type BeforeUpdateTeamHook = Arc<
    dyn Fn(String, Team, Organization) -> BoxFuture<'static, laravel::Result<String>> + Send + Sync,
>;
pub(crate) type BeforeDeleteTeamHook =
    Arc<dyn Fn(Team, Organization) -> BoxFuture<'static, laravel::Result<()>> + Send + Sync>;
pub(crate) type BeforeAddTeamMemberHook = Arc<
    dyn Fn(Team, String, Organization) -> BoxFuture<'static, laravel::Result<()>> + Send + Sync,
>;
pub(crate) type BeforeRemoveTeamMemberHook = Arc<
    dyn Fn(TeamMember, Team, Organization) -> BoxFuture<'static, laravel::Result<()>> + Send + Sync,
>;

/// Collection of dynamic limit resolvers and `before_*` lifecycle hooks registered on
/// [`OrganizationRegistry`](crate::OrganizationRegistry).
#[derive(Clone, Default)]
pub(crate) struct OrganizationHooks {
    pub(crate) organization_limit: Option<OrgLimitFn>,
    pub(crate) membership_limit: Option<MembershipLimitFn>,
    pub(crate) invitation_limit: Option<InvitationLimitFn>,
    pub(crate) maximum_teams: Option<TeamLimitFn>,
    pub(crate) maximum_members_per_team: Option<TeamMemberLimitFn>,
    pub(crate) maximum_roles_per_organization: Option<RoleLimitFn>,
    pub(crate) initial_active_organization: Option<InitialActiveOrgFn>,
    pub(crate) send_invitation_email: Option<SendInvitationEmailFn>,

    pub(crate) before_create_organization: Vec<BeforeCreateOrgHook>,
    pub(crate) before_update_organization: Vec<BeforeUpdateOrgHook>,
    pub(crate) before_delete_organization: Vec<BeforeDeleteOrgHook>,
    pub(crate) before_add_member: Vec<BeforeAddMemberHook>,
    pub(crate) before_remove_member: Vec<BeforeRemoveMemberHook>,
    pub(crate) before_update_member_role: Vec<BeforeUpdateMemberRoleHook>,
    pub(crate) before_create_invitation: Vec<BeforeCreateInvitationHook>,
    pub(crate) before_accept_invitation: Vec<BeforeInvitationActionHook>,
    pub(crate) before_reject_invitation: Vec<BeforeInvitationActionHook>,
    pub(crate) before_cancel_invitation: Vec<BeforeInvitationActionHook>,
    pub(crate) before_create_team: Vec<BeforeCreateTeamHook>,
    pub(crate) before_update_team: Vec<BeforeUpdateTeamHook>,
    pub(crate) before_delete_team: Vec<BeforeDeleteTeamHook>,
    pub(crate) before_add_team_member: Vec<BeforeAddTeamMemberHook>,
    pub(crate) before_remove_team_member: Vec<BeforeRemoveTeamMemberHook>,
}

impl std::fmt::Debug for OrganizationHooks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OrganizationHooks")
            .field(
                "before_create_organization",
                &self.before_create_organization.len(),
            )
            .field(
                "before_update_organization",
                &self.before_update_organization.len(),
            )
            .field(
                "before_delete_organization",
                &self.before_delete_organization.len(),
            )
            .field("before_add_member", &self.before_add_member.len())
            .field("before_remove_member", &self.before_remove_member.len())
            .field(
                "before_update_member_role",
                &self.before_update_member_role.len(),
            )
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn input_builders_populate_fields() {
        let create = CreateOrganizationInput::from_name("Acme & Co.!")
            .logo("https://cdn.test/logo.png")
            .metadata(json!({ "tier": "enterprise" }));
        assert_eq!(create.name, "Acme & Co.!");
        assert_eq!(create.slug, "acme-co");
        assert_eq!(create.logo.as_deref(), Some("https://cdn.test/logo.png"));
        assert_eq!(create.metadata, Some(json!({ "tier": "enterprise" })));

        let update = UpdateOrganizationInput::new()
            .name("Renamed")
            .slug("renamed")
            .logo(None)
            .metadata(Some(json!({ "active": true })));
        assert_eq!(update.name.as_deref(), Some("Renamed"));
        assert_eq!(update.slug.as_deref(), Some("renamed"));
        assert_eq!(update.logo, Some(None));
        assert_eq!(update.metadata, Some(Some(json!({ "active": true }))));

        let team_id = laravel::str::uuid();
        let add_member = AddMemberInput::new("user-1", "member")
            .roles(["admin", "billing"])
            .team_id(team_id);
        assert_eq!(add_member.user_id, "user-1");
        assert_eq!(add_member.roles, vec!["admin", "billing"]);
        assert_eq!(add_member.team_id, Some(team_id));
    }
}
