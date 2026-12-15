use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, post},
};
use nakusu_common::Nakusu;
use serde::Serialize;
use tracing::error;

use crate::{db_models::{nakusu::NakusuRepo}, help::{auth::{AccountantsTokenPolicy, RouterAuthExt}, err::AppErr, state::AppState}};

async fn nakusu_list(State(state): State<Arc<AppState>>, Path(project_id): Path<i32>) -> Result<Json<Vec<Nakusu>>, AppErr> {
    let pool = state.pool().await?;
    let api = NakusuRepo::new(pool);
    let nakusu_list = api.fetch_by_project_id(project_id).await;
    match nakusu_list {
        Ok(nakusu_list) => Ok(Json(nakusu_list)),
        Err(e) => {
            error!("Something went wrong: {e}");
            Err(e)
        }
    }
}


#[derive(Serialize)]
struct NakusuId {
    nakusu_id: u64,
}

async fn nakusu_data_details(
    State(state): State<Arc<AppState>>,
    Path(nakusu_id): Path<u64>,
) -> Result<Json<Option<Nakusu>>, AppErr> {
    let pool = state.pool().await?;
    let details = NakusuRepo::new(pool)
        .fetch_by_id(nakusu_id)
        .await;
    match details {
        Ok(d) => Ok(Json(d)),
        Err(e) => {
            error!("Listing data failed {e}");
            Err(e)
        }
    }
}

async fn register_nakusu(
    State(state): State<Arc<AppState>>,
    Json(nakusu): Json<Nakusu>,
) -> Result<(StatusCode, Json<NakusuId>), AppErr> {
    // Validation is not done yet
    let nakusu_id = NakusuRepo::new(state.pool().await?)
        .insert(&nakusu)
        .await?;
    Ok((StatusCode::CREATED, Json(NakusuId { nakusu_id })))
}

async fn nakusu_update(
    State(state): State<Arc<AppState>>,
    Json(nakusu): Json<Nakusu>,
) -> Result<Json<NakusuId>, AppErr> {
    let r = NakusuRepo::new(state.pool().await?)
        .update(&nakusu)
        .await;
    match r 
    {
        // this is more of an update count, than id
        Ok(nakusu_id) =>  Ok(Json(NakusuId { nakusu_id })),
        Err(e ) => {
            error!("Update failed: {e}");
            Err(e)
        } 
    }

}

async fn nakusu_remove(
    State(state): State<Arc<AppState>>,
    Path(nakusu_id): Path<u64>,
) -> Result<Json<NakusuId>, AppErr> {
    let deleted_count = !NakusuRepo::new(state.pool().await?)
        .delete(nakusu_id)
        .await?;
    Ok(Json(NakusuId { nakusu_id: deleted_count }))
}

/// Lists non-deleted email and supports create, replace, and soft delete.
pub fn route() -> Router<Arc<AppState>> {
    Router::new()
        .route("/nakusu/list/{project_id}", get(nakusu_list))
        .route("/nakusu/details/{nakusu_id}", get(nakusu_data_details))
        .route("/nakusu/create", post(register_nakusu))
        .route("/nakusu/update/{nakusu_id}", post(nakusu_update))
        .route("/nakusu/delete/{nakusu_id}", post(nakusu_remove))
        .with_policy::<AccountantsTokenPolicy>()
}
