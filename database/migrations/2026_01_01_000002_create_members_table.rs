use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("members", |table| {
            table.uuid("id").primary();
            table.foreign_uuid("organization_id").constrained().cascade_on_delete();
            table.string("user_id").index();
            table.string("role");
            table.timestamps();

            table.unique(["organization_id", "user_id"]);
        })
        .await
}
