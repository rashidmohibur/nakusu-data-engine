use std::sync::Arc;

use std::time::Instant;

use axum::{
    extract::{Request, State},
    middleware::{self, Next},
    response::Response,
    routing::get,
    Json, Router,
};
use tracing::debug;
use serde_json::{json, Value};

use crate::help::{err::json_errors, state::AppState};

async fn index(State(state): State<Arc<AppState>>) -> Json<Value> {
    Json(json!({ "app": state.to_string() }))
}
async fn health(State(state): State<Arc<AppState>>) -> Json<Value> {
    Json(json!({ "status": "ok", "app": state.to_string() }))
}

/// Logs every request with its final status, including 401/404/405 rejections.
async fn log_request(req: Request, next: Next) -> Response {
    let method = req.method().clone();
    let uri = req.uri().clone();
    let started = Instant::now();
    let res = next.run(req).await;
    debug!(
        "{method} {uri} -> {} ({:.2?})",
        res.status().as_u16(),
        started.elapsed()
    );
    res
}

pub fn route(route: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    route
    .route("/", get(index))
    .route("/health", get(health))
    .nest("/accounting/upsider", super::upsider_api::route())
    .nest(
        "/account",
        super::upsider_nakusu_map_api::route()
            .merge(super::project_api::route())
            .merge(super::s3_account_api::route())
            .merge(super::mail_api::route())
            .merge(super::expense_rules_api::route()),
    )
    // Last so it also wraps the 404 fallback and every nested router.
    .layer(middleware::from_fn(json_errors))
    // Outermost, so the logged status is what the client actually receives.
    .layer(middleware::from_fn(log_request))
}
