use std::{sync::Arc, time::Instant};

use axum::{
    extract::{MatchedPath, Request, State},
    middleware::{self, Next},
    response::Response,
    routing::get,
    Json, Router,
};
use serde_json::{json, Value};
use tracing::info;

use crate::help::{err::json_errors, state::AppState};

async fn index(State(state): State<Arc<AppState>>) -> Json<Value> {
    Json(json!({ "app": state.to_string() }))
}
async fn health(State(state): State<Arc<AppState>>) -> Json<Value> {
    Json(json!({ "status": "ok", "app": state.to_string() }))
}

/// Logs each response, including rejections, using the route pattern instead of the request URL.
async fn log_request(req: Request, next: Next) -> Response {
    let start = Instant::now();
    let method = req.method().clone();
    let route = req.extensions().get::<MatchedPath>().cloned();
    let response = next.run(req).await;
    info!(
        target: "http_access",
        method = %method,
        route = route.as_ref().map_or("<unmatched>", MatchedPath::as_str),
        status = response.status().as_u16(),
        latency_ms = start.elapsed().as_millis(),
        "HTTP request"
    );
    response
}

pub fn route(route: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    route
    .route("/", get(index))
    .route("/health", get(health))
    .nest(
        "/accounting",
        super::upsider_nakusu_map_api::route()
            .merge(super::project_api::route())
            .merge(super::s3_account_api::route())
            .merge(super::cash_file_api::route())
            .merge(super::mail_api::route())
            .merge(super::shop_rules_api::route())
            .merge(super::account_api::route())
            .merge(super::upsider_api::route())
            .merge(super::nakusu_api::route()),
    )
    // Last so it also wraps the 404 fallback and every nested router.
    .layer(middleware::from_fn(json_errors))
    // Outermost, so the logged status is what the client actually receives.
    .layer(middleware::from_fn(log_request))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::StatusCode};
    use std::{
        io::{self, Write},
        sync::Mutex,
    };
    use tower::ServiceExt;

    #[derive(Clone, Default)]
    struct LogWriter(Arc<Mutex<Vec<u8>>>);

    impl Write for LogWriter {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().write(buf)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[tokio::test]
    async fn log_request_covers_success_and_rejections() {
        let output = LogWriter::default();
        let writer = output.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(move || writer.clone())
            .finish();
        let _guard = tracing::subscriber::set_default(subscriber);
        let app = route(Router::new()).with_state(Arc::new(AppState::new()));

        let cases = [
            (
                "GET",
                "/health?token=query-secret",
                "/health",
                StatusCode::OK,
            ),
            (
                "GET",
                "/accounting/project/details/123",
                "/accounting/project/details/{project_id}",
                StatusCode::UNAUTHORIZED,
            ),
            ("GET", "/missing", "<unmatched>", StatusCode::NOT_FOUND),
            ("POST", "/health", "/health", StatusCode::METHOD_NOT_ALLOWED),
        ];
        for (method, uri, _, status) in cases {
            let request = Request::builder()
                .method(method)
                .uri(uri)
                .header("x-private", "header-secret")
                .body(Body::from("body-secret"))
                .unwrap();
            let response = app.clone().oneshot(request).await.unwrap();
            assert_eq!(response.status(), status);
        }

        let output = output.0.lock().unwrap();
        let log = std::str::from_utf8(&output).unwrap();
        assert_eq!(log.lines().count(), cases.len(), "{log}");
        for (line, (method, _, route, status)) in log.lines().zip(cases) {
            assert!(line.contains("INFO http_access:"), "{line}");
            assert!(line.contains(&format!("method={method}")), "{line}");
            assert!(line.contains(&format!("route=\"{route}\"")), "{line}");
            assert!(line.contains(&format!("status={}", status.as_u16())), "{line}");
        }
        assert!(!log.contains("secret"), "{log}");
    }
}
