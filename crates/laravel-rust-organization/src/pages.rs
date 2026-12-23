use std::any::TypeId;
use std::collections::HashSet;
use std::sync::Arc;

use laravel::routing::RouteHandler;

use crate::registry::OrganizationRegistry;

/// A well-known organization page marked with [`#[laravel_rust_organization::page(..)]`](crate::page).
#[doc(hidden)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum __PageKind {
    /// Where organization invitation emails link to, receiving the plaintext `token` as a `{token}`
    /// path parameter (or `?token=...` query parameter if the route has no `{token}` segment).
    AcceptInvitation,
}

impl __PageKind {
    pub(crate) const fn attribute(self) -> &'static str {
        match self {
            Self::AcceptInvitation => "#[laravel_rust_organization::page(accept_invitation)]",
        }
    }
}

/// A handler marked with [`#[laravel_rust_organization::page(..)]`](crate::page), collected by
/// `inventory` for automatic crate discovery.
#[doc(hidden)]
#[derive(Debug)]
pub struct __Page {
    pub crate_name: &'static str,
    pub register: fn(&mut OrganizationRegistry),
}

inventory::collect!(__Page);

type PageUrlBuilder = Arc<dyn Fn(&str) -> laravel::Result<String> + Send + Sync>;

#[derive(Clone)]
pub(crate) struct RegisteredPage {
    pub(crate) handler_name: &'static str,
    pub(crate) handler_type_id: TypeId,
    pub(crate) location: &'static str,
    pub(crate) build_url: PageUrlBuilder,
}

impl std::fmt::Debug for RegisteredPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RegisteredPage")
            .field("handler_name", &self.handler_name)
            .field("location", &self.location)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Default, Debug)]
pub(crate) struct OrganizationPages {
    pub(crate) accept_invitation: Option<RegisteredPage>,
    pub(crate) discovered_crates: HashSet<String>,
    pub(crate) conflicts: Vec<String>,
}

impl OrganizationPages {
    pub(crate) fn mark<H, T>(&mut self, kind: __PageKind, handler: H, location: &'static str)
    where
        H: RouteHandler<T> + Copy + Send + Sync + 'static,
    {
        let handler_type_id = TypeId::of::<H>();
        let handler_name = std::any::type_name::<H>();

        let slot = match kind {
            __PageKind::AcceptInvitation => &mut self.accept_invitation,
        };

        match slot {
            Some(existing) if existing.handler_type_id != handler_type_id => {
                self.conflicts.push(format!(
                    "`{}` at {} and `{}` at {} are both marked `{}`: mark one page of each kind",
                    existing.handler_name,
                    existing.location,
                    handler_name,
                    location,
                    kind.attribute()
                ));
            }
            Some(_) => {}
            None => {
                *slot = Some(RegisteredPage {
                    handler_name,
                    handler_type_id,
                    location,
                    build_url: Arc::new(move |token: &str| {
                        laravel::url::route(handler, [("token", token)])
                    }),
                });
            }
        }
    }

    pub(crate) fn validate_on_boot(&self) -> laravel::Result<()> {
        if !self.conflicts.is_empty() {
            return Err(laravel::abort_with(500, self.conflicts.join("\n")));
        }

        if let Some(page) = &self.accept_invitation
            && let Err(err) = (page.build_url)("organization-page-probe")
        {
            return Err(laravel::abort_with(
                500,
                format!(
                    "`{}` is marked `{}` at {}, but its invitation URL could not be resolved \
                     (ensure a route uses it and only requires `{{token}}` or query parameters): {err}",
                    page.handler_name,
                    __PageKind::AcceptInvitation.attribute(),
                    page.location
                ),
            ));
        }

        Ok(())
    }
}
