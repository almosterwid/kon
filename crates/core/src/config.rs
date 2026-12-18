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
    pub brevo_api_key: Option<String>,
    pub resend_api_key: Option<String>,
    pub email_from: String,
    pub llm_requests_per_minute: u32,
    pub s3_endpoint: String,
    pub s3_bucket: Option<String>,
    pub s3_region: String,
    pub s3_access_key_id: Option<String>,
    pub s3_secret_access_key: Option<String>,
    pub max_upload_bytes: i64,
    pub max_user_storage_bytes: i64,
    pub max_user_attachments: i64,
    pub pg_max_connections: u32,
    pub max_concurrent_uploads: usize,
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
        let brevo_api_key = env::var("BREVO_API_KEY")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());
        let resend_api_key = env::var("RESEND_API_KEY")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());
        let email_from = env::var("EMAIL_FROM")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "Kon <no-reply@konsumi.loc.cc>".to_string());
        let llm_requests_per_minute = env::var("LLM_REQUESTS_PER_MINUTE")
            .ok()
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(30);

        let s3_endpoint = env::var("S3_ENDPOINT")
            .ok()
            .map(|v| v.trim().trim_end_matches('/').to_string())
            .filter(|v| !v.is_empty())
            .unwrap_or_default();
        let s3_bucket = env::var("S3_BUCKET")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());
        let s3_region = env::var("S3_REGION")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .or_else(|| infer_s3_region(&s3_endpoint))
            .unwrap_or_else(|| "us-east-1".to_string());
        let s3_access_key_id = env::var("S3_ACCESS_KEY_ID")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());
        let s3_secret_access_key = env::var("S3_SECRET_ACCESS_KEY")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());

        let max_upload_mb = env::var("MAX_UPLOAD_MB")
            .ok()
            .and_then(|v| v.parse::<i64>().ok())
            .unwrap_or(5)
            .clamp(1, 12);
        let max_user_storage_mb = env::var("MAX_USER_STORAGE_MB")
            .ok()
            .and_then(|v| v.parse::<i64>().ok())
            .unwrap_or(50)
            .clamp(5, 5_000);
        let max_user_attachments = env::var("MAX_USER_ATTACHMENTS")
            .ok()
            .and_then(|v| v.parse::<i64>().ok())
            .unwrap_or(25)
            .clamp(5, 1_000);
        let pg_max_connections = env::var("PG_MAX_CONNECTIONS")
            .ok()
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(8)
            .clamp(2, 32);
        let max_concurrent_uploads = env::var("MAX_CONCURRENT_UPLOADS")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(3)
            .clamp(1, 16);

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
            brevo_api_key,
            resend_api_key,
            email_from,
            llm_requests_per_minute,
            s3_endpoint,
            s3_bucket,
            s3_region,
            s3_access_key_id,
            s3_secret_access_key,
            max_upload_bytes: max_upload_mb * 1024 * 1024,
            max_user_storage_bytes: max_user_storage_mb * 1024 * 1024,
            max_user_attachments,
            pg_max_connections,
            max_concurrent_uploads,
        }
    }

    pub fn google_oauth_configured(&self) -> bool {
        self.google_client_id.is_some()
            && self.google_client_secret.is_some()
            && self.google_redirect_uri.is_some()
    }

    pub fn email_reset_configured(&self) -> bool {
        self.brevo_api_key.is_some() || self.resend_api_key.is_some()
    }

    pub fn s3_configured(&self) -> bool {
        !self.s3_endpoint.is_empty()
            && self.s3_bucket.is_some()
            && self.s3_access_key_id.is_some()
            && self.s3_secret_access_key.is_some()
    }

    pub fn s3_provider_label(&self) -> String {
        let ep = self.s3_endpoint.to_ascii_lowercase();
        if ep.contains("idrivee2") {
            "IDrive e2".to_string()
        } else if ep.contains("backblazeb2.com") {
            "Backblaze B2".to_string()
        } else if ep.contains("r2.cloudflarestorage.com") {
            "Cloudflare R2".to_string()
        } else if ep.contains("storjshare.io") {
            "Storj".to_string()
        } else if ep.contains("tigris") {
            "Tigris".to_string()
        } else if ep.contains("oraclecloud.com") {
            "Oracle OCI".to_string()
        } else if !ep.is_empty() {
            "S3 Storage".to_string()
        } else {
            "Database (Text-only)".to_string()
        }
    }
}

/// Automatically derives the S3 region from well-known endpoints (such as Backblaze B2
/// `https://s3.us-west-004.backblazeb2.com` -> `us-west-004` or Cloudflare R2 -> `auto`)
/// when `S3_REGION` is omitted.
pub fn infer_s3_region(endpoint: &str) -> Option<String> {
    let lower = endpoint.trim().to_ascii_lowercase();
    let host = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))
        .unwrap_or(&lower)
        .split('/')
        .next()
        .unwrap_or("");
    let host = host.split(':').next().unwrap_or(host);

    if host.ends_with(".backblazeb2.com") {
        let parts: Vec<&str> = host.split('.').collect();
        if parts.len() >= 4 && parts[0] == "s3" {
            return Some(parts[1].to_string());
        }
    }
    if host.ends_with(".r2.cloudflarestorage.com") {
        return Some("auto".to_string());
    }
    None
}
