use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("ai_usage_logs", |table| {
            table.id();
            table.nullable_morphs("userable");
            table.string("request_type").length(50).comment("Type of AI request (e.g., resume_parse)");
            table.string("invocation_id").length(64).nullable().comment("The agent invocation id");
            table.foreign_id("model_id").nullable().references("ai_models").null_on_delete();
            table.string("provider_name").length(50).nullable().comment("Provider that served the request (e.g., gemini, openrouter)");
            table.string("model_name").length(100).comment("Denormalized for quick queries");
            table.integer("input_tokens").unsigned().default(0);
            table.integer("cache_read_input_tokens").unsigned().default(0).comment("Input tokens served from cache (subset of input_tokens)");
            table.integer("cache_write_input_tokens").unsigned().default(0).comment("Input tokens written to cache");
            table.integer("output_tokens").unsigned().default(0);
            table.integer("reasoning_tokens").unsigned().default(0).comment("Thinking/reasoning tokens (subset of output_tokens)");
            table.decimal("cost_usd", 10, 6).default(0);
            table.integer("latency_ms").unsigned().nullable();
            table.string("status").length(20).default("success");
            table.text("error_message").nullable();
            table.timestamp("created_at").use_current();

            table.index(["userable_type", "userable_id", "created_at"]);
            table.index(["request_type", "created_at"]);
            table.index(["model_name", "created_at"]);
        })
        .await
}
