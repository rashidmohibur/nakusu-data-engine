use std::sync::Arc;

use axum::{
    extract::{Query, State},
    routing::get,
    Json, Router,
};
use serde::Deserialize;

use crate::{
    db_models::upsider_nakusu_map::{UpsiderNakusuMap, UpsiderNakusuMapRepo},
    help::{
        auth::{AccountantsTokenPolicy, RouterAuthExt},
        err::AppErr,
        state::AppState,
    },
};

#[derive(Deserialize)]
struct MapQuery {
    project_id: i32,
}

/// `GET /account/map?project_id=...`
async fn map(
    State(state): State<Arc<AppState>>,
    Query(query): Query<MapQuery>,
) -> Result<Json<Vec<UpsiderNakusuMap>>, AppErr> {
    if query.project_id <= 0 {
        return Err(AppErr::with_http_status("Invalid project_id", 400));
    }

    let pool = state.pool().await?;
    let rows = UpsiderNakusuMapRepo::new(pool)
        .fetch_by_project_id(query.project_id)
        .await?;
    Ok(Json(rows))
}

pub fn route() -> Router<Arc<AppState>> {
    Router::new()
        .route("/map", get(map))
        .with_policy::<AccountantsTokenPolicy>()
}
