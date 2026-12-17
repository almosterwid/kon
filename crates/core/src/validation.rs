use crate::error::{AppError, AppResult};

pub fn validate_email(email: &str) -> AppResult<String> {
    let trimmed = email.trim().to_ascii_lowercase();
    if trimmed.len() < 5 || trimmed.len() > 254 {
        return Err(AppError::validation(
            "Email must be between 5 and 254 characters",
        ));
    }
    let parts: Vec<&str> = trimmed.split('@').collect();
    if parts.len() != 2
        || parts[0].is_empty()
        || !parts[1].contains('.')
        || parts[1].starts_with('.')
        || parts[1].ends_with('.')
    {
        return Err(AppError::validation("Please enter a valid email address"));
    }
    Ok(trimmed)
}

pub fn validate_password(password: &str) -> AppResult<()> {
    if password.len() < 8 {
        return Err(AppError::validation(
            "Password must be at least 8 characters long",
        ));
    }
    if password.len() > 128 {
        return Err(AppError::validation(
            "Password must be at most 128 characters long",
        ));
    }
    Ok(())
}

pub fn validate_title(title: &str) -> AppResult<String> {
    let trimmed = title.trim();
    if trimmed.is_empty() {
        return Err(AppError::validation("Title cannot be empty"));
    }
    if trimmed.len() > 240 {
        return Err(AppError::validation("Title cannot exceed 240 characters"));
    }
    Ok(trimmed.to_string())
}

pub fn validate_content(content: &str) -> AppResult<String> {
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return Err(AppError::validation("Content cannot be empty"));
    }
    if trimmed.len() > 500_000 {
        return Err(AppError::validation(
            "Content exceeds maximum size (500 KB)",
        ));
    }
    Ok(trimmed.to_string())
}

pub fn sanitize_tags(tags: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for raw in tags {
        let cleaned = raw
            .trim()
            .trim_start_matches('#')
            .to_ascii_lowercase()
            .replace(' ', "-");
        if !cleaned.is_empty() && cleaned.len() <= 48 && !out.contains(&cleaned) {
            out.push(cleaned);
        }
        if out.len() >= 20 {
            break;
        }
    }
    out
}

pub fn validate_http_url(raw: &str) -> AppResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AppError::validation("URL cannot be empty"));
    }
    if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
        return Err(AppError::validation(
            "URL must begin with http:// or https://",
        ));
    }
    if trimmed.len() > 2048 {
        return Err(AppError::validation("URL is too long"));
    }
    Ok(trimmed.to_string())
}
