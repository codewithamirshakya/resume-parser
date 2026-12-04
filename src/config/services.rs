use laravel::config::Section;
use laravel::time::ExactDuration;

#[derive(Debug, Clone, Section)]
pub struct ResumeAgent {
    #[env("AI_RESUME_PROVIDER", default = "gemini")]
    pub provider: String,
    #[env("AI_RESUME_MODEL", default = "gemini-3.7-flash")]
    pub model: String,
    #[env("AI_RESUME_FALLBACK_PROVIDER", default = "openrouter")]
    pub fallback_provider: String,
    #[env("AI_RESUME_FALLBACK_MODEL", default = "google/gemini-3.7-flash")]
    pub fallback_model: String,
    /// How long to wait for one provider's answer.
    #[env("AI_REQUEST_TIMEOUT", seconds, default = 120)]
    pub timeout: ExactDuration,
    /// How long a parsed answer is kept for an identical upload. `0` turns the cache off.
    #[env("AI_RESUME_CACHE_TTL", minutes, default = 1440)]
    pub cache_ttl: ExactDuration,
    /// Parses an hour for one IP.
    #[env("AI_RESUME_RATE_LIMIT", default = 20)]
    pub rate_limit: u32,
}

#[derive(Debug, Clone, Section)]
pub struct Gemini {
    #[env("GEMINI_API_KEY")]
    pub key: Option<String>,
    #[env("GEMINI_URL", default = "https://generativelanguage.googleapis.com/v1beta/")]
    pub url: String,
}

#[derive(Debug, Clone, Section)]
pub struct OpenRouter {
    #[env("OPENROUTER_API_KEY")]
    pub key: Option<String>,
    #[env("OPENROUTER_URL", default = "https://openrouter.ai/api/v1")]
    pub url: String,
}
