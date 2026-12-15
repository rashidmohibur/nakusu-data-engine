use std::sync::Arc;

use axum::{
    Json, Router, extract::{Path, State}, routing::get,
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

pub fn route() -> Router<Arc<AppState>> {
    Router::new()
        .route("/upsider/list/{project_id}", get(map))
        .with_policy::<AccountantsTokenPolicy>()
}
