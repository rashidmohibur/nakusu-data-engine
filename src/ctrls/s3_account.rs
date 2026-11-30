use std::sync::Arc;

use aws_sdk_s3::{Client, primitives::ByteStream};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Multipart, Query, State, multipart::MultipartError},
    http::StatusCode,
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use tokio::sync::OnceCell;
use tracing::debug;

use crate::{
    db_models::project::ProjectRepo,
    help::{
        auth::{AccountTokenPolicy, RouterAuthExt},
        env::AppEnv,
        err::AppErr,
        names::{
            ENV_AWS_ACCESS_KEY_ID, ENV_AWS_REGION, ENV_AWS_SECRET_ACCESS_KEY, ENV_BUCKET_PATH,
        },
        state::AppState,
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

/// Base directory inside a project, e.g. `receipts`, `direct-pay-receipts`, `suica`.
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
}

/// multipart/form-data with text fields `project_id`, `directory` and file field `file`.
async fn upload(
    State(state): State<Arc<AppState>>,
    mut multipart: Multipart,
) -> Result<(StatusCode, Json<Uploaded>), AppErr> {
    let mut project_id: Option<i32> = None;
    let mut directory: Option<String> = None;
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
            Some("directory") => {
                directory = Some(clean_directory(&field.text().await.map_err(multipart_err)?)?);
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
    let directory =
        directory.ok_or_else(|| AppErr::with_http_status("Missing directory", 400))?;
    let upload = upload.ok_or_else(|| AppErr::with_http_status("Missing file", 400))?;

    let project_directory = project_directory(&state, project_id).await?;

    let s3 = s3().await?;
    let key = object_key(&s3.prefix, &project_directory, &directory, &upload.file_name);
    let size = upload.bytes.len();
    s3.client
        .put_object()
        .bucket(&s3.bucket)
        .key(&key)
        .set_content_type(upload.content_type)
        .body(ByteStream::from(upload.bytes))
        .send()
        .await
        .map_err(|err| {
            AppErr::new(format!(
                "S3 put s3://{}/{key} failed: {}",
                s3.bucket,
                aws_sdk_s3::error::DisplayErrorContext(err)
            ))
        })?;
    debug!("Uploaded {size} bytes to s3://{}/{key}", s3.bucket);

    Ok((
        StatusCode::CREATED,
        Json(Uploaded {
            project_id,
            directory,
            key,
            size,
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
    Ok(ProjectRepo::new(state.pool().await?)
        .fetch_by_id(valid_project_id(project_id)?)
        .await?
        .ok_or_else(|| AppErr::with_http_status("Project not found", 404))?
        .data
        .project_directory)
}

#[derive(Deserialize)]
struct ListQuery {
    project_id: i32,
    directory: String,
}

#[derive(Serialize)]
struct StoredFile {
    file_name: String,
    key: String,
    size: i64,
    last_modified: Option<String>,
}

#[derive(Serialize)]
struct FileList {
    project_id: i32,
    directory: String,
    files: Vec<StoredFile>,
}

/// `GET /account/s3/list?project_id=1&directory=receipts`: every file in that directory.
async fn list(
    State(state): State<Arc<AppState>>,
    Query(query): Query<ListQuery>,
) -> Result<Json<FileList>, AppErr> {
    let directory = clean_directory(&query.directory)?;
    let project_directory = project_directory(&state, query.project_id).await?;
    let s3 = s3().await?;
    let dir_prefix = format!(
        "{}/",
        object_key(&s3.prefix, &project_directory, &directory, "")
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

    Ok(Json(FileList {
        project_id: query.project_id,
        directory,
        files,
    }))
}

#[derive(Deserialize)]
struct DeleteFile {
    project_id: i32,
    directory: String,
    file_name: String,
}

#[derive(Serialize)]
struct Deleted {
    project_id: i32,
    directory: String,
    key: String,
}

/// `POST /account/s3/delete` with JSON
/// `{"project_id": 1, "directory": "receipts", "file_name": "a.pdf"}`.
async fn delete(
    State(state): State<Arc<AppState>>,
    Json(req): Json<DeleteFile>,
) -> Result<Json<Deleted>, AppErr> {
    let directory = clean_directory(&req.directory)?;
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

    Ok(Json(Deleted {
        project_id: req.project_id,
        directory,
        key,
    }))
}

pub fn route() -> Router<Arc<AppState>> {
    Router::new()
        .route("/s3/upload", post(upload))
        .route("/s3/list", get(list))
        .route("/s3/delete", post(delete))
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .with_policy::<AccountTokenPolicy>()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request};
    use tower::ServiceExt;

    #[test]
    fn bucket_path_splits_bucket_and_prefix() {
        assert_eq!(split_bucket_path("b").unwrap(), ("b".into(), "".into()));
        assert_eq!(
            split_bucket_path("/b/x/y/").unwrap(),
            ("b".into(), "x/y".into())
        );
        assert_eq!(
            split_bucket_path("s3://b/x").unwrap(),
            ("b".into(), "x".into())
        );
        assert!(split_bucket_path(" / ").is_err());
    }

    #[test]
    fn file_name_is_reduced_to_base_name() {
        assert_eq!(clean_file_name("../../etc/passwd").unwrap(), "passwd");
        assert_eq!(clean_file_name("C:\\tmp\\a.pdf").unwrap(), "a.pdf");
        assert!(clean_file_name("dir/..").is_err());
        assert!(clean_file_name("").is_err());
        assert!(clean_file_name("a\nb").is_err());
    }

    #[test]
    fn object_key_joins_non_empty_parts() {
        assert_eq!(
            object_key("", "/2026-10/", "suica", "a.pdf"),
            "2026-10/suica/a.pdf"
        );
        assert_eq!(
            object_key("in", "2026-10", "receipts", ""),
            "in/2026-10/receipts"
        );
    }

    #[test]
    fn directory_is_a_single_safe_segment() {
        for ok in ["receipts", "direct-pay-receipts", "suica", " suica_2 "] {
            assert!(clean_directory(ok).is_ok(), "{ok}");
        }
        for bad in ["", "..", "a/b", "../x", "a b", "a.b", &"x".repeat(65)] {
            assert!(clean_directory(bad).is_err(), "{bad}");
        }
    }

    #[tokio::test]
    async fn s3_routes_require_account_authentication() {
        for (method, uri) in [
            ("POST", "/account/s3/upload"),
            ("GET", "/account/s3/list?project_id=1&directory=receipts"),
            ("POST", "/account/s3/delete"),
        ] {
            let app =
                crate::ctrls::index::route(Router::new()).with_state(Arc::new(AppState::new()));
            let request = Request::builder()
                .method(method)
                .uri(uri)
                .body(Body::empty())
                .unwrap();
            let response = app.oneshot(request).await.unwrap();
            assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{method} {uri}");
        }
    }
}
