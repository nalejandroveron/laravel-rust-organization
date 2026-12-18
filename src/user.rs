use laravel::auth::{self, Authenticatable};

/// Bridge trait connecting a host application's [`Authenticatable`] `User` model to
/// `laravel-rust-organization`.
///
/// Because Laravel packages cannot register authentication guards or own the application's
/// `users` table, host applications implement this small trait on their `User` struct:
///
/// ```no_run
/// # use laravel::auth::{Authenticatable, RememberToken};
/// # use laravel::hash::PasswordHash;
/// # use laravel::model::model;
/// # use laravel_rust_organization::OrganizationUser;
/// # #[model]
/// # #[derive(Authenticatable)]
/// # pub struct User {
/// #     pub id: u64,
/// #     pub name: String,
/// #     pub email: String,
/// #     #[serde(skip)]
/// #     pub password: PasswordHash,
/// #     #[serde(skip)]
/// #     pub remember_token: Option<RememberToken>,
/// # }
/// impl OrganizationUser for User {
///     fn organization_user_id(&self) -> String {
///         self.id.to_string()
///     }
///
///     fn organization_email(&self) -> &str {
///         &self.email
///     }
///
///     fn organization_display_name(&self) -> Option<&str> {
///         Some(&self.name)
///     }
/// }
/// ```
pub trait OrganizationUser: Authenticatable + Clone + Send + Sync + 'static {
    /// Canonical string identifier for this user (`u64`, `i64`, `Uuid`, `Ulid`, or `String`).
    fn organization_user_id(&self) -> String;

    /// The user's email address (used for invitation ownership matching).
    fn organization_email(&self) -> &str;

    /// Optional display name for invitation emails and audit events.
    fn organization_display_name(&self) -> Option<&str> {
        None
    }
}

/// Normalizes an email address (trimmed and lowercased) for case-insensitive matching across
/// PostgreSQL, SQLite, and MySQL/MariaDB.
pub fn normalize_email(email: &str) -> String {
    email.trim().to_ascii_lowercase()
}

/// Generic wrapper over [`laravel::auth::has_verified_email`].
///
/// Returns `true` when `U` derives `MustVerifyEmail` and has verified its email, OR when `U`
/// does not derive `MustVerifyEmail` (matching Laravel Rust's package convention).
pub fn user_has_verified_email<U: Authenticatable + 'static>(user: &U) -> bool {
    auth::has_verified_email(user)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_email_trims_and_lowercases() {
        assert_eq!(
            normalize_email("  Alice.Smith+Tag@Example.COM \n"),
            "alice.smith+tag@example.com"
        );
        assert_eq!(normalize_email("bob@acme.io"), "bob@acme.io");
    }
}
