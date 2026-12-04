use crate::{
    db_service::DbService,
    models::{required_title, ApiError, Task, TaskStatus},
};
use axum::{extract::{Path, State}, http::StatusCode, Json};
use chrono::NaiveDateTime;
use serde::Deserialize;
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateTask {
    title: String,
    description: Option<String>,
    due_date: Option<NaiveDateTime>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateTaskStatus {
    status: TaskStatus,
    resolution_note: Option<String>,
}

pub async fn create_task(
    State(db): State<DbService>,
    Path(project_id): Path<Uuid>,
    Json(input): Json<CreateTask>,
) -> Result<(StatusCode, Json<Task>), ApiError> {
    let task = db.create_task(
        project_id, required_title(&input.title)?, input.description.as_deref(),
        input.due_date.map(|date| date.format("%Y-%m-%dT%H:%M:%S%.f").to_string()),
    ).await?;
    Ok((StatusCode::CREATED, Json(task)))
}

pub async fn get_task(
    State(db): State<DbService>,
    Path(id): Path<Uuid>,
) -> Result<Json<Task>, ApiError> {
    Ok(Json(db.get_task(id).await?))
}

pub async fn update_task(
    State(db): State<DbService>,
    Path(id): Path<Uuid>,
    Json(input): Json<UpdateTaskStatus>,
) -> Result<Json<Task>, ApiError> {
    Ok(Json(db.update_status(id, input.status, input.resolution_note.as_deref()).await?))
}
