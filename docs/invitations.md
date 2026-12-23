# Invitations & Custom Mail

`InvitationManager` issues a one-time 64-character CSPRNG token (only its SHA-256 hash is persisted, and `token_hash` is hidden via `#[serde(skip)]`) and queues the default `OrganizationInvitationEmail` mailable.

## Invitation Lifecycle

```rust
use laravel_rust_organization::{CreateInvitationInput, InvitationLookup, InvitationManager};

// Send an invitation (optionally specifying roles, team_id, resend, or recipient locale).
let created = invitations
    .invite(
        &owner,
        org.id,
        CreateInvitationInput::new("bob@example.com")
            .role("admin")
            .team_id(eng_team.id)
            .resend(true),
    )
    .await?;

// Recipient accepts or rejects using the secret token (or invitation UUID).
let (accepted, member) = invitations
    .accept(&bob, InvitationLookup::token(&created.token))
    .await?;

// Fetch by ID/token, paginate org invitations, or manage lifecycle:
let fetched = invitations.get(&owner, created.invitation.id).await?;
let org_invites = invitations
    .paginate_for_organization(&owner, org.id, 25, Some(1))
    .await?;
let pending = invitations.list_for_user(&bob).await?; // requires verified email
invitations.reject(&bob, InvitationLookup::token(&created.token)).await?;
invitations.cancel(&owner, created.invitation.id).await?;
```

### Security & Verification Safeguards

- **Token hashing**: only the SHA-256 digest of the token is stored in `invitations.token_hash`; the plaintext token is returned once in `CreatedInvitation` and passed to the invitation email / `InvitationCreated` event.
- **Unverified enumeration protection**: `list_for_user` always requires a verified email address (`EmailVerificationRequired`), preventing unverified accounts from enumerating pending invitations for an email address.
- **Strict verification mode**: set `OrganizationConfig::require_email_verification_on_invitation = true` to also require email verification for `get`, `accept`, and `reject`.
- **Expiration**: expired pending invitations are rejected on acceptance (`InvitationExpired`) and excluded from `invitation_limit` counts.

## Marking the Invitation Acceptance Page *(recommended)*

Just like `#[laravel::auth::page(reset_password)]`, annotate the route handler that renders your invitation acceptance screen with `#[laravel_rust_organization::page(accept_invitation)]`:

```rust
use laravel::routing::{Params, Router};

#[laravel_rust_organization::page(accept_invitation)]
pub async fn show_invitation(Params(token): Params<String>) -> laravel::inertia::Page {
    laravel::inertia::render("invitations/Accept", laravel::inertia::props! { token })
}

// routes/web.rs
pub fn routes(route: &mut Router) {
    route.get("/invitations/{token}", show_invitation);
}
```

- The attribute does not alter your handler, so you route it and link to it as usual.
- `OrganizationServiceProvider` discovers the `"app"` crate automatically — no extra `src/app.rs` wiring is required. (If your marked handler lives in another crate, such as a workspace package or integration test, call `app.organizations().discover(env!("CARGO_CRATE_NAME"))` in `with_services`, matching `auth.discover(...)`.)
- Links are built with `laravel::url::route` using the current request origin or `APP_URL`: a route with `{token}` fills the path segment (`/invitations/<token>`), and a route without `{token}` receives `?token=<token>` in the query string.
- Application boot validates the marked handler early, failing if two handlers are marked `accept_invitation` or if no route uses it.

## Customizing Invitation Templates, URLs & Mailables

The default `OrganizationInvitationEmail` extends `laravel::mail.message`, uses `laravel::mail.components`, and localizes its subject and body via `laravel::lang` (see [Localization](localization.md) to translate or adjust wording via `lang/<locale>.json` or pass `.locale(...)` per invitation).

- **Layout overrides**: place an override template at `resources/views/vendor/organization/mail/invitation.html`.
- **Custom URLs or custom mailables**: register `invitation_url(...)` (which takes precedence over the marked page when set) and optionally disable the default email to send your own mailable from an `InvitationCreated` listener:

```rust
use laravel::Application;
use laravel::event::Event;
use laravel::mail::{self, Address};
use laravel_rust_organization::events::InvitationCreated;
use laravel_rust_organization::{OrganizationConfig, RegistersOrganizations};

Application::configure()
    .with_config(|config, _| {
        config
            .section_mut::<OrganizationConfig>()
            .send_default_invitation_email = false;
    })
    .with_services(|app| {
        // Optional escape hatch when a marked #[page(accept_invitation)] route isn't enough.
        app.organizations().invitation_url(|org, inv, token| {
            format!("https://app.example.com/{}/invites/{}/{}", org.slug, inv.id, token)
        });
    })
    .with_events(|events, _| {
        events.listen(|event: Event<InvitationCreated>| async move {
            // `event` carries organization, invitation, plaintext `token`, `url`, and `expires_in_hours`.
            mail::to(Address::new(&event.invitation.email))
                .queue(MyCustomInviteEmail::from(&*event))
                .await
        });
    });
```

---

[Back to README](../README.md)
