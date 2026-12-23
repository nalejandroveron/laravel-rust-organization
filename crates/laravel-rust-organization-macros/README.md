# `laravel-rust-organization-macros`

Procedural attribute macros (`#[page(..)]`, `#[resolve_organization]`, `#[require_active_organization]`, `#[require_role::one(..)]`, `#[require_role::any(..)]`, `#[require_permission::one(..)]`, `#[require_permission::all(..)]`, `#[require_organization_feature(..)]`, `#[require_team_feature(..)]`, `#[require_team_or_organization_feature(..)]`) for [`laravel-rust-organization`](https://crates.io/crates/laravel-rust-organization).

Do not depend on this crate directly—depend on `laravel-rust-organization`, which re-exports all macros.
