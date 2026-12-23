use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote, quote_spanned};
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::{Expr, FnArg, ItemFn, Lit, Signature, Token, Type, bracketed, parenthesized};

pub(crate) fn expand_unit_guard(
    attr_name: &str,
    guard_type: &TokenStream,
    args: TokenStream,
    function: ItemFn,
) -> syn::Result<TokenStream> {
    if !args.is_empty() {
        return Err(syn::Error::new_spanned(
            args,
            format!("`#[{attr_name}]` does not accept arguments"),
        ));
    }

    let mut function = function;
    require_async_handler(&function.sig, attr_name)?;
    let insert_at = leading_guard_count(&function.sig);
    let guard_arg: FnArg =
        syn::parse2(quote!(_: ::laravel_rust_organization::__Guard<#guard_type>))?;
    function.sig.inputs.insert(insert_at, guard_arg);

    Ok(quote!(#function))
}

pub(crate) fn expand_require_role_one(
    args: TokenStream,
    function: ItemFn,
) -> syn::Result<TokenStream> {
    const ATTR: &str = "laravel_rust_organization::require_role::one(..)";
    let role: SingleExpr = syn::parse2(args).map_err(|err| {
        syn::Error::new(
            err.span(),
            format!("`#[{ATTR}]` expects a single role name (for example `\"owner\"`): {err}"),
        )
    })?;
    reject_empty_string_lit(&role.expr, "role name")?;

    let role_expr = &role.expr;
    let body = quote_spanned! {role_expr.span()=>
        ::laravel_rust_organization::__check_role_one(parts, #role_expr).await
    };

    expand_generated_guard(ATTR, function, &body)
}

pub(crate) fn expand_require_role_any(
    args: TokenStream,
    function: ItemFn,
) -> syn::Result<TokenStream> {
    const ATTR: &str = "laravel_rust_organization::require_role::any(..)";
    let roles: ExprList = syn::parse2(args).map_err(|err| {
        syn::Error::new(
            err.span(),
            format!(
                "`#[{ATTR}]` expects a non-empty list of roles (for example `[\"owner\", \"billing\"]`): {err}"
            ),
        )
    })?;

    if roles.items.is_empty() {
        return Err(syn::Error::new(
            roles.span,
            format!("`#[{ATTR}]` requires at least one role"),
        ));
    }
    for role in &roles.items {
        reject_empty_string_lit(role, "role name")?;
    }

    let items = &roles.items;
    let body = quote! {
        ::laravel_rust_organization::__check_role_any(parts, [#(#items),*]).await
    };

    expand_generated_guard(ATTR, function, &body)
}

pub(crate) fn expand_require_permission_one(
    args: TokenStream,
    function: ItemFn,
) -> syn::Result<TokenStream> {
    const ATTR: &str = "laravel_rust_organization::require_permission::one(..)";
    let pair: TwoExprs = syn::parse2(args).map_err(|err| {
        syn::Error::new(
            err.span(),
            format!(
                "`#[{ATTR}]` expects `(resource, action)` (for example `\"project\", \"create\"`): {err}"
            ),
        )
    })?;
    reject_empty_string_lit(&pair.first, "permission resource")?;
    reject_empty_string_lit(&pair.second, "permission action")?;

    let resource = &pair.first;
    let action = &pair.second;
    let body = quote_spanned! {resource.span()=>
        ::laravel_rust_organization::__check_permission_one(parts, #resource, #action).await
    };

    expand_generated_guard(ATTR, function, &body)
}

pub(crate) fn expand_require_permission_all(
    args: TokenStream,
    function: ItemFn,
) -> syn::Result<TokenStream> {
    const ATTR: &str = "laravel_rust_organization::require_permission::all(..)";
    let parsed: PermissionAllArgs = syn::parse2(args).map_err(|err| {
        syn::Error::new(
            err.span(),
            format!(
                "`#[{ATTR}]` expects permission entries such as `[(\"project\", [\"create\", \"update\"]), (\"team\", \"read\")]` or a `PermissionRequest` expression: {err}"
            ),
        )
    })?;

    let body = match parsed {
        PermissionAllArgs::Entries(entries, span) => {
            if entries.is_empty() {
                return Err(syn::Error::new(
                    span,
                    format!("`#[{ATTR}]` requires at least one permission entry"),
                ));
            }

            let mut allows = Vec::with_capacity(entries.len());
            for entry in entries {
                reject_empty_string_lit(&entry.resource, "permission resource")?;
                if entry.actions.is_empty() {
                    return Err(syn::Error::new(
                        entry.actions_span,
                        format!("`#[{ATTR}]` permission entry requires at least one action"),
                    ));
                }
                for action in &entry.actions {
                    reject_empty_string_lit(action, "permission action")?;
                }
                let resource = entry.resource;
                let actions = entry.actions;
                allows.push(quote_spanned! {resource.span()=>
                    __perms = __perms.allow(#resource, [#(#actions),*]);
                });
            }

            quote! {
                let mut __perms = ::laravel_rust_organization::PermissionRequest::new();
                #(#allows)*
                ::laravel_rust_organization::__check_permission_all(parts, __perms).await
            }
        }
        PermissionAllArgs::Expr(expr) => {
            quote_spanned! {expr.span()=>
                ::laravel_rust_organization::__check_permission_all(parts, #expr).await
            }
        }
    };

    expand_generated_guard(ATTR, function, &body)
}

pub(crate) fn expand_require_organization_feature(
    args: TokenStream,
    function: ItemFn,
) -> syn::Result<TokenStream> {
    const ATTR: &str = "laravel_rust_organization::require_organization_feature(..)";
    let flag: SingleExpr = syn::parse2(args).map_err(|err| {
        syn::Error::new(
            err.span(),
            format!(
                "`#[{ATTR}]` expects a single Organization-scoped `#[flag]` (for example `ai_assistant`): {err}"
            ),
        )
    })?;

    let flag_expr = &flag.expr;
    let body = quote_spanned! {flag_expr.span()=>
        ::laravel_rust_organization::__check_organization_feature(parts, #flag_expr).await
    };

    expand_generated_guard(ATTR, function, &body)
}

pub(crate) fn expand_require_team_feature(
    args: TokenStream,
    function: ItemFn,
) -> syn::Result<TokenStream> {
    const ATTR: &str = "laravel_rust_organization::require_team_feature(..)";
    let flag: SingleExpr = syn::parse2(args).map_err(|err| {
        syn::Error::new(
            err.span(),
            format!(
                "`#[{ATTR}]` expects a single Team-scoped `#[flag]` (for example `team_beta_editor`): {err}"
            ),
        )
    })?;

    let flag_expr = &flag.expr;
    let body = quote_spanned! {flag_expr.span()=>
        ::laravel_rust_organization::__check_team_feature(parts, #flag_expr).await
    };

    expand_generated_guard(ATTR, function, &body)
}

pub(crate) fn expand_require_team_or_organization_feature(
    args: TokenStream,
    function: ItemFn,
) -> syn::Result<TokenStream> {
    const ATTR: &str = "laravel_rust_organization::require_team_or_organization_feature(..)";
    let pair: TwoExprs = syn::parse2(args).map_err(|err| {
        syn::Error::new(
            err.span(),
            format!(
                "`#[{ATTR}]` expects `(team_flag, org_flag)` (for example `team_beta_editor, org_beta_editor`): {err}"
            ),
        )
    })?;

    let team_flag = &pair.first;
    let org_flag = &pair.second;
    let body = quote_spanned! {team_flag.span()=>
        ::laravel_rust_organization::__check_team_or_organization_feature(
            parts,
            #team_flag,
            #org_flag,
        )
        .await
    };

    expand_generated_guard(ATTR, function, &body)
}

fn expand_generated_guard(
    attr_name: &str,
    mut function: ItemFn,
    check_body: &TokenStream,
) -> syn::Result<TokenStream> {
    require_async_handler(&function.sig, attr_name)?;

    let insert_at = leading_guard_count(&function.sig);
    let vis = &function.vis;
    let guard_ident = format_ident!("__laravel_org_guard_{}_{}", function.sig.ident, insert_at);

    let guard_arg: FnArg =
        syn::parse2(quote!(_: ::laravel_rust_organization::__Guard<#guard_ident>))?;
    function.sig.inputs.insert(insert_at, guard_arg);

    Ok(quote! {
        #[doc(hidden)]
        #[allow(non_camel_case_types, dead_code)]
        #vis struct #guard_ident;

        impl ::laravel_rust_organization::__RequestGuard for #guard_ident {
            fn check(
                parts: &mut ::laravel_rust_organization::__Parts,
            ) -> ::laravel_rust_organization::__GuardFuture<'_> {
                ::std::boxed::Box::pin(async move {
                    #check_body
                })
            }
        }

        #function
    })
}

fn leading_guard_count(sig: &Signature) -> usize {
    sig.inputs
        .iter()
        .take_while(|arg| is_internal_guard_arg(arg))
        .count()
}

fn is_internal_guard_arg(arg: &FnArg) -> bool {
    let FnArg::Typed(pat_type) = arg else {
        return false;
    };
    let Type::Path(type_path) = &*pat_type.ty else {
        return false;
    };
    type_path
        .path
        .segments
        .last()
        .is_some_and(|seg| seg.ident == "__Guard")
}

pub(crate) fn require_async_handler(sig: &Signature, attr_name: &str) -> syn::Result<()> {
    if sig.asyncness.is_none()
        || sig.constness.is_some()
        || sig.unsafety.is_some()
        || sig.abi.is_some()
        || sig.receiver().is_some()
        || !sig.generics.params.is_empty()
        || sig.generics.where_clause.is_some()
    {
        return Err(syn::Error::new_spanned(
            sig,
            format!(
                "`#[{attr_name}]` goes on a handler: a safe async function without generic parameters"
            ),
        ));
    }

    Ok(())
}

fn reject_empty_string_lit(expr: &Expr, label: &str) -> syn::Result<()> {
    if let Expr::Lit(expr_lit) = expr
        && let Lit::Str(lit) = &expr_lit.lit
        && lit.value().trim().is_empty()
    {
        return Err(syn::Error::new(
            lit.span(),
            format!("{label} cannot be empty"),
        ));
    }
    Ok(())
}

struct SingleExpr {
    expr: Expr,
}

impl Parse for SingleExpr {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let expr: Expr = input.parse()?;
        let _ = input.parse::<Option<Token![,]>>()?;
        if !input.is_empty() {
            return Err(input.error("unexpected extra tokens"));
        }
        Ok(Self { expr })
    }
}

struct TwoExprs {
    first: Expr,
    second: Expr,
}

impl Parse for TwoExprs {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let first: Expr = input.parse()?;
        let _: Token![,] = input.parse()?;
        let second: Expr = input.parse()?;
        let _ = input.parse::<Option<Token![,]>>()?;
        if !input.is_empty() {
            return Err(input.error("unexpected extra tokens"));
        }
        Ok(Self { first, second })
    }
}

struct ExprList {
    items: Vec<Expr>,
    span: Span,
}

impl Parse for ExprList {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let span = input.span();
        if input.peek(syn::token::Bracket) {
            let content;
            bracketed!(content in input);
            let parsed = Punctuated::<Expr, Token![,]>::parse_terminated(&content)?;
            let _ = input.parse::<Option<Token![,]>>()?;
            if !input.is_empty() {
                return Err(input.error("unexpected extra tokens after list"));
            }
            return Ok(Self {
                items: parsed.into_iter().collect(),
                span,
            });
        }

        let parsed = Punctuated::<Expr, Token![,]>::parse_terminated(input)?;
        Ok(Self {
            items: parsed.into_iter().collect(),
            span,
        })
    }
}

struct PermissionEntry {
    resource: Expr,
    actions: Vec<Expr>,
    actions_span: Span,
}

impl Parse for PermissionEntry {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let content;
        parenthesized!(content in input);
        let resource: Expr = content.parse()?;
        let _: Token![,] = content.parse()?;
        let actions_span = content.span();
        let actions = if content.peek(syn::token::Bracket) {
            let bracket_content;
            bracketed!(bracket_content in content);
            Punctuated::<Expr, Token![,]>::parse_terminated(&bracket_content)?
                .into_iter()
                .collect()
        } else {
            let action: Expr = content.parse()?;
            vec![action]
        };
        let _ = content.parse::<Option<Token![,]>>()?;
        if !content.is_empty() {
            return Err(content.error("unexpected extra tokens in permission entry"));
        }
        Ok(Self {
            resource,
            actions,
            actions_span,
        })
    }
}

enum PermissionAllArgs {
    Entries(Vec<PermissionEntry>, Span),
    Expr(Expr),
}

impl Parse for PermissionAllArgs {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let span = input.span();
        if input.peek(syn::token::Bracket) {
            let content;
            bracketed!(content in input);
            let entries = Punctuated::<PermissionEntry, Token![,]>::parse_terminated(&content)?;
            let _ = input.parse::<Option<Token![,]>>()?;
            if !input.is_empty() {
                return Err(input.error("unexpected extra tokens after permission list"));
            }
            return Ok(Self::Entries(entries.into_iter().collect(), span));
        }

        if input.peek(syn::token::Paren) {
            let entries = Punctuated::<PermissionEntry, Token![,]>::parse_terminated(input)?;
            return Ok(Self::Entries(entries.into_iter().collect(), span));
        }

        let expr: Expr = input.parse()?;
        let _ = input.parse::<Option<Token![,]>>()?;
        if !input.is_empty() {
            return Err(input.error("unexpected extra tokens"));
        }
        Ok(Self::Expr(expr))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_fn() -> ItemFn {
        syn::parse_str("pub async fn billing(org: ActiveOrganization) -> &'static str { \"ok\" }")
            .unwrap()
    }

    #[test]
    fn unit_guards_insert_built_in_guard_before_user_args() {
        let expanded = expand_unit_guard(
            "laravel_rust_organization::require_active_organization",
            &quote!(::laravel_rust_organization::__RequireActiveOrganizationGuard),
            TokenStream::new(),
            sample_fn(),
        )
        .unwrap()
        .to_string();

        assert!(expanded.contains(
            "__Guard < :: laravel_rust_organization :: __RequireActiveOrganizationGuard >"
        ));
        assert!(expanded.contains("org : ActiveOrganization"));
    }

    #[test]
    fn unit_guards_reject_arguments() {
        let err = expand_unit_guard(
            "laravel_rust_organization::resolve_organization",
            &quote!(::laravel_rust_organization::__ResolveOrganizationGuard),
            quote!("unexpected"),
            sample_fn(),
        )
        .unwrap_err()
        .to_string();

        assert!(err.contains("does not accept arguments"), "{err}");
    }

    #[test]
    fn require_role_one_and_any_expand_and_validate() {
        let one = expand_require_role_one(quote!("owner"), sample_fn())
            .unwrap()
            .to_string();
        assert!(one.contains("__check_role_one (parts , \"owner\")"));
        assert!(one.contains("pub struct __laravel_org_guard_billing_0"));

        let any_bracketed = expand_require_role_any(quote!(["owner", "billing"]), sample_fn())
            .unwrap()
            .to_string();
        assert!(any_bracketed.contains("__check_role_any (parts , [\"owner\" , \"billing\"])"));

        let any_bare = expand_require_role_any(quote!("owner", "billing"), sample_fn())
            .unwrap()
            .to_string();
        assert!(any_bare.contains("__check_role_any (parts , [\"owner\" , \"billing\"])"));

        let empty_err = expand_require_role_any(quote!([]), sample_fn())
            .unwrap_err()
            .to_string();
        assert!(empty_err.contains("at least one role"), "{empty_err}");

        let blank_err = expand_require_role_one(quote!("  "), sample_fn())
            .unwrap_err()
            .to_string();
        assert!(blank_err.contains("cannot be empty"), "{blank_err}");
    }

    #[test]
    fn require_permission_one_and_all_expand_and_validate() {
        let one = expand_require_permission_one(quote!("project", "create"), sample_fn())
            .unwrap()
            .to_string();
        assert!(one.contains("__check_permission_one (parts , \"project\" , \"create\")"));

        let all_tuples = expand_require_permission_all(
            quote!([("project", ["create", "update"]), ("team", "read")]),
            sample_fn(),
        )
        .unwrap()
        .to_string();
        assert!(all_tuples.contains("PermissionRequest :: new ()"));
        assert!(all_tuples.contains(". allow (\"project\" , [\"create\" , \"update\"])"));
        assert!(all_tuples.contains(". allow (\"team\" , [\"read\"])"));
        assert!(all_tuples.contains("__check_permission_all (parts , __perms)"));

        let all_expr = expand_require_permission_all(
            quote!(PermissionRequest::new().allow("project", ["create"])),
            sample_fn(),
        )
        .unwrap()
        .to_string();
        assert!(all_expr.contains("__check_permission_all (parts , PermissionRequest :: new ()"));

        let empty_err = expand_require_permission_all(quote!([]), sample_fn())
            .unwrap_err()
            .to_string();
        assert!(
            empty_err.contains("at least one permission entry"),
            "{empty_err}"
        );

        let empty_actions_err =
            expand_require_permission_all(quote!([("project", [])]), sample_fn())
                .unwrap_err()
                .to_string();
        assert!(
            empty_actions_err.contains("at least one action"),
            "{empty_actions_err}"
        );
    }

    #[test]
    fn feature_guards_expand_and_preserve_stacking_order() {
        let first_stream =
            expand_require_organization_feature(quote!(org_ai_assistant), sample_fn()).unwrap();
        let first_str = first_stream.to_string();
        assert!(first_str.contains("__check_organization_feature (parts , org_ai_assistant)"));
        assert!(first_str.contains("__laravel_org_guard_billing_0"));

        // Simulate stacking a second attribute on the already-expanded function.
        let file: syn::File = syn::parse2(first_stream).unwrap();
        let updated_fn = file
            .items
            .into_iter()
            .find_map(|item| match item {
                syn::Item::Fn(func) => Some(func),
                _ => None,
            })
            .unwrap();

        let second_stream = expand_require_team_or_organization_feature(
            quote!(team_beta_editor, org_beta_editor),
            updated_fn,
        )
        .unwrap()
        .to_string();

        assert!(second_stream.contains("__laravel_org_guard_billing_1"));
        let pos0 = second_stream
            .find("__Guard < __laravel_org_guard_billing_0 >")
            .unwrap();
        let pos1 = second_stream
            .find("__Guard < __laravel_org_guard_billing_1 >")
            .unwrap();
        let pos_org = second_stream.find("org : ActiveOrganization").unwrap();
        assert!(pos0 < pos1 && pos1 < pos_org);
    }
}
