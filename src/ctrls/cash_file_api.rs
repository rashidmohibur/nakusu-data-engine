//! 立替 (cash) receipts. Files are written only to the project's `cash_receipts` S3 directory
//! and tracked in `tbl_cash_file`. Nothing is ever physically deleted: removal flags the row
//! and leaves the S3 object in place.

use std::sync::Arc;

use aws_sdk_s3::primitives::ByteStream;
use axum::{
    Json, Router,
    body::Body,
    extract::{DefaultBodyLimit, Multipart, Path, State},
    http::{HeaderValue, StatusCode, header},
    response::Response,
    routing::{get, post},
};
use nakusu_common::{
    cash::{CashFileRows, SaveCashRows},
    cash_file::{
        CashFile, CashFileList, CashFileName, CashFileUploaded, DeleteCashFile, RenameCashFile,
        UpdateCashFileRemark,
    },
};
use serde::Serialize;
use tracing::debug;
use unicode_normalization::UnicodeNormalization;

use super::s3_account_api::{
    MAX_BODY_BYTES, MAX_FILE_BYTES, clean_file_name, is_precondition_failed, multipart_err,
    object_key, project_directory, s3,
};
use crate::{
    db_models::{cash::CashRepo, cash_file::CashFileRepo},
    help::{
        auth::{AccountantsTokenPolicy, RouterAuthExt},
        err::AppErr,
        names::CASH_RECEIPTS_DIR,
        state::AppState,
    },
};

const DEFAULT_CONTENT_TYPE: &str = "application/octet-stream";

#[derive(Default)]
struct CashForm {
    project_id: Option<i32>,
    cash_file_id: Option<u64>,
    etag: Option<String>,
    file: Option<(String, String, Vec<u8>)>,
}

impl CashForm {
    async fn read(mut multipart: Multipart) -> Result<Self, AppErr> {
        let mut form = CashForm::default();
        while let Some(field) = multipart.next_field().await.map_err(multipart_err)? {
            match field.name() {
                Some("project_id") => {
                    let raw = field.text().await.map_err(multipart_err)?;
                    form.project_id = Some(
                        raw.trim()
                            .parse()
                            .map_err(|_| AppErr::with_http_status("Invalid project_id", 400))?,
                    );
                }
                Some("cash_file_id") => {
                    let raw = field.text().await.map_err(multipart_err)?;
                    form.cash_file_id = Some(
                        raw.trim()
                            .parse()
                            .map_err(|_| AppErr::with_http_status("Invalid cash_file_id", 400))?,
                    );
                }
                Some("etag") => {
                    form.etag = Some(field.text().await.map_err(multipart_err)?.trim().to_string())
                }
                Some("file") => {
                    // NFC, so macOS (NFD) and Windows names of the same file are one name.
                    let file_name: String = clean_file_name(field.file_name().unwrap_or(""))?.nfc().collect();
                    let content_type = field
                        .content_type()
                        .unwrap_or(DEFAULT_CONTENT_TYPE)
                        .to_string();
                    let bytes = field.bytes().await.map_err(multipart_err)?;
                    if bytes.len() > MAX_FILE_BYTES {
                        return Err(AppErr::with_http_status("File too large (max 10 MB)", 413));
                    }
                    form.file = Some((file_name, content_type, bytes.to_vec()));
                }
                _ => {}
            }
        }
        Ok(form)
    }

    fn project_id(&self) -> Result<i32, AppErr> {
        self.project_id
            .filter(|id| *id > 0)
            .ok_or_else(|| AppErr::with_http_status("Invalid or missing project_id", 400))
    }
}

async fn active_file(state: &AppState, project_id: i32, cash_file_id: u64) -> Result<CashFile, AppErr> {
    CashFileRepo::new(state.pool().await?)
        .fetch_one(project_id, cash_file_id)
        .await?
        .ok_or_else(|| AppErr::with_http_status("File not found", 404))
}

/// multipart/form-data with text field `project_id` and file field `file`.
/// An active file with the same (NFC) name is kept and the upload is skipped (200);
/// otherwise the file is stored under a key unique to its row (201).
async fn upload_cash_file(
    State(state): State<Arc<AppState>>,
    multipart: Multipart,
) -> Result<(StatusCode, Json<CashFileUploaded>), AppErr> {
    let form = CashForm::read(multipart).await?;
    let project_id = form.project_id()?;
    let (file_name, content_type, bytes) =
        form.file.ok_or_else(|| AppErr::with_http_status("Missing file", 400))?;
    let project_directory = project_directory(&state, project_id).await?;
    if project_directory.trim().trim_matches('/').is_empty() {
        return Err(AppErr::new(format!("Project {project_id} has no S3 directory")));
    }

    let repo = CashFileRepo::new(state.pool().await?);
    let size = bytes.len();
    let mut tx = repo.begin().await?;
    let Some(cash_file_id) =
        CashFileRepo::insert(&mut tx, project_id, &file_name, size as i64, &content_type).await?
    else {
        drop(tx);
        let file = repo
            .fetch_by_name(project_id, &file_name)
            .await?
            .ok_or_else(|| AppErr::with_http_status("File was removed during upload", 409))?;
        debug!("Skipped cash upload; {file_name} already exists in project {project_id}");
        return Ok((StatusCode::OK, Json(CashFileUploaded { skipped: true, file })));
    };

    let s3 = s3().await?;
    let key = object_key(
        &s3.prefix,
        &project_directory,
        CASH_RECEIPTS_DIR,
        &format!("{cash_file_id}_{file_name}"),
    );
    CashFileRepo::set_s3_key(&mut tx, cash_file_id, &key).await?;
    // The row is only committed once the object exists. If-None-Match never overwrites a key.
    s3.client
        .put_object()
        .bucket(&s3.bucket)
        .key(&key)
        .if_none_match("*")
        .content_type(&content_type)
        .body(ByteStream::from(bytes))
        .send()
        .await
        .map_err(|err| {
            AppErr::new(format!(
                "S3 put s3://{}/{key} failed: {}",
                s3.bucket,
                aws_sdk_s3::error::DisplayErrorContext(err)
            ))
        })?;
    tx.commit().await?;
    debug!("Uploaded {size} bytes to s3://{}/{key}", s3.bucket);

    let file = active_file(&state, project_id, cash_file_id).await?;
    Ok((StatusCode::CREATED, Json(CashFileUploaded { skipped: false, file })))
}

/// GET /accounting/s3/cash/list/{project_id}: active (not deleted) files, by name.
async fn list_cash_files(
    State(state): State<Arc<AppState>>,
    Path(project_id): Path<i32>,
) -> Result<Json<CashFileList>, AppErr> {
    if project_id <= 0 {
        return Err(AppErr::with_http_status("Invalid project_id", 400));
    }
    let files = CashFileRepo::new(state.pool().await?)
        .fetch_by_project(project_id)
        .await?;
    Ok(Json(CashFileList { project_id, files }))
}

/// GET /accounting/s3/cash/file/{project_id}/{cash_file_id}: raw bytes.
/// The `ETag` header is what `/s3/cash/replace` expects back.
async fn download_cash_file(
    State(state): State<Arc<AppState>>,
    Path((project_id, cash_file_id)): Path<(i32, u64)>,
) -> Result<Response, AppErr> {
    let file = active_file(&state, project_id, cash_file_id).await?;
    let s3 = s3().await?;
    let key = &file.s3_key;
    let object = match s3.client.get_object().bucket(&s3.bucket).key(key).send().await {
        Ok(object) => object,
        Err(err) if err.as_service_error().is_some_and(|e| e.is_no_such_key()) => {
            return Err(AppErr::with_http_status("File not found", 404));
        }
        Err(err) => {
            return Err(AppErr::new(format!(
                "S3 get s3://{}/{key} failed: {}",
                s3.bucket,
                aws_sdk_s3::error::DisplayErrorContext(err)
            )));
        }
    };
    let content_type = object.content_type().unwrap_or(DEFAULT_CONTENT_TYPE).to_string();
    let etag = object.e_tag().map(str::to_string);
    let bytes = object
        .body
        .collect()
        .await
        .map_err(|err| AppErr::new(format!("S3 read s3://{}/{key} failed: {err}", s3.bucket)))?
        .into_bytes();

    let mut response = Response::new(Body::from(bytes));
    let headers = response.headers_mut();
    if let Ok(value) = HeaderValue::from_str(&content_type) {
        headers.insert(header::CONTENT_TYPE, value);
    }
    if let Some(value) = etag.and_then(|etag| HeaderValue::from_str(&etag).ok()) {
        headers.insert(header::ETAG, value);
    }
    Ok(response)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Replaced {
    cash_file_id: u64,
    size: usize,
    etag: Option<String>,
}

/// multipart/form-data with text fields `project_id`, `cash_file_id`, `etag` and file field `file`.
/// Overwrites the file's own object (image edits) only while its ETag still equals `etag`.
/// A PROCESSED file becomes MODIFIED.
async fn replace_cash_file(
    State(state): State<Arc<AppState>>,
    multipart: Multipart,
) -> Result<Json<Replaced>, AppErr> {
    let form = CashForm::read(multipart).await?;
    let project_id = form.project_id()?;
    let cash_file_id = form
        .cash_file_id
        .ok_or_else(|| AppErr::with_http_status("Missing cash_file_id", 400))?;
    let etag = form
        .etag
        .filter(|etag| !etag.is_empty())
        .ok_or_else(|| AppErr::with_http_status("Missing etag", 400))?;
    let (_, content_type, bytes) = form.file.ok_or_else(|| AppErr::with_http_status("Missing file", 400))?;

    let file = active_file(&state, project_id, cash_file_id).await?;
    let s3 = s3().await?;
    let key = &file.s3_key;
    let size = bytes.len();
    let put = s3
        .client
        .put_object()
        .bucket(&s3.bucket)
        .key(key)
        .if_match(&etag)
        .content_type(content_type)
        .body(ByteStream::from(bytes))
        .send()
        .await;
    let output = match put {
        Ok(output) => output,
        Err(err) if is_precondition_failed(&err) => {
            return Err(AppErr::with_http_status(
                "The file was changed after it was opened",
                409,
            ));
        }
        Err(err) => {
            return Err(AppErr::new(format!(
                "S3 put s3://{}/{key} failed: {}",
                s3.bucket,
                aws_sdk_s3::error::DisplayErrorContext(err)
            )));
        }
    };
    CashFileRepo::new(state.pool().await?)
        .mark_replaced(cash_file_id, size as i64)
        .await?;
    debug!("Replaced {size} bytes at s3://{}/{key}", s3.bucket);

    Ok(Json(Replaced {
        cash_file_id,
        size,
        etag: output.e_tag().map(str::to_string),
    }))
}

/// POST /accounting/s3/cash/delete: soft delete only. The S3 object is not removed.
async fn delete_cash_file(
    State(state): State<Arc<AppState>>,
    Json(req): Json<DeleteCashFile>,
) -> Result<Json<DeleteCashFile>, AppErr> {
    let deleted = CashFileRepo::new(state.pool().await?)
        .soft_delete(req.project_id, req.cash_file_id)
        .await?;
    if !deleted {
        return Err(AppErr::with_http_status("File not found", 404));
    }
    debug!("Soft-deleted cash file {} in project {}", req.cash_file_id, req.project_id);
    Ok(Json(req))
}

/// Matches `tbl_cash_file.remark VARCHAR(1000)`.
const MAX_REMARK_CHARS: usize = 1000;

/// POST /accounting/s3/cash/remark: sets the 備考 of an active file and returns the updated row.
async fn update_cash_file_remark(
    State(state): State<Arc<AppState>>,
    Json(req): Json<UpdateCashFileRemark>,
) -> Result<Json<CashFile>, AppErr> {
    let remark = req.remark.trim();
    if remark.chars().count() > MAX_REMARK_CHARS {
        return Err(AppErr::with_http_status("Remark is too long", 400));
    }
    let repo = CashFileRepo::new(state.pool().await?);
    if !repo.set_remark(req.project_id, req.cash_file_id, remark).await? {
        return Err(AppErr::with_http_status("File not found", 404));
    }
    Ok(Json(active_file(&state, req.project_id, req.cash_file_id).await?))
}

fn extension(name: &str) -> Option<String> {
    name.rsplit_once('.').map(|(_, ext)| ext.to_lowercase())
}

/// POST /accounting/s3/cash/rename: the new name must be `利用者名_部門[-N].ext` with the current
/// extension. 409 when another active file has the name. The S3 object is not moved.
async fn rename_cash_file(
    State(state): State<Arc<AppState>>,
    Json(req): Json<RenameCashFile>,
) -> Result<Json<CashFile>, AppErr> {
    let file_name: String = clean_file_name(&req.file_name)?.nfc().collect();
    if CashFileName::parse(&file_name).is_none() {
        return Err(AppErr::with_http_status("File name must be 利用者名_部門.ext", 400));
    }
    let current = active_file(&state, req.project_id, req.cash_file_id).await?;
    if extension(&current.file_name) != extension(&file_name) {
        return Err(AppErr::with_http_status("The file extension cannot be changed", 400));
    }
    match CashFileRepo::new(state.pool().await?)
        .rename(req.project_id, req.cash_file_id, &file_name)
        .await?
    {
        None => Err(AppErr::with_http_status("File not found", 404)),
        Some(false) => Err(AppErr::with_http_status("A file with this name already exists", 409)),
        Some(true) => Ok(Json(active_file(&state, req.project_id, req.cash_file_id).await?)),
    }
}

/// GET /accounting/cash/list/{project_id}: active files with their processed rows.
async fn list_cash_rows(
    State(state): State<Arc<AppState>>,
    Path(project_id): Path<i32>,
) -> Result<Json<Vec<CashFileRows>>, AppErr> {
    if project_id <= 0 {
        return Err(AppErr::with_http_status("Invalid project_id", 400));
    }
    Ok(Json(CashRepo::new(state.pool().await?).fetch_by_project(project_id).await?))
}

/// POST /accounting/cash/save/{project_id}: replaces one file's rows and sets its status.
async fn save_cash_rows(
    State(state): State<Arc<AppState>>,
    Path(project_id): Path<i32>,
    Json(req): Json<SaveCashRows>,
) -> Result<StatusCode, AppErr> {
    CashRepo::new(state.pool().await?).save(project_id, &req).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub fn route() -> Router<Arc<AppState>> {
    Router::new()
        .route("/s3/cash/upload", post(upload_cash_file))
        .route("/s3/cash/replace", post(replace_cash_file))
        .route("/s3/cash/list/{project_id}", get(list_cash_files))
        .route("/s3/cash/file/{project_id}/{cash_file_id}", get(download_cash_file))
        .route("/s3/cash/delete", post(delete_cash_file))
        .route("/s3/cash/remark", post(update_cash_file_remark))
        .route("/s3/cash/rename", post(rename_cash_file))
        .route("/cash/list/{project_id}", get(list_cash_rows))
        .route("/cash/save/{project_id}", post(save_cash_rows))
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .with_policy::<AccountantsTokenPolicy>()
}
