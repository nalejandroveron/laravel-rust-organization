use std::any::{TypeId, type_name};
use std::borrow::Cow;
use std::fmt;

use laravel::auth::Authenticatable;
use laravel::config::Config;
use laravel::db::schema::Blueprint;
use laravel::db::{Decode, Nullable, Row, Transaction, Value};
use laravel::model::{Faker, Model};
use laravel::str::{Ulid, Uuid};
use serde::{Deserialize, Serialize};

use crate::errors::OrganizationError;

/// Database column kind derived from the host application's `User` [`Model::Key`] type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UserKeyKind {
    /// 64-bit unsigned integer (`u64`, e.g. `BIGINT UNSIGNED`).
    UnsignedBigInt,
    /// 32-bit unsigned integer (`u32`, e.g. `INT UNSIGNED`).
    UnsignedInt,
    /// 16-bit unsigned integer (`u16`, e.g. `SMALLINT UNSIGNED`).
    UnsignedSmallInt,
    /// 64-bit signed integer (`i64`, e.g. `BIGINT`).
    SignedBigInt,
    /// 32-bit signed integer (`i32`, e.g. `INT`).
    SignedInt,
    /// 16-bit signed integer (`i16`, e.g. `SMALLINT`).
    SignedSmallInt,
    /// Universally unique identifier (`Uuid`).
    Uuid,
    /// Lexicographically sortable identifier (`Ulid`).
    Ulid,
    /// Variable-length text/string key (`String`).
    String,
}

impl UserKeyKind {
    /// Inspects `U::Key` at compile/registration time to select the matching SQL column type.
    ///
    /// Returns `None` if `U::Key` is a custom `ModelKey` type not directly supported by
    /// `laravel-rust-organization`'s dynamic foreign key builder.
    pub fn try_from_model<U: Model>() -> Option<Self> {
        let tid = TypeId::of::<U::Key>();
        if tid == TypeId::of::<u64>() {
            Some(Self::UnsignedBigInt)
        } else if tid == TypeId::of::<u32>() {
            Some(Self::UnsignedInt)
        } else if tid == TypeId::of::<u16>() {
            Some(Self::UnsignedSmallInt)
        } else if tid == TypeId::of::<i64>() {
            Some(Self::SignedBigInt)
        } else if tid == TypeId::of::<i32>() {
            Some(Self::SignedInt)
        } else if tid == TypeId::of::<i16>() {
            Some(Self::SignedSmallInt)
        } else if tid == TypeId::of::<Uuid>() {
            Some(Self::Uuid)
        } else if tid == TypeId::of::<Ulid>() {
            Some(Self::Ulid)
        } else if tid == TypeId::of::<String>() {
            Some(Self::String)
        } else {
            None
        }
    }

    /// Human-readable label for diagnostics and error messages.
    pub const fn expected_description(self) -> &'static str {
        match self {
            Self::UnsignedBigInt | Self::UnsignedInt | Self::UnsignedSmallInt => "unsigned integer",
            Self::SignedBigInt | Self::SignedInt | Self::SignedSmallInt => "signed integer",
            Self::Uuid => "uuid",
            Self::Ulid => "ulid",
            Self::String => "string",
        }
    }

    /// Checks whether a live database column `type_name` (from `Schema::columns`) is compatible
    /// with this `UserKeyKind` across SQLite, PostgreSQL, MySQL, and MariaDB.
    pub(crate) fn is_compatible_with_db_type(self, raw_type_name: &str) -> bool {
        let ty = raw_type_name.trim().to_ascii_lowercase();
        let is_int = ty.contains("int") || ty.contains("serial");
        let is_uuid = ty.contains("uuid");
        let is_text = ty.contains("char") || ty.contains("text");

        match self {
            Self::UnsignedBigInt
            | Self::UnsignedInt
            | Self::UnsignedSmallInt
            | Self::SignedBigInt
            | Self::SignedInt
            | Self::SignedSmallInt => is_int && !is_uuid && !is_text,
            Self::Uuid => {
                // Postgres/MariaDB use native `uuid`; MySQL uses `char(36)`; SQLite uses `varchar`/`text`.
                // Reject PostgreSQL's `character varying` (varchar) when the model expects native `Uuid`.
                if ty.starts_with("character varying") {
                    false
                } else {
                    (is_uuid || is_text) && !is_int
                }
            }
            Self::Ulid | Self::String => is_text && !is_int && !is_uuid,
        }
    }
}

/// Describes the host application's `users` table and primary key column.
///
/// Automatically populated into per-application [`laravel::config::Config`] by
/// [`OrganizationServiceProvider`](crate::OrganizationServiceProvider) using `U::META` and
/// `U::Key`, so package migrations create matching foreign keys (`ON DELETE CASCADE` /
/// `ON DELETE SET NULL`) and [`UserId`] binds and decodes with the native column type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UserKeySchema {
    /// Rust model name from `Model::META.name`.
    pub model_name: &'static str,
    /// Database table name from `Model::META.table`.
    pub table: &'static str,
    /// Primary key column name from `Model::META.key`.
    pub column: &'static str,
    /// Rust type name of `Model::Key`.
    pub key_type_name: &'static str,
    /// Classified SQL column kind for foreign-key generation and decoding.
    pub kind: UserKeyKind,
}

impl UserKeySchema {
    /// Derives a [`UserKeySchema`] directly from a [`Model`] type's `META` and `Key`, returning
    /// `None` if `U::Key` is an unsupported custom key type.
    pub fn try_for_model<U: Model>() -> Option<Self> {
        let kind = UserKeyKind::try_from_model::<U>()?;
        Some(Self {
            model_name: U::META.name,
            table: U::META.table,
            column: U::META.key.name(),
            key_type_name: type_name::<U::Key>(),
            kind,
        })
    }
}

/// Internal per-application registration state stored in [`Config`] by
/// [`OrganizationServiceProvider`](crate::OrganizationServiceProvider).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RegisteredUserSchema {
    Valid(UserKeySchema),
    UnsupportedKey {
        model_name: &'static str,
        table: &'static str,
        column: &'static str,
        key_type_name: &'static str,
    },
}

/// Records `U`'s key schema in `config` during `OrganizationServiceProvider::<U>::config()`.
pub(crate) fn register_user_key_schema<U: Model>(config: &mut Config) {
    match UserKeySchema::try_for_model::<U>() {
        Some(schema) => {
            config.set(schema);
            config.set(RegisteredUserSchema::Valid(schema));
        }
        None => {
            config.set(RegisteredUserSchema::UnsupportedKey {
                model_name: U::META.name,
                table: U::META.table,
                column: U::META.key.name(),
                key_type_name: type_name::<U::Key>(),
            });
        }
    }
}

/// Validates that `OrganizationServiceProvider::<User>` registered a supported `UserKeySchema`.
pub(crate) fn require_registered_user_schema(config: &Config) -> laravel::Result<UserKeySchema> {
    match config.get::<RegisteredUserSchema>() {
        Some(RegisteredUserSchema::Valid(schema)) => Ok(*schema),
        Some(RegisteredUserSchema::UnsupportedKey {
            model_name,
            table,
            column,
            key_type_name,
        }) => Err(laravel::abort_with(
            500,
            format!(
                "Unsupported OrganizationUser primary key type `{key_type_name}` on model `{model_name}` (`{table}.{column}`). \
                 Supported key types are `u64`, `u32`, `u16`, `i64`, `i32`, `i16`, `Uuid`, `Ulid`, and `String`."
            ),
        )),
        None => Err(laravel::abort_with(
            500,
            "OrganizationServiceProvider::<User>::new() must be registered so `laravel-rust-organization` \
             can resolve your `User` model's table and primary key schema.",
        )),
    }
}

/// Referential action applied when a referenced user row is deleted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UserFkDeleteAction {
    Cascade,
    SetNull,
}

/// Migration-time resolved user key column specification.
pub(crate) struct ResolvedUserColumn {
    pub(crate) schema: UserKeySchema,
    pub(crate) effective_kind: UserKeyKind,
}

impl ResolvedUserColumn {
    /// Appends a `column_name` column matching the host `User` key type, indexes it, and
    /// attaches a foreign key constraint to `schema.table(schema.column)`.
    pub(crate) fn add_column(
        &self,
        table: &mut Blueprint,
        column_name: &str,
        nullable: bool,
        on_delete: UserFkDeleteAction,
    ) {
        let col = match self.effective_kind {
            UserKeyKind::UnsignedBigInt => table.foreign_id(column_name),
            UserKeyKind::UnsignedInt => table.integer(column_name).unsigned(),
            UserKeyKind::UnsignedSmallInt => table.small_integer(column_name).unsigned(),
            UserKeyKind::SignedBigInt => table.big_integer(column_name),
            UserKeyKind::SignedInt => table.integer(column_name),
            UserKeyKind::SignedSmallInt => table.small_integer(column_name),
            UserKeyKind::Uuid => table.foreign_uuid(column_name),
            UserKeyKind::Ulid => table.foreign_ulid(column_name),
            UserKeyKind::String => table.string(column_name),
        };
        if nullable {
            col.nullable();
        }
        col.index();

        let fk = table
            .foreign([column_name])
            .references(self.schema.table, [self.schema.column]);
        match on_delete {
            UserFkDeleteAction::Cascade => {
                fk.cascade_on_delete();
            }
            UserFkDeleteAction::SetNull => {
                fk.null_on_delete();
            }
        }
    }
}

/// Resolves and strictly validates the host `User` table, primary key column, column type, and
/// primary/unique index before creating foreign-key columns in package migrations.
pub(crate) async fn resolve_user_fk_column(
    tx: &mut Transaction<'_>,
) -> laravel::Result<ResolvedUserColumn> {
    let schema = require_registered_user_schema(&laravel::config())?;

    if !tx.schema().has_table(schema.table).await? {
        return Err(laravel::abort_with(
            500,
            format!(
                "Table `{table}` (declared by OrganizationUser model `{model}`) does not exist while running \
                 `laravel-rust-organization` migrations. Ensure your `{table}` migration is registered and has \
                 an earlier timestamp than `2026_01_01_000002` (for example `0001_01_01_000000_create_{table}_table.rs`), \
                 or verify `#[model(table = \"{table}\")]` on `{model}`.",
                table = schema.table,
                model = schema.model_name,
            ),
        ));
    }

    let cols = tx.schema().columns(schema.table).await?;
    let Some(pk_col) = cols
        .iter()
        .find(|c| c.name.eq_ignore_ascii_case(schema.column))
    else {
        let available: Vec<&str> = cols.iter().map(|c| c.name.as_str()).collect();
        return Err(laravel::abort_with(
            500,
            format!(
                "Primary key column `{table}.{col}` (declared by OrganizationUser model `{model}`) does not exist. \
                 Available columns on `{table}`: [{available}]. Ensure `{model}`'s `#[key]` field matches the `{table}` migration.",
                table = schema.table,
                col = schema.column,
                model = schema.model_name,
                available = available.join(", "),
            ),
        ));
    };

    if !schema.kind.is_compatible_with_db_type(&pk_col.type_name) {
        return Err(laravel::abort_with(
            500,
            format!(
                "Column type mismatch for `{table}.{col}`: OrganizationUser model `{model}` declares key type `{key_ty}` \
                 (expects {expected}), but the database column has type `{db_ty}`. Update either `{model}`'s key field type \
                 or the `{table}` migration so they match.",
                table = schema.table,
                col = schema.column,
                model = schema.model_name,
                key_ty = schema.key_type_name,
                expected = schema.kind.expected_description(),
                db_ty = pk_col.type_name,
            ),
        ));
    }

    let indexes = tx.schema().indexes(schema.table).await?;
    let has_unique_key = indexes.iter().any(|idx| {
        (idx.primary || idx.unique)
            && idx.columns.len() == 1
            && idx.columns[0].eq_ignore_ascii_case(schema.column)
    });
    if !has_unique_key {
        return Err(laravel::abort_with(
            500,
            format!(
                "Referenced key column `{table}.{col}` (declared by OrganizationUser model `{model}`) is not a \
                 primary key or single-column unique index. Add `.primary()` or `.unique()` to `{table}.{col}` \
                 so foreign keys can reference it.",
                table = schema.table,
                col = schema.column,
                model = schema.model_name,
            ),
        ));
    }

    // Align MySQL signedness when a Rust `i64`/`i32`/`i16` model is backed by an unsigned column
    // (such as `table.id()` -> `bigint unsigned`).
    let effective_kind = if pk_col.type_name.to_ascii_lowercase().contains("unsigned") {
        match schema.kind {
            UserKeyKind::SignedBigInt => UserKeyKind::UnsignedBigInt,
            UserKeyKind::SignedInt => UserKeyKind::UnsignedInt,
            UserKeyKind::SignedSmallInt => UserKeyKind::UnsignedSmallInt,
            other => other,
        }
    } else {
        schema.kind
    };

    Ok(ResolvedUserColumn {
        schema,
        effective_kind,
    })
}

/// Typed user identifier stored on [`Member`](crate::Member), [`TeamMember`](crate::TeamMember),
/// and [`Invitation`](crate::Invitation).
///
/// Binds and decodes using the host `User` model's native database key type (`BIGINT`, `UUID`,
/// `ULID`, `VARCHAR`, etc.), enabling real foreign key constraints (`ON DELETE CASCADE` /
/// `ON DELETE SET NULL`) and cast-free SQL joins across PostgreSQL, MySQL/MariaDB, and SQLite.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(untagged)]
pub enum UserId {
    /// Unsigned integer user key (`u64`, `u32`, or `u16`).
    Unsigned(u64),
    /// Signed integer user key (`i64`, `i32`, or `i16`).
    Signed(i64),
    /// UUID user key.
    Uuid(Uuid),
    /// ULID user key.
    Ulid(Ulid),
    /// String/text user key.
    Text(String),
}

impl UserId {
    /// Extracts the typed primary key directly from any [`Model`] via `U::META`.
    pub fn from_model<U: Model>(user: &U) -> Self {
        let key_col = U::META.key.name();
        let field = U::META
            .columns
            .iter()
            .find(|f| f.name == key_col)
            .expect("Model::META.key must exist in Model::META.columns");

        match (field.value)(user) {
            Value::UnsignedInteger(Some(v)) => Self::Unsigned(v),
            Value::BigInteger(Some(v)) => Self::Signed(v),
            Value::Integer(Some(v)) => Self::Signed(i64::from(v)),
            Value::SmallInteger(Some(v)) => Self::Signed(i64::from(v)),
            Value::Uuid(Some(v)) => Self::Uuid(v),
            Value::Ulid(Some(v)) => Self::Ulid(v),
            Value::Text(Some(v)) => Self::Text(v.into_owned()),
            other => Self::Text(format!("{other:?}")),
        }
    }

    /// Returns a human-readable label for this `UserId` variant.
    pub const fn variant_description(&self) -> &'static str {
        match self {
            Self::Unsigned(_) => "unsigned integer",
            Self::Signed(_) => "signed integer",
            Self::Uuid(_) => "uuid",
            Self::Ulid(_) => "ulid",
            Self::Text(_) => "string",
        }
    }

    /// Returns `true` if this `UserId` variant matches `kind`.
    pub const fn matches_kind(&self, kind: UserKeyKind) -> bool {
        matches!(
            (self, kind),
            (
                Self::Unsigned(_),
                UserKeyKind::UnsignedBigInt
                    | UserKeyKind::UnsignedInt
                    | UserKeyKind::UnsignedSmallInt
            ) | (
                Self::Signed(_),
                UserKeyKind::SignedBigInt | UserKeyKind::SignedInt | UserKeyKind::SignedSmallInt
            ) | (Self::Uuid(_), UserKeyKind::Uuid)
                | (Self::Ulid(_), UserKeyKind::Ulid)
                | (Self::Text(_), UserKeyKind::String)
        )
    }

    /// Validates that this `UserId` variant matches the active application's registered
    /// [`UserKeySchema`], preventing silent type mismatches (e.g. passing a string `"42"` when
    /// `User.id` is `u64`).
    pub fn validate_for_active_schema(&self) -> Result<(), OrganizationError> {
        let config = laravel::config();
        let schema = match config.get::<RegisteredUserSchema>() {
            Some(RegisteredUserSchema::Valid(schema)) => *schema,
            Some(RegisteredUserSchema::UnsupportedKey {
                model_name,
                key_type_name,
                ..
            }) => {
                return Err(OrganizationError::InvalidUserId(format!(
                    "model `{model_name}` uses unsupported key type `{key_type_name}`"
                )));
            }
            None => {
                return Err(OrganizationError::InvalidUserId(
                    "OrganizationServiceProvider::<User>::new() must be registered".into(),
                ));
            }
        };

        if !self.matches_kind(schema.kind) {
            return Err(OrganizationError::InvalidUserId(format!(
                "got {} (`{self}`), but `{}` primary key `{}.{}` expects {} (`{}`)",
                self.variant_description(),
                schema.model_name,
                schema.table,
                schema.column,
                schema.kind.expected_description(),
                schema.key_type_name,
            )));
        }

        Ok(())
    }

    /// Parses a string representation (e.g. from a route parameter or CLI) according to the active
    /// application's registered [`UserKeySchema`].
    pub fn parse_for_active_schema(raw: &str) -> Result<Self, OrganizationError> {
        let config = laravel::config();
        let schema = match config.get::<RegisteredUserSchema>() {
            Some(RegisteredUserSchema::Valid(schema)) => *schema,
            Some(RegisteredUserSchema::UnsupportedKey {
                model_name,
                key_type_name,
                ..
            }) => {
                return Err(OrganizationError::InvalidUserId(format!(
                    "model `{model_name}` uses unsupported key type `{key_type_name}`"
                )));
            }
            None => {
                return Err(OrganizationError::InvalidUserId(
                    "OrganizationServiceProvider::<User>::new() must be registered".into(),
                ));
            }
        };

        match schema.kind {
            UserKeyKind::UnsignedBigInt
            | UserKeyKind::UnsignedInt
            | UserKeyKind::UnsignedSmallInt => {
                raw.parse::<u64>().map(Self::Unsigned).map_err(|e| {
                    OrganizationError::InvalidUserId(format!(
                        "`{raw}` is not a valid unsigned integer for `{}.{}`: {e}",
                        schema.table, schema.column
                    ))
                })
            }
            UserKeyKind::SignedBigInt | UserKeyKind::SignedInt | UserKeyKind::SignedSmallInt => {
                raw.parse::<i64>().map(Self::Signed).map_err(|e| {
                    OrganizationError::InvalidUserId(format!(
                        "`{raw}` is not a valid signed integer for `{}.{}`: {e}",
                        schema.table, schema.column
                    ))
                })
            }
            UserKeyKind::Uuid => raw.parse::<Uuid>().map(Self::Uuid).map_err(|e| {
                OrganizationError::InvalidUserId(format!(
                    "`{raw}` is not a valid UUID for `{}.{}`: {e}",
                    schema.table, schema.column
                ))
            }),
            UserKeyKind::Ulid => raw.parse::<Ulid>().map(Self::Ulid).map_err(|e| {
                OrganizationError::InvalidUserId(format!(
                    "`{raw}` is not a valid ULID for `{}.{}`: {e}",
                    schema.table, schema.column
                ))
            }),
            UserKeyKind::String => {
                if raw.is_empty() {
                    return Err(OrganizationError::InvalidUserId(format!(
                        "empty string is not a valid `{}.{}`",
                        schema.table, schema.column
                    )));
                }
                Ok(Self::Text(raw.to_owned()))
            }
        }
    }

    /// Generates a synthetic `UserId` matching the active [`UserKeySchema`] for model factories.
    pub(crate) fn fake_for_active_schema(fake: &mut Faker) -> Self {
        let kind = laravel::config()
            .get::<UserKeySchema>()
            .map_or(UserKeyKind::String, |s| s.kind);

        let uuid = fake.uuid();
        let [b0, b1, b2, b3, ..] = *uuid.as_bytes();
        let sample = u32::from_be_bytes([b0, b1, b2, b3]);
        match kind {
            UserKeyKind::UnsignedBigInt
            | UserKeyKind::UnsignedInt
            | UserKeyKind::UnsignedSmallInt => Self::Unsigned(u64::from(sample.max(1))),
            UserKeyKind::SignedBigInt | UserKeyKind::SignedInt | UserKeyKind::SignedSmallInt => {
                Self::Signed(i64::from((sample & 0x7fff_ffff).max(1)))
            }
            UserKeyKind::Uuid => Self::Uuid(uuid),
            UserKeyKind::Ulid => Self::Ulid(laravel::str::ulid()),
            UserKeyKind::String => Self::Text(uuid.to_string()),
        }
    }

    /// Returns the inner `u64` if this is [`UserId::Unsigned`].
    pub fn as_u64(&self) -> Option<u64> {
        match self {
            Self::Unsigned(v) => Some(*v),
            _ => None,
        }
    }

    /// Returns the inner `i64` if this is [`UserId::Signed`].
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Signed(v) => Some(*v),
            _ => None,
        }
    }

    /// Returns the inner [`Uuid`] if this is [`UserId::Uuid`].
    pub fn as_uuid(&self) -> Option<Uuid> {
        match self {
            Self::Uuid(v) => Some(*v),
            _ => None,
        }
    }

    /// Returns the inner [`Ulid`] if this is [`UserId::Ulid`].
    pub fn as_ulid(&self) -> Option<Ulid> {
        match self {
            Self::Ulid(v) => Some(*v),
            _ => None,
        }
    }

    /// Returns the inner `&str` if this is [`UserId::Text`].
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Text(v) => Some(v.as_str()),
            _ => None,
        }
    }
}

impl fmt::Display for UserId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsigned(v) => write!(f, "{v}"),
            Self::Signed(v) => write!(f, "{v}"),
            Self::Uuid(v) => write!(f, "{v}"),
            Self::Ulid(v) => write!(f, "{v}"),
            Self::Text(v) => f.write_str(v),
        }
    }
}

impl From<&UserId> for UserId {
    fn from(id: &UserId) -> Self {
        id.clone()
    }
}

impl From<u64> for UserId {
    fn from(v: u64) -> Self {
        Self::Unsigned(v)
    }
}

impl From<u32> for UserId {
    fn from(v: u32) -> Self {
        Self::Unsigned(u64::from(v))
    }
}

impl From<u16> for UserId {
    fn from(v: u16) -> Self {
        Self::Unsigned(u64::from(v))
    }
}

impl From<i64> for UserId {
    fn from(v: i64) -> Self {
        Self::Signed(v)
    }
}

impl From<i32> for UserId {
    fn from(v: i32) -> Self {
        Self::Signed(i64::from(v))
    }
}

impl From<i16> for UserId {
    fn from(v: i16) -> Self {
        Self::Signed(i64::from(v))
    }
}

impl From<Uuid> for UserId {
    fn from(v: Uuid) -> Self {
        Self::Uuid(v)
    }
}

impl From<Ulid> for UserId {
    fn from(v: Ulid) -> Self {
        Self::Ulid(v)
    }
}

impl From<String> for UserId {
    fn from(v: String) -> Self {
        Self::Text(v)
    }
}

impl From<&str> for UserId {
    fn from(v: &str) -> Self {
        Self::Text(v.to_owned())
    }
}

impl Nullable for UserId {
    fn null() -> Value<'static> {
        let kind = laravel::config()
            .get::<UserKeySchema>()
            .map_or(UserKeyKind::String, |s| s.kind);

        match kind {
            UserKeyKind::UnsignedBigInt
            | UserKeyKind::UnsignedInt
            | UserKeyKind::UnsignedSmallInt => Value::UnsignedInteger(None),
            UserKeyKind::SignedBigInt | UserKeyKind::SignedInt | UserKeyKind::SignedSmallInt => {
                Value::BigInteger(None)
            }
            UserKeyKind::Uuid => Value::Uuid(None),
            UserKeyKind::Ulid => Value::Ulid(None),
            UserKeyKind::String => Value::Text(None),
        }
    }
}

impl From<UserId> for Value<'static> {
    fn from(id: UserId) -> Self {
        match id {
            UserId::Unsigned(v) => Value::UnsignedInteger(Some(v)),
            UserId::Signed(v) => Value::BigInteger(Some(v)),
            UserId::Uuid(v) => Value::Uuid(Some(v)),
            UserId::Ulid(v) => Value::Ulid(Some(v)),
            UserId::Text(v) => Value::Text(Some(Cow::Owned(v))),
        }
    }
}

impl<'a> From<&'a UserId> for Value<'a> {
    fn from(id: &'a UserId) -> Self {
        match id {
            UserId::Unsigned(v) => Value::UnsignedInteger(Some(*v)),
            UserId::Signed(v) => Value::BigInteger(Some(*v)),
            UserId::Uuid(v) => Value::Uuid(Some(*v)),
            UserId::Ulid(v) => Value::Ulid(Some(*v)),
            UserId::Text(v) => Value::Text(Some(Cow::Borrowed(v.as_str()))),
        }
    }
}

impl Decode for UserId {
    fn decode(row: &Row, index: usize) -> laravel::Result<Self> {
        let schema = require_registered_user_schema(&laravel::config())?;

        match schema.kind {
            UserKeyKind::UnsignedBigInt
            | UserKeyKind::UnsignedInt
            | UserKeyKind::UnsignedSmallInt => Ok(Self::Unsigned(u64::decode(row, index)?)),
            UserKeyKind::SignedBigInt | UserKeyKind::SignedInt | UserKeyKind::SignedSmallInt => {
                Ok(Self::Signed(i64::decode(row, index)?))
            }
            UserKeyKind::Uuid => Ok(Self::Uuid(Uuid::decode(row, index)?)),
            UserKeyKind::Ulid => Ok(Self::Ulid(Ulid::decode(row, index)?)),
            UserKeyKind::String => Ok(Self::Text(String::decode(row, index)?)),
        }
    }
}

/// Bridge trait connecting a host application's [`Authenticatable`] + [`Model`] `User` struct to
/// `laravel-rust-organization`.
///
/// Because `OrganizationUser` requires [`Model`], [`OrganizationServiceProvider`](crate::OrganizationServiceProvider)
/// automatically inspects `U::META` and `U::Key` to create matching foreign keys (`ON DELETE CASCADE`
/// on `members` and `team_members`, `ON DELETE SET NULL` on `invitations.inviter_id`) and
/// [`organization_user_id`](Self::organization_user_id) has a default implementation:
///
/// ```no_run
/// # use laravel::auth::{Authenticatable, RememberToken};
/// # use laravel::hash::PasswordHash;
/// # use laravel::model::model;
/// # use laravel_rust_organization::OrganizationUser;
/// # #[model]
/// # #[derive(Authenticatable)]
/// # pub struct User {
/// #     pub id: u64,
/// #     pub name: String,
/// #     pub email: String,
/// #     #[serde(skip)]
/// #     pub password: PasswordHash,
/// #     #[serde(skip)]
/// #     pub remember_token: Option<RememberToken>,
/// # }
/// impl OrganizationUser for User {
///     fn organization_email(&self) -> &str {
///         &self.email
///     }
///
///     fn organization_display_name(&self) -> Option<String> {
///         Some(self.name.clone())
///     }
/// }
/// ```
///
/// Returning an owned `Option<String>` also supports computed display names for `User` models
/// without a single `name` column (for example,
/// `Some(format!("{} {}", self.first_name, self.last_name))`).
pub trait OrganizationUser: Authenticatable + Model + Clone + Send + Sync + 'static {
    /// Typed identifier for this user (`u64`, `i64`, `Uuid`, `Ulid`, or `String`).
    ///
    /// Defaults to extracting `Self::META.key` via [`UserId::from_model`].
    fn organization_user_id(&self) -> UserId {
        UserId::from_model(self)
    }

    /// The user's email address (used for invitation ownership matching).
    fn organization_email(&self) -> &str;

    /// Optional display name for invitation emails and audit events.
    ///
    /// Return a stored field (`Some(self.name.clone())`), a computed display name
    /// (`Some(format!("{} {}", self.first_name, self.last_name))`), or `None` (the default).
    fn organization_display_name(&self) -> Option<String> {
        None
    }
}

/// Normalizes an email address (trimmed and lowercased) for case-insensitive matching across
/// PostgreSQL, SQLite, and MySQL/MariaDB.
pub fn normalize_email(email: &str) -> String {
    email.trim().to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_email_trims_and_lowercases() {
        assert_eq!(
            normalize_email("  Alice.Smith+Tag@Example.COM \n"),
            "alice.smith+tag@example.com"
        );
        assert_eq!(normalize_email("bob@acme.io"), "bob@acme.io");
    }

    #[test]
    fn user_id_display_and_conversions() {
        assert_eq!(UserId::from(42_u64).to_string(), "42");
        assert_eq!(UserId::from(-7_i64).to_string(), "-7");
        assert_eq!(UserId::from("usr_1").to_string(), "usr_1");

        let uuid = laravel::str::uuid();
        assert_eq!(UserId::from(uuid).as_uuid(), Some(uuid));
        assert_eq!(UserId::from(42_u64).as_u64(), Some(42));
        assert_eq!(UserId::from(-7_i64).as_i64(), Some(-7));
        assert_eq!(UserId::from("abc").as_str(), Some("abc"));
    }

    #[test]
    fn db_type_compatibility_matrix_across_drivers() {
        // Integer keys
        for kind in [
            UserKeyKind::UnsignedBigInt,
            UserKeyKind::SignedBigInt,
            UserKeyKind::UnsignedInt,
            UserKeyKind::SignedInt,
        ] {
            assert!(kind.is_compatible_with_db_type("integer"));
            assert!(kind.is_compatible_with_db_type("bigint"));
            assert!(kind.is_compatible_with_db_type("bigint unsigned"));
            assert!(kind.is_compatible_with_db_type("bigserial"));
            assert!(!kind.is_compatible_with_db_type("uuid"));
            assert!(!kind.is_compatible_with_db_type("varchar(255)"));
            assert!(!kind.is_compatible_with_db_type("character varying(255)"));
        }

        // UUID keys
        assert!(UserKeyKind::Uuid.is_compatible_with_db_type("uuid"));
        assert!(UserKeyKind::Uuid.is_compatible_with_db_type("char(36)"));
        assert!(UserKeyKind::Uuid.is_compatible_with_db_type("varchar"));
        assert!(!UserKeyKind::Uuid.is_compatible_with_db_type("integer"));
        assert!(!UserKeyKind::Uuid.is_compatible_with_db_type("bigint"));
        assert!(!UserKeyKind::Uuid.is_compatible_with_db_type("character varying(255)"));

        // ULID & String keys
        for kind in [UserKeyKind::Ulid, UserKeyKind::String] {
            assert!(kind.is_compatible_with_db_type("varchar(255)"));
            assert!(kind.is_compatible_with_db_type("character varying(255)"));
            assert!(kind.is_compatible_with_db_type("char(26)"));
            assert!(kind.is_compatible_with_db_type("text"));
            assert!(!kind.is_compatible_with_db_type("integer"));
            assert!(!kind.is_compatible_with_db_type("bigint unsigned"));
            assert!(!kind.is_compatible_with_db_type("uuid"));
        }
    }

    #[test]
    fn organization_display_name_supports_computed_cloned_and_default_none() {
        use laravel::auth::RememberToken;
        use laravel::hash::PasswordHash;
        use laravel::model::model;

        #[model(table = "split_name_users")]
        #[derive(Authenticatable)]
        struct SplitNameUser {
            id: u64,
            first_name: String,
            last_name: String,
            email: String,
            #[serde(skip)]
            password: PasswordHash,
            #[serde(skip)]
            remember_token: Option<RememberToken>,
        }

        impl OrganizationUser for SplitNameUser {
            fn organization_email(&self) -> &str {
                &self.email
            }

            fn organization_display_name(&self) -> Option<String> {
                Some(format!("{} {}", self.first_name, self.last_name))
            }
        }

        #[model(table = "single_name_users")]
        #[derive(Authenticatable)]
        struct SingleNameUser {
            id: u64,
            name: String,
            email: String,
            #[serde(skip)]
            password: PasswordHash,
            #[serde(skip)]
            remember_token: Option<RememberToken>,
        }

        impl OrganizationUser for SingleNameUser {
            fn organization_email(&self) -> &str {
                &self.email
            }

            fn organization_display_name(&self) -> Option<String> {
                Some(self.name.clone())
            }
        }

        #[model(table = "default_display_name_users")]
        #[derive(Authenticatable)]
        struct DefaultDisplayNameUser {
            id: u64,
            email: String,
            #[serde(skip)]
            password: PasswordHash,
            #[serde(skip)]
            remember_token: Option<RememberToken>,
        }

        impl OrganizationUser for DefaultDisplayNameUser {
            fn organization_email(&self) -> &str {
                &self.email
            }
        }

        let password = PasswordHash::from("hashed-password");

        let split_user = SplitNameUser {
            id: 1,
            first_name: "Ada".into(),
            last_name: "Lovelace".into(),
            email: "ada@example.com".into(),
            password: password.clone(),
            remember_token: None,
            __connection: laravel::model::__Connection::default(),
        };
        assert_eq!(
            split_user.organization_display_name(),
            Some("Ada Lovelace".to_owned())
        );

        let single_user = SingleNameUser {
            id: 2,
            name: "Grace Hopper".into(),
            email: "grace@example.com".into(),
            password: password.clone(),
            remember_token: None,
            __connection: laravel::model::__Connection::default(),
        };
        assert_eq!(
            single_user.organization_display_name(),
            Some("Grace Hopper".to_owned())
        );

        let default_user = DefaultDisplayNameUser {
            id: 3,
            email: "anon@example.com".into(),
            password,
            remember_token: None,
            __connection: laravel::model::__Connection::default(),
        };
        assert_eq!(default_user.organization_display_name(), None);
    }
}
