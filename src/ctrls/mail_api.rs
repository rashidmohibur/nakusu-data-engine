use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, post},
};
use nakusu_common::mail::EmailName;
use serde::Serialize;

use crate::{db_models::email::EmailRepo, help::{auth::{AccountantsTokenPolicy, RouterAuthExt}, err::AppErr, state::AppState}};


#[derive(Serialize)]
struct MailNameId {
    emaployee_id_auto: i32,
}


fn validate_id(id: i32) -> Result<(), AppErr> {
    if id <= 0 {
        return Err(AppErr::with_http_status("Invalid employee_id_auto", 400));
    }
    Ok(())
}

fn user_informatin_not_found() -> AppErr {
    AppErr::with_http_status("Employee not found", 404)
}

async fn employee_list(State(state): State<Arc<AppState>>) -> Result<Json<Vec<EmailName>>, AppErr> {
    let mail_name = EmailRepo::new(state.pool().await?).fetch_all().await?;
    Ok(Json(mail_name))
}

async fn employee_details(
    State(state): State<Arc<AppState>>,
    Path(employee_id_auto): Path<i32>,
) -> Result<Json<EmailName>, AppErr> {
    validate_id(employee_id_auto)?;
    let pool = state.pool().await?;
    let details = EmailRepo::new(pool)
        .fetch_by_id(employee_id_auto)
        .await?
        .ok_or_else(user_informatin_not_found)?;
     Ok(Json(details))
}

async fn employee_create(
    State(state): State<Arc<AppState>>,
    Json(mail): Json<EmailName>,
) -> Result<(StatusCode, Json<MailNameId>), AppErr> {
    // Validation is not done yet
    let emaployee_id_auto = EmailRepo::new(state.pool().await?)
        .insert(&mail)
        .await?;
    Ok((StatusCode::CREATED, Json(MailNameId { emaployee_id_auto })))
}

async fn email_update(
    State(state): State<Arc<AppState>>,
    Path(emaployee_id_auto): Path<i32>,
    Json(email): Json<EmailName>,
) -> Result<Json<MailNameId>, AppErr> {
    validate_id(emaployee_id_auto)?;
    if !EmailRepo::new(state.pool().await?)
        .update(emaployee_id_auto, &email)
        .await?
    {
        return Err(user_informatin_not_found());
    }
    Ok(Json(MailNameId { emaployee_id_auto }))
}

async fn email_remove(
    State(state): State<Arc<AppState>>,
    Path(emaployee_id_auto): Path<i32>,
) -> Result<Json<MailNameId>, AppErr> {
    validate_id(emaployee_id_auto)?;
    if !EmailRepo::new(state.pool().await?)
        .delete(emaployee_id_auto)
        .await?
    {
        return Err(user_informatin_not_found());
    }
    Ok(Json(MailNameId { emaployee_id_auto }))
}

/// Lists non-deleted email and supports create, replace, and soft delete.
pub fn route() -> Router<Arc<AppState>> {
    Router::new()
        .route("/mail/list", get(employee_list))
        .route("/mail/details/{employee_id_auto}", get(employee_details))
        .route("/mail/create", post(employee_create))
        .route("/mail/update/{emaployee_id_auto}", post(email_update))
        .route("/mail/delete/{emaployee_id_auto}", post(email_remove))
        .with_policy::<AccountantsTokenPolicy>()
}
