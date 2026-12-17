use argon2::{
    password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use chrono::{DateTime, Duration, Utc};
use neurovault_core::{
    config::AppConfig,
    crypto::{random_token_hex, sha256_hex},
    validation::{validate_email, validate_password},
    AppError, AppResult, UserProfile,
};
use serde::Deserialize;
use uuid::Uuid;

use crate::AuthRepository;

#[derive(Debug, Clone)]
pub struct AuthSessionResult {
    pub user: UserProfile,
    pub raw_session_token: String,
    pub cookie_header: String,
}

#[derive(Clone)]
pub struct AuthService {
    repo: AuthRepository,
    config: AppConfig,
    http: reqwest::Client,
}

impl AuthService {
    pub fn new(repo: AuthRepository, config: AppConfig) -> Self {
        Self {
            repo,
            config,
            http: reqwest::Client::new(),
        }
    }

    pub async fn register(
        &self,
        email: &str,
        password: &str,
        display_name: &str,
    ) -> AppResult<AuthSessionResult> {
        let email = validate_email(email)?;
        validate_password(password)?;
        let display_name = display_name.trim();
        let display_name = if display_name.is_empty() {
            email.split('@').next().unwrap_or("Researcher")
        } else {
            display_name
        };

        let salt = SaltString::generate(&mut OsRng);
        let password_hash = Argon2::default()
            .hash_password(password.as_bytes(), &salt)
            .map_err(|e| AppError::internal(format!("Password hashing failed: {e}")))?
            .to_string();

        let record = self
            .repo
            .create_user(&email, display_name, Some(&password_hash), None)
            .await?;

        let user = record.into_profile()?;
        self.issue_session(user).await
    }

    pub async fn login(&self, email: &str, password: &str) -> AppResult<AuthSessionResult> {
        let email = validate_email(email)?;
        let record = self
            .repo
            .find_user_by_email(&email)
            .await?
            .ok_or_else(|| AppError::unauthorized("Invalid email or password"))?;

        let stored_hash = record
            .password_hash
            .as_deref()
            .ok_or_else(|| AppError::unauthorized("Use Google sign-in for this account"))?;

        let parsed_hash = PasswordHash::new(stored_hash)
            .map_err(|_| AppError::internal("Corrupted password hash record"))?;

        Argon2::default()
            .verify_password(password.as_bytes(), &parsed_hash)
            .map_err(|_| AppError::unauthorized("Invalid email or password"))?;

        let user = record.into_profile()?;
        self.issue_session(user).await
    }

    pub async fn verify_session_token(&self, raw_token: &str) -> AppResult<Option<UserProfile>> {
        let trimmed = raw_token.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }
        let token_hash = sha256_hex(trimmed);
        let Some(session) = self.repo.find_session(&token_hash).await? else {
            return Ok(None);
        };

        let expires = DateTime::parse_from_rfc3339(&session.expires_at)
            .map(|d| d.with_timezone(&Utc))
            .unwrap_or_else(|_| Utc::now() - Duration::seconds(1));

        if expires < Utc::now() {
            let _ = self.repo.delete_session(&token_hash).await;
            return Ok(None);
        }

        let user_id =
            Uuid::parse_str(&session.user_id).map_err(|e| AppError::storage(e.to_string()))?;
        let user = self
            .repo
            .find_user_by_id(user_id)
            .await?
            .map(|r| r.into_profile())
            .transpose()?;
        Ok(user)
    }

    pub async fn logout(&self, raw_token: &str) -> AppResult<String> {
        if !raw_token.trim().is_empty() {
            let token_hash = sha256_hex(raw_token.trim());
            self.repo.delete_session(&token_hash).await?;
        }
        Ok(self.clear_cookie_header())
    }

    pub fn google_auth_url(&self) -> AppResult<String> {
        let client_id =
            self.config.google_client_id.as_deref().ok_or_else(|| {
                AppError::validation("Google OAuth is not configured on this server")
            })?;
        let redirect_uri = self
            .config
            .google_redirect_uri
            .as_deref()
            .ok_or_else(|| AppError::validation("GOOGLE_REDIRECT_URI is not configured"))?;

        let state = random_token_hex(16);
        let mut auth_url = url::Url::parse("https://accounts.google.com/o/oauth2/v2/auth")
            .map_err(|e| AppError::internal(e.to_string()))?;
        auth_url
            .query_pairs_mut()
            .append_pair("client_id", client_id)
            .append_pair("redirect_uri", redirect_uri)
            .append_pair("response_type", "code")
            .append_pair("scope", "openid email profile")
            .append_pair("state", &state);
        Ok(auth_url.to_string())
    }

    pub async fn exchange_google_code(&self, code: &str) -> AppResult<AuthSessionResult> {
        let client_id = self
            .config
            .google_client_id
            .as_deref()
            .ok_or_else(|| AppError::validation("Google OAuth client ID missing"))?;
        let client_secret = self
            .config
            .google_client_secret
            .as_deref()
            .ok_or_else(|| AppError::validation("Google OAuth client secret missing"))?;
        let redirect_uri = self
            .config
            .google_redirect_uri
            .as_deref()
            .ok_or_else(|| AppError::validation("Google redirect URI missing"))?;

        #[derive(Deserialize)]
        struct TokenResp {
            access_token: String,
        }
        #[derive(Deserialize)]
        struct GoogleUserInfo {
            sub: String,
            email: String,
            name: Option<String>,
        }

        let token_resp: TokenResp = self
            .http
            .post("https://oauth2.googleapis.com/token")
            .form(&[
                ("code", code),
                ("client_id", client_id),
                ("client_secret", client_secret),
                ("redirect_uri", redirect_uri),
                ("grant_type", "authorization_code"),
            ])
            .send()
            .await
            .map_err(|e| AppError::external(format!("Google token exchange failed: {e}")))?
            .error_for_status()
            .map_err(|e| AppError::external(format!("Google token endpoint error: {e}")))?
            .json()
            .await
            .map_err(|e| AppError::external(format!("Invalid Google token payload: {e}")))?;

        let info: GoogleUserInfo = self
            .http
            .get("https://openidconnect.googleapis.com/v1/userinfo")
            .bearer_auth(&token_resp.access_token)
            .send()
            .await
            .map_err(|e| AppError::external(format!("Google userinfo failed: {e}")))?
            .error_for_status()
            .map_err(|e| AppError::external(format!("Google userinfo status error: {e}")))?
            .json()
            .await
            .map_err(|e| AppError::external(format!("Invalid Google userinfo payload: {e}")))?;

        let email = validate_email(&info.email)?;
        let record = if let Some(existing) = self.repo.find_user_by_google_sub(&info.sub).await? {
            existing
        } else if let Some(by_email) = self.repo.find_user_by_email(&email).await? {
            let uid =
                Uuid::parse_str(&by_email.id).map_err(|e| AppError::storage(e.to_string()))?;
            self.repo.link_google_sub(uid, &info.sub).await?;
            by_email
        } else {
            let name = info
                .name
                .as_deref()
                .unwrap_or_else(|| email.split('@').next().unwrap_or("Researcher"));
            self.repo
                .create_user(&email, name, None, Some(&info.sub))
                .await?
        };

        let user = record.into_profile()?;
        self.issue_session(user).await
    }

    pub fn build_cookie_header(&self, raw_token: &str) -> String {
        let max_age = self.config.session_ttl_hours * 3600;
        let secure = if self.config.session_secure_cookie {
            "; Secure"
        } else {
            ""
        };
        format!(
            "{}={}; HttpOnly; SameSite=Lax; Path=/; Max-Age={}{}",
            self.config.session_cookie_name, raw_token, max_age, secure
        )
    }

    pub fn clear_cookie_header(&self) -> String {
        format!(
            "{}=; HttpOnly; SameSite=Lax; Path=/; Max-Age=0",
            self.config.session_cookie_name
        )
    }

    pub fn cookie_name(&self) -> &str {
        &self.config.session_cookie_name
    }

    async fn issue_session(&self, user: UserProfile) -> AppResult<AuthSessionResult> {
        let raw_token = random_token_hex(32);
        let token_hash = sha256_hex(&raw_token);
        let expires_at = Utc::now() + Duration::hours(self.config.session_ttl_hours);
        self.repo
            .create_session(user.id, &token_hash, expires_at)
            .await?;
        let cookie_header = self.build_cookie_header(&raw_token);
        Ok(AuthSessionResult {
            user,
            raw_session_token: raw_token,
            cookie_header,
        })
    }
}
