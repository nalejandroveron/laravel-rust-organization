use laravel::config::Section;

/// Configuration section for `laravel-rust-organization`.
///
/// Consuming applications can override any field via environment variables or in `src/app.rs`:
///
/// ```no_run
/// # use laravel::Application;
/// # use laravel_rust_organization::OrganizationConfig;
/// Application::configure().with_config(|config, _| {
///     let org = config.section_mut::<OrganizationConfig>();
///     org.teams_enabled = true;
///     org.dynamic_access_control_enabled = true;
/// });
/// ```
#[derive(Debug, Clone, Section)]
pub struct OrganizationConfig {
    /// Maximum number of organizations a single user may create (`None` = unlimited).
    #[env("ORGANIZATION_LIMIT")]
    pub organization_limit: Option<u64>,

    /// Role assigned to the user who creates an organization (`"owner"` or `"admin"`).
    #[env("ORGANIZATION_CREATOR_ROLE", default = "owner")]
    pub creator_role: String,

    /// Default role assigned to newly invited or added members when unspecified.
    #[env("ORGANIZATION_DEFAULT_MEMBER_ROLE", default = "member")]
    pub default_member_role: String,

    /// Maximum number of members allowed per organization (`None` = unlimited; Better Auth default: 100).
    #[env("ORGANIZATION_MEMBERSHIP_LIMIT", default = 100)]
    pub membership_limit: Option<u64>,

    /// Lifetime of newly created invitations in seconds (default: 48 hours = 172,800s).
    #[env("ORGANIZATION_INVITATION_EXPIRES_IN", default = 172_800)]
    pub invitation_expires_in_secs: u64,

    /// Whether re-inviting an already-invited email cancels previous pending invitations automatically.
    #[env("ORGANIZATION_CANCEL_PENDING_INVITATIONS_ON_REINVITE", default = false)]
    pub cancel_pending_invitations_on_reinvite: bool,

    /// Maximum number of pending invitations a user may send (`None` = unlimited; Better Auth default: 100).
    #[env("ORGANIZATION_INVITATION_LIMIT", default = 100)]
    pub invitation_limit: Option<u64>,

    /// Whether accepting, rejecting, or reading an invitation requires the recipient's email to be verified.
    ///
    /// Matches Better Auth's default (`false`) for opaque invitation IDs/tokens so newly invited
    /// users without an account can sign up and accept immediately. Note that listing a user's own
    /// pending invitations by email ALWAYS requires a verified email regardless of this setting.
    #[env(
        "ORGANIZATION_REQUIRE_EMAIL_VERIFICATION_ON_INVITATION",
        default = false
    )]
    pub require_email_verification_on_invitation: bool,

    /// Whether the default invitation mailable is queued automatically when creating invitations.
    #[env("ORGANIZATION_SEND_DEFAULT_INVITATION_EMAIL", default = true)]
    pub send_default_invitation_email: bool,

    /// Whether sub-teams inside organizations are enabled.
    #[env("ORGANIZATION_TEAMS_ENABLED", default = false)]
    pub teams_enabled: bool,

    /// Maximum number of teams per organization (`None` = unlimited).
    #[env("ORGANIZATION_MAXIMUM_TEAMS")]
    pub maximum_teams: Option<u64>,

    /// Maximum number of members per team (`None` = unlimited).
    #[env("ORGANIZATION_MAXIMUM_MEMBERS_PER_TEAM")]
    pub maximum_members_per_team: Option<u64>,

    /// Whether removing the last remaining team in an organization is permitted.
    #[env("ORGANIZATION_ALLOW_REMOVING_ALL_TEAMS", default = true)]
    pub allow_removing_all_teams: bool,

    /// Whether runtime database-backed Dynamic Access Control (`organization_roles`) is enabled.
    #[env("ORGANIZATION_DYNAMIC_ACCESS_CONTROL_ENABLED", default = false)]
    pub dynamic_access_control_enabled: bool,

    /// Maximum number of dynamic roles per organization (`None` = unlimited).
    #[env("ORGANIZATION_MAXIMUM_ROLES_PER_ORGANIZATION")]
    pub maximum_roles_per_organization: Option<u64>,

    /// HTTP header name used to resolve the active organization on stateless/API requests.
    #[env("ORGANIZATION_ACTIVE_ORG_HEADER", default = "x-organization-id")]
    pub active_org_header: String,

    /// HTTP header name used to resolve the active organization by slug on stateless/API requests.
    #[env("ORGANIZATION_ACTIVE_ORG_SLUG_HEADER", default = "x-organization-slug")]
    pub active_org_slug_header: String,

    /// HTTP header name used to resolve the active team on stateless/API requests.
    #[env("ORGANIZATION_ACTIVE_TEAM_HEADER", default = "x-team-id")]
    pub active_team_header: String,

    /// Route parameter name inspected when resolving the active organization from URL segments.
    #[env("ORGANIZATION_ACTIVE_ORG_ROUTE_PARAM", default = "organization")]
    pub active_org_route_param: String,

    /// Session key storing the active organization ID on `web` routes.
    #[env(
        "ORGANIZATION_SESSION_ACTIVE_ORG_KEY",
        default = "organization.active_organization_id"
    )]
    pub session_active_org_key: String,

    /// Session key storing the active team ID on `web` routes.
    #[env(
        "ORGANIZATION_SESSION_ACTIVE_TEAM_KEY",
        default = "organization.active_team_id"
    )]
    pub session_active_team_key: String,

    /// Whether to automatically set an active organization in the session when a user logs in.
    #[env("ORGANIZATION_AUTO_SET_ACTIVE_ORG_ON_LOGIN", default = false)]
    pub auto_set_active_org_on_login: bool,
}
