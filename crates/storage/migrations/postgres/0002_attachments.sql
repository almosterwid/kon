-- Kon PostgreSQL Schema Migration 0002: S3/Storj Content-Addressed File Attachments

CREATE TABLE IF NOT EXISTS file_attachments (
    id TEXT PRIMARY KEY NOT NULL,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    knowledge_item_id TEXT NOT NULL REFERENCES knowledge_items(id) ON DELETE CASCADE,
    sha256 TEXT NOT NULL,
    object_key TEXT NOT NULL,
    original_filename TEXT NOT NULL,
    mime_type TEXT NOT NULL,
    size_bytes BIGINT NOT NULL,
    created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_attachments_user ON file_attachments(user_id);
CREATE INDEX IF NOT EXISTS idx_attachments_item ON file_attachments(knowledge_item_id);
CREATE INDEX IF NOT EXISTS idx_attachments_sha256 ON file_attachments(sha256);
