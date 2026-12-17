use std::env;

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub database_url: String,
    pub bind_addr: String,
    pub encryption_key: String,
    pub session_cookie_name: String,
    pub session_secure_cookie: bool,
    pub session_ttl_hours: i64,
    pub firecrawl_base_url: String,
    pub firecrawl_api_key: Option<String>,
    pub ollama_base_url: String,
    pub google_client_id: Option<String>,
    pub google_client_secret: Option<String>,
    pub google_redirect_uri: Option<String>,
    pub llm_requests_per_minute: u32,
}

impl AppConfig {
    pub fn from_env() -> Self {
        let _ = dotenvy::dotenv();

        let database_url = env::var("DATABASE_URL")
            .unwrap_or_else(|_| "sqlite://neurovault.db?mode=rwc".to_string());
        let bind_addr = env::var("BIND_ADDR").unwrap_or_else(|_| "127.0.0.1:8080".to_string());
        let encryption_key = env::var("ENCRYPTION_KEY").unwrap_or_else(|_| {
            "neurovault-dev-encryption-key-change-me-in-production-32bytes".to_string()
        });
        let session_cookie_name =
            env::var("SESSION_COOKIE_NAME").unwrap_or_else(|_| "neurovault_session".to_string());
        let session_secure_cookie = env::var("SESSION_SECURE_COOKIE")
            .map(|v| matches!(v.as_str(), "1" | "true" | "TRUE"))
            .unwrap_or(false);
        let session_ttl_hours = env::var("SESSION_TTL_HOURS")
            .ok()
            .and_then(|v| v.parse::<i64>().ok())
            .unwrap_or(24 * 14);
        let firecrawl_base_url = env::var("FIRECRAWL_BASE_URL")
            .unwrap_or_else(|_| "https://api.firecrawl.dev".to_string());
        let firecrawl_api_key = env::var("FIRECRAWL_API_KEY")
            .ok()
            .filter(|v| !v.trim().is_empty());
        let ollama_base_url =
            env::var("OLLAMA_BASE_URL").unwrap_or_else(|_| "http://localhost:11434".to_string());
        let google_client_id = env::var("GOOGLE_CLIENT_ID")
            .ok()
            .filter(|v| !v.trim().is_empty());
        let google_client_secret = env::var("GOOGLE_CLIENT_SECRET")
            .ok()
            .filter(|v| !v.trim().is_empty());
        let google_redirect_uri = env::var("GOOGLE_REDIRECT_URI")
            .ok()
            .filter(|v| !v.trim().is_empty());
        let llm_requests_per_minute = env::var("LLM_REQUESTS_PER_MINUTE")
            .ok()
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(30);

        Self {
            database_url,
            bind_addr,
            encryption_key,
            session_cookie_name,
            session_secure_cookie,
            session_ttl_hours,
            firecrawl_base_url,
            firecrawl_api_key,
            ollama_base_url,
            google_client_id,
            google_client_secret,
            google_redirect_uri,
            llm_requests_per_minute,
        }
    }

    pub fn google_oauth_configured(&self) -> bool {
        self.google_client_id.is_some()
            && self.google_client_secret.is_some()
            && self.google_redirect_uri.is_some()
    }
}
