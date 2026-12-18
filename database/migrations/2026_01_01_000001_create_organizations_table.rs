use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("organizations", |table| {
            table.uuid("id").primary();
            table.string("name");
            table.string("slug").unique();
            table.string("logo").nullable();
            table.json("metadata").nullable();
            table.timestamps();
        })
        .await
}
