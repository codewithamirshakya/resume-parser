use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("resume_parse_results", |table| {
            table.id();
            table.string("content_hash").length(64).unique().comment("SHA-256 of the files, prompt, schema and model");
            table.json("answer").comment("The resume agent's answer, before it is normalised");
            table.timestamp("expires_at").index();
            table.timestamps();
        })
        .await
}
