use std::fmt::Write as _;

use laravel::lang;
use laravel::mail::{Mailable, Message};
use laravel::str::Uuid;
use laravel::view::{data, view};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Default mailable queued when an organization invitation is created.
///
/// The subject and template are localized through `laravel::lang` (using the active request locale
/// or [`CreateInvitationInput::locale`](crate::CreateInvitationInput::locale)). Consuming
/// applications can override wording in `lang/<locale>.json`, replace the template at
/// `resources/views/vendor/organization/mail/invitation.html`, or disable the default email via
/// `OrganizationConfig::send_default_invitation_email = false` and listen to
/// [`InvitationCreated`](crate::events::InvitationCreated) to send their own mailable.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OrganizationInvitationEmail {
    /// Primary key of the invitation record.
    pub invitation_id: Uuid,
    /// Primary key of the target organization.
    pub organization_id: Uuid,
    /// Display name of the target organization.
    pub organization_name: String,
    /// Unique slug of the target organization.
    pub organization_slug: String,
    /// Normalized recipient email address.
    pub email: String,
    /// Role(s) offered to the recipient upon acceptance.
    pub role: String,
    /// Email address of the member who sent the invitation.
    pub inviter_email: String,
    /// Optional display name of the inviter.
    pub inviter_name: Option<String>,
    /// Plaintext invitation acceptance secret (never stored in the database).
    pub token: String,
    /// Acceptance URL generated from the handler marked
    /// `#[laravel_rust_organization::page(accept_invitation)]` or overridden via
    /// `OrganizationRegistry::invitation_url(...)` (if configured).
    pub url: Option<String>,
    /// Invitation lifetime in whole hours.
    pub expires_in_hours: u64,
}

impl Mailable for OrganizationInvitationEmail {
    fn build(&self) -> laravel::Result<Message> {
        Ok(Message::new()
            .subject(lang::get!(
                "You've been invited to join :organization",
                organization = self.organization_name
            ))
            .view(view(
                "organization::mail.invitation",
                data! {
                    organization_name => &self.organization_name,
                    organization_slug => &self.organization_slug,
                    inviter_name => &self.inviter_name,
                    inviter_email => &self.inviter_email,
                    role => &self.role,
                    invitation_id => self.invitation_id.to_string(),
                    token => &self.token,
                    url => &self.url,
                    expires_in_hours => self.expires_in_hours,
                },
            )))
    }
}

/// Generates a cryptographically random 64-character invitation token via [`laravel::str::random`]
/// and its SHA-256 hex digest.
pub fn generate_invitation_token() -> (String, String) {
    let plaintext = laravel::str::random(64);
    let digest = hash_invitation_token(&plaintext);
    (plaintext, digest)
}

/// Computes the SHA-256 hex digest stored in `invitations.token_hash`.
pub fn hash_invitation_token(token: &str) -> String {
    let digest = Sha256::digest(token.as_bytes());
    let mut encoded = String::with_capacity(digest.len() * 2);
    for byte in digest {
        let _ = write!(&mut encoded, "{byte:02x}");
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generate_invitation_token_produces_unique_64_char_tokens_and_matching_sha256() {
        let (token1, hash1) = generate_invitation_token();
        let (token2, hash2) = generate_invitation_token();

        assert_eq!(token1.len(), 64);
        assert_eq!(token2.len(), 64);
        assert_ne!(token1, token2);
        assert_ne!(hash1, hash2);

        assert_eq!(hash1.len(), 64);
        assert!(hash1.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(hash1, hash_invitation_token(&token1));
        assert_eq!(hash2, hash_invitation_token(&token2));
    }

    #[test]
    fn hash_invitation_token_is_deterministic() {
        let a = hash_invitation_token("secret-token-value");
        let b = hash_invitation_token("secret-token-value");
        let c = hash_invitation_token("different-token");
        assert_eq!(a, b);
        assert_ne!(a, c);
    }

    #[tokio::test]
    async fn default_mailable_builds_message_successfully() {
        let app = laravel::Application::configure()
            .for_testing(env!("CARGO_MANIFEST_DIR"))
            .create();

        app.scope(async || {
            let email = OrganizationInvitationEmail {
                invitation_id: laravel::str::uuid(),
                organization_id: laravel::str::uuid(),
                organization_name: "Acme Corp".to_owned(),
                organization_slug: "acme-corp".to_owned(),
                email: "invitee@example.com".to_owned(),
                role: "admin".to_owned(),
                inviter_email: "owner@example.com".to_owned(),
                inviter_name: Some("Alice".to_owned()),
                token: "tok-123".to_owned(),
                url: Some("https://app.test/invites/tok-123".to_owned()),
                expires_in_hours: 48,
            };

            assert!(email.build().is_ok());
        })
        .await;
    }
}
