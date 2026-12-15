use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, post},
};
use nakusu_common::{ProjectDetailsResponse, project::{Project}};
use serde::Serialize;
use tracing::error;

use crate::{db_models::{project::ProjectRepo, upsider_nakusu_map::UpsiderNakusuMapRepo}, help::{auth::{AccountantsTokenPolicy, RouterAuthExt}, err::AppErr, state::AppState}};


#[derive(Serialize)]
struct ProjectId {
    project_id: i32,
}

fn validate_project(project: &Project) -> Result<(), AppErr> {
    if project.project_directory.trim().is_empty() {
        return Err(AppErr::with_http_status(
            "project_directory is required",
            400,
        ));
    }
    for (field, value, max) in [
        ("project_name", project.project_name.as_str(), 200),
        ("target_month", project.target_month.as_str(), 16),
        ("project_directory", project.project_directory.as_str(), 16),
    ] {
        if value.chars().count() > max {
            return Err(AppErr::with_http_status(
                format!("{field} must be at most {max} characters"),
                400,
            ));
        }
    }
    Ok(())
}

fn validate_id(id: i32) -> Result<(), AppErr> {
    if id <= 0 {
        return Err(AppErr::with_http_status("Invalid project_id", 400));
    }
    Ok(())
}

fn project_not_found() -> AppErr {
    AppErr::with_http_status("Project not found", 404)
}

async fn project_list(State(state): State<Arc<AppState>>) -> Result<Json<Vec<Project>>, AppErr> {
    let projects = ProjectRepo::new(state.pool().await?).fetch_all().await;
    let projects = match projects {
        Ok(projects) => projects,
        Err(e) => {
            error!("Error in Project List Generating {e}");
            return Err(e)
        }
    };
    Ok(Json(projects))
}



/// Project fields, its `status`, and every Upsider of the project with its matched Nakusus.
async fn project_details(
    State(state): State<Arc<AppState>>,
    Path(project_id): Path<i32>,
) -> Result<Json<ProjectDetailsResponse>, AppErr> {
    validate_id(project_id)?;
    let pool = state.pool().await?;
    let details = ProjectRepo::new(pool)
        .fetch_details(project_id)
        .await?
        .ok_or_else(project_not_found);
    let details = match details {
        Ok(details) => details,
        Err(e ) => {
            error!("Error in Project Details Generating {e}");
            return Err(e)
        }
    };
    let upsider_nakusu_map = UpsiderNakusuMapRepo::new(pool)
        .fetch_by_project_id(project_id)
        .await;
    let upsider_nakusu_map = match upsider_nakusu_map {
        Ok(upsider_nakusu_map) => upsider_nakusu_map,
        Err(e) => {
            error!("Error in creating Map {e}");
            return Err(e)
        }
    };
    Ok(Json(ProjectDetailsResponse {
        details,
        upsider_nakusu_map,
    }))
}

async fn project_basic(
    State(state): State<Arc<AppState>>,
    Path(project_id): Path<i32>,
) -> Result<Json<Project>, AppErr> {
    let api = ProjectRepo::new(state.pool().await?);
    let r = api.fetch_by_id(project_id).await;
    match r {
        Ok(r) => match r {
            Some(s) => Ok(Json(s)),
            None => {
                error!("project not found: {project_id}");
                return Err(project_not_found());
            }
        },
        Err(e) => {
            error!("Query execution failed: {e}");
            return Err(e);
        }
    }
}

async fn project_create(
    State(state): State<Arc<AppState>>,
    Json(project): Json<Project>,
) -> Result<(StatusCode, Json<ProjectId>), AppErr> {
    validate_project(&project)?;
    let project_id = ProjectRepo::new(state.pool().await?)
        .insert(&project)
        .await?;
    Ok((StatusCode::CREATED, Json(ProjectId { project_id })))
}

async fn project_update(
    State(state): State<Arc<AppState>>,
    Path(project_id): Path<i32>,
    Json(project): Json<Project>,
) -> Result<Json<ProjectId>, AppErr> {
    validate_id(project_id)?;
    validate_project(&project)?;
    if !ProjectRepo::new(state.pool().await?)
        .update(project_id, &project)
        .await?
    {
        return Err(project_not_found());
    }
    Ok(Json(ProjectId { project_id }))
}

async fn project_remove(
    State(state): State<Arc<AppState>>,
    Path(project_id): Path<i32>,
) -> Result<Json<ProjectId>, AppErr> {
    validate_id(project_id)?;
    if !ProjectRepo::new(state.pool().await?)
        .delete(project_id)
        .await?
    {
        return Err(project_not_found());
    }
    Ok(Json(ProjectId { project_id }))
}

/// Lists non-deleted projects and supports create, replace, and soft delete.
/// POST and PUT accept `project_close_date` as `YYYY-MM-DD`, `null`, or omitted.
pub fn route() -> Router<Arc<AppState>> {
    Router::new()
        .route("/project/list", get(project_list))
        .route("/project/details/{project_id}", get(project_details))
        .route("/project/basic/{project_id}", get(project_basic))
        .route("/project/create", post(project_create))
        .route("/project/update/{project_id}", post(project_update))
        .route("/project/delete/{project_id}", post(project_remove))
        .with_policy::<AccountantsTokenPolicy>()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::Body,
        http::{Method, Request},
    };
    use tower::ServiceExt;

    #[tokio::test]
    async fn project_routes_require_account_authentication() {
        let app = crate::ctrls::index_api::route(Router::new()).with_state(Arc::new(AppState::new()));
        for (method, path) in [
            (Method::GET, "/account/project/list"),
            (Method::GET, "/account/project/details/1"),
            (Method::POST, "/account/project/create"),
            (Method::POST, "/account/project/update/1"),
            (Method::POST, "/account/project/delete/1"),
        ] {
            let request = Request::builder()
                .method(method)
                .uri(path)
                .body(Body::empty())
                .unwrap();
            let response = app.clone().oneshot(request).await.unwrap();
            assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        }
    }
}
