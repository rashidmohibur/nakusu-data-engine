mod ctrls;
mod help;
mod db_models;
mod models;

use std::sync::Arc;
use axum::Router;
use tracing::info;
use tracing_subscriber::{prelude::*, EnvFilter};
use crate::help::{err::AppErr, names::{get_host, validate_env_state}, state::AppState};

#[tokio::main]
async fn main() -> Result<(), AppErr> {
    
    tracing_subscriber::registry()
        .with(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .with(tracing_subscriber::fmt::layer())
        .init();
    validate_env_state()?;
    let state = Arc::new(AppState::new());
    let app = ctrls::index::route(Router::new());
    let app = app.with_state(state);
    let host= get_host()?;
    let listener = tokio::net::TcpListener::bind(&host)
        .await
        .unwrap();

    info!("Listening on {host}");
    axum::serve(listener, app).await.unwrap();
    Ok(())
}
