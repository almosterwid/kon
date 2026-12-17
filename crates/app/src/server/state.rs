use std::sync::{Arc, OnceLock};

use neurovault_ai_providers::{AiProviderService, ProviderRepository};
use neurovault_auth::{AuthRepository, AuthService};
use neurovault_core::{config::AppConfig, events::EventBus, AppError, AppResult};
use neurovault_graph::{GraphRepository, GraphService};
use neurovault_knowledge::{KnowledgeRepository, KnowledgeService};
use neurovault_storage::{seed_demo_vault_if_empty, DbPool, JobStore};
use neurovault_users::{UserRepository, UserService};
use neurovault_verification::{VerificationRepository, VerificationService};

static APP_STATE: OnceLock<Arc<AppState>> = OnceLock::new();

#[derive(Clone)]
pub struct AppState {
    pub config: AppConfig,
    pub jobs: JobStore,
    pub auth: AuthService,
    pub users: UserService,
    pub providers: AiProviderService,
    pub knowledge: KnowledgeService,
    pub graph: GraphService,
    pub verification: VerificationService,
}

impl AppState {
    pub async fn init() -> AppResult<Arc<Self>> {
        if let Some(existing) = APP_STATE.get() {
            return Ok(existing.clone());
        }

        let config = AppConfig::from_env();
        let pool = DbPool::connect(&config.database_url).await?;
        pool.migrate().await?;
        seed_demo_vault_if_empty(&pool).await?;

        let bus = EventBus::default();
        let jobs = JobStore::new(pool.clone(), bus.clone());
        let auth = AuthService::new(AuthRepository::new(pool.clone()), config.clone());
        let users = UserService::new(UserRepository::new(pool.clone()));
        let providers =
            AiProviderService::new(ProviderRepository::new(pool.clone()), config.clone());
        let knowledge = KnowledgeService::new(KnowledgeRepository::new(pool.clone()), bus.clone());
        let graph = GraphService::new(GraphRepository::new(pool.clone()), bus.clone());
        let verification = VerificationService::new(
            VerificationRepository::new(pool.clone()),
            knowledge.clone(),
            jobs.clone(),
            bus.clone(),
        );

        let state = Arc::new(Self {
            config,
            jobs,
            auth,
            users,
            providers,
            knowledge,
            graph,
            verification,
        });

        let _ = APP_STATE.set(state.clone());
        Ok(state)
    }

    pub fn global() -> AppResult<Arc<Self>> {
        APP_STATE
            .get()
            .cloned()
            .ok_or_else(|| AppError::internal("Application state not initialized"))
    }
}
