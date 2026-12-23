#![allow(missing_docs)]

mod common;

use std::fmt;

use laravel::auth::{Authenticatable, MustVerifyEmail, RememberToken};
use laravel::db::schema::ReferentialAction;
use laravel::db::{self, Decode, Row, Value};
use laravel::hash::PasswordHash;
use laravel::model::{KeySource, ModelKey, create, model};
use laravel::str::Uuid;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use laravel_rust_organization::{
    AddMemberInput, CreateInvitationInput, CreateOrganizationInput, Invitation, InvitationManager,
    Member, MemberIdentifier, MemberManager, OrganizationConfig, OrganizationError,
    OrganizationManager, OrganizationServiceProvider, OrganizationUser, TeamManager, TeamMember,
    UserId,
};
use serde::{Deserialize, Serialize};

laravel::db::migrations!(fn uuid_user_migrations = "tests/migrations_uuid_users");
laravel::db::migrations!(fn string_user_migrations = "tests/migrations_string_users");
laravel::db::migrations!(fn bad_pk_col_migrations = "tests/migrations_bad_pk_col");
laravel::db::migrations!(fn bad_pk_type_migrations = "tests/migrations_bad_pk_type");
laravel::db::migrations!(fn non_unique_pk_migrations = "tests/migrations_non_unique_pk");

#[model(table = "uuid_users")]
#[derive(Authenticatable, MustVerifyEmail)]
pub struct UuidUser {
    pub id: Uuid,
    pub name: String,
    pub email: String,
    pub email_verified_at: Option<Timestamp>,
    #[serde(skip)]
    pub password: PasswordHash,
    #[serde(skip)]
    pub remember_token: Option<RememberToken>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl OrganizationUser for UuidUser {
    fn organization_email(&self) -> &str {
        &self.email
    }

    fn organization_display_name(&self) -> Option<String> {
        Some(self.name.clone())
    }
}

#[model(table = "string_users")]
#[derive(Authenticatable, MustVerifyEmail)]
pub struct StringUser {
    #[key]
    #[auth(id)]
    pub user_key: String,
    pub name: String,
    pub email: String,
    pub email_verified_at: Option<Timestamp>,
    #[serde(skip)]
    pub password: PasswordHash,
    #[serde(skip)]
    pub remember_token: Option<RememberToken>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl OrganizationUser for StringUser {
    fn organization_email(&self) -> &str {
        &self.email
    }

    fn organization_display_name(&self) -> Option<String> {
        Some(self.name.clone())
    }
}

fn u64_app_with_teams() -> Application {
    common::configure()
        .with_config(|config, _| {
            let org = config.section_mut::<OrganizationConfig>();
            org.teams_enabled = true;
            org.send_default_invitation_email = false;
        })
        .create()
}

fn uuid_app() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([("DATABASE_URL", "sqlite::memory:")])
        .with_migrations(uuid_user_migrations())
        .with_providers(|p| {
            p.add(OrganizationServiceProvider::<UuidUser>::new());
        })
        .with_config(|config, _| {
            config
                .section_mut::<OrganizationConfig>()
                .send_default_invitation_email = false;
        })
        .refresh_database()
        .create()
}

fn string_app() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([("DATABASE_URL", "sqlite::memory:")])
        .with_migrations(string_user_migrations())
        .with_providers(|p| {
            p.add(OrganizationServiceProvider::<StringUser>::new());
        })
        .with_config(|config, _| {
            config
                .section_mut::<OrganizationConfig>()
                .send_default_invitation_email = false;
        })
        .refresh_database()
        .create()
}

#[laravel::test(app = u64_app_with_teams)]
async fn u64_users_have_real_fks_native_joins_and_cascade_semantics(
    app: Application,
) -> laravel::Result<()> {
    // 1. Inspect FKs on members, team_members, and invitations.
    let (member_fks, team_member_fks, invitation_fks) = db::transaction(async |tx| {
        Ok((
            tx.schema().foreign_keys("members").await?,
            tx.schema().foreign_keys("team_members").await?,
            tx.schema().foreign_keys("invitations").await?,
        ))
    })
    .await?;

    let member_user_fk = member_fks
        .iter()
        .find(|fk| fk.columns == vec!["user_id"])
        .expect("members.user_id FK must exist");
    assert_eq!(member_user_fk.foreign_table, "users");
    assert_eq!(member_user_fk.foreign_columns, vec!["id"]);
    assert_eq!(member_user_fk.on_delete, ReferentialAction::Cascade);

    let tm_user_fk = team_member_fks
        .iter()
        .find(|fk| fk.columns == vec!["user_id"])
        .expect("team_members.user_id FK must exist");
    assert_eq!(tm_user_fk.foreign_table, "users");
    assert_eq!(tm_user_fk.foreign_columns, vec!["id"]);
    assert_eq!(tm_user_fk.on_delete, ReferentialAction::Cascade);

    let inv_user_fk = invitation_fks
        .iter()
        .find(|fk| fk.columns == vec!["inviter_id"])
        .expect("invitations.inviter_id FK must exist");
    assert_eq!(inv_user_fk.foreign_table, "users");
    assert_eq!(inv_user_fk.foreign_columns, vec!["id"]);
    assert_eq!(inv_user_fk.on_delete, ReferentialAction::SetNull);

    // 2. Setup org, team, members, and pending invitation.
    let orgs = app.resolve::<OrganizationManager>().await;
    let members = app.resolve::<MemberManager>().await;
    let teams = app.resolve::<TeamManager>().await;
    let invitations = app.resolve::<InvitationManager>().await;

    let owner = common::create_verified_user("Owner", "fk-owner@example.com").await?;
    let admin = common::create_verified_user("Admin", "fk-admin@example.com").await?;
    let invitee = common::create_verified_user("Invitee", "fk-invitee@example.com").await?;

    let (org, _) = orgs
        .create(&owner, CreateOrganizationInput::new("FK Corp", "fk-corp"))
        .await?;
    let team = teams.create_team(&owner, org.id, "Core").await?;

    // Nonexistent user_id is rejected by the database FK constraint.
    let ghost = members
        .add_member(org.id, AddMemberInput::new(999_999_u64, "member"))
        .await;
    assert!(
        ghost.is_err(),
        "FK constraint must reject nonexistent user_id"
    );

    members
        .add_member(
            org.id,
            AddMemberInput::new(admin.id, "admin").team_id(team.id),
        )
        .await?;

    let created_inv = invitations
        .invite(
            &admin,
            org.id,
            CreateInvitationInput::new("fk-invitee@example.com").role("member"),
        )
        .await?;
    assert_eq!(
        created_inv.invitation.inviter_id,
        Some(UserId::Unsigned(admin.id))
    );

    // 3. Native SQL JOIN with zero casts.
    let joined: Vec<(UserId, String, String)> = db::table("members")
        .join("users", db::col("users.id").eq(db::col("members.user_id")))
        .filter(db::col("members.organization_id").eq(org.id))
        .order_by(db::col("users.email").asc())
        .select(["members.user_id", "members.role", "users.email"])
        .get()
        .await?;
    assert_eq!(
        joined,
        vec![
            (
                UserId::Unsigned(admin.id),
                "admin".to_owned(),
                "fk-admin@example.com".to_owned()
            ),
            (
                UserId::Unsigned(owner.id),
                "owner".to_owned(),
                "fk-owner@example.com".to_owned()
            ),
        ]
    );

    // 4. Deleting admin cascades their Member + TeamMember rows AND sets inviter_id = NULL on the pending invitation.
    let admin_id = admin.id;
    admin.delete().await?;

    assert!(
        Member::query()
            .filter(Member::user_id.eq(UserId::Unsigned(admin_id)))
            .first()
            .await?
            .is_none(),
        "ON DELETE CASCADE must remove members row"
    );
    assert!(
        TeamMember::query()
            .filter(TeamMember::user_id.eq(UserId::Unsigned(admin_id)))
            .first()
            .await?
            .is_none(),
        "ON DELETE CASCADE must remove team_members row"
    );

    let persisted_inv = Invitation::find(created_inv.invitation.id)
        .await?
        .expect("pending invitation must survive inviter deletion");
    assert_eq!(persisted_inv.inviter_id, None);

    // Invitee can still accept the invitation after the inviter was deleted!
    let (_accepted, new_member) = invitations
        .accept(&invitee, created_inv.invitation.id)
        .await?;
    assert_eq!(new_member.user_id, UserId::Unsigned(invitee.id));

    Ok(())
}

#[laravel::test(app = uuid_app)]
async fn uuid_users_on_custom_table_get_matching_fk_and_cascade(
    app: Application,
) -> laravel::Result<()> {
    let fks = db::transaction(async |tx| tx.schema().foreign_keys("members").await).await?;
    let user_fk = fks
        .iter()
        .find(|fk| fk.columns == vec!["user_id"])
        .expect("members.user_id FK must exist");
    assert_eq!(user_fk.foreign_table, "uuid_users");
    assert_eq!(user_fk.foreign_columns, vec!["id"]);
    assert_eq!(user_fk.on_delete, ReferentialAction::Cascade);

    let owner = create!(UuidUser {
        name: "UUID Owner",
        email: "uuid-owner@example.com",
        email_verified_at: Some(laravel::now()),
        password: "password123",
    })
    .await?;

    let orgs = app.resolve::<OrganizationManager>().await;
    let members = app.resolve::<MemberManager>().await;
    let (org, member) = orgs
        .create(&owner, CreateOrganizationInput::new("UUID Org", "uuid-org"))
        .await?;
    assert_eq!(member.user_id, UserId::Uuid(owner.id));
    assert_eq!(
        UserId::parse_for_active_schema(&owner.id.to_string()).unwrap(),
        UserId::Uuid(owner.id)
    );

    // Ghost UUID rejected by FK.
    assert!(
        members
            .add_member(org.id, AddMemberInput::new(laravel::str::uuid(), "member"))
            .await
            .is_err()
    );

    // Native JOIN on uuid_users.id.
    let joined: Vec<(UserId, String)> = db::table("members")
        .join(
            "uuid_users",
            db::col("uuid_users.id").eq(db::col("members.user_id")),
        )
        .select(["members.user_id", "uuid_users.email"])
        .get()
        .await?;
    assert_eq!(
        joined,
        vec![(UserId::Uuid(owner.id), "uuid-owner@example.com".to_owned())]
    );

    // Cascade on delete.
    owner.delete().await?;
    assert_eq!(Member::query().count().await?, 0);

    Ok(())
}

#[laravel::test(app = string_app)]
async fn string_users_with_custom_pk_column_get_matching_fk_and_cascade(
    app: Application,
) -> laravel::Result<()> {
    let fks = db::transaction(async |tx| tx.schema().foreign_keys("members").await).await?;
    let user_fk = fks
        .iter()
        .find(|fk| fk.columns == vec!["user_id"])
        .expect("members.user_id FK must exist");
    assert_eq!(user_fk.foreign_table, "string_users");
    assert_eq!(user_fk.foreign_columns, vec!["user_key"]);
    assert_eq!(user_fk.on_delete, ReferentialAction::Cascade);

    let owner = create!(StringUser {
        user_key: "usr_01JSTRING",
        name: "String Owner",
        email: "str-owner@example.com",
        email_verified_at: Some(laravel::now()),
        password: "password123",
    })
    .await?;

    let orgs = app.resolve::<OrganizationManager>().await;
    let (org, member) = orgs
        .create(&owner, CreateOrganizationInput::new("Str Org", "str-org"))
        .await?;
    assert_eq!(member.user_id, UserId::Text("usr_01JSTRING".into()));

    // Native JOIN on string_users.user_key.
    let joined: Vec<(UserId, String)> = db::table("members")
        .join(
            "string_users",
            db::col("string_users.user_key").eq(db::col("members.user_id")),
        )
        .filter(db::col("members.organization_id").eq(org.id))
        .select(["members.user_id", "string_users.name"])
        .get()
        .await?;
    assert_eq!(
        joined,
        vec![(
            UserId::Text("usr_01JSTRING".into()),
            "String Owner".to_owned()
        )]
    );

    // Cascade on delete.
    owner.delete().await?;
    assert_eq!(Member::query().count().await?, 0);

    Ok(())
}

// --- Error-path hardening tests ---

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CustomAccountId(pub u64);

impl fmt::Display for CustomAccountId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl From<CustomAccountId> for Value<'static> {
    fn from(v: CustomAccountId) -> Self {
        Value::UnsignedInteger(Some(v.0))
    }
}

impl From<&CustomAccountId> for Value<'_> {
    fn from(v: &CustomAccountId) -> Self {
        Value::UnsignedInteger(Some(v.0))
    }
}

impl Decode for CustomAccountId {
    fn decode(row: &Row, index: usize) -> laravel::Result<Self> {
        Ok(Self(u64::decode(row, index)?))
    }
}

impl ModelKey for CustomAccountId {
    fn source() -> KeySource<Self> {
        KeySource::Database
    }
}

#[model(table = "users", route_key = "email")]
#[derive(Authenticatable)]
pub struct UnsupportedKeyUser {
    pub id: CustomAccountId,
    pub email: String,
    #[serde(skip)]
    pub password: PasswordHash,
    #[serde(skip)]
    pub remember_token: Option<RememberToken>,
}

impl OrganizationUser for UnsupportedKeyUser {
    fn organization_email(&self) -> &str {
        &self.email
    }
}

#[laravel::test]
async fn migration_fails_clearly_when_users_table_does_not_exist() {
    // No `users` migration registered — simulates missing table or migration timestamp after 2026_01_01_000002.
    let err = Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([("DATABASE_URL", "sqlite::memory:")])
        .with_providers(|p| {
            p.add(OrganizationServiceProvider::<common::User>::new());
        })
        .refresh_database()
        .create()
        .boot()
        .await
        .expect_err("must fail when users table does not exist");

    let msg = format!("{err:?}");
    assert!(
        msg.contains("Table `users`")
            && msg.contains("does not exist")
            && msg.contains("2026_01_01_000002"),
        "unexpected error message: {msg}"
    );
}

#[laravel::test]
async fn migration_fails_clearly_when_user_pk_column_is_missing() {
    let err = Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([("DATABASE_URL", "sqlite::memory:")])
        .with_migrations(bad_pk_col_migrations())
        .with_providers(|p| {
            p.add(OrganizationServiceProvider::<common::User>::new());
        })
        .refresh_database()
        .create()
        .boot()
        .await
        .expect_err("must fail when users.id column does not exist");

    let msg = format!("{err:?}");
    assert!(
        msg.contains("users.id") && msg.contains("does not exist") && msg.contains("uid"),
        "unexpected error message: {msg}"
    );
}

#[laravel::test]
async fn migration_fails_clearly_when_user_pk_type_mismatches_model() {
    // `common::User` has `id: u64`, while `bad_pk_type_migrations` creates `table.uuid("id").primary()`.
    let err = Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([("DATABASE_URL", "sqlite::memory:")])
        .with_migrations(bad_pk_type_migrations())
        .with_providers(|p| {
            p.add(OrganizationServiceProvider::<common::User>::new());
        })
        .refresh_database()
        .create()
        .boot()
        .await
        .expect_err("must fail on u64 model vs uuid/varchar column");

    let msg = format!("{err:?}");
    assert!(
        msg.contains("Column type mismatch")
            && msg.contains("users.id")
            && msg.contains("unsigned integer"),
        "unexpected error message: {msg}"
    );
}

#[laravel::test]
async fn migration_fails_clearly_when_user_key_column_is_not_primary_or_unique() {
    let err = Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([("DATABASE_URL", "sqlite::memory:")])
        .with_migrations(non_unique_pk_migrations())
        .with_providers(|p| {
            p.add(OrganizationServiceProvider::<common::User>::new());
        })
        .refresh_database()
        .create()
        .boot()
        .await
        .expect_err("must fail when users.id has no primary or unique index");

    let msg = format!("{err:?}");
    assert!(
        msg.contains("users.id") && msg.contains("primary key or single-column unique index"),
        "unexpected error message: {msg}"
    );
}

#[laravel::test]
async fn boot_fails_clearly_for_unsupported_custom_model_key_type() {
    let err = Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([("DATABASE_URL", "sqlite::memory:")])
        .with_providers(|p| {
            p.add(OrganizationServiceProvider::<UnsupportedKeyUser>::new());
        })
        .create()
        .boot()
        .await
        .expect_err("must fail for unsupported custom ModelKey newtype");

    let msg = format!("{err:?}");
    assert!(
        msg.contains("Unsupported OrganizationUser primary key type")
            && msg.contains("CustomAccountId"),
        "unexpected error message: {msg}"
    );
}

#[laravel::test(app = u64_app_with_teams)]
async fn runtime_rejects_mismatched_user_id_variant_and_bad_parse(
    app: Application,
) -> laravel::Result<()> {
    let orgs = app.resolve::<OrganizationManager>().await;
    let members = app.resolve::<MemberManager>().await;
    let teams = app.resolve::<TeamManager>().await;

    let owner = common::create_verified_user("Owner", "mismatch-owner@example.com").await?;
    let (org, _) = orgs
        .create(
            &owner,
            CreateOrganizationInput::new("Mismatch Org", "mismatch-org"),
        )
        .await?;
    let team = teams.create_team(&owner, org.id, "Ops").await?;

    // Passing a string UserId when User::id is u64 returns OrganizationError::InvalidUserId (422).
    let err = members
        .add_member(org.id, AddMemberInput::new("42", "member"))
        .await
        .unwrap_err();
    let org_err = err
        .downcast_ref::<OrganizationError>()
        .expect("must downcast to OrganizationError");
    assert_eq!(org_err.code(), "invalid_user_id");
    assert!(org_err.to_string().contains("unsigned integer"));

    // Same validation on remove_member(UserId), add_team_member, remove_team_member, list_for_user_id.
    let err = members
        .remove_member(&owner, org.id, MemberIdentifier::UserId(UserId::from("42")))
        .await
        .unwrap_err();
    assert_eq!(
        err.downcast_ref::<OrganizationError>().unwrap().code(),
        "invalid_user_id"
    );

    let err = teams
        .add_team_member(&owner, team.id, "42")
        .await
        .unwrap_err();
    assert_eq!(
        err.downcast_ref::<OrganizationError>().unwrap().code(),
        "invalid_user_id"
    );

    let err = orgs.list_for_user_id("42").await.unwrap_err();
    assert_eq!(
        err.downcast_ref::<OrganizationError>().unwrap().code(),
        "invalid_user_id"
    );

    // parse_for_active_schema returns OrganizationError::InvalidUserId on bad input.
    let parse_err = UserId::parse_for_active_schema("not-a-number").unwrap_err();
    assert_eq!(parse_err.code(), "invalid_user_id");
    assert!(parse_err.to_string().contains("users.id"));

    Ok(())
}
