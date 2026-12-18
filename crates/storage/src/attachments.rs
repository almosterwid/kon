use std::collections::HashSet;
use std::sync::Arc;

use chrono::{DateTime, Duration, Utc};
use neurovault_core::{AppError, AppResult, FileAttachmentInfo, UserStorageQuota};
use tracing::warn;
use uuid::Uuid;

use crate::{
    db_query_execute, db_query_fetch_all, db_query_fetch_optional, db_query_scalar,
    object_storage::{sha256_hex, ObjectStorage},
    DbPool,
};

#[derive(Debug, Clone)]
pub struct AttachmentLimits {
    pub max_upload_bytes: i64,
    pub max_user_storage_bytes: i64,
    pub max_user_attachments: i64,
}

impl Default for AttachmentLimits {
    fn default() -> Self {
        Self {
            max_upload_bytes: 5 * 1024 * 1024,
            max_user_storage_bytes: 50 * 1024 * 1024,
            max_user_attachments: 25,
        }
    }
}

#[derive(sqlx::FromRow)]
struct AttachmentRow {
    id: String,
    knowledge_item_id: String,
    original_filename: String,
    mime_type: String,
    size_bytes: i64,
    sha256: String,
    created_at: String,
}

#[derive(sqlx::FromRow)]
struct AttachmentKeyRow {
    sha256: String,
    object_key: String,
}

#[derive(sqlx::FromRow)]
struct AttachmentDownloadRow {
    object_key: String,
    original_filename: String,
}

/// Manages content-addressed binary file attachments (PDF, DOCX, ZIP) in any
/// S3-compatible bucket (Backblaze B2, Cloudflare R2, Storj, MinIO) while
/// enforcing per-user quotas, SHA-256 deduplication, and reference-counted deletion.
#[derive(Clone)]
pub struct AttachmentService {
    pool: DbPool,
    storage: Option<Arc<dyn ObjectStorage>>,
    limits: AttachmentLimits,
}

impl AttachmentService {
    pub fn new(
        pool: DbPool,
        storage: Option<Arc<dyn ObjectStorage>>,
        limits: AttachmentLimits,
    ) -> Self {
        Self {
            pool,
            storage,
            limits,
        }
    }

    pub fn is_object_storage_enabled(&self) -> bool {
        self.storage.is_some()
    }

    pub fn provider_label(&self) -> String {
        self.storage
            .as_ref()
            .map(|s| s.provider_label().to_string())
            .unwrap_or_else(|| "Text-only (DB)".to_string())
    }

    /// Only archive heavy binary documents in S3/Backblaze B2; keep lightweight
    /// text/Markdown/JSON/CSV/HTML files purely as parsed text in PostgreSQL/SQLite.
    pub fn is_binary_archive_candidate(filename: &str) -> bool {
        let lower = filename.trim().to_ascii_lowercase();
        lower.ends_with(".pdf") || lower.ends_with(".docx") || lower.ends_with(".zip")
    }

    /// Detects MIME type for supported binary attachment extensions.
    pub fn detect_mime_type(filename: &str) -> &'static str {
        let lower = filename.trim().to_ascii_lowercase();
        if lower.ends_with(".pdf") {
            "application/pdf"
        } else if lower.ends_with(".docx") {
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
        } else if lower.ends_with(".zip") {
            "application/zip"
        } else {
            "application/octet-stream"
        }
    }

    /// Validates raw uploaded file size before parsing or storing.
    pub fn validate_upload_size(&self, size_bytes: i64) -> AppResult<()> {
        if size_bytes <= 0 {
            return Err(AppError::validation("Uploaded file is empty."));
        }
        if size_bytes > self.limits.max_upload_bytes {
            let max_mb = self.limits.max_upload_bytes as f64 / (1024.0 * 1024.0);
            return Err(AppError::validation(format!(
                "File exceeds the {max_mb:.0} MB maximum upload size per file."
            )));
        }
        Ok(())
    }

    /// Pre-flight check before importing a file so quota errors fail cleanly
    /// without leaving partially created notes behind.
    pub async fn check_upload_quota(
        &self,
        user_id: Uuid,
        original_filename: &str,
        size_bytes: i64,
    ) -> AppResult<()> {
        self.validate_upload_size(size_bytes)?;
        if !Self::is_binary_archive_candidate(original_filename) || self.storage.is_none() {
            return Ok(());
        }
        let quota = self.quota_for_user(user_id).await?;
        if quota.attachment_count >= quota.max_attachments {
            return Err(AppError::validation(format!(
                "Attachment limit reached ({} of {} stored files). Delete older attachments to upload more.",
                quota.attachment_count, quota.max_attachments
            )));
        }
        if quota.used_bytes + size_bytes > quota.max_bytes {
            let used_mb = quota.used_bytes as f64 / (1024.0 * 1024.0);
            let max_mb = quota.max_bytes as f64 / (1024.0 * 1024.0);
            return Err(AppError::validation(format!(
                "Storage quota exceeded ({used_mb:.1} MB used of {max_mb:.0} MB). Delete older files to free space."
            )));
        }
        Ok(())
    }

    /// Returns the user's current storage usage and configured quotas.
    /// Sums `size_bytes` in Rust so SQLite and PostgreSQL behave identically
    /// without Postgres `SUM(BIGINT) -> NUMERIC` decode mismatches.
    pub async fn quota_for_user(&self, user_id: Uuid) -> AppResult<UserStorageQuota> {
        let rows: Vec<(i64,)> = db_query_fetch_all!(
            &self.pool,
            "SELECT size_bytes FROM file_attachments WHERE user_id = $1",
            user_id.to_string(),
        )
        .map_err(|e| AppError::storage(format!("Failed to query user storage quota: {e}")))?;

        let attachment_count = rows.len() as i64;
        let used_bytes: i64 = rows.into_iter().map(|(sz,)| sz).sum();

        Ok(UserStorageQuota {
            used_bytes,
            max_bytes: self.limits.max_user_storage_bytes,
            attachment_count,
            max_attachments: self.limits.max_user_attachments,
            max_file_bytes: self.limits.max_upload_bytes,
            object_storage_enabled: self.storage.is_some(),
            provider_label: self.provider_label(),
        })
    }

    /// Archives a binary file to S3/Backblaze B2 when configured and the file is a binary
    /// document (`.pdf`, `.docx`, `.zip`). Deduplicates identical files via SHA-256.
    pub async fn store_attachment(
        &self,
        user_id: Uuid,
        knowledge_item_id: Uuid,
        original_filename: &str,
        bytes: &[u8],
    ) -> AppResult<Option<FileAttachmentInfo>> {
        if !Self::is_binary_archive_candidate(original_filename) {
            return Ok(None);
        }
        let Some(storage) = &self.storage else {
            return Ok(None);
        };

        let size_bytes = bytes.len() as i64;
        self.validate_upload_size(size_bytes)?;

        let quota = self.quota_for_user(user_id).await?;
        if quota.attachment_count >= quota.max_attachments {
            return Err(AppError::validation(format!(
                "Attachment limit reached ({} of {} stored files). Delete older attachments to upload more.",
                quota.attachment_count, quota.max_attachments
            )));
        }
        if quota.used_bytes + size_bytes > quota.max_bytes {
            let used_mb = quota.used_bytes as f64 / (1024.0 * 1024.0);
            let max_mb = quota.max_bytes as f64 / (1024.0 * 1024.0);
            return Err(AppError::validation(format!(
                "Storage quota exceeded ({used_mb:.1} MB used of {max_mb:.0} MB). Delete older files to free space."
            )));
        }

        let sha256 = sha256_hex(bytes);
        let object_key = format!("blobs/{sha256}");
        let mime_type = Self::detect_mime_type(original_filename);

        // Content-addressed deduplication: only PUT to S3 if no existing row references this hash.
        let existing_refs: i64 = db_query_scalar!(
            &self.pool,
            "SELECT COUNT(*) FROM file_attachments WHERE sha256 = $1",
            sha256.as_str(),
        )
        .map_err(|e| AppError::storage(format!("Failed to check attachment deduplication: {e}")))?;

        if existing_refs == 0 {
            storage.put_object(&object_key, mime_type, bytes).await?;
        }

        let id = Uuid::new_v4();
        let now = Utc::now();
        let clean_filename = original_filename.trim();
        let stored_filename = if clean_filename.is_empty() {
            "attachment.bin"
        } else {
            clean_filename
        };

        db_query_execute!(
            &self.pool,
            "INSERT INTO file_attachments (id, user_id, knowledge_item_id, sha256, object_key, original_filename, mime_type, size_bytes, created_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
            id.to_string(),
            user_id.to_string(),
            knowledge_item_id.to_string(),
            sha256.as_str(),
            object_key.as_str(),
            stored_filename,
            mime_type,
            size_bytes,
            now.to_rfc3339(),
        )
        .map_err(|e| AppError::storage(format!("Failed to record attachment metadata: {e}")))?;

        Ok(Some(FileAttachmentInfo {
            id,
            knowledge_item_id,
            original_filename: stored_filename.to_string(),
            mime_type: mime_type.to_string(),
            size_bytes,
            sha256,
            created_at: now,
        }))
    }

    pub async fn list_for_user(&self, user_id: Uuid) -> AppResult<Vec<FileAttachmentInfo>> {
        let rows: Vec<AttachmentRow> = db_query_fetch_all!(
            &self.pool,
            "SELECT id, knowledge_item_id, original_filename, mime_type, size_bytes, sha256, created_at \
             FROM file_attachments WHERE user_id = $1 ORDER BY created_at DESC",
            user_id.to_string(),
        )
        .map_err(|e| AppError::storage(format!("Failed to list user attachments: {e}")))?;

        Ok(rows
            .into_iter()
            .filter_map(|r| {
                let id = Uuid::parse_str(&r.id).ok()?;
                let knowledge_item_id = Uuid::parse_str(&r.knowledge_item_id).ok()?;
                let created_at = DateTime::parse_from_rfc3339(&r.created_at)
                    .map(|dt| dt.with_timezone(&Utc))
                    .unwrap_or_else(|_| Utc::now());
                Some(FileAttachmentInfo {
                    id,
                    knowledge_item_id,
                    original_filename: r.original_filename,
                    mime_type: r.mime_type,
                    size_bytes: r.size_bytes,
                    sha256: r.sha256,
                    created_at,
                })
            })
            .collect())
    }

    /// Generates a short-lived (5-minute) presigned download URL directly from Backblaze B2 / S3
    /// so file downloads never stream through the web server's RAM.
    pub async fn presign_download(&self, user_id: Uuid, attachment_id: Uuid) -> AppResult<String> {
        let Some(storage) = &self.storage else {
            return Err(AppError::not_found(
                "Object storage is not configured on this server.",
            ));
        };

        let row: Option<AttachmentDownloadRow> = db_query_fetch_optional!(
            &self.pool,
            "SELECT object_key, original_filename FROM file_attachments WHERE id = $1 AND user_id = $2",
            attachment_id.to_string(),
            user_id.to_string(),
        )
        .map_err(|e| AppError::storage(format!("Failed to load attachment: {e}")))?;

        let row = row.ok_or_else(|| AppError::not_found("Attachment not found"))?;
        storage.presign_get_url(&row.object_key, Some(&row.original_filename), 300)
    }

    /// Deletes attachment metadata for a knowledge item BEFORE the item row is deleted,
    /// then garbage-collects any S3 objects whose reference count drops to zero.
    pub async fn delete_for_item(&self, user_id: Uuid, knowledge_item_id: Uuid) -> AppResult<()> {
        let rows: Vec<AttachmentKeyRow> = db_query_fetch_all!(
            &self.pool,
            "SELECT sha256, object_key FROM file_attachments WHERE knowledge_item_id = $1 AND user_id = $2",
            knowledge_item_id.to_string(),
            user_id.to_string(),
        )
        .map_err(|e| AppError::storage(format!("Failed to lookup attachments for deletion: {e}")))?;

        if rows.is_empty() {
            return Ok(());
        }

        db_query_execute!(
            &self.pool,
            "DELETE FROM file_attachments WHERE knowledge_item_id = $1 AND user_id = $2",
            knowledge_item_id.to_string(),
            user_id.to_string(),
        )
        .map_err(|e| AppError::storage(format!("Failed to delete attachment rows: {e}")))?;

        let Some(storage) = &self.storage else {
            return Ok(());
        };

        let mut checked = HashSet::new();
        for row in rows {
            if !checked.insert(row.sha256.clone()) {
                continue;
            }
            let remaining: i64 = db_query_scalar!(
                &self.pool,
                "SELECT COUNT(*) FROM file_attachments WHERE sha256 = $1",
                row.sha256.as_str(),
            )
            .map_err(|e| {
                AppError::storage(format!("Failed to count remaining attachment refs: {e}"))
            })?;

            if remaining == 0 {
                if let Err(err) = storage.delete_object(&row.object_key).await {
                    warn!(
                        key = %row.object_key,
                        error = %err,
                        "Failed to delete unreferenced object from S3 storage"
                    );
                }
            }
        }
        Ok(())
    }

    /// Lightweight housekeeping to keep free-tier Postgres/SQLite compact:
    /// prunes expired login sessions and completed/failed background jobs older than 14 days.
    pub async fn prune_expired_maintenance(&self) -> AppResult<(u64, u64)> {
        let now = Utc::now();
        let now_str = now.to_rfc3339();
        let job_cutoff = (now - Duration::days(14)).to_rfc3339();

        let expired_sessions = db_query_execute!(
            &self.pool,
            "DELETE FROM sessions WHERE expires_at < $1",
            now_str.as_str(),
        )
        .map_err(|e| AppError::storage(format!("Failed to prune expired sessions: {e}")))?;

        let _ = db_query_execute!(
            &self.pool,
            "DELETE FROM password_reset_codes WHERE expires_at < $1 OR used_at IS NOT NULL",
            now_str.as_str(),
        );

        let old_jobs = db_query_execute!(
            &self.pool,
            "DELETE FROM background_jobs WHERE state IN ('completed', 'failed') AND updated_at < $1",
            job_cutoff.as_str(),
        )
        .map_err(|e| AppError::storage(format!("Failed to prune old background jobs: {e}")))?;

        Ok((expired_sessions, old_jobs))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use async_trait::async_trait;

    use super::*;

    #[derive(Default)]
    struct MockStorage {
        puts: Mutex<Vec<String>>,
        deletes: Mutex<Vec<String>>,
    }

    #[async_trait]
    impl ObjectStorage for MockStorage {
        async fn put_object(&self, key: &str, _content_type: &str, _bytes: &[u8]) -> AppResult<()> {
            self.puts.lock().expect("puts lock").push(key.to_string());
            Ok(())
        }

        async fn delete_object(&self, key: &str) -> AppResult<()> {
            self.deletes
                .lock()
                .expect("deletes lock")
                .push(key.to_string());
            Ok(())
        }

        fn presign_get_url(
            &self,
            key: &str,
            download_filename: Option<&str>,
            expires_secs: u64,
        ) -> AppResult<String> {
            Ok(format!(
                "https://s3.us-west-004.backblazeb2.com/test/{key}?expires={expires_secs}&file={}",
                download_filename.unwrap_or("file")
            ))
        }

        fn provider_label(&self) -> &str {
            "Backblaze B2"
        }
    }

    async fn setup_test_pool() -> (DbPool, Uuid, Uuid, Uuid) {
        let pool = DbPool::connect("sqlite::memory:")
            .await
            .expect("in-memory sqlite");
        pool.migrate().await.expect("migrations");

        let user_a = Uuid::new_v4();
        let user_b = Uuid::new_v4();
        let item_a = Uuid::new_v4();
        let item_b = Uuid::new_v4();
        let now = Utc::now().to_rfc3339();

        for (uid, email) in [(user_a, "a@test.local"), (user_b, "b@test.local")] {
            db_query_execute!(
                &pool,
                "INSERT INTO users (id, email, display_name, password_hash, theme, reduced_motion, created_at, updated_at) \
                 VALUES ($1, $2, 'Tester', 'hash', 'midnight', 0, $3, $3)",
                uid.to_string(),
                email,
                now.as_str(),
            )
            .expect("insert user");
        }

        for (item_id, uid) in [(item_a, user_a), (item_b, user_b)] {
            db_query_execute!(
                &pool,
                "INSERT INTO knowledge_items (id, user_id, title, content, source_kind, tags_json, verification_status, created_at, updated_at) \
                 VALUES ($1, $2, 'Doc', 'Body', 'document', '[]', 'unchecked', $3, $3)",
                item_id.to_string(),
                uid.to_string(),
                now.as_str(),
            )
            .expect("insert item");
        }

        (pool, user_a, user_b, item_a)
    }

    #[tokio::test]
    async fn deduplicates_puts_and_refcounts_deletes() {
        let (pool, user_a, user_b, item_a) = setup_test_pool().await;
        // Fetch item_b id
        let (item_b_str,): (String,) = db_query_fetch_optional!(
            &pool,
            "SELECT id FROM knowledge_items WHERE user_id = $1",
            user_b.to_string(),
        )
        .expect("query item_b")
        .expect("item_b exists");
        let item_b = Uuid::parse_str(&item_b_str).expect("valid uuid");

        let mock = Arc::new(MockStorage::default());
        let svc = AttachmentService::new(
            pool,
            Some(mock.clone()),
            AttachmentLimits {
                max_upload_bytes: 1024,
                max_user_storage_bytes: 2048,
                max_user_attachments: 5,
            },
        );

        let payload = b"%PDF-1.4 identical research paper bytes";
        let att_a = svc
            .store_attachment(user_a, item_a, "paper.pdf", payload)
            .await
            .expect("store a")
            .expect("pdf archived");
        let att_b = svc
            .store_attachment(user_b, item_b, "copy.pdf", payload)
            .await
            .expect("store b")
            .expect("pdf archived");

        assert_eq!(att_a.sha256, att_b.sha256);
        assert_eq!(mock.puts.lock().expect("lock").len(), 1);

        // Text files are NOT archived to S3
        let md_res = svc
            .store_attachment(user_a, item_a, "notes.md", b"# Hello")
            .await
            .expect("md skipped");
        assert!(md_res.is_none());

        // Presigned download works for owner and rejects non-owner
        let url = svc
            .presign_download(user_a, att_a.id)
            .await
            .expect("owner presign");
        assert!(url.contains("paper.pdf"));
        assert!(svc.presign_download(user_b, att_a.id).await.is_err());

        // Deleting user A's item keeps the blob in S3 while user B still references it
        svc.delete_for_item(user_a, item_a).await.expect("delete a");
        assert_eq!(mock.deletes.lock().expect("lock").len(), 0);

        // Deleting user B's item removes the last reference -> triggers S3 DELETE
        svc.delete_for_item(user_b, item_b).await.expect("delete b");
        assert_eq!(mock.deletes.lock().expect("lock").len(), 1);
    }

    #[tokio::test]
    async fn enforces_per_file_and_per_user_quotas() {
        let (pool, user_a, _user_b, item_a) = setup_test_pool().await;
        let mock = Arc::new(MockStorage::default());
        let svc = AttachmentService::new(
            pool,
            Some(mock),
            AttachmentLimits {
                max_upload_bytes: 100,
                max_user_storage_bytes: 150,
                max_user_attachments: 2,
            },
        );

        // Exceeds per-file limit
        assert!(svc
            .store_attachment(user_a, item_a, "big.pdf", &[1u8; 101])
            .await
            .is_err());

        // First 90-byte upload succeeds
        svc.store_attachment(user_a, item_a, "one.pdf", &[2u8; 90])
            .await
            .expect("first upload");

        // Second 90-byte upload exceeds 150-byte user storage quota
        assert!(svc
            .store_attachment(user_a, item_a, "two.pdf", &[3u8; 90])
            .await
            .is_err());

        let quota = svc.quota_for_user(user_a).await.expect("quota");
        assert_eq!(quota.used_bytes, 90);
        assert_eq!(quota.attachment_count, 1);
        assert!(quota.object_storage_enabled);
        assert_eq!(quota.provider_label, "Backblaze B2");
    }
}
