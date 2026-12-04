mod db_service;
mod models;
mod project_handlers;
mod task_handlers;

use axum::{
    routing::{get, patch, post},
    Router,
};
use db_service::DbService;
use std::net::SocketAddr;

fn app(db: DbService) -> Router {
    Router::new()
        .route("/projects", post(project_handlers::create_project))
        .route("/projects/:id", get(project_handlers::get_project))
        .route("/projects/:id/tasks", post(task_handlers::create_task))
        .route("/tasks/:id", get(task_handlers::get_task).merge(patch(task_handlers::update_task)))
        .with_state(db)
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let database_url = std::env::var("DATABASE_URL").unwrap_or_else(|_| "sqlite://todo.db".into());
    let addr = std::env::var("BIND_ADDR").unwrap_or_else(|_| "127.0.0.1:8080".into());
    let addr: SocketAddr = addr.parse()?;
    let db = DbService::new(&database_url).await?;
    let listener = tokio::net::TcpListener::bind(addr).await?;
    println!("Server listening on {}", listener.local_addr()?);
    axum::serve(listener, app(db)).await?;
    Ok(())
}

#[cfg(test)]
#[path = "tests_moved/task_lifecycle_test.rs"]
mod task_lifecycle_test;
