use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ThemePreference {
    Light,
    #[default]
    Midnight,
    Cyberpunk,
    System,
}

impl ThemePreference {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Midnight => "midnight",
            Self::Cyberpunk => "cyberpunk",
            Self::System => "system",
        }
    }

    pub fn from_str_lossy(value: &str) -> Self {
        match value.to_ascii_lowercase().as_str() {
            "light" => Self::Light,
            "cyberpunk" | "cyber" | "neon" => Self::Cyberpunk,
            "system" => Self::System,
            _ => Self::Midnight,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UserProfile {
    pub id: Uuid,
    pub email: String,
    pub display_name: String,
    pub theme: ThemePreference,
    pub reduced_motion: bool,
    pub google_connected: bool,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    #[default]
    Note,
    Link,
    File,
    Import,
}

impl SourceKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Note => "note",
            Self::Link => "link",
            Self::File => "file",
            Self::Import => "import",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "link" => Self::Link,
            "file" => Self::File,
            "import" => Self::Import,
            _ => Self::Note,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum VerificationStatus {
    Verified,
    Disputed,
    #[default]
    Unchecked,
}

impl VerificationStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Verified => "verified",
            Self::Disputed => "disputed",
            Self::Unchecked => "unchecked",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "verified" | "supported" => Self::Verified,
            "disputed" => Self::Disputed,
            _ => Self::Unchecked,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KnowledgeItem {
    pub id: Uuid,
    pub user_id: Uuid,
    pub title: String,
    pub content: String,
    pub summary: Option<String>,
    pub source_kind: SourceKind,
    pub source_url: Option<String>,
    pub source_label: Option<String>,
    pub tags: Vec<String>,
    pub verification_status: VerificationStatus,
    pub linked_count: i64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CreateKnowledgeInput {
    pub title: String,
    pub content: String,
    pub source_kind: SourceKind,
    pub source_url: Option<String>,
    pub source_label: Option<String>,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UpdateKnowledgeInput {
    pub id: Uuid,
    pub title: String,
    pub content: String,
    pub source_url: Option<String>,
    pub source_label: Option<String>,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum NodeKind {
    #[default]
    Note,
    Concept,
    Source,
}

impl NodeKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Note => "note",
            Self::Concept => "concept",
            Self::Source => "source",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "concept" => Self::Concept,
            "source" => Self::Source,
            _ => Self::Note,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum EdgeKind {
    #[default]
    Wikilink,
    AiRelation,
    Citation,
    TagLink,
}

impl EdgeKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Wikilink => "wikilink",
            Self::AiRelation => "ai_relation",
            Self::Citation => "citation",
            Self::TagLink => "tag_link",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "ai_relation" => Self::AiRelation,
            "citation" => Self::Citation,
            "tag_link" => Self::TagLink,
            _ => Self::Wikilink,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GraphNode {
    pub id: Uuid,
    pub user_id: Uuid,
    pub knowledge_item_id: Option<Uuid>,
    pub label: String,
    pub kind: NodeKind,
    pub tags: Vec<String>,
    pub source_label: Option<String>,
    pub verification_status: VerificationStatus,
    pub degree: usize,
    pub summary: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GraphEdge {
    pub id: Uuid,
    pub user_id: Uuid,
    pub source_id: Uuid,
    pub target_id: Uuid,
    pub relation: String,
    pub kind: EdgeKind,
    pub weight: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct KnowledgeGraphSnapshot {
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BacklinkInfo {
    pub edge_id: Uuid,
    pub node_id: Uuid,
    pub knowledge_item_id: Option<Uuid>,
    pub label: String,
    pub relation: String,
    pub direction: String, // "incoming" | "outgoing"
    pub verification_status: VerificationStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ClaimVerdict {
    Supported,
    Disputed,
    #[default]
    Unverified,
}

impl ClaimVerdict {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Supported => "supported",
            Self::Disputed => "disputed",
            Self::Unverified => "unverified",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "supported" | "verified" => Self::Supported,
            "disputed" | "refuted" | "contradicted" => Self::Disputed,
            _ => Self::Unverified,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ReviewDecision {
    #[default]
    Pending,
    Accepted,
    Edited,
    Rejected,
}

impl ReviewDecision {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Accepted => "accepted",
            Self::Edited => "edited",
            Self::Rejected => "rejected",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "accepted" => Self::Accepted,
            "edited" => Self::Edited,
            "rejected" => Self::Rejected,
            _ => Self::Pending,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EvidenceCitation {
    pub title: String,
    pub url: String,
    pub snippet: String,
    pub retrieved_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VerificationClaim {
    pub id: Uuid,
    pub run_id: Uuid,
    pub knowledge_item_id: Uuid,
    pub claim_text: String,
    pub search_queries: Vec<String>,
    pub verdict: ClaimVerdict,
    pub confidence: f32,
    pub rationale: String,
    pub citations: Vec<EvidenceCitation>,
    pub user_decision: ReviewDecision,
    pub user_note: Option<String>,
    pub checked_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VerificationRun {
    pub id: Uuid,
    pub user_id: Uuid,
    pub knowledge_item_id: Option<Uuid>,
    pub knowledge_title: String,
    pub topic: Option<String>,
    pub provider_name: String,
    pub model_name: String,
    pub status: String,
    pub claims: Vec<VerificationClaim>,
    pub created_at: DateTime<Utc>,
    pub completed_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    Gemini,
    Ollama,
    OpenAiCompatible,
    Firecrawl,
}

impl ProviderKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Gemini => "gemini",
            Self::Ollama => "ollama",
            Self::OpenAiCompatible => "openai_compatible",
            Self::Firecrawl => "firecrawl",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "gemini" => Self::Gemini,
            "ollama" => Self::Ollama,
            "firecrawl" => Self::Firecrawl,
            _ => Self::OpenAiCompatible,
        }
    }
}

/// Safe public view of a user's saved provider configuration.
/// Encrypted keys are NEVER sent back to the client.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProviderConfigPublic {
    pub id: Uuid,
    pub kind: ProviderKind,
    pub display_name: String,
    pub base_url: String,
    pub model_name: String,
    pub is_default: bool,
    pub has_api_key: bool,
    pub key_hint: Option<String>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SaveProviderConfigInput {
    pub kind: ProviderKind,
    pub display_name: String,
    pub base_url: String,
    pub model_name: String,
    pub api_key: Option<String>,
    pub is_default: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProviderTestResult {
    pub ok: bool,
    pub latency_ms: u64,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BackgroundJobStatus {
    pub id: Uuid,
    pub user_id: Uuid,
    pub kind: String,
    pub label: String,
    pub state: String, // "queued" | "running" | "completed" | "failed"
    pub progress: u8,  // 0..=100
    pub detail: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GraphConversionResult {
    pub knowledge_item_id: Uuid,
    pub nodes_created: usize,
    pub edges_created: usize,
    pub extracted_concepts: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VaultStats {
    pub total_items: i64,
    pub total_nodes: i64,
    pub total_edges: i64,
    pub verified_claims: i64,
    pub disputed_claims: i64,
    pub unchecked_items: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct EngineStatus {
    pub llm_configured: bool,
    pub llm_provider: String,
    pub llm_model: String,
    pub llm_is_local: bool,
    pub firecrawl_configured: bool,
    pub firecrawl_base_url: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SmartSearchMode {
    #[default]
    DirectWeb,
    AiSynthesized,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SmartWebCheckResult {
    pub query: String,
    pub mode: SmartSearchMode,
    pub verdict: ClaimVerdict,
    pub confidence: f32,
    pub rationale: String,
    pub citations: Vec<EvidenceCitation>,
    pub provider_name: String,
    pub model_name: String,
    pub checked_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssistantAttachmentInput {
    pub kind: String, // "local_file" | "vault_note"
    pub name: String,
    pub vault_item_id: Option<Uuid>,
    pub base64_data: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssistantTurnInput {
    pub role: String, // "user" | "assistant"
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssistantActionRecord {
    pub action: String,
    pub summary: String,
    pub target_id: Option<Uuid>,
    pub navigate_to: Option<String>,
    pub switch_theme: Option<ThemePreference>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssistantMiniNode {
    pub id: Uuid,
    pub label: String,
    pub kind: NodeKind,
    pub verification_status: VerificationStatus,
    pub is_center: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssistantMiniEdge {
    pub source_id: Uuid,
    pub target_id: Uuid,
    pub relation: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssistantReply {
    pub kicker: String,
    pub answer: String,
    pub claims: Vec<VerificationClaim>,
    pub actions: Vec<AssistantActionRecord>,
    pub mini_nodes: Vec<AssistantMiniNode>,
    pub mini_edges: Vec<AssistantMiniEdge>,
    pub used_provider: String,
    pub used_model: String,
    pub is_local_model: bool,
    pub copilot_used: bool,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FileAttachmentInfo {
    pub id: Uuid,
    pub knowledge_item_id: Uuid,
    pub original_filename: String,
    pub mime_type: String,
    pub size_bytes: i64,
    pub sha256: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct UserStorageQuota {
    pub used_bytes: i64,
    pub max_bytes: i64,
    pub attachment_count: i64,
    pub max_attachments: i64,
    pub max_file_bytes: i64,
    pub object_storage_enabled: bool,
    pub provider_label: String,
}
