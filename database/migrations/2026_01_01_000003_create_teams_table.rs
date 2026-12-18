use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("teams", |table| {
            table.uuid("id").primary();
            table.string("name");
            table.foreign_uuid("organization_id").constrained().cascade_on_delete();
            table.timestamps();

            table.index(["organization_id", "name"]);
        })
        .await
}
