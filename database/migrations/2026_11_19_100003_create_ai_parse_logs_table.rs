use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("ai_parse_logs", |table| {
            table.id();
            table.string("document_type").length(50);
            table.foreign_id("usage_log_id").nullable().references("ai_usage_logs").null_on_delete();
            table.string("status").length(20);
            table.tiny_integer("file_count").unsigned();
            table.big_integer("total_file_bytes").unsigned();
            table.boolean("used_fallback").default(false);
            table.decimal("parse_confidence", 4, 3).nullable();
            table.small_integer("filled_field_count").unsigned().nullable();
            table.json("missing_for_screening").nullable();
            table.string("error_class").nullable();
            table.integer("latency_ms").unsigned().nullable();
            table.timestamp("created_at").use_current();

            table.index(["document_type", "created_at"]);
            table.index(["status", "created_at"]);
        })
        .await
}
