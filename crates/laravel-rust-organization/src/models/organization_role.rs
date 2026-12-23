use std::collections::{BTreeMap, BTreeSet};

use laravel::db;
use laravel::model::{BelongsTo, Faker, IntoCreate, create, factory, model};
use laravel::str::Uuid;
use laravel::time::Timestamp;

use super::Organization;

/// Maps resource names (e.g. `"organization"`, `"project"`) to sets of allowed action names
/// (e.g. `["create", "update"]`).
pub type PermissionMap = BTreeMap<String, BTreeSet<String>>;

/// A runtime-defined role scoped to a single [`Organization`] when Dynamic Access Control is
/// enabled.
#[model]
pub struct OrganizationRole {
    pub id: Uuid,
    pub organization_id: Uuid,
    pub role: String,
    pub permission: db::Json<PermissionMap>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,

    #[belongs_to]
    pub organization: BelongsTo<Organization>,
}

#[factory(OrganizationRole)]
pub struct OrganizationRoleFactory;

impl OrganizationRoleFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<OrganizationRole> {
        create!(OrganizationRole {
            organization: Organization::factory(),
            role: format!("role_{}", fake.unique().slug()),
            permission: PermissionMap::new(),
        })
    }

    pub fn with_permissions(self, permissions: impl Into<PermissionMap>) -> Self {
        let permissions = permissions.into();
        self.state(move |role, _| role.permission(permissions.clone()))
    }
}
