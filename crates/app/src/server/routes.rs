use std::sync::Arc;

use axum::{
    extract::{Path, Query, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Redirect, Response},
    routing::get,
    Router,
};
use neurovault_import_export::{
    export_csv, export_graph_png, export_graph_svg, export_json_bundle, export_obsidian_zip,
    export_pdf_report,
};
use neurovault_storage::DEMO_USER_ID;
use serde::Deserialize;
use uuid::Uuid;

use crate::server::state::AppState;

pub fn api_router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/api/health", get(health_check))
        .route("/api/export/obsidian", get(download_obsidian_zip))
        .route("/api/export/json", get(download_json))
        .route("/api/export/csv", get(download_csv))
        .route("/api/export/pdf", get(download_pdf))
        .route("/api/export/graph.svg", get(download_graph_svg))
        .route("/api/export/graph.png", get(download_graph_png))
        .route("/api/attachments/{id}/download", get(download_attachment))
        .route("/api/auth/google", get(google_oauth_start))
        .route("/api/auth/google/callback", get(google_oauth_callback))
        .with_state(state)
}

async fn health_check() -> impl IntoResponse {
    (StatusCode::OK, "ok")
}

pub fn extract_cookie_value(headers: &HeaderMap, name: &str) -> Option<String> {
    let raw = headers.get(header::COOKIE)?.to_str().ok()?;
    for part in raw.split(';') {
        let mut kv = part.trim().splitn(2, '=');
        if let (Some(k), Some(v)) = (kv.next(), kv.next()) {
            if k.trim() == name {
                return Some(v.trim().to_string());
            }
        }
    }
    None
}

async fn resolve_effective_user_id(state: &AppState, headers: &HeaderMap) -> Uuid {
    if let Some(token) = extract_cookie_value(headers, state.auth.cookie_name()) {
        if let Ok(Some(user)) = state.auth.verify_session_token(&token).await {
            return user.id;
        }
    }
    DEMO_USER_ID
}

fn file_response(content_type: &str, filename: &str, bytes: Vec<u8>) -> Response {
    let mut resp = Response::new(axum::body::Body::from(bytes));
    *resp.status_mut() = StatusCode::OK;
    if let Ok(ct) = HeaderValue::from_str(content_type) {
        resp.headers_mut().insert(header::CONTENT_TYPE, ct);
    }
    if let Ok(cd) = HeaderValue::from_str(&format!("attachment; filename=\"{filename}\"")) {
        resp.headers_mut().insert(header::CONTENT_DISPOSITION, cd);
    }
    resp
}

async fn download_obsidian_zip(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Response, (StatusCode, String)> {
    let uid = resolve_effective_user_id(&state, &headers).await;
    let items = state
        .knowledge
        .list(uid)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let runs = state
        .verification
        .list_runs(uid)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let bytes = export_obsidian_zip(&items, &runs)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(file_response("application/zip", "kon-obsidian.zip", bytes))
}

async fn download_json(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Response, (StatusCode, String)> {
    let uid = resolve_effective_user_id(&state, &headers).await;
    let items = state
        .knowledge
        .list(uid)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let graph = state
        .graph
        .get_snapshot(uid)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let runs = state
        .verification
        .list_runs(uid)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let bytes = export_json_bundle(&items, &graph, &runs)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(file_response("application/json", "kon-graph.json", bytes))
}

async fn download_csv(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Response, (StatusCode, String)> {
    let uid = resolve_effective_user_id(&state, &headers).await;
    let items = state
        .knowledge
        .list(uid)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let runs = state
        .verification
        .list_runs(uid)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let bytes = export_csv(&items, &runs)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(file_response(
        "text/csv; charset=utf-8",
        "kon-items.csv",
        bytes,
    ))
}

async fn download_pdf(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Response, (StatusCode, String)> {
    let uid = resolve_effective_user_id(&state, &headers).await;
    let items = state
        .knowledge
        .list(uid)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let runs = state
        .verification
        .list_runs(uid)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let bytes = export_pdf_report(&items, &runs)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(file_response("application/pdf", "kon-report.pdf", bytes))
}

#[derive(Deserialize)]
struct ThemeQuery {
    theme: Option<String>,
}

async fn download_graph_svg(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<ThemeQuery>,
) -> Result<Response, (StatusCode, String)> {
    let uid = resolve_effective_user_id(&state, &headers).await;
    let graph = state
        .graph
        .get_snapshot(uid)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let dark = q.theme.as_deref() != Some("light");
    let svg = export_graph_svg(&graph, dark);
    Ok(file_response(
        "image/svg+xml",
        "kon-graph.svg",
        svg.into_bytes(),
    ))
}

async fn download_graph_png(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<ThemeQuery>,
) -> Result<Response, (StatusCode, String)> {
    let uid = resolve_effective_user_id(&state, &headers).await;
    let graph = state
        .graph
        .get_snapshot(uid)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let dark = q.theme.as_deref() != Some("light");
    let png = export_graph_png(&graph, dark)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(file_response("image/png", "kon-graph.png", png))
}

async fn download_attachment(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(attachment_id): Path<Uuid>,
) -> Response {
    let uid = resolve_effective_user_id(&state, &headers).await;
    match state.attachments.presign_download(uid, attachment_id).await {
        Ok(url) => Redirect::temporary(&url).into_response(),
        Err(e) => {
            let status =
                StatusCode::from_u16(e.status_code()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
            (status, e.to_string()).into_response()
        }
    }
}

async fn google_oauth_start(State(state): State<Arc<AppState>>) -> Response {
    match state.auth.google_auth_url() {
        Ok(url) => Redirect::temporary(&url).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, e.to_string()).into_response(),
    }
}

#[derive(Deserialize)]
struct OAuthCallbackQuery {
    code: Option<String>,
    error: Option<String>,
}

async fn google_oauth_callback(
    State(state): State<Arc<AppState>>,
    Query(q): Query<OAuthCallbackQuery>,
) -> Response {
    if let Some(err) = q.error {
        return Redirect::temporary(&format!("/auth?error={err}")).into_response();
    }
    let Some(code) = q.code else {
        return Redirect::temporary("/auth?error=missing_code").into_response();
    };
    match state.auth.exchange_google_code(&code).await {
        Ok(session) => {
            let mut resp = Redirect::temporary("/collection").into_response();
            if let Ok(hv) = HeaderValue::from_str(&session.cookie_header) {
                resp.headers_mut().insert(header::SET_COOKIE, hv);
            }
            resp
        }
        Err(e) => (
            StatusCode::BAD_GATEWAY,
            format!("Google sign-in failed: {e}"),
        )
            .into_response(),
    }
}
