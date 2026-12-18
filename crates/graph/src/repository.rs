use chrono::Utc;
use neurovault_core::{
    AppError, AppResult, BacklinkInfo, EdgeKind, GraphEdge, GraphNode, KnowledgeGraphSnapshot,
    NodeKind, VerificationStatus,
};
use neurovault_storage::{db_query_execute, db_query_fetch_all, db_query_fetch_optional, DbPool};
use sqlx::FromRow;
use std::collections::HashMap;
use uuid::Uuid;

#[derive(FromRow)]
struct NodeRow {
    id: String,
    user_id: String,
    knowledge_item_id: Option<String>,
    label: String,
    kind: String,
    tags_json: String,
    source_label: Option<String>,
    verification_status: String,
    summary: Option<String>,
}

#[derive(FromRow)]
struct EdgeRow {
    id: String,
    user_id: String,
    source_id: String,
    target_id: String,
    relation: String,
    kind: String,
    weight: f64,
}

impl NodeRow {
    fn into_model(self, degree: usize) -> AppResult<GraphNode> {
        let tags: Vec<String> = serde_json::from_str(&self.tags_json).unwrap_or_default();
        Ok(GraphNode {
            id: Uuid::parse_str(&self.id).map_err(|e| AppError::storage(e.to_string()))?,
            user_id: Uuid::parse_str(&self.user_id)
                .map_err(|e| AppError::storage(e.to_string()))?,
            knowledge_item_id: self
                .knowledge_item_id
                .as_deref()
                .map(Uuid::parse_str)
                .transpose()
                .map_err(|e| AppError::storage(e.to_string()))?,
            label: self.label,
            kind: NodeKind::from_str_lossy(&self.kind),
            tags,
            source_label: self.source_label,
            verification_status: VerificationStatus::from_str_lossy(&self.verification_status),
            degree,
            summary: self.summary,
        })
    }
}

impl EdgeRow {
    fn into_model(self) -> AppResult<GraphEdge> {
        Ok(GraphEdge {
            id: Uuid::parse_str(&self.id).map_err(|e| AppError::storage(e.to_string()))?,
            user_id: Uuid::parse_str(&self.user_id)
                .map_err(|e| AppError::storage(e.to_string()))?,
            source_id: Uuid::parse_str(&self.source_id)
                .map_err(|e| AppError::storage(e.to_string()))?,
            target_id: Uuid::parse_str(&self.target_id)
                .map_err(|e| AppError::storage(e.to_string()))?,
            relation: self.relation,
            kind: EdgeKind::from_str_lossy(&self.kind),
            weight: self.weight as f32,
        })
    }
}

#[derive(Clone)]
pub struct GraphRepository {
    pool: DbPool,
}

impl GraphRepository {
    pub fn new(pool: DbPool) -> Self {
        Self { pool }
    }

    pub async fn load_snapshot(&self, user_id: Uuid) -> AppResult<KnowledgeGraphSnapshot> {
        let edge_rows: Vec<EdgeRow> = db_query_fetch_all!(
            &self.pool,
            "SELECT id, user_id, source_id, target_id, relation, kind, weight FROM graph_edges WHERE user_id = $1",
            user_id.to_string(),
        )
        .map_err(|e| AppError::storage(e.to_string()))?;

        let edges: Vec<GraphEdge> = edge_rows
            .into_iter()
            .map(EdgeRow::into_model)
            .collect::<AppResult<_>>()?;

        let mut degrees: HashMap<Uuid, usize> = HashMap::new();
        for e in &edges {
            *degrees.entry(e.source_id).or_insert(0) += 1;
            *degrees.entry(e.target_id).or_insert(0) += 1;
        }

        let node_rows: Vec<NodeRow> = db_query_fetch_all!(
            &self.pool,
            "SELECT id, user_id, knowledge_item_id, label, kind, tags_json, source_label, verification_status, summary FROM graph_nodes WHERE user_id = $1 ORDER BY label ASC",
            user_id.to_string(),
        )
        .map_err(|e| AppError::storage(e.to_string()))?;

        let mut nodes = Vec::with_capacity(node_rows.len());
        for row in node_rows {
            let id = Uuid::parse_str(&row.id).map_err(|e| AppError::storage(e.to_string()))?;
            let deg = degrees.get(&id).copied().unwrap_or(0);
            nodes.push(row.into_model(deg)?);
        }

        Ok(KnowledgeGraphSnapshot { nodes, edges })
    }

    pub async fn find_node_by_label(
        &self,
        user_id: Uuid,
        label: &str,
    ) -> AppResult<Option<GraphNode>> {
        let row: Option<NodeRow> = db_query_fetch_optional!(
            &self.pool,
            "SELECT id, user_id, knowledge_item_id, label, kind, tags_json, source_label, verification_status, summary FROM graph_nodes WHERE user_id = $1 AND LOWER(label) = LOWER($2) LIMIT 1",
            user_id.to_string(),
            label,
        )
        .map_err(|e| AppError::storage(e.to_string()))?;
        row.map(|r| r.into_model(0)).transpose()
    }

    pub async fn find_node_by_item(
        &self,
        user_id: Uuid,
        item_id: Uuid,
    ) -> AppResult<Option<GraphNode>> {
        let row: Option<NodeRow> = db_query_fetch_optional!(
            &self.pool,
            "SELECT id, user_id, knowledge_item_id, label, kind, tags_json, source_label, verification_status, summary FROM graph_nodes WHERE user_id = $1 AND knowledge_item_id = $2 LIMIT 1",
            user_id.to_string(),
            item_id.to_string(),
        )
        .map_err(|e| AppError::storage(e.to_string()))?;
        row.map(|r| r.into_model(0)).transpose()
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn upsert_node(
        &self,
        user_id: Uuid,
        id: Uuid,
        knowledge_item_id: Option<Uuid>,
        label: &str,
        kind: NodeKind,
        tags: &[String],
        source_label: Option<&str>,
        status: VerificationStatus,
        summary: Option<&str>,
    ) -> AppResult<Uuid> {
        let now = Utc::now().to_rfc3339();
        let tags_json = serde_json::to_string(tags).unwrap_or_else(|_| "[]".into());

        if let Some(item_id) = knowledge_item_id {
            if let Some(existing) = self.find_node_by_item(user_id, item_id).await? {
                db_query_execute!(
                    &self.pool,
                    "UPDATE graph_nodes SET label = $1, tags_json = $2, source_label = $3, verification_status = $4, summary = $5, updated_at = $6 WHERE id = $7",
                    label,
                    tags_json,
                    source_label,
                    status.as_str(),
                    summary,
                    &now,
                    existing.id.to_string(),
                )
                .map_err(|e| AppError::storage(e.to_string()))?;
                return Ok(existing.id);
            }
        }

        if let Some(existing) = self.find_node_by_label(user_id, label).await? {
            if knowledge_item_id.is_some() && existing.knowledge_item_id.is_none() {
                db_query_execute!(
                    &self.pool,
                    "UPDATE graph_nodes SET knowledge_item_id = $1, kind = $2, tags_json = $3, source_label = $4, verification_status = $5, summary = $6, updated_at = $7 WHERE id = $8",
                    knowledge_item_id.map(|u| u.to_string()),
                    kind.as_str(),
                    tags_json,
                    source_label,
                    status.as_str(),
                    summary,
                    &now,
                    existing.id.to_string(),
                )
                .map_err(|e| AppError::storage(e.to_string()))?;
            }
            return Ok(existing.id);
        }

        db_query_execute!(
            &self.pool,
            "INSERT INTO graph_nodes (id, user_id, knowledge_item_id, label, kind, tags_json, source_label, verification_status, summary, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
            id.to_string(),
            user_id.to_string(),
            knowledge_item_id.map(|u| u.to_string()),
            label,
            kind.as_str(),
            tags_json,
            source_label,
            status.as_str(),
            summary,
            &now,
            &now,
        )
        .map_err(|e| AppError::storage(e.to_string()))?;
        Ok(id)
    }

    pub async fn ensure_edge(
        &self,
        user_id: Uuid,
        source_id: Uuid,
        target_id: Uuid,
        relation: &str,
        kind: EdgeKind,
        weight: f32,
    ) -> AppResult<bool> {
        if source_id == target_id {
            return Ok(false);
        }
        let existing: Option<(String,)> = db_query_fetch_optional!(
            &self.pool,
            "SELECT id FROM graph_edges WHERE user_id = $1 AND source_id = $2 AND target_id = $3 AND kind = $4 LIMIT 1",
            user_id.to_string(),
            source_id.to_string(),
            target_id.to_string(),
            kind.as_str(),
        )
        .map_err(|e| AppError::storage(e.to_string()))?;

        if existing.is_some() {
            return Ok(false);
        }

        db_query_execute!(
            &self.pool,
            "INSERT INTO graph_edges (id, user_id, source_id, target_id, relation, kind, weight, created_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
            Uuid::new_v4().to_string(),
            user_id.to_string(),
            source_id.to_string(),
            target_id.to_string(),
            relation,
            kind.as_str(),
            f64::from(weight),
            Utc::now().to_rfc3339(),
        )
        .map_err(|e| AppError::storage(e.to_string()))?;
        Ok(true)
    }

    pub async fn delete_edge(&self, user_id: Uuid, edge_id: Uuid) -> AppResult<()> {
        db_query_execute!(
            &self.pool,
            "DELETE FROM graph_edges WHERE user_id = $1 AND id = $2",
            user_id.to_string(),
            edge_id.to_string(),
        )
        .map_err(|e| AppError::storage(e.to_string()))?;
        Ok(())
    }

    pub async fn find_node_by_id(
        &self,
        user_id: Uuid,
        node_id: Uuid,
    ) -> AppResult<Option<GraphNode>> {
        let row: Option<NodeRow> = db_query_fetch_optional!(
            &self.pool,
            "SELECT id, user_id, knowledge_item_id, label, kind, tags_json, source_label, verification_status, summary FROM graph_nodes WHERE user_id = $1 AND id = $2 LIMIT 1",
            user_id.to_string(),
            node_id.to_string(),
        )
        .map_err(|e| AppError::storage(e.to_string()))?;
        row.map(|r| r.into_model(0)).transpose()
    }

    /// Deletes a graph node and all incident edges cleanly across SQLite & PostgreSQL.
    /// Returns the deleted node if it existed.
    pub async fn delete_node(&self, user_id: Uuid, node_id: Uuid) -> AppResult<Option<GraphNode>> {
        let existing = self.find_node_by_id(user_id, node_id).await?;
        if existing.is_none() {
            return Ok(None);
        }
        let uid = user_id.to_string();
        let nid = node_id.to_string();

        db_query_execute!(
            &self.pool,
            "DELETE FROM graph_edges WHERE user_id = $1 AND (source_id = $2 OR target_id = $2)",
            uid.as_str(),
            nid.as_str(),
        )
        .map_err(|e| AppError::storage(e.to_string()))?;

        db_query_execute!(
            &self.pool,
            "DELETE FROM graph_nodes WHERE user_id = $1 AND id = $2",
            uid.as_str(),
            nid.as_str(),
        )
        .map_err(|e| AppError::storage(e.to_string()))?;

        Ok(existing)
    }

    /// Unrestricted edge creation between any two distinct nodes (including updating an existing
    /// relation label if the user reconnects them with a new label).
    pub async fn connect_nodes_unrestricted(
        &self,
        user_id: Uuid,
        source_id: Uuid,
        target_id: Uuid,
        relation: &str,
    ) -> AppResult<bool> {
        if source_id == target_id {
            return Ok(false);
        }
        let existing: Option<(String, String)> = db_query_fetch_optional!(
            &self.pool,
            "SELECT id, relation FROM graph_edges WHERE user_id = $1 AND ((source_id = $2 AND target_id = $3) OR (source_id = $3 AND target_id = $2)) LIMIT 1",
            user_id.to_string(),
            source_id.to_string(),
            target_id.to_string(),
        )
        .map_err(|e| AppError::storage(e.to_string()))?;

        if let Some((edge_id, old_rel)) = existing {
            if old_rel.trim().eq_ignore_ascii_case(relation.trim()) {
                return Ok(false);
            }
            db_query_execute!(
                &self.pool,
                "UPDATE graph_edges SET relation = $1 WHERE id = $2 AND user_id = $3",
                relation,
                edge_id,
                user_id.to_string(),
            )
            .map_err(|e| AppError::storage(e.to_string()))?;
            return Ok(true);
        }

        db_query_execute!(
            &self.pool,
            "INSERT INTO graph_edges (id, user_id, source_id, target_id, relation, kind, weight, created_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
            Uuid::new_v4().to_string(),
            user_id.to_string(),
            source_id.to_string(),
            target_id.to_string(),
            relation,
            EdgeKind::Wikilink.as_str(),
            1.0_f64,
            Utc::now().to_rfc3339(),
        )
        .map_err(|e| AppError::storage(e.to_string()))?;
        Ok(true)
    }

    pub async fn backlinks(&self, user_id: Uuid, node_id: Uuid) -> AppResult<Vec<BacklinkInfo>> {
        let snapshot = self.load_snapshot(user_id).await?;
        let node_map: HashMap<Uuid, &GraphNode> =
            snapshot.nodes.iter().map(|n| (n.id, n)).collect();
        let mut out = Vec::new();
        for edge in &snapshot.edges {
            if edge.target_id == node_id {
                if let Some(src) = node_map.get(&edge.source_id) {
                    out.push(BacklinkInfo {
                        edge_id: edge.id,
                        node_id: src.id,
                        knowledge_item_id: src.knowledge_item_id,
                        label: src.label.clone(),
                        relation: edge.relation.clone(),
                        direction: "incoming".to_string(),
                        verification_status: src.verification_status,
                    });
                }
            } else if edge.source_id == node_id {
                if let Some(dst) = node_map.get(&edge.target_id) {
                    out.push(BacklinkInfo {
                        edge_id: edge.id,
                        node_id: dst.id,
                        knowledge_item_id: dst.knowledge_item_id,
                        label: dst.label.clone(),
                        relation: edge.relation.clone(),
                        direction: "outgoing".to_string(),
                        verification_status: dst.verification_status,
                    });
                }
            }
        }
        Ok(out)
    }
}
