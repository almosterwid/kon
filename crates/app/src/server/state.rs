use std::sync::{Arc, OnceLock};

use neurovault_ai_providers::{AiProviderService, ProviderRepository};
use neurovault_auth::{AuthRepository, AuthService};
use neurovault_core::{config::AppConfig, events::EventBus, AppError, AppResult};
use neurovault_graph::{GraphRepository, GraphService};
use neurovault_knowledge::{KnowledgeRepository, KnowledgeService};
use neurovault_storage::{
    seed_demo_vault_if_empty, AttachmentLimits, AttachmentService, DbPool, JobStore, ObjectStorage,
    S3ObjectStorage,
};
use neurovault_users::{UserRepository, UserService};
use neurovault_verification::{VerificationRepository, VerificationService};
use tracing::{info, warn};

static APP_STATE: OnceLock<Arc<AppState>> = OnceLock::new();

#[derive(Clone)]
pub struct AppState {
    pub config: AppConfig,
    pub jobs: JobStore,
    pub attachments: AttachmentService,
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

        let s3_client: Option<Arc<dyn ObjectStorage>> = match S3ObjectStorage::from_config(&config)
        {
            Ok(Some(client)) => {
                info!(
                    provider = %client.provider_label(),
                    bucket = ?config.s3_bucket,
                    region = %config.s3_region,
                    "S3-compatible object storage enabled"
                );
                Some(Arc::new(client))
            }
            Ok(None) => {
                info!("S3 object storage not configured; running in text-only database mode");
                None
            }
            Err(err) => {
                warn!(error = %err, "Invalid S3 configuration; falling back to text-only database mode");
                None
            }
        };

        let attachments = AttachmentService::new(
            pool.clone(),
            s3_client,
            AttachmentLimits {
                max_upload_bytes: config.max_upload_bytes,
                max_user_storage_bytes: config.max_user_storage_bytes,
                max_user_attachments: config.max_user_attachments,
            },
        );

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

        // Background maintenance: prune expired sessions & old completed/failed jobs at boot and daily.
        let maint_attachments = attachments.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(60 * 60 * 24));
            loop {
                interval.tick().await;
                match maint_attachments.prune_expired_maintenance().await {
                    Ok((sessions, jobs_pruned)) if sessions > 0 || jobs_pruned > 0 => {
                        info!(
                            sessions,
                            jobs_pruned, "Database maintenance pruned expired records"
                        );
                    }
                    Ok(_) => {}
                    Err(err) => {
                        warn!(error = %err, "Database maintenance task failed");
                    }
                }
            }
        });

        let state = Arc::new(Self {
            config,
            jobs,
            attachments,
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
