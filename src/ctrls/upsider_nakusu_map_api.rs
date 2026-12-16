use std::sync::Arc;

use axum::{
    Json, Router, extract::{Path, State}, routing::{get, post},
};

use crate::{
    db_models::upsider_nakusu_map::{UpsiderNakusuMap, UpsiderNakusuMapRepo},
    help::{
        auth::{AccountantsTokenPolicy, RouterAuthExt},
        err::AppErr,
        state::AppState,
    },
};

async fn map(
    State(state): State<Arc<AppState>>,
    Path(project_id): Path<i32>,
) -> Result<Json<Vec<UpsiderNakusuMap>>, AppErr> {

    let pool = state.pool().await?;
    let rows = UpsiderNakusuMapRepo::new(pool)
        .fetch_by_project_id(project_id)
        .await?;
    Ok(Json(rows))
}

/// POST /accounting/upsider/save/{project_id}: one Upsider row and all of its Nakusu rows.
async fn save(
    State(state): State<Arc<AppState>>,
    Path(project_id): Path<i32>,
    Json(record): Json<UpsiderNakusuMap>,
) -> Result<Json<serde_json::Value>, AppErr> {
    let pool = state.pool().await?;
    UpsiderNakusuMapRepo::new(pool).save(project_id, &record).await?;
    Ok(Json(serde_json::json!({ "saved": true })))
}

pub fn route() -> Router<Arc<AppState>> {
    Router::new()
        .route("/upsider/list/{project_id}", get(map))
        .route("/upsider/save/{project_id}", post(save))
        .with_policy::<AccountantsTokenPolicy>()
}
