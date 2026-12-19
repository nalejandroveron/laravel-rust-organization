use laravel::db::Transaction;

use crate::user::{UserFkDeleteAction, resolve_user_fk_column};

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    let user_col = resolve_user_fk_column(tx).await?;

    tx.schema()
        .create("team_members", |table| {
            table.uuid("id").primary();
            table
                .foreign_uuid("team_id")
                .constrained()
                .cascade_on_delete();
            user_col.add_column(table, "user_id", false, UserFkDeleteAction::Cascade);
            table.timestamp("created_at");

            table.unique(["team_id", "user_id"]);
        })
        .await
}
