use std::sync::Arc;

use axum::{routing::get, Json, Router};
use serde_json::{json, Value};

use crate::help::{
    auth::{AccountingPolicy, BearerClaims, RouterAuthExt},
    state::AppState,
};

async fn index(claims: BearerClaims) -> Json<Value> {
    Json(json!({ "subject": claims.subject }))
}

pub fn route() -> Router<Arc<AppState>> {
    Router::new()
        .route("/", get(index))
        .with_policy::<AccountingPolicy>()
}
