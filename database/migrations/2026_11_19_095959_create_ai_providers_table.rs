use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("ai_providers", |table| {
            table.id();
            table.string("name").length(100).comment("Provider name (e.g., Google Gemini, OpenRouter)");
            table.string("type").length(50).unique().comment("The resume agent's provider key (e.g., gemini, openrouter)");
            table.string("api_endpoint").nullable().comment("Custom API endpoint if needed");
            table.string("region").length(50).nullable().comment("Cloud region, for data residency");
            table.boolean("is_active").default(true);
            table.boolean("is_default").default(false).comment("Default provider for new requests");
            table.integer("priority").default(0).comment("Fallback priority (higher = try first)");
            table.integer("rate_limit_per_minute").unsigned().default(60);
            table.json("config").nullable().comment("Provider-specific config");
            table.json("metadata").nullable();
            table.timestamps();
            table.soft_deletes();

            table.index(["is_active", "priority"]);
        })
        .await
}
