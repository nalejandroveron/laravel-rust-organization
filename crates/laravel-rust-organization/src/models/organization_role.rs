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
    /// Unique identifier for the dynamic role record.
    pub id: Uuid,
    /// Organization that owns this dynamic role.
    pub organization_id: Uuid,
    /// Role name unique within [`Self::organization_id`].
    pub role: String,
    /// JSON-serialized [`PermissionMap`] granted by this role.
    pub permission: db::Json<PermissionMap>,
    /// Timestamp when the role was created.
    pub created_at: Timestamp,
    /// Timestamp when the role was last updated.
    pub updated_at: Timestamp,

    /// Parent [`Organization`] relation.
    #[belongs_to]
    pub organization: BelongsTo<Organization>,
}

/// Model factory for generating [`OrganizationRole`] test records.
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

    /// Sets the [`PermissionMap`] granted by the generated role.
    pub fn with_permissions(self, permissions: impl Into<PermissionMap>) -> Self {
        let permissions = permissions.into();
        self.state(move |role, _| role.permission(permissions.clone()))
    }
}
