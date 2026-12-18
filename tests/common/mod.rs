#![allow(dead_code)]

use laravel::auth::{Authenticatable, MustVerifyEmail, RememberToken};
use laravel::container::Registrar;
use laravel::foundation::{ApplicationBuilder, ServiceProvider};
use laravel::hash::PasswordHash;
use laravel::mail::Address;
use laravel::model::{self, create, model};
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use laravel_rust_organization::{OrganizationServiceProvider, OrganizationUser};

laravel::db::migrations!(fn test_migrations = "tests/migrations");

#[model]
#[derive(Authenticatable, MustVerifyEmail)]
pub struct User {
    pub id: u64,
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

impl From<&User> for Address {
    fn from(user: &User) -> Self {
        Address::new(&user.email).with_name(&user.name)
    }
}

impl OrganizationUser for User {
    fn organization_user_id(&self) -> String {
        self.id.to_string()
    }

    fn organization_email(&self) -> &str {
        &self.email
    }

    fn organization_display_name(&self) -> Option<&str> {
        Some(&self.name)
    }
}

#[laravel::auth::page(verify_email)]
pub async fn verify_email_stub() -> &'static str {
    "verified"
}

struct TestAuthPagesProvider;

impl ServiceProvider for TestAuthPagesProvider {
    fn register(&self, app: &mut Registrar) {
        app.routing().web(|route| {
            route.get("/verify-email/{id}/{hash}", verify_email_stub);
        });
    }
}

pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([("DATABASE_URL", "sqlite::memory:")])
        .with_migrations(test_migrations())
        .with_auth(|auth, _| {
            auth.session::<model::Users<User>>();
            auth.discover(env!("CARGO_CRATE_NAME"));
        })
        .with_providers(|providers| {
            providers.add(TestAuthPagesProvider);
            providers.add(OrganizationServiceProvider::<User>::new());
        })
        .refresh_database()
}

pub fn create_app() -> Application {
    configure().create()
}

pub async fn create_verified_user(name: &str, email: &str) -> laravel::Result<User> {
    create!(User {
        name,
        email,
        email_verified_at: Some(laravel::now()),
        password: "password123",
    })
    .await
}

pub async fn create_unverified_user(name: &str, email: &str) -> laravel::Result<User> {
    create!(User {
        name,
        email,
        email_verified_at: None,
        password: "password123",
    })
    .await
}
