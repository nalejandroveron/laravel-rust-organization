use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("invitations", |table| {
            table.uuid("id").primary();
            table.foreign_uuid("organization_id").constrained().cascade_on_delete();
            table.string("email").index();
            table.string("role");
            table.string("status").index();
            table.string("token_hash").unique();
            table.foreign_uuid("team_id").nullable().constrained().null_on_delete();
            table.string("inviter_id").index();
            table.timestamp("expires_at");
            table.timestamps();

            table.index(["organization_id", "email", "status"]);
        })
        .await
}
