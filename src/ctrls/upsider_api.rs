use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Multipart, Path, State, multipart::MultipartError},
    routing::{get, post},
};
use nakusu_common::{Upsider, upsider::UpsiderReceiptRemapResult};
use serde_json::{Value, json};
use tracing::error;

use crate::{
    ctrls::s3_account_api::list_credit_receipt_files,
    db_models::{project::ProjectRepo, upsider::UpsiderRepo},
    help::{
        auth::{AccountantsTokenPolicy, BearerClaims, RouterAuthExt},
        err::AppErr,
        extract_zip::{extract_single_file_from_zip_bytes, is_zip_file},
        state::AppState,
        upsider_csv::parse_rows,
    },
};

const MAX_FILE_BYTES: usize = 10 * 1024 * 1024;
const MAX_BODY_BYTES: usize = MAX_FILE_BYTES + 64 * 1024;

async fn index(claims: BearerClaims) -> Json<Value> {
    Json(json!({ "subject": claims.subject }))
}

fn multipart_error(err: MultipartError) -> AppErr {
    AppErr::with_http_status(err.body_text(), i32::from(err.status().as_u16()))
}

/// POST /accounting/upsider/import: multipart `project_id` and `file` (CSV or single-file ZIP).
/// Rows are matched by project, transaction date, and settlement ID.
/// Re-imports preserve receipts. Only CSV data changes move a processed row to `MODIFIED`.
async fn import_zip_file(
    State(state): State<Arc<AppState>>,
    mut multipart: Multipart,
) -> Result<Json<Value>, AppErr> {
    let mut project_id = None;
    let mut upload = None;
    while let Some(field) = multipart.next_field().await.map_err(multipart_error)? {
        match field.name() {
            Some("project_id") if project_id.is_none() => {
                let raw = field.text().await.map_err(multipart_error)?;
                project_id = Some(
                    raw.trim()
                        .parse::<i32>()
                        .ok()
                        .filter(|id| *id > 0)
                        .ok_or_else(|| AppErr::with_http_status("Invalid project_id", 400))?,
                );
            }
            Some("file") if upload.is_none() => {
                let file_name = field.file_name().map(str::to_owned);
                let bytes = field.bytes().await.map_err(multipart_error)?;
                if bytes.len() > MAX_FILE_BYTES {
                    return Err(AppErr::with_http_status("File too large (max 10 MB)", 413));
                }
                let is_zip = is_zip_file(file_name.as_deref(), &bytes);
                upload = Some((bytes, is_zip));
            }
            Some("project_id" | "file") => {
                return Err(AppErr::with_http_status(
                    "Duplicate project_id or file",
                    400,
                ));
            }
            _ => {}
        }
    }

    let project_id =
        project_id.ok_or_else(|| AppErr::with_http_status("Missing project_id", 400))?;
    let (bytes, is_zip) = upload.ok_or_else(|| AppErr::with_http_status("Missing file", 400))?;
    let rows = tokio::task::spawn_blocking(move || {
        let bytes = if is_zip {
            extract_single_file_from_zip_bytes(&bytes, MAX_FILE_BYTES)?
        } else {
            bytes.to_vec()
        };
        parse_rows(&bytes, project_id)
    })
    .await
    .map_err(|err| AppErr::new(format!("CSV import task failed: {err}")))??;

    let pool = state.pool().await?;
    if ProjectRepo::new(pool)
        .fetch_by_id(project_id)
        .await?
        .is_none()
    {
        return Err(AppErr::with_http_status("Project not found", 404));
    }
    UpsiderRepo::new(pool).import_rows(&rows).await?;
    Ok(Json(
        json!({ "project_id": project_id, "imported": rows.len() }),
    ))
}

/// POST /accounting/upsider/remap/{project_id}: rebuild receipt links from S3.
/// File names use `CARD_NAME__YYYY-MM-DD-HH-MM-SS__MERCHANT__AMOUNT[.ext]`.
/// Returns changed rows after commit. Files without a match count toward `total`, not `matched`.
async fn remap_image_with_upsider(
    State(state): State<Arc<AppState>>,
    Path(project_id): Path<i32>,
) -> Result<Json<UpsiderReceiptRemapResult>, AppErr> {
    let listing = list_credit_receipt_files(&state, project_id).await?;
    let file_names = listing
        .files
        .into_iter()
        .map(|file| file.file_name)
        .collect();
    let result = UpsiderRepo::new(state.pool().await?)
        .remap_receipts(project_id, file_names)
        .await?;
    Ok(Json(result))
}

async fn list_upsider(State(state): State<Arc<AppState>>, Path(project_id): Path<i32>) -> Result<Json<Vec<Upsider>>, AppErr> {
    let api = UpsiderRepo::new(state.pool().await?);
    let r = api.fetch_by_project_id(project_id).await;
    match r {
        Ok(r) => Ok(Json(r)),
        Err(e) => {
            error!("Failed to execute the query {e}");
            Err(e)
        }
    }
}

pub fn route() -> Router<Arc<AppState>> {
    Router::new()
        .route("/upsider/import", get(index).merge(post(import_zip_file).layer(DefaultBodyLimit::max(MAX_BODY_BYTES))))
        .route("/upsider/remap/{project_id}", post(remap_image_with_upsider))
        .route("/upsider/list_upsider/{project_id}", get(list_upsider))
        .with_policy::<AccountantsTokenPolicy>()
}
