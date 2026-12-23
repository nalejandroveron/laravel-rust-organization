# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.7.2](https://github.com/nalejandroveron/laravel-rust-organization/compare/laravel-rust-organization-v0.7.1...laravel-rust-organization-v0.7.2) - 2026-12-23

### Other

- standardize CI, templates, and workspace lints
- standardize workspace layout under crates/

## [0.7.1](https://github.com/nalejandroveron/laravel-rust-organization/compare/laravel-rust-organization-v0.7.0...laravel-rust-organization-v0.7.1) - 2026-12-23

### Other

- use workspace version inheritance and serialize release-plz jobs
- release ([#8](https://github.com/nalejandroveron/laravel-rust-organization/pull/8))

## [0.7.0](https://github.com/nalejandroveron/laravel-rust-organization/compare/laravel-rust-organization-v0.6.0...laravel-rust-organization-v0.7.0) - 2026-12-23

### Added

- add handler attribute macros for tenant, role, permission, and feature guards
- add localization support, bundled Spanish translations, and organization:lang:publish command
- add #[page(accept_invitation)] macro and update invitation mail template

### Other

- split documentation into docs/ guides with README index
- [**breaking**] target laravel-rust 0.5

## [0.6.0](https://github.com/nalejandroveron/laravel-rust-organization/compare/v0.5.0...v0.6.0) - 2026-12-19

### Added

- [**breaking**] return Option<String> from OrganizationUser::organization_display_name

## [0.5.0](https://github.com/nalejandroveron/laravel-rust-organization/compare/v0.4.0...v0.5.0) - 2026-12-19

### Added

- [**breaking**] derive user foreign keys and typed UserId from OrganizationUser

### Other

- format code with rustfmt
- update readme

## [0.4.0](https://github.com/nalejandroveron/laravel-rust-organization/compare/v0.3.0...v0.4.0) - 2026-12-19

### Fixed

- [**breaking**] guard in-use role deletion, exclude expired invites from limits, and eliminate N+1 queries

### Other

- [**breaking**] replace get_full and unbounded lists with per-resource get and paginate APIs

## [0.3.0](https://github.com/nalejandroveron/laravel-rust-organization/compare/v0.2.0...v0.3.0) - 2026-12-18

### Other

- [**breaking**] simplify RBAC, middleware, context, hooks, mail, and pagination

## [0.2.0](https://github.com/nalejandroveron/laravel-rust-organization/compare/v0.1.0...v0.2.0) - 2026-12-18

### Added

- [**breaking**] remove BoxFuture from public authorizer and hook APIs
