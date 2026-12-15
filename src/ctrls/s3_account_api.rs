use std::sync::Arc;

use aws_sdk_s3::{
    Client,
    config::http::HttpResponse,
    error::SdkError,
    primitives::ByteStream,
};
use axum::{
    Json, Router,
    body::Body,
    extract::{DefaultBodyLimit, Multipart, Path, State, multipart::MultipartError},
    http::{HeaderValue, StatusCode, header},
    response::Response,
    routing::{get, post},
};
use nakusu_common::{
    s3_file::{DeleteFile, FileList, StoredFile},
    upsider::UpsiderReceiptRemapResult,
};
use serde::{Serialize};
use tokio::sync::OnceCell;
use tracing::debug;
use unicode_normalization::UnicodeNormalization;


use crate::{
    db_models::{project::ProjectRepo, upsider::UpsiderRepo}, help::{
        auth::{AccountantsTokenPolicy, RouterAuthExt}, env::AppEnv, err::AppErr, names::{
            CASH_RECEIPTS_DIR, CREDIT_RECEIPTS_DIR, ENV_AWS_ACCESS_KEY_ID, ENV_AWS_REGION, ENV_AWS_SECRET_ACCESS_KEY, ENV_BUCKET_PATH,
        }, state::AppState,
    },
};

const MAX_FILE_BYTES: usize = 10 * 1024 * 1024;
// Room for multipart boundaries, headers and the project_id field.
const MAX_BODY_BYTES: usize = MAX_FILE_BYTES + 64 * 1024;
const MAX_FILE_NAME_CHARS: usize = 255;
const MAX_DIRECTORY_CHARS: usize = 64;

struct S3Target {
    client: Client,
    bucket: String,
    prefix: String,
}

static S3: OnceCell<S3Target> = OnceCell::const_new();

/// `BUCKET_PATH` is `bucket`, `bucket/some/prefix` or `s3://bucket/some/prefix`.
fn split_bucket_path(raw: &str) -> Result<(String, String), AppErr> {
    let raw = raw.trim();
    let raw = raw.strip_prefix("s3://").unwrap_or(raw).trim_matches('/');
    let (bucket, prefix) = raw.split_once('/').unwrap_or((raw, ""));
    if bucket.is_empty() {
        return Err(AppErr::new(format!("{ENV_BUCKET_PATH} has no bucket name")));
    }
    Ok((bucket.to_string(), prefix.trim_matches('/').to_string()))
}

async fn s3() -> Result<&'static S3Target, AppErr> {
    S3.get_or_try_init(|| async {
        let (bucket, prefix) = split_bucket_path(&AppEnv::get::<String>(ENV_BUCKET_PATH)?)?;
        // Fail early with a clear message; the SDK chain below reads the same variables.
        for name in [ENV_AWS_ACCESS_KEY_ID, ENV_AWS_SECRET_ACCESS_KEY, ENV_AWS_REGION] {
            AppEnv::get::<String>(name)?;
        }
        // Standard AWS env chain (also honours AWS_SESSION_TOKEN and AWS_ENDPOINT_URL).
        let config = aws_config::from_env().load().await;
        // MinIO / LocalStack endpoints need path-style addressing; real AWS keeps the default.
        let s3_config = aws_sdk_s3::config::Builder::from(&config)
            .force_path_style(std::env::var_os("AWS_ENDPOINT_URL").is_some())
            .build();
        Ok(S3Target {
            client: Client::from_conf(s3_config),
            bucket,
            prefix,
        })
    })
    .await
}

/// Keeps only the base name, so clients cannot write outside the project directory.
fn clean_file_name(raw: &str) -> Result<String, AppErr> {
    let name = raw.rsplit(['/', '\\']).next().unwrap_or("").trim();
    if name.is_empty() || name == "." || name == ".." || name.chars().any(char::is_control) {
        return Err(AppErr::with_http_status("Invalid file name", 400));
    }
    if name.chars().count() > MAX_FILE_NAME_CHARS {
        return Err(AppErr::with_http_status(
            format!("File name must be at most {MAX_FILE_NAME_CHARS} characters"),
            400,
        ));
    }
    Ok(name.to_string())
}

/// One path segment only, so it cannot escape the project directory.
fn clean_directory(raw: &str) -> Result<String, AppErr> {
    let dir = raw.trim();
    let valid = !dir.is_empty()
        && dir.chars().count() <= MAX_DIRECTORY_CHARS
        && dir
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if !valid {
        return Err(AppErr::with_http_status(
            format!(
                "Invalid directory: use 1-{MAX_DIRECTORY_CHARS} letters, digits, '-' or '_'"
            ),
            400,
        ));
    }
    Ok(dir.to_string())
}

fn object_key(prefix: &str, project_directory: &str, directory: &str, file_name: &str) -> String {
    [prefix, project_directory.trim().trim_matches('/'), directory, file_name]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("/")
}

fn multipart_err(err: MultipartError) -> AppErr {
    AppErr::with_http_status(err.body_text(), err.status().as_u16() as i32)
}

struct Upload {
    file_name: String,
    content_type: Option<String>,
    bytes: Vec<u8>,
}

#[derive(Serialize)]
struct Uploaded {
    project_id: i32,
    directory: String,
    key: String,
    size: usize,
    /// True when a file with the same (Unicode-equivalent) name already existed and was kept.
    skipped: bool,
    remap: UpsiderReceiptRemapResult,
}

/// Same name once normalized, e.g. macOS NFD `ガ` (`カ` + U+3099) and Windows NFC `ガ`.
fn same_file_name(a: &str, b: &str) -> bool {
    a.nfc().eq(b.nfc())
}

fn is_precondition_failed<E>(err: &SdkError<E, HttpResponse>) -> bool {
    err.raw_response()
        .is_some_and(|res| res.status().as_u16() == StatusCode::PRECONDITION_FAILED.as_u16())
}

/// multipart/form-data with text field `project_id` and file field `file`.
/// Existing files are never deleted or overwritten: a name already in the project's
/// credit-receipt directory (compared after NFC normalization) is skipped.
/// Receipt links in `tbl_upsider` are remapped afterwards in either case.
async fn s3_file_upload_credit_receipts(
    State(state): State<Arc<AppState>>,
    mut multipart: Multipart,
) -> Result<(StatusCode, Json<Uploaded>), AppErr> {
    let mut project_id: Option<i32> = None;
    let directory: String = CREDIT_RECEIPTS_DIR.to_string();
    let mut upload: Option<Upload> = None;

    while let Some(field) = multipart.next_field().await.map_err(multipart_err)? {
        match field.name() {
            Some("project_id") => {
                let raw = field.text().await.map_err(multipart_err)?;
                project_id = Some(
                    raw.trim()
                        .parse()
                        .map_err(|_| AppErr::with_http_status("Invalid project_id", 400))?,
                );
            }
            Some("file") => {
                let file_name = clean_file_name(field.file_name().unwrap_or(""))?;
                let content_type = field.content_type().map(str::to_string);
                let bytes = field.bytes().await.map_err(multipart_err)?;
                if bytes.len() > MAX_FILE_BYTES {
                    return Err(AppErr::with_http_status("File too large (max 10 MB)", 413));
                }
                upload = Some(Upload {
                    file_name,
                    content_type,
                    bytes: bytes.to_vec(),
                });
            }
            _ => {}
        }
    }

    let project_id = project_id
        .filter(|id| *id > 0)
        .ok_or_else(|| AppErr::with_http_status("Invalid or missing project_id", 400))?;
    let upload = upload.ok_or_else(|| AppErr::with_http_status("Missing file", 400))?;

    let project_directory = project_directory(&state, project_id).await?;
    let mut file_names: Vec<String> = list_credit_receipt_files(&state, project_id)
        .await?
        .files
        .into_iter()
        .map(|file| file.file_name)
        .collect();

    let s3 = s3().await?;
    let size = upload.bytes.len();
    let existing = file_names
        .iter()
        .find(|name| same_file_name(name, &upload.file_name))
        .cloned();
    let (key, skipped) = match existing {
        Some(existing) => {
            let key = object_key(&s3.prefix, &project_directory, &directory, &existing);
            debug!("Skipped upload; s3://{}/{key} already exists", s3.bucket);
            (key, true)
        }
        None => {
            let key = object_key(&s3.prefix, &project_directory, &directory, &upload.file_name);
            // If-None-Match keeps a concurrent upload of the same key from being overwritten.
            let put = s3
                .client
                .put_object()
                .bucket(&s3.bucket)
                .key(&key)
                .if_none_match("*")
                .set_content_type(upload.content_type)
                .body(ByteStream::from(upload.bytes))
                .send()
                .await;
            let skipped = match put {
                Ok(_) => false,
                Err(err) if is_precondition_failed(&err) => true,
                Err(err) => {
                    return Err(AppErr::new(format!(
                        "S3 put s3://{}/{key} failed: {}",
                        s3.bucket,
                        aws_sdk_s3::error::DisplayErrorContext(err)
                    )));
                }
            };
            if skipped {
                debug!("Skipped upload; s3://{}/{key} already exists", s3.bucket);
            } else {
                debug!("Uploaded {size} bytes to s3://{}/{key}", s3.bucket);
                file_names.push(upload.file_name);
            }
            (key, skipped)
        }
    };

    let remap = UpsiderRepo::new(state.pool().await?)
        .remap_receipts(project_id, file_names)
        .await?;

    Ok((
        if skipped { StatusCode::OK } else { StatusCode::CREATED },
        Json(Uploaded {
            project_id,
            directory,
            key,
            size,
            skipped,
            remap,
        }),
    ))
}

fn valid_project_id(project_id: i32) -> Result<i32, AppErr> {
    if project_id <= 0 {
        return Err(AppErr::with_http_status("Invalid project_id", 400));
    }
    Ok(project_id)
}

async fn project_directory(state: &AppState, project_id: i32) -> Result<String, AppErr> {
    let project_id = valid_project_id(project_id)?;
    Ok(ProjectRepo::new(state.pool().await?)
        .fetch_by_id(project_id)
        .await?
        .ok_or_else(|| AppErr::with_http_status("Project not found", 404))?
        .project_directory)
}


async fn s3_file_list_credit_receipts(
    State(state): State<Arc<AppState>>,
    Path(project_id): Path<i32>,
) -> Result<Json<FileList>, AppErr> {
    Ok(Json(list_credit_receipt_files(&state, project_id).await?))
}

pub(super) async fn list_credit_receipt_files(
    state: &AppState,
    project_id: i32,
) -> Result<FileList, AppErr> {
    list_project_files(state, project_id, CREDIT_RECEIPTS_DIR).await
}

async fn s3_file_list_cash_receipts(
    State(state): State<Arc<AppState>>,
    Path(project_id): Path<i32>,
) -> Result<Json<FileList>, AppErr> {
    Ok(Json(list_project_files(&state, project_id, CASH_RECEIPTS_DIR).await?))
}


/// Lists every direct child of a receipt directory in the project's S3 prefix.
async fn list_project_files(
    state: &AppState,
    project_id: i32,
    directory: &str,
) -> Result<FileList, AppErr> {
    let project_directory = project_directory(state, project_id).await?;
    if project_directory.trim().trim_matches('/').is_empty() {
        return Err(AppErr::new(format!("Project {project_id} has no S3 directory")));
    }
    let s3 = s3().await?;
    let dir_prefix = format!(
        "{}/",
        object_key(&s3.prefix, &project_directory, directory, "")
    );

    let mut files = Vec::new();
    let mut pages = s3
        .client
        .list_objects_v2()
        .bucket(&s3.bucket)
        .prefix(&dir_prefix)
        // Only direct children; uploads never create nested keys.
        .delimiter("/")
        .into_paginator()
        .send();
    while let Some(page) = pages.next().await {
        let page = page.map_err(|err| {
            AppErr::new(format!(
                "S3 list s3://{}/{dir_prefix} failed: {}",
                s3.bucket,
                aws_sdk_s3::error::DisplayErrorContext(err)
            ))
        })?;
        for object in page.contents() {
            let Some(key) = object.key() else { continue };
            let file_name = key.strip_prefix(&dir_prefix).unwrap_or(key);
            if file_name.is_empty() {
                continue;
            }
            files.push(StoredFile {
                file_name: file_name.to_string(),
                key: key.to_string(),
                size: object.size().unwrap_or(0),
                last_modified: object.last_modified().map(|t| t.to_string()),
            });
        }
    }

    Ok(FileList { project_id, files })
}

async fn s3_file_delete_credit_file(
    State(state): State<Arc<AppState>>,
    Json(req): Json<DeleteFile>,
) -> Result<Json<DeleteFile>, AppErr> {
    let directory = CREDIT_RECEIPTS_DIR;
    let file_name = clean_file_name(&req.file_name)?;
    if file_name != req.file_name.trim() {
        return Err(AppErr::with_http_status("Invalid file name", 400));
    }
    let project_directory = project_directory(&state, req.project_id).await?;
    let s3 = s3().await?;
    let key = object_key(&s3.prefix, &project_directory, &directory, &file_name);

    // S3 deletes succeed even for missing keys, so check first to report 404.
    match s3.client.head_object().bucket(&s3.bucket).key(&key).send().await {
        Ok(_) => {}
        Err(err) if err.as_service_error().is_some_and(|e| e.is_not_found()) => {
            return Err(AppErr::with_http_status("File not found", 404));
        }
        Err(err) => {
            return Err(AppErr::new(format!(
                "S3 head s3://{}/{key} failed: {}",
                s3.bucket,
                aws_sdk_s3::error::DisplayErrorContext(err)
            )));
        }
    }

    s3.client
        .delete_object()
        .bucket(&s3.bucket)
        .key(&key)
        .send()
        .await
        .map_err(|err| {
            AppErr::new(format!(
                "S3 delete s3://{}/{key} failed: {}",
                s3.bucket,
                aws_sdk_s3::error::DisplayErrorContext(err)
            ))
        })?;
    debug!("Deleted s3://{}/{key}", s3.bucket);

    Ok(Json(DeleteFile {
        project_id: req.project_id,
        file_name: key,
    }))
}

/// Bare file name only, rejecting anything `clean_file_name` would have to strip.
fn exact_file_name(raw: &str) -> Result<String, AppErr> {
    let file_name = clean_file_name(raw)?;
    if file_name != raw {
        return Err(AppErr::with_http_status("Invalid file name", 400));
    }
    Ok(file_name)
}

async fn credit_receipt_key(state: &AppState, project_id: i32, file_name: &str) -> Result<String, AppErr> {
    let project_directory = project_directory(state, project_id).await?;
    if project_directory.trim().trim_matches('/').is_empty() {
        return Err(AppErr::new(format!("Project {project_id} has no S3 directory")));
    }
    Ok(object_key(&s3().await?.prefix, &project_directory, CREDIT_RECEIPTS_DIR, file_name))
}

/// GET /accounting/s3/receipts/file/{project_id}/{file_name}: the receipt's raw bytes.
/// The `ETag` header is what `/s3/receipts/replace` expects back.
async fn s3_file_download_credit_receipt(
    State(state): State<Arc<AppState>>,
    Path((project_id, file_name)): Path<(i32, String)>,
) -> Result<Response, AppErr> {
    let file_name = exact_file_name(&file_name)?;
    let key = credit_receipt_key(&state, project_id, &file_name).await?;
    let s3 = s3().await?;
    let object = match s3.client.get_object().bucket(&s3.bucket).key(&key).send().await {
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
    let content_type = object
        .content_type()
        .unwrap_or("application/octet-stream")
        .to_string();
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
struct Replaced {
    project_id: i32,
    key: String,
    size: usize,
    etag: Option<String>,
}

/// multipart/form-data with text fields `project_id` and `etag` and file field `file`.
/// Overwrites an existing credit receipt only while its ETag still equals `etag`, so an edit
/// based on an older download cannot overwrite a newer one. The name is unchanged, so no remap.
async fn s3_file_replace_credit_receipt(
    State(state): State<Arc<AppState>>,
    mut multipart: Multipart,
) -> Result<Json<Replaced>, AppErr> {
    let mut project_id: Option<i32> = None;
    let mut etag: Option<String> = None;
    let mut upload: Option<Upload> = None;

    while let Some(field) = multipart.next_field().await.map_err(multipart_err)? {
        match field.name() {
            Some("project_id") => {
                let raw = field.text().await.map_err(multipart_err)?;
                project_id = Some(
                    raw.trim()
                        .parse()
                        .map_err(|_| AppErr::with_http_status("Invalid project_id", 400))?,
                );
            }
            Some("etag") => etag = Some(field.text().await.map_err(multipart_err)?.trim().to_string()),
            Some("file") => {
                let file_name = exact_file_name(field.file_name().unwrap_or(""))?;
                let content_type = field.content_type().map(str::to_string);
                let bytes = field.bytes().await.map_err(multipart_err)?;
                if bytes.len() > MAX_FILE_BYTES {
                    return Err(AppErr::with_http_status("File too large (max 10 MB)", 413));
                }
                upload = Some(Upload {
                    file_name,
                    content_type,
                    bytes: bytes.to_vec(),
                });
            }
            _ => {}
        }
    }

    let project_id = project_id
        .filter(|id| *id > 0)
        .ok_or_else(|| AppErr::with_http_status("Invalid or missing project_id", 400))?;
    let etag = etag
        .filter(|etag| !etag.is_empty())
        .ok_or_else(|| AppErr::with_http_status("Missing etag", 400))?;
    let upload = upload.ok_or_else(|| AppErr::with_http_status("Missing file", 400))?;

    let key = credit_receipt_key(&state, project_id, &upload.file_name).await?;
    let s3 = s3().await?;
    let size = upload.bytes.len();
    let put = s3
        .client
        .put_object()
        .bucket(&s3.bucket)
        .key(&key)
        .if_match(&etag)
        .set_content_type(upload.content_type)
        .body(ByteStream::from(upload.bytes))
        .send()
        .await;
    let output = match put {
        Ok(output) => output,
        Err(err) if is_precondition_failed(&err) => {
            return Err(AppErr::with_http_status(
                "The file was changed or deleted after it was opened",
                409,
            ));
        }
        Err(err) if err.raw_response().is_some_and(|res| res.status().as_u16() == 404) => {
            return Err(AppErr::with_http_status("File not found", 404));
        }
        Err(err) => {
            return Err(AppErr::new(format!(
                "S3 put s3://{}/{key} failed: {}",
                s3.bucket,
                aws_sdk_s3::error::DisplayErrorContext(err)
            )));
        }
    };
    debug!("Replaced {size} bytes at s3://{}/{key}", s3.bucket);

    Ok(Json(Replaced {
        project_id,
        key,
        size,
        etag: output.e_tag().map(str::to_string),
    }))
}

pub fn route() -> Router<Arc<AppState>> {
    Router::new()
        .route("/s3/receipts/upload", post(s3_file_upload_credit_receipts))
        .route("/s3/receipts/replace", post(s3_file_replace_credit_receipt))
        .route("/s3/receipts/file/{project_id}/{file_name}", get(s3_file_download_credit_receipt))
        .route("/s3/receipts/list/{project_id}", get(s3_file_list_credit_receipts))
        .route("/s3/receipts/delete", post(s3_file_delete_credit_file))
        .route("/s3/cash/list/{project_id}", get(s3_file_list_cash_receipts))
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .with_policy::<AccountantsTokenPolicy>()
}

#[cfg(test)]
mod tests {
    use super::same_file_name;

    #[test]
    fn file_names_match_across_unicode_normalization_forms() {
        assert!(same_file_name("カード__ガス.jpg", "カード__カ\u{3099}ス.jpg"));
        assert!(!same_file_name("a.jpg", "A.jpg"));
    }
}
