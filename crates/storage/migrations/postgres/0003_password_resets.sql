-- Kon PostgreSQL Schema Migration 0003: 6-Digit Email Password Reset Codes (Resend)

CREATE TABLE IF NOT EXISTS password_reset_codes (
    id TEXT PRIMARY KEY NOT NULL,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    code_hash TEXT NOT NULL,
    attempts BIGINT NOT NULL DEFAULT 0,
    expires_at TEXT NOT NULL,
    used_at TEXT,
    created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_password_resets_user ON password_reset_codes(user_id, created_at);
CREATE INDEX IF NOT EXISTS idx_password_resets_expires ON password_reset_codes(expires_at);
