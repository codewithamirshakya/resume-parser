use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("ai_agent_models", |table| {
            table.id();
            table.string("agent").length(50).unique().comment("The agent's key (e.g., resume)");
            table.foreign_id("model_id").references("ai_models").restrict_on_delete();
            table.foreign_id("fallback_model_id").nullable().references("ai_models").restrict_on_delete();
            table.timestamps();
        })
        .await
}
