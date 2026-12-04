use crate::{
    db_service::DbService,
    models::{required_title, ApiError, Project, Task},
};
use axum::{extract::{Path, State}, http::StatusCode, Json};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateProject {
    title: String,
    description: Option<String>,
}

#[derive(Serialize)]
pub struct ProjectDetail {
    project: Project,
    tasks: Vec<Task>,
}

pub async fn create_project(
    State(db): State<DbService>,
    Json(input): Json<CreateProject>,
) -> Result<(StatusCode, Json<Project>), ApiError> {
    let project = db.create_project(required_title(&input.title)?, input.description.as_deref()).await?;
    Ok((StatusCode::CREATED, Json(project)))
}

pub async fn get_project(
    State(db): State<DbService>,
    Path(id): Path<Uuid>,
) -> Result<Json<ProjectDetail>, ApiError> {
    let (project, tasks) = db.get_project(id).await?;
    Ok(Json(ProjectDetail { project, tasks }))
}
