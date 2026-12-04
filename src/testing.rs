use laravel::Application;
use laravel::foundation::ApplicationBuilder;

/// Create a fresh application for tests, reading `.env.testing` or `.env` with the overrides below.
pub fn create() -> Application {
    configure().create()
}

pub fn configure() -> ApplicationBuilder {
    crate::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("APP_ENV", "testing"),
            ("APP_DEBUG", "true"),
            ("BCRYPT_ROUNDS", "4"),
            ("BROADCAST_CONNECTION", "discard"),
            ("CACHE_STORE", "memory"),
            ("FEATURE_STORE", "memory"),
            ("MAIL_MAILER", "log"),
            ("OTEL_SDK_DISABLED", "true"),
            ("QUEUE_CONNECTION", "sync"),
            ("SEARCH_ENGINE", "database"),
            ("SESSION_DRIVER", "memory"),
            ("SMS_SENDER", "log"),
            ("WORKFLOW_STORE", "memory"),
            ("GEMINI_API_KEY", ""),
            ("OPENROUTER_API_KEY", ""),
            ("AI_RESUME_PROVIDER", "gemini"),
            ("AI_RESUME_MODEL", "gemini-model"),
            ("AI_RESUME_FALLBACK_PROVIDER", "openrouter"),
            ("AI_RESUME_FALLBACK_MODEL", "openrouter-model"),
            ("AI_RESUME_CACHE_TTL", "1440"),
        ])
        .refresh_database()
}
