use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("ai_parse_logs", |table| {
            table.boolean("cache_hit").default(false).comment("Answered from the cache, without calling the agent");
        })
        .await
}
