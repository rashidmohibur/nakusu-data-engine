use std::env;
use std::error::Error;
use std::fmt;
use std::num::ParseIntError;

use axum::{
    body::to_bytes,
    extract::Request,
    http::{
        header::{CONTENT_LENGTH, CONTENT_TYPE},
        StatusCode,
    },
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;

#[derive(Debug)]
pub struct AppErr {
    http_status: i32,
    msg: String,
}

impl AppErr {
    pub fn new(msg: impl Into<String>) -> Self {
        Self {
            http_status: 500,
            msg: msg.into(),
        }
    }

    pub fn with_http_status(msg: impl Into<String>, http_status: i32) -> Self {
        Self {
            http_status,
            msg: msg.into(),
        }
    }
}

impl fmt::Display for AppErr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.msg)
    }
}

impl Error for AppErr {}

impl AppErr {
    fn status(&self) -> StatusCode {
        u16::try_from(self.http_status)
            .ok()
            .and_then(|s| StatusCode::from_u16(s).ok())
            .unwrap_or(StatusCode::INTERNAL_SERVER_ERROR)
    }
}

/// Every error leaves as `{"http_status": <code>, "msg": "..."}` with the same
/// code on the HTTP status line. 5xx details stay in the log; the client only
/// gets a generic message.
impl IntoResponse for AppErr {
    fn into_response(self) -> Response {
        let status = self.status();
        let msg = if status.is_server_error() {
            tracing::error!(status = status.as_u16(), "{}", self.msg);
            "Internal server error".to_string()
        } else {
            self.msg
        };
        (status, Json(json!({ "http_status": status.as_u16(), "msg": msg }))).into_response()
    }
}

/// Bodies larger than this are not echoed back; the status reason is used instead.
const MAX_ERROR_BODY: usize = 64 * 1024;

/// Router-wide layer that rewrites non-JSON error responses produced outside
/// our handlers (extractor rejections, 404, 405, ...) into the `AppErr` shape,
/// keeping the original status and headers such as `Allow`.
pub async fn json_errors(req: Request, next: Next) -> Response {
    let res = next.run(req).await;
    let status = res.status();
    let is_json = res
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("application/json"));
    if !(status.is_client_error() || status.is_server_error()) || is_json {
        return res;
    }

    let (mut parts, body) = res.into_parts();
    let text = to_bytes(body, MAX_ERROR_BODY)
        .await
        .map(|b| String::from_utf8_lossy(&b).trim().to_string())
        .unwrap_or_default();
    let msg = if text.is_empty() {
        status.canonical_reason().unwrap_or("Error").to_string()
    } else {
        text
    };

    let fresh = AppErr::with_http_status(msg, i32::from(status.as_u16())).into_response();
    let (fresh_parts, fresh_body) = fresh.into_parts();
    parts.headers.remove(CONTENT_LENGTH);
    parts.headers.insert(CONTENT_TYPE, fresh_parts.headers[CONTENT_TYPE].clone());
    Response::from_parts(parts, fresh_body)
}

impl From<sqlx::Error> for AppErr {
    fn from(value: sqlx::Error) -> Self {
        if let sqlx::Error::Database(db) = &value
            && db.is_unique_violation()
        {
            return Self::with_http_status(format!("[DB ERROR]: {}", db.message()), 409);
        }
        Self::new(format!("[DB ERROR]: {value}"))
    }
}

impl From<env::VarError> for AppErr {
    fn from(value: env::VarError) -> Self {
        Self::new(format!("[ENV ERROR]: {value}"))
    }
}

impl From<ParseIntError> for AppErr {
    fn from(value: ParseIntError) -> Self {
        Self::new(format!("[PARSE ERROR]: {value}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::help::auth::{AccountingPolicy, RouterAuthExt};
    use axum::{
        body::Body,
        extract::Query,
        http::header::{ALLOW, AUTHORIZATION},
        middleware,
        routing::get,
        Router,
    };
    use serde::Deserialize;
    use serde_json::Value;
    use tower::ServiceExt;

    #[derive(Deserialize)]
    struct Q {
        #[allow(dead_code)]
        n: u32,
    }

    async fn call(req: axum::http::Request<Body>) -> (StatusCode, axum::http::HeaderMap, Value) {
        let app = Router::new()
            .route("/q", get(|Query(_): Query<Q>| async { "ok" }))
            .route("/boom", get(|| async { Err::<(), _>(AppErr::new("db password leaked")) }))
            .nest(
                "/secure",
                Router::new()
                    .route("/", get(|| async { "ok" }))
                    .with_policy::<AccountingPolicy>(),
            )
            .layer(middleware::from_fn(json_errors));
        let res = app.oneshot(req).await.unwrap();
        let (parts, body) = res.into_parts();
        let body = to_bytes(body, MAX_ERROR_BODY).await.unwrap();
        (parts.status, parts.headers, serde_json::from_slice(&body).unwrap())
    }

    fn get_req(uri: &str) -> axum::http::Request<Body> {
        axum::http::Request::get(uri).body(Body::empty()).unwrap()
    }

    #[tokio::test]
    async fn errors_are_json_with_matching_status() {
        let (s, _, b) = call(get_req("/secure")).await;
        assert_eq!(s, StatusCode::UNAUTHORIZED);
        assert_eq!(b, json!({ "http_status": 401, "msg": "Missing Authorization header" }));

        let mut req = get_req("/secure");
        req.headers_mut().insert(AUTHORIZATION, "Bearer bob:users".parse().unwrap());
        let (s, _, b) = call(req).await;
        assert_eq!((s, &b["http_status"]), (StatusCode::FORBIDDEN, &json!(403)));

        let (s, _, b) = call(get_req("/q?n=abc")).await;
        assert_eq!((s, &b["http_status"]), (StatusCode::BAD_REQUEST, &json!(400)));
        assert!(b["msg"].as_str().unwrap().contains("invalid digit"));

        let (s, _, b) = call(get_req("/nope")).await;
        assert_eq!(b, json!({ "http_status": 404, "msg": "Not Found" }));
        assert_eq!(s, StatusCode::NOT_FOUND);

        let (s, h, b) = call(axum::http::Request::post("/q").body(Body::empty()).unwrap()).await;
        assert_eq!((s, &b["http_status"]), (StatusCode::METHOD_NOT_ALLOWED, &json!(405)));
        assert!(h.contains_key(ALLOW), "original headers are kept");
        assert_eq!(h[CONTENT_TYPE], "application/json");

        let (s, _, b) = call(get_req("/boom")).await;
        assert_eq!(s, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(b, json!({ "http_status": 500, "msg": "Internal server error" }));
    }
}
