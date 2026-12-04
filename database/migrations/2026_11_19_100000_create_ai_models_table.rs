use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("ai_models", |table| {
            table.id();
            table.foreign_id("provider_id").references("ai_providers").cascade_on_delete();
            table.string("model_name").length(100).comment("Technical ID (e.g., gemini-3.7-flash)");
            table.string("display_name").comment("Human-readable name");
            table.json("capabilities").nullable().comment(r#"["text","vision","embedding","function_calling"]"#);
            table.decimal("cost_per_1k_input_tokens", 10, 6).nullable().comment("USD per 1K input tokens");
            table.decimal("cost_per_1k_output_tokens", 10, 6).nullable().comment("USD per 1K output tokens");
            table.decimal("cost_per_1k_cache_read_tokens", 10, 6).nullable().comment("USD per 1K cached (read) input tokens");
            table.decimal("cost_per_1k_cache_write_tokens", 10, 6).nullable().comment("USD per 1K cache-write input tokens");
            table.integer("max_tokens").unsigned().nullable().comment("Max output tokens");
            table.integer("context_window").unsigned().nullable().comment("Context window size (input)");
            table.boolean("supports_streaming").default(false);
            table.boolean("supports_function_calling").default(false);
            table.boolean("supports_vision").default(false).comment("Can process images/PDFs");
            table.boolean("is_active").default(true);
            table.json("metadata").nullable();
            table.timestamps();
            table.soft_deletes();

            table.unique(["provider_id", "model_name"]);
            table.index(["provider_id", "is_active"]);
        })
        .await
}
