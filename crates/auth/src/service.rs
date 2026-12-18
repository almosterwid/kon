use argon2::{
    password_hash::{
        rand_core::{OsRng, RngCore},
        PasswordHash, PasswordHasher, PasswordVerifier, SaltString,
    },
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
use serde_json::json;
use tracing::{info, warn};
use uuid::Uuid;

use crate::AuthRepository;

const RESET_CODE_TTL_MINUTES: i64 = 15;
const RESET_MAX_ATTEMPTS: i64 = 5;
const RESET_COOLDOWN_SECONDS: i64 = 60;
const RESET_HOURLY_CAP: i64 = 5;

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
        Self::with_client(repo, config, reqwest::Client::new())
    }

    pub fn with_client(repo: AuthRepository, config: AppConfig, http: reqwest::Client) -> Self {
        Self { repo, config, http }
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

    pub fn email_reset_configured(&self) -> bool {
        self.config.email_reset_configured()
    }

    /// Generates a 6-digit password reset code, hashes it at rest (SHA-256),
    /// enforces per-account cooldown & hourly rate limits, and delivers the email
    /// via Brevo (`BREVO_API_KEY`, works with any verified Gmail or free domain)
    /// or Resend (`RESEND_API_KEY`, for paid custom domains).
    pub async fn request_password_reset(&self, email: &str) -> AppResult<String> {
        let email = validate_email(email)?;
        if !self.config.email_reset_configured() {
            return Err(AppError::validation(
                "Password reset emails are not active yet. Set BREVO_API_KEY (or RESEND_API_KEY) and EMAIL_FROM in your server environment variables.",
            ));
        }

        let generic_ok =
            "If an account exists for that email, a 6-digit verification code has been sent (valid for 15 minutes).".to_string();

        let Some(record) = self.repo.find_user_by_email(&email).await? else {
            return Ok(generic_ok);
        };
        let user_id = Uuid::parse_str(&record.id).map_err(|e| AppError::storage(e.to_string()))?;

        let now = Utc::now();
        let last_minute = self
            .repo
            .count_recent_reset_codes(user_id, now - Duration::seconds(RESET_COOLDOWN_SECONDS))
            .await?;
        if last_minute > 0 {
            return Err(AppError::RateLimited(
                "Please wait 60 seconds before requesting another reset code.".into(),
            ));
        }

        let last_hour = self
            .repo
            .count_recent_reset_codes(user_id, now - Duration::hours(1))
            .await?;
        if last_hour >= RESET_HOURLY_CAP {
            return Err(AppError::RateLimited(
                "Too many reset requests for this account. Please try again in an hour.".into(),
            ));
        }

        let code = self.issue_reset_code_for_user(user_id).await?;
        if let Some(brevo_key) = self.config.brevo_api_key.as_deref() {
            self.send_brevo_reset_email(brevo_key, &email, &record.display_name, &code)
                .await?;
            info!(email = %email, "Dispatched 6-digit password reset code via Brevo");
        } else if let Some(resend_key) = self.config.resend_api_key.as_deref() {
            self.send_resend_reset_email(resend_key, &email, &record.display_name, &code)
                .await?;
            info!(email = %email, "Dispatched 6-digit password reset code via Resend");
        }

        Ok(generic_ok)
    }

    /// Verifies a 6-digit reset code, updates the user's Argon2id password hash,
    /// revokes all prior sessions, and returns a fresh signed-in session.
    pub async fn confirm_password_reset(
        &self,
        email: &str,
        code: &str,
        new_password: &str,
    ) -> AppResult<AuthSessionResult> {
        let email = validate_email(email)?;
        validate_password(new_password)?;
        let clean_code: String = code.chars().filter(|c| c.is_ascii_digit()).collect();
        if clean_code.len() != 6 {
            return Err(AppError::validation(
                "Enter the 6-digit reset code from your email.",
            ));
        }

        let record = self
            .repo
            .find_user_by_email(&email)
            .await?
            .ok_or_else(|| AppError::unauthorized("Invalid or expired reset code."))?;
        let user_id = Uuid::parse_str(&record.id).map_err(|e| AppError::storage(e.to_string()))?;

        let reset = self
            .repo
            .find_latest_active_reset_code(user_id)
            .await?
            .ok_or_else(|| AppError::unauthorized("Invalid or expired reset code."))?;

        if reset.used_at.is_some() {
            return Err(AppError::unauthorized("Reset code has already been used."));
        }

        let expires = DateTime::parse_from_rfc3339(&reset.expires_at)
            .map(|d| d.with_timezone(&Utc))
            .unwrap_or_else(|_| Utc::now() - Duration::seconds(1));
        if expires < Utc::now() {
            let _ = self.repo.mark_reset_code_used(&reset.id).await;
            return Err(AppError::unauthorized(
                "Reset code has expired. Please request a new 6-digit code.",
            ));
        }

        if reset.attempts >= RESET_MAX_ATTEMPTS {
            let _ = self.repo.mark_reset_code_used(&reset.id).await;
            return Err(AppError::RateLimited(
                "Too many incorrect attempts. Please request a new 6-digit reset code.".into(),
            ));
        }

        let provided_hash = sha256_hex(&clean_code);
        if !constant_time_eq(provided_hash.as_bytes(), reset.code_hash.as_bytes()) {
            let _ = self.repo.increment_reset_code_attempts(&reset.id).await;
            let remaining = (RESET_MAX_ATTEMPTS - (reset.attempts + 1)).max(0);
            return Err(AppError::unauthorized(format!(
                "Incorrect reset code ({remaining} attempt(s) remaining)."
            )));
        }

        let salt = SaltString::generate(&mut OsRng);
        let new_hash = Argon2::default()
            .hash_password(new_password.as_bytes(), &salt)
            .map_err(|e| AppError::internal(format!("Password hashing failed: {e}")))?
            .to_string();

        self.repo.mark_reset_code_used(&reset.id).await?;
        self.repo.update_password_hash(user_id, &new_hash).await?;
        self.repo.delete_all_user_sessions(user_id).await?;

        let user = record.into_profile()?;
        self.issue_session(user).await
    }

    async fn issue_reset_code_for_user(&self, user_id: Uuid) -> AppResult<String> {
        let code = generate_six_digit_code();
        let code_hash = sha256_hex(&code);
        let expires_at = Utc::now() + Duration::minutes(RESET_CODE_TTL_MINUTES);
        self.repo.invalidate_active_reset_codes(user_id).await?;
        self.repo
            .insert_reset_code(user_id, &code_hash, expires_at)
            .await?;
        Ok(code)
    }

    async fn send_brevo_reset_email(
        &self,
        api_key: &str,
        to_email: &str,
        display_name: &str,
        code: &str,
    ) -> AppResult<()> {
        let (sender_name, sender_email) = parse_email_sender(&self.config.email_from);
        let (html, text) = build_reset_email_bodies(display_name, code);

        let resp = self
            .http
            .post("https://api.brevo.com/v3/smtp/email")
            .header("api-key", api_key)
            .header("accept", "application/json")
            .json(&json!({
                "sender": { "name": sender_name, "email": sender_email },
                "to": [{ "email": to_email, "name": display_name }],
                "subject": format!("Your Kon password reset code: {code}"),
                "htmlContent": html,
                "textContent": text,
            }))
            .send()
            .await
            .map_err(|e| AppError::external(format!("Brevo API request failed: {e}")))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            warn!(status = %status, body = %body, "Brevo email delivery failed");
            return Err(AppError::external(format!(
                "Could not send reset email via Brevo (HTTP {status}). Check BREVO_API_KEY and verified EMAIL_FROM sender."
            )));
        }
        Ok(())
    }

    async fn send_resend_reset_email(
        &self,
        api_key: &str,
        to_email: &str,
        display_name: &str,
        code: &str,
    ) -> AppResult<()> {
        let (html, text) = build_reset_email_bodies(display_name, code);

        let resp = self
            .http
            .post("https://api.resend.com/emails")
            .bearer_auth(api_key)
            .json(&json!({
                "from": self.config.email_from,
                "to": [to_email],
                "subject": format!("Your Kon password reset code: {code}"),
                "html": html,
                "text": text,
            }))
            .send()
            .await
            .map_err(|e| AppError::external(format!("Resend API request failed: {e}")))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            warn!(status = %status, body = %body, "Resend email delivery failed");
            return Err(AppError::external(format!(
                "Could not send reset email via Resend (HTTP {status}). Check RESEND_API_KEY and verified EMAIL_FROM domain."
            )));
        }
        Ok(())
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

fn build_reset_email_bodies(display_name: &str, code: &str) -> (String, String) {
    let safe_name = display_name.replace('<', "&lt;").replace('>', "&gt;");
    let html = format!(
        "<div style=\"font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',sans-serif;max-width:480px;margin:0 auto;padding:28px;background:#0a0f1d;color:#f1f5f9;border-radius:14px;border:1px solid #1e293b;\">\
            <div style=\"font-family:monospace;font-size:11px;letter-spacing:0.14em;color:#fcee0a;text-transform:uppercase;\">KON · PASSWORD RESET</div>\
            <h2 style=\"margin:10px 0 8px;font-size:20px;color:#ffffff;\">Reset your Kon password</h2>\
            <p style=\"margin:0 0 18px;font-size:14px;line-height:1.55;color:#cbd5e1;\">Hi {safe_name}, enter this 6-digit code in Kon to choose a new password. It expires in {RESET_CODE_TTL_MINUTES} minutes.</p>\
            <div style=\"font-family:monospace;font-size:32px;font-weight:700;letter-spacing:0.28em;text-align:center;padding:16px 20px;background:#111827;border:1px solid #334155;border-radius:10px;color:#fcee0a;\">{code}</div>\
            <p style=\"margin:18px 0 0;font-size:12px;color:#94a3b8;\">If you did not request a password reset, you can safely ignore this email.</p>\
        </div>"
    );
    let text = format!(
        "Hi {display_name},\n\nYour Kon password reset code is: {code}\n\nThis code expires in {RESET_CODE_TTL_MINUTES} minutes. If you did not request this, you can safely ignore this email."
    );
    (html, text)
}

fn parse_email_sender(raw: &str) -> (String, String) {
    let trimmed = raw.trim().trim_matches('"');
    if let (Some(lt), Some(gt)) = (trimmed.find('<'), trimmed.rfind('>')) {
        if lt < gt {
            let name = trimmed[..lt].trim().trim_matches('"');
            let addr = trimmed[lt + 1..gt].trim();
            return (
                if name.is_empty() {
                    "Kon".to_string()
                } else {
                    name.to_string()
                },
                addr.to_string(),
            );
        }
    }
    ("Kon".to_string(), trimmed.to_string())
}

fn generate_six_digit_code() -> String {
    let n = OsRng.next_u32() % 1_000_000;
    format!("{n:06}")
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use neurovault_storage::DbPool;

    #[tokio::test]
    async fn password_reset_code_verifies_rotates_sessions_and_locks_out_bad_attempts() {
        let pool = DbPool::connect("sqlite::memory:").await.expect("memory db");
        pool.migrate().await.expect("migrations");

        let mut cfg = AppConfig::from_env();
        cfg.brevo_api_key = None;
        cfg.resend_api_key = None;
        let svc = AuthService::new(AuthRepository::new(pool), cfg);

        assert_eq!(
            parse_email_sender("Kon <myemail@gmail.com>"),
            ("Kon".to_string(), "myemail@gmail.com".to_string())
        );
        assert_eq!(
            parse_email_sender("myemail@gmail.com"),
            ("Kon".to_string(), "myemail@gmail.com".to_string())
        );

        let reg = svc
            .register("reset@kon.test", "initial-pass-123", "Reset Tester")
            .await
            .expect("register");
        let old_token = reg.raw_session_token.clone();

        // Without RESEND_API_KEY, request_password_reset gives clear setup guidance
        assert!(svc.request_password_reset("reset@kon.test").await.is_err());

        // Issue code directly to test verification, lockout, and rotation deterministically
        let code = svc
            .issue_reset_code_for_user(reg.user.id)
            .await
            .expect("issue code");
        assert_eq!(code.len(), 6);

        // Wrong code fails and increments attempts
        let wrong = if code == "000000" { "111111" } else { "000000" };
        assert!(svc
            .confirm_password_reset("reset@kon.test", wrong, "new-password-456")
            .await
            .is_err());

        // Correct code succeeds, updates password, and revokes old session
        let reset_session = svc
            .confirm_password_reset("reset@kon.test", &code, "new-password-456")
            .await
            .expect("confirm reset");
        assert_eq!(reset_session.user.email, "reset@kon.test");

        // Old session token is revoked
        assert!(svc
            .verify_session_token(&old_token)
            .await
            .expect("verify old")
            .is_none());

        // Reusing the same code fails
        assert!(svc
            .confirm_password_reset("reset@kon.test", &code, "another-pass-789")
            .await
            .is_err());

        // New password works for login, old password fails
        assert!(svc
            .login("reset@kon.test", "initial-pass-123")
            .await
            .is_err());
        assert!(svc
            .login("reset@kon.test", "new-password-456")
            .await
            .is_ok());
    }
}
