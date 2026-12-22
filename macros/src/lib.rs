//! Procedural macros for `laravel-rust-organization`, re-exported by `laravel-rust-organization`.

use proc_macro::TokenStream;
use quote::{quote, quote_spanned};
use syn::{Ident, ItemFn, Signature};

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

    let function = match syn::parse::<ItemFn>(input) {
        Ok(function) => function,
        Err(err) => {
            return syn::Error::new(
                err.span(),
                "`#[laravel_rust_organization::page(..)]` goes on the async handler of the page",
            )
            .to_compile_error()
            .into();
        }
    };

    match expand_page(page, function) {
        Ok(tokens) => tokens.into(),
        Err(err) => err.to_compile_error().into(),
    }
}

fn expand_page(page: Ident, function: ItemFn) -> syn::Result<proc_macro2::TokenStream> {
    let variant = match page.to_string().as_str() {
        "accept_invitation" => quote!(AcceptInvitation),
        _ => {
            return Err(syn::Error::new(
                page.span(),
                format!("unknown organization page `{page}`; expected {PAGES}"),
            ));
        }
    };

    require_async_handler(&function.sig)?;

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

fn require_async_handler(sig: &Signature) -> syn::Result<()> {
    const MESSAGE: &str = "`#[laravel_rust_organization::page(..)]` goes on a handler: a safe async function without generic parameters";

    if sig.asyncness.is_none()
        || sig.constness.is_some()
        || sig.unsafety.is_some()
        || sig.abi.is_some()
        || sig.receiver().is_some()
        || !sig.generics.params.is_empty()
        || sig.generics.where_clause.is_some()
    {
        return Err(syn::Error::new_spanned(sig, MESSAGE));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_valid_accept_invitation_handler() {
        let page: Ident = syn::parse_str("accept_invitation").unwrap();
        let func: ItemFn =
            syn::parse_str("pub async fn show() -> &'static str { \"ok\" }").unwrap();

        let expanded = expand_page(page, func).unwrap().to_string();
        assert!(expanded.contains("__PageKind :: AcceptInvitation"));
        assert!(expanded.contains("__inventory :: submit !"));
        assert!(expanded.contains("show"));
    }

    #[test]
    fn rejects_unknown_page_name() {
        let page: Ident = syn::parse_str("unknown_page").unwrap();
        let func: ItemFn = syn::parse_str("pub async fn show() {}").unwrap();

        let err = expand_page(page, func).unwrap_err().to_string();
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
            let err = expand_page(page, func).unwrap_err().to_string();
            assert!(
                err.contains("safe async function without generic parameters"),
                "{err}"
            );
        }
    }
}
