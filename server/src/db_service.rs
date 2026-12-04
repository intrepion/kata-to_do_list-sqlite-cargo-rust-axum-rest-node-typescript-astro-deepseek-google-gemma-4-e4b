use crate::models::{ApiError, Project, Task, TaskStatus};
use sqlx::{sqlite::SqliteConnectOptions, SqlitePool};
use uuid::Uuid;

#[derive(Clone)]
pub struct DbService {
    pool: SqlitePool,
}

impl DbService {
    pub async fn new(database_url: &str) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        let options = database_url.parse::<SqliteConnectOptions>()?
            .create_if_missing(true)
            .foreign_keys(true);
        let pool = SqlitePool::connect_with(options).await?;
        sqlx::migrate!("./database/migrations").run(&pool).await?;
        Ok(Self { pool })
    }

    pub async fn create_project(&self, title: &str, description: Option<&str>) -> Result<Project, ApiError> {
        let row = sqlx::query_as(
            "INSERT INTO projects (id, title, description) VALUES (?, ?, ?) RETURNING *",
        )
        .bind(Uuid::new_v4().to_string())
        .bind(title)
        .bind(description)
        .fetch_one(&self.pool)
        .await;
        match row {
            Err(sqlx::Error::Database(ref error)) if error.is_unique_violation() => {
                Err(ApiError::Conflict("A project with this title already exists"))
            }
            other => Ok(other?),
        }
    }

    pub async fn get_project(&self, id: Uuid) -> Result<(Project, Vec<Task>), ApiError> {
        let id = id.to_string();
        let project = sqlx::query_as("SELECT * FROM projects WHERE id = ?")
            .bind(&id)
            .fetch_optional(&self.pool)
            .await?
            .ok_or(ApiError::NotFound("Project not found"))?;
        let tasks = sqlx::query_as("SELECT * FROM tasks WHERE project_id = ? ORDER BY created_at, id")
            .bind(id)
            .fetch_all(&self.pool)
            .await?;
        Ok((project, tasks))
    }

    pub async fn create_task(
        &self, project_id: Uuid, title: &str, description: Option<&str>, due_date: Option<String>,
    ) -> Result<Task, ApiError> {
        sqlx::query_as(
            "INSERT INTO tasks (id, project_id, title, description, due_date)
             SELECT ?, id, ?, ?, ? FROM projects WHERE id = ?
             RETURNING *",
        )
        .bind(Uuid::new_v4().to_string())
        .bind(title)
        .bind(description)
        .bind(due_date)
        .bind(project_id.to_string())
        .fetch_optional(&self.pool)
        .await?
        .ok_or(ApiError::NotFound("Project not found"))
    }

    pub async fn get_task(&self, id: Uuid) -> Result<Task, ApiError> {
        sqlx::query_as("SELECT * FROM tasks WHERE id = ?")
            .bind(id.to_string())
            .fetch_optional(&self.pool)
            .await?
            .ok_or(ApiError::NotFound("Task not found"))
    }

    pub async fn update_status(
        &self, id: Uuid, status: TaskStatus, resolution_note: Option<&str>,
    ) -> Result<Task, ApiError> {
        let current = self.get_task(id).await?;
        if !status.permits_from(&current.status) {
            return Err(ApiError::Conflict("Invalid task status transition"));
        }
        let note = resolution_note.map(str::trim).filter(|note| !note.is_empty());
        if status == TaskStatus::Completed && note.is_none() {
            return Err(ApiError::Invalid("A resolution note is required to complete a task"));
        }
        if status != TaskStatus::Completed && resolution_note.is_some() {
            return Err(ApiError::Invalid("Only completed tasks may have a resolution note"));
        }

        // Compare the stored status in the write too: a concurrent request must not bypass the rule.
        sqlx::query_as(
            "UPDATE tasks SET status = ?, resolution_note = ?, updated_at = CURRENT_TIMESTAMP
             WHERE id = ? AND status = ? RETURNING *",
        )
        .bind(status.as_str())
        .bind(note)
        .bind(id.to_string())
        .bind(current.status)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(ApiError::Conflict("Task status changed; reload the task"))
    }
}
