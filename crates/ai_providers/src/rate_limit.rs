use std::{
    collections::{HashMap, VecDeque},
    sync::Mutex,
    time::{Duration, Instant},
};

use neurovault_core::{AppError, AppResult};
use uuid::Uuid;

#[derive(Debug)]
pub struct UserRateLimiter {
    max_per_minute: u32,
    buckets: Mutex<HashMap<Uuid, VecDeque<Instant>>>,
}

impl UserRateLimiter {
    pub fn new(max_per_minute: u32) -> Self {
        Self {
            max_per_minute: max_per_minute.max(1),
            buckets: Mutex::new(HashMap::new()),
        }
    }

    pub fn check_and_record(&self, user_id: Uuid) -> AppResult<()> {
        let mut guard = self
            .buckets
            .lock()
            .map_err(|_| AppError::internal("Rate limiter lock poisoned"))?;
        let now = Instant::now();
        let window = Duration::from_secs(60);
        let queue = guard.entry(user_id).or_default();

        while let Some(&front) = queue.front() {
            if now.duration_since(front) >= window {
                queue.pop_front();
            } else {
                break;
            }
        }

        if queue.len() as u32 >= self.max_per_minute {
            return Err(AppError::RateLimited(format!(
                "AI request limit reached ({} requests/min). Please wait a moment.",
                self.max_per_minute
            )));
        }

        queue.push_back(now);
        Ok(())
    }
}
