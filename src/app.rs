use laravel::Application;
use laravel::foundation::ApplicationBuilder;

use crate::config::services::ResumeAgent;
use crate::routes;

laravel::db::migrations!(fn migrations = "database/migrations");

pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .with_providers(|providers| {
            providers.add(laravel_api_docs::ApiDocsServiceProvider);
        })
        .with_migrations(migrations())
        .with_schema(laravel::db::schema!("database/schema"))
        .with_routing(|routing, config| {
            let resume_agent = config.section::<ResumeAgent>().clone();

            routing
                .api(move |route| routes::api::routes(route, &resume_agent))
                .health("/up");
        })
}

pub fn create() -> Application {
    configure().create()
}
