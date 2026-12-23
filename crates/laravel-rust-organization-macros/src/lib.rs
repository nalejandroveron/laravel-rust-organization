//! Procedural macros for `laravel-rust-organization`, re-exported by `laravel-rust-organization`.

mod guards;

use proc_macro::TokenStream;
use quote::{quote, quote_spanned};
use syn::{Ident, ItemFn};

const PAGES: &str = "`accept_invitation`";

/// Marks a route handler as a well-known organization page, mirroring `#[laravel::auth::page(..)]`.
#[proc_macro_attribute]
pub fn page(args: TokenStream, input: TokenStream) -> TokenStream {
    let page = match syn::parse::<Ident>(args) {
        Ok(ident) => ident,
        Err(err) => {
            let message = format!(
                "`#[laravel_rust_organization::page(..)]` expects a page name ({PAGES}): {err}"
            );
            return syn::Error::new(err.span(), message)
                .to_compile_error()
                .into();
        }
    };

    let function = match parse_handler_fn(
        input,
        "`#[laravel_rust_organization::page(..)]` goes on the async handler of the page",
    ) {
        Ok(function) => function,
        Err(err) => return err.to_compile_error().into(),
    };

    match expand_page(&page, &function) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}

/// Resolves the active organization and optional team into request extensions for a handler
/// without requiring one to be selected (mirroring `ResolveOrganization`).
#[proc_macro_attribute]
pub fn resolve_organization(args: TokenStream, input: TokenStream) -> TokenStream {
    let function = match parse_handler_fn(
        input,
        "`#[laravel_rust_organization::resolve_organization]` goes on an async handler function",
    ) {
        Ok(function) => function,
        Err(err) => return err.to_compile_error().into(),
    };

    match guards::expand_unit_guard(
        "laravel_rust_organization::resolve_organization",
        &quote!(::laravel_rust_organization::__ResolveOrganizationGuard),
        args.into(),
        function,
    ) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}

/// Requires an authenticated user and an active organization for a handler (mirroring
/// `RequireActiveOrganization`).
#[proc_macro_attribute]
pub fn require_active_organization(args: TokenStream, input: TokenStream) -> TokenStream {
    let function = match parse_handler_fn(
        input,
        "`#[laravel_rust_organization::require_active_organization]` goes on an async handler function",
    ) {
        Ok(function) => function,
        Err(err) => return err.to_compile_error().into(),
    };

    match guards::expand_unit_guard(
        "laravel_rust_organization::require_active_organization",
        &quote!(::laravel_rust_organization::__RequireActiveOrganizationGuard),
        args.into(),
        function,
    ) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}

/// Requires the active organization member to hold a single role (re-exported as
/// `laravel_rust_organization::require_role::one`).
#[proc_macro_attribute]
pub fn require_role_one(args: TokenStream, input: TokenStream) -> TokenStream {
    let function = match parse_handler_fn(
        input,
        "`#[laravel_rust_organization::require_role::one(..)]` goes on an async handler function",
    ) {
        Ok(function) => function,
        Err(err) => return err.to_compile_error().into(),
    };

    match guards::expand_require_role_one(args.into(), function) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}

/// Requires the active organization member to hold at least one of the listed roles (re-exported
/// as `laravel_rust_organization::require_role::any`).
#[proc_macro_attribute]
pub fn require_role_any(args: TokenStream, input: TokenStream) -> TokenStream {
    let function = match parse_handler_fn(
        input,
        "`#[laravel_rust_organization::require_role::any(..)]` goes on an async handler function",
    ) {
        Ok(function) => function,
        Err(err) => return err.to_compile_error().into(),
    };

    match guards::expand_require_role_any(args.into(), function) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}

/// Requires the active organization member to hold a single `(resource, action)` permission
/// (re-exported as `laravel_rust_organization::require_permission::one`).
#[proc_macro_attribute]
pub fn require_permission_one(args: TokenStream, input: TokenStream) -> TokenStream {
    let function = match parse_handler_fn(
        input,
        "`#[laravel_rust_organization::require_permission::one(..)]` goes on an async handler function",
    ) {
        Ok(function) => function,
        Err(err) => return err.to_compile_error().into(),
    };

    match guards::expand_require_permission_one(args.into(), function) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}

/// Requires the active organization member to satisfy every declared permission (re-exported as
/// `laravel_rust_organization::require_permission::all`).
#[proc_macro_attribute]
pub fn require_permission_all(args: TokenStream, input: TokenStream) -> TokenStream {
    let function = match parse_handler_fn(
        input,
        "`#[laravel_rust_organization::require_permission::all(..)]` goes on an async handler function",
    ) {
        Ok(function) => function,
        Err(err) => return err.to_compile_error().into(),
    };

    match guards::expand_require_permission_all(args.into(), function) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}

/// Requires an `Organization`-scoped `#[flag]` to be active on the active organization (mirroring
/// `RequireOrganizationFeature::new`).
#[proc_macro_attribute]
pub fn require_organization_feature(args: TokenStream, input: TokenStream) -> TokenStream {
    let function = match parse_handler_fn(
        input,
        "`#[laravel_rust_organization::require_organization_feature(..)]` goes on an async handler function",
    ) {
        Ok(function) => function,
        Err(err) => return err.to_compile_error().into(),
    };

    match guards::expand_require_organization_feature(args.into(), function) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}

/// Requires a `Team`-scoped `#[flag]` to be active on the active team (mirroring
/// `RequireTeamFeature::new`).
#[proc_macro_attribute]
pub fn require_team_feature(args: TokenStream, input: TokenStream) -> TokenStream {
    let function = match parse_handler_fn(
        input,
        "`#[laravel_rust_organization::require_team_feature(..)]` goes on an async handler function",
    ) {
        Ok(function) => function,
        Err(err) => return err.to_compile_error().into(),
    };

    match guards::expand_require_team_feature(args.into(), function) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}

/// Requires a `Team`-scoped `#[flag]` on the active team or falls back to an `Organization`-scoped
/// `#[flag]` on the active organization (mirroring `RequireTeamOrOrganizationFeature::new`).
#[proc_macro_attribute]
pub fn require_team_or_organization_feature(args: TokenStream, input: TokenStream) -> TokenStream {
    let function = match parse_handler_fn(
        input,
        "`#[laravel_rust_organization::require_team_or_organization_feature(..)]` goes on an async handler function",
    ) {
        Ok(function) => function,
        Err(err) => return err.to_compile_error().into(),
    };

    match guards::expand_require_team_or_organization_feature(args.into(), function) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}

fn parse_handler_fn(input: TokenStream, message: &str) -> syn::Result<ItemFn> {
    syn::parse::<ItemFn>(input).map_err(|err| syn::Error::new(err.span(), message))
}

fn expand_page(page: &Ident, function: &ItemFn) -> syn::Result<proc_macro2::TokenStream> {
    let variant = match page.to_string().as_str() {
        "accept_invitation" => quote!(AcceptInvitation),
        _ => {
            return Err(syn::Error::new(
                page.span(),
                format!("unknown organization page `{page}`; expected {PAGES}"),
            ));
        }
    };

    guards::require_async_handler(&function.sig, "laravel_rust_organization::page(..)")?;

    let name = &function.sig.ident;
    let location =
        quote_spanned!(page.span() => ::core::concat!(::core::file!(), ":", ::core::line!()));

    Ok(quote! {
        #function
        ::laravel_rust_organization::__inventory::submit! {
            ::laravel_rust_organization::__Page {
                crate_name: ::core::env!("CARGO_CRATE_NAME"),
                register: |__org_registry| {
                    __org_registry.__page(
                        ::laravel_rust_organization::__PageKind::#variant,
                        #name,
                        #location,
                    );
                },
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_valid_accept_invitation_handler() {
        let page: Ident = syn::parse_str("accept_invitation").unwrap();
        let func: ItemFn =
            syn::parse_str("pub async fn show() -> &'static str { \"ok\" }").unwrap();

        let expanded = expand_page(&page, &func).unwrap().to_string();
        assert!(expanded.contains("__PageKind :: AcceptInvitation"));
        assert!(expanded.contains("__inventory :: submit !"));
        assert!(expanded.contains("show"));
    }

    #[test]
    fn rejects_unknown_page_name() {
        let page: Ident = syn::parse_str("unknown_page").unwrap();
        let func: ItemFn = syn::parse_str("pub async fn show() {}").unwrap();

        let err = expand_page(&page, &func).unwrap_err().to_string();
        assert!(
            err.contains("unknown organization page `unknown_page`"),
            "{err}"
        );
        assert!(err.contains("accept_invitation"), "{err}");
    }

    #[test]
    fn rejects_non_async_or_generic_or_method_handlers() {
        for source in [
            "pub fn sync_handler() {}",
            "pub async fn generic_handler<T>() {}",
            "pub async unsafe fn unsafe_handler() {}",
            "pub async fn method_handler(&self) {}",
        ] {
            let page: Ident = syn::parse_str("accept_invitation").unwrap();
            let func: ItemFn = syn::parse_str(source).unwrap();
            let err = expand_page(&page, &func).unwrap_err().to_string();
            assert!(
                err.contains("safe async function without generic parameters"),
                "{err}"
            );
        }
    }
}
