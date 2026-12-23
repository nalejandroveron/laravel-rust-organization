# Localization

`laravel-rust-organization` integrates with Laravel for Rust 0.5's localization system (`laravel::lang`) across invitation emails, JSON error responses, bundled starter translations, and a CLI publish command.

## Invitation Emails

The default `OrganizationInvitationEmail` translates its subject, heading, body, CTA button, expiry pluralization (`trans_choice`), and subcopy into the active locale:

- By default, invitations are queued and rendered in the active request's locale (`laravel::lang::locale()`).
- To send an invitation in a specific recipient language independent of the inviter's current locale, chain `.locale(...)` on `CreateInvitationInput`:

```rust
use laravel_rust_organization::CreateInvitationInput;

invitations
    .invite(
        &owner,
        org.id,
        CreateInvitationInput::new("mateo@example.com")
            .role("admin")
            .locale("es"),
    )
    .await?;
```

The email subcopy reuses Laravel's built-in `"If the button doesn't work, paste this URL into your browser:"` key, so translations published via `laravel lang:publish` apply automatically.

## Translated Error Messages

`OrganizationError::translated_message()` translates all 37 domain error variants via `laravel::lang::get!`, and the default JSON error renderer returns `"message": error.translated_message()` in the active request locale.

`Display` (`error.to_string()`) continues to render English so logs, backtraces, and unit tests outside a booted application work without requiring an active locale context.

## Bundled Package Translations & Overrides

`OrganizationServiceProvider` registers the crate's embedded `lang/` directory (currently shipping Spanish in `lang/es.json`) via `app.translations(laravel::embed!("lang"))`.

- **App overrides win**: any entry you define in your application's `lang/<locale>.json` overrides the package's bundled translation.
- **Empty strings fall back**: leaving an entry as `""` in your application's `lang/es.json` falls back to the package's bundled Spanish translation (or English if no translation exists).
- **Negotiation isolation**: bundled package locales never alter `request.preferred_locale()` — an English-only app without its own `lang/es.json` continues negotiating `APP_LOCALE`.

## Publishing Keys for a New Language

Run the included console command to merge every translatable message key from `laravel-rust-organization` into your application's `lang/<locale>.json`:

```shell
laravel organization:lang:publish fr
```

Mirrors `laravel lang:publish`:

- Preserves all existing translations and existing filename casing (for example, `pt-br` updates an existing `lang/pt_BR.json`).
- Adds missing singular strings with `""` and missing plural keys with `{"one": "", "other": ""}`.
- Keeps keys sorted alphabetically and is safe to re-run after package upgrades.

---

[Back to README](../README.md)
