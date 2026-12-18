use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("team_members", |table| {
            table.uuid("id").primary();
            table.foreign_uuid("team_id").constrained().cascade_on_delete();
            table.string("user_id").index();
            table.timestamp("created_at");

            table.unique(["team_id", "user_id"]);
        })
        .await
}
