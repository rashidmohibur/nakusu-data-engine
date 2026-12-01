//! Route-level bearer token policies.
//!
//! Each controller decides its own policy by layering its router:
//!
//! ```ignore
//! Router::new()
//!     .route("/", get(list))
//!     .with_policy::<AccountingPolicy>()
//! ```
//!
//! Routers that never call `with_policy` stay public (e.g. `/`, `/health`).
//! Handlers behind a policy can take `BearerClaims` as an extractor.

use axum::{
    extract::{FromRequestParts, Request},
    http::{header::AUTHORIZATION, request::Parts, HeaderMap, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    Router,
};

use crate::help::{err::AppErr, names::ENV_ACCOUNT_API_TOKEN};

#[derive(Debug)]
pub struct AuthError {
    status: StatusCode,
    msg: &'static str,
}

impl AuthError {
    pub fn unauthorized(msg: &'static str) -> Self {
        Self { status: StatusCode::UNAUTHORIZED, msg }
    }

    pub fn forbidden(msg: &'static str) -> Self {
        Self { status: StatusCode::FORBIDDEN, msg }
    }
}

impl IntoResponse for AuthError {
    fn into_response(self) -> Response {
        AppErr::with_http_status(self.msg, i32::from(self.status.as_u16())).into_response()
    }
}

#[derive(Debug, Clone)]
pub struct BearerClaims {
    pub subject: String,
    pub scopes: Vec<String>,
}

impl BearerClaims {
    pub fn has_scope(&self, scope: &str) -> bool {
        self.scopes.iter().any(|s| s == scope)
    }
}

pub fn extract_bearer_token(headers: &HeaderMap) -> Result<&str, AuthError> {
    let header_val = headers
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .ok_or(AuthError::unauthorized("Missing Authorization header"))?;

    let token = header_val
        .strip_prefix("Bearer ")
        .ok_or(AuthError::unauthorized("Invalid Bearer token format"))?
        .trim();

    if token.is_empty() {
        return Err(AuthError::unauthorized("Empty Bearer token"));
    }
    Ok(token)
}

/// Single place to plug in real token verification (JWT, introspection, ...).
///
/// Until that exists, release builds reject every token. Debug builds accept
/// `<subject>:<scope>,<scope>` so protected routes can be exercised locally.
pub fn decode_token(token: &str) -> Result<BearerClaims, AuthError> {
    #[cfg(debug_assertions)]
    {
        if let Some((subject, scopes)) = token.split_once(':') {
            if !subject.is_empty() {
                return Ok(BearerClaims {
                    subject: subject.to_string(),
                    scopes: scopes
                        .split(',')
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .collect(),
                });
            }
        }
        Err(AuthError::unauthorized("Invalid token"))
    }
    #[cfg(not(debug_assertions))]
    {
        let _ = token;
        Err(AuthError::unauthorized("Token verification not configured"))
    }
}

/// A policy decides whether a bearer token may access a group of routes.
///
/// Most policies only need `REQUIRED_SCOPES`; override `authorize` or
/// `validate` for custom rules or a different verification method.
pub trait TokenPolicy: Send + Sync + 'static {
    const REQUIRED_SCOPES: &'static [&'static str] = &[];

    fn authorize(claims: &BearerClaims) -> Result<(), AuthError> {
        if Self::REQUIRED_SCOPES.iter().all(|s| claims.has_scope(s)) {
            Ok(())
        } else {
            Err(AuthError::forbidden("Insufficient scope"))
        }
    }

    fn validate(token: &str) -> Result<BearerClaims, AuthError> {
        let claims = decode_token(token)?;
        Self::authorize(&claims)?;
        Ok(claims)
    }
}

async fn require_policy<P: TokenPolicy>(mut req: Request, next: Next) -> Result<Response, AuthError> {
    let claims = P::validate(extract_bearer_token(req.headers())?)?;
    req.extensions_mut().insert(claims);
    Ok(next.run(req).await)
}

pub trait RouterAuthExt {
    /// Guards every route registered on this router so far with policy `P`.
    fn with_policy<P: TokenPolicy>(self) -> Self;
}

impl<S> RouterAuthExt for Router<S>
where
    S: Clone + Send + Sync + 'static,
{
    fn with_policy<P: TokenPolicy>(self) -> Self {
        self.route_layer(middleware::from_fn(require_policy::<P>))
    }
}

/// Claims set by `with_policy`. Rejects with 401 if the route is not guarded.
impl<S: Send + Sync> FromRequestParts<S> for BearerClaims {
    type Rejection = AuthError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        parts
            .extensions
            .get::<BearerClaims>()
            .cloned()
            .ok_or(AuthError::unauthorized("Missing credentials"))
    }
}

pub struct AccountingPolicy;

impl TokenPolicy for AccountingPolicy {
    const REQUIRED_SCOPES: &'static [&'static str] = &["accounting"];
}

#[allow(dead_code)]
pub struct UsersPolicy;

impl TokenPolicy for UsersPolicy {
    const REQUIRED_SCOPES: &'static [&'static str] = &["users"];
}

/// Shared-secret check for `/account`: the bearer token must equal
/// `ACCOUNT_API_TOKEN`. Fails closed if the variable is unset or empty.
pub struct AccountantsTokenPolicy;

impl TokenPolicy for AccountantsTokenPolicy {
    fn validate(token: &str) -> Result<BearerClaims, AuthError> {
        let expected = std::env::var(ENV_ACCOUNT_API_TOKEN).unwrap_or_default();
        if expected.is_empty() {
            return Err(AuthError::unauthorized("Token verification not configured"));
        }
        if !constant_time_eq(token.as_bytes(), expected.as_bytes()) {
            return Err(AuthError::unauthorized("Invalid token"));
        }
        Ok(BearerClaims { subject: "account".to_string(), scopes: Vec::new() })
    }
}

/// Avoids leaking how many leading bytes matched through response timing.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, routing::get};
    use tower::ServiceExt;

    async fn status(app: Router, path: &str, token: Option<&str>) -> StatusCode {
        let mut req = Request::builder().uri(path);
        if let Some(t) = token {
            req = req.header(AUTHORIZATION, format!("Bearer {t}"));
        }
        app.oneshot(req.body(Body::empty()).unwrap()).await.unwrap().status()
    }

    fn app() -> Router {
        Router::new()
            .route("/health", get(|| async { "ok" }))
            .nest(
                "/accounting",
                Router::new()
                    .route("/", get(|c: BearerClaims| async move { c.subject }))
                    .with_policy::<AccountingPolicy>(),
            )
            .nest(
                "/users",
                Router::new()
                    .route("/", get(|| async { "users" }))
                    .with_policy::<UsersPolicy>(),
            )
    }

    #[tokio::test]
    async fn public_route_needs_no_token() {
        assert_eq!(status(app(), "/health", None).await, StatusCode::OK);
    }

    #[tokio::test]
    async fn each_controller_enforces_its_own_policy() {
        assert_eq!(status(app(), "/accounting", None).await, StatusCode::UNAUTHORIZED);
        assert_eq!(status(app(), "/accounting", Some("bob:accounting")).await, StatusCode::OK);
        assert_eq!(status(app(), "/accounting", Some("bob:users")).await, StatusCode::FORBIDDEN);
        assert_eq!(status(app(), "/users", Some("bob:users")).await, StatusCode::OK);
        assert_eq!(status(app(), "/users", Some("bob:accounting")).await, StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn account_token_must_match_env_secret() {
        let app = || {
            Router::new()
                .route("/map", get(|| async { "ok" }))
                .with_policy::<AccountantsTokenPolicy>()
        };
        // Only this test touches ACCOUNT_API_TOKEN.
        unsafe { std::env::remove_var(ENV_ACCOUNT_API_TOKEN) };
        assert_eq!(status(app(), "/map", Some("")).await, StatusCode::UNAUTHORIZED);

        unsafe { std::env::set_var(ENV_ACCOUNT_API_TOKEN, "s3cret") };
        assert_eq!(status(app(), "/map", None).await, StatusCode::UNAUTHORIZED);
        assert_eq!(status(app(), "/map", Some("s3cre")).await, StatusCode::UNAUTHORIZED);
        assert_eq!(status(app(), "/map", Some("s3cret!")).await, StatusCode::UNAUTHORIZED);
        assert_eq!(status(app(), "/map", Some("s3cret")).await, StatusCode::OK);
    }
}
