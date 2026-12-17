use neurovault_core::{AppError, AppResult, ThemePreference, UserProfile};
use uuid::Uuid;

use crate::UserRepository;

#[derive(Clone)]
pub struct UserService {
    repo: UserRepository,
}

impl UserService {
    pub fn new(repo: UserRepository) -> Self {
        Self { repo }
    }

    pub async fn get_profile(&self, user_id: Uuid) -> AppResult<UserProfile> {
        self.repo
            .find_by_id(user_id)
            .await?
            .ok_or_else(|| AppError::not_found("User profile not found"))
    }

    pub async fn update_preferences(
        &self,
        user_id: Uuid,
        theme: ThemePreference,
        reduced_motion: bool,
    ) -> AppResult<UserProfile> {
        self.repo
            .update_preferences(user_id, theme, reduced_motion)
            .await
    }

    pub async fn update_display_name(
        &self,
        user_id: Uuid,
        display_name: &str,
    ) -> AppResult<UserProfile> {
        let trimmed = display_name.trim();
        if trimmed.is_empty() || trimmed.len() > 80 {
            return Err(AppError::validation(
                "Display name must be between 1 and 80 characters",
            ));
        }
        self.repo.update_display_name(user_id, trimmed).await
    }
}
