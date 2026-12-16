use crate::{app, db_service::DbService};
use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use serde_json::{json, Value};
use tower::ServiceExt;

async fn request(app: &Router, method: &str, path: &str, payload: Option<Value>) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(method)
        .uri(path)
        .header("content-type", "application/json")
        .body(match payload {
            Some(value) => Body::from(value.to_string()),
            None => Body::empty(),
        })
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    let body = serde_json::from_slice(&bytes).unwrap_or_else(|_| json!(String::from_utf8_lossy(&bytes)));
    (status, body)
}

async fn project(app: &Router) -> Value {
    let (status, body) = request(app, "POST", "/projects", Some(json!({"title": "Release"}))).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    body
}

async fn task(app: &Router, id: &str) -> Value {
    let path = format!("/projects/{id}/tasks");
    let input = json!({"title": "Ship", "description": "Write notes", "due_date": "2027-02-03T11:30:00"});
    let (status, body) = request(app, "POST", &path, Some(input)).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["status"], "PENDING");
    assert_eq!(body["project_id"], id);
    assert_eq!(body["due_date"], "2027-02-03T11:30:00");
    body
}

#[tokio::test]
async fn lifecycle_persists_after_reopening_sqlite() {
    let dir = tempfile::tempdir().unwrap();
    let database = format!("sqlite://{}", dir.path().join("todo.db").display());
    let id;
    let project_id;
    {
        let router = app(DbService::new(&database).await.unwrap());
        let p = project(&router).await;
        project_id = p["id"].as_str().unwrap().to_owned();
        let t = task(&router, &project_id).await;
        id = t["id"].as_str().unwrap().to_owned();
        let path = format!("/tasks/{id}");
        let (status, body) = request(&router, "PATCH", &path, Some(json!({"status": "IN_PROGRESS"}))).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["status"], "IN_PROGRESS");
        let (status, body) = request(
            &router, "PATCH", &path,
            Some(json!({"status": "COMPLETED", "resolution_note": " Verification passed. "})),
        ).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["status"], "COMPLETED");
        assert_eq!(body["resolution_note"], "Verification passed.");
    }
    let router = app(DbService::new(&database).await.unwrap());
    let (status, body) = request(&router, "GET", &format!("/tasks/{id}"), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["status"], "COMPLETED");
    assert_eq!(body["resolution_note"], "Verification passed.");
    let (status, detail) = request(&router, "GET", &format!("/projects/{project_id}"), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(detail["project"]["id"], project_id);
    assert_eq!(detail["tasks"], json!([body]));
    let (status, _) = request(
        &router, "PATCH", &format!("/tasks/{id}"), Some(json!({"status": "PENDING"}))
    ).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let replacement = task(&router, &project_id).await;
    assert_ne!(replacement["id"], id);
}

#[tokio::test]
async fn rejects_skips_repeats_and_blank_completion_notes() {
    let dir = tempfile::tempdir().unwrap();
    let database = format!("sqlite://{}", dir.path().join("todo.db").display());
    let router = app(DbService::new(&database).await.unwrap());
    let p = project(&router).await;
    let t = task(&router, p["id"].as_str().unwrap()).await;
    let path = format!("/tasks/{}", t["id"].as_str().unwrap());
    let (status, _) = request(&router, "PATCH", &path, Some(json!({
        "status": "COMPLETED", "resolution_note": "Attempt to skip"
    }))).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(
        request(&router, "PATCH", &path, Some(json!({"status": "IN_PROGRESS"}))).await.0,
        StatusCode::OK
    );
    for payload in [json!({"status": "COMPLETED"}), json!({"status": "COMPLETED", "resolution_note": " \t "})] {
        assert_eq!(request(&router, "PATCH", &path, Some(payload)).await.0, StatusCode::UNPROCESSABLE_ENTITY);
    }
    for invalid in ["PENDING", "IN_PROGRESS"] {
        assert_eq!(
            request(&router, "PATCH", &path, Some(json!({"status": invalid}))).await.0,
            StatusCode::CONFLICT
        );
    }
    let (_, body) = request(&router, "GET", &path, None).await;
    assert_eq!(body["status"], "IN_PROGRESS");
    assert!(body["resolution_note"].is_null());
}

#[tokio::test]
async fn rejects_missing_parent_duplicates_and_blank_titles() {
    let dir = tempfile::tempdir().unwrap();
    let database = format!("sqlite://{}", dir.path().join("todo.db").display());
    let router = app(DbService::new(&database).await.unwrap());
    let _ = project(&router).await;
    assert_eq!(
        request(&router, "POST", "/projects", Some(json!({"title": " Release "}))).await.0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        request(&router, "POST", "/projects", Some(json!({"title": " "}))).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let missing = uuid::Uuid::new_v4();
    assert_eq!(
        request(&router, "POST", &format!("/projects/{missing}/tasks"), Some(json!({"title": "Orphan"}))).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(request(&router, "GET", &format!("/tasks/{missing}"), None).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn competing_requests_can_only_complete_once() {
    let dir = tempfile::tempdir().unwrap();
    let database = format!("sqlite://{}", dir.path().join("todo.db").display());
    let router = app(DbService::new(&database).await.unwrap());
    let p = project(&router).await;
    let t = task(&router, p["id"].as_str().unwrap()).await;
    let path = format!("/tasks/{}", t["id"].as_str().unwrap());
    assert_eq!(
        request(&router, "PATCH", &path, Some(json!({"status": "IN_PROGRESS"}))).await.0,
        StatusCode::OK
    );
    let (a, b) = tokio::join!(
        request(&router, "PATCH", &path, Some(json!({"status": "COMPLETED", "resolution_note": "First"}))),
        request(&router, "PATCH", &path, Some(json!({"status": "COMPLETED", "resolution_note": "Second"}))),
    );
    assert!(
        (a.0 == StatusCode::OK && b.0 == StatusCode::CONFLICT)
            || (b.0 == StatusCode::OK && a.0 == StatusCode::CONFLICT),
        "{a:?} {b:?}"
    );
}

#[tokio::test]
async fn rejects_a_resolution_note_before_completion() {
    let dir = tempfile::tempdir().unwrap();
    let database = format!("sqlite://{}", dir.path().join("todo.db").display());
    let router = app(DbService::new(&database).await.unwrap());
    let p = project(&router).await;
    let t = task(&router, p["id"].as_str().unwrap()).await;
    let path = format!("/tasks/{}", t["id"].as_str().unwrap());
    let input = json!({"status": "IN_PROGRESS", "resolution_note": "Not done"});
    assert_eq!(request(&router, "PATCH", &path, Some(input)).await.0, StatusCode::UNPROCESSABLE_ENTITY);
    let (_, unchanged) = request(&router, "GET", &path, None).await;
    assert_eq!(unchanged["status"], "PENDING");
    assert!(unchanged["resolution_note"].is_null());
}

#[tokio::test]
async fn a_database_error_does_not_expose_sqlite_details() {
    let dir = tempfile::tempdir().unwrap();
    let database = format!("sqlite://{}", dir.path().join("todo.db").display());
    let router = app(DbService::new(&database).await.unwrap());

    // Force a real schema error on this isolated test database, never on app data.
    let pool = sqlx::SqlitePool::connect(&database).await.unwrap();
    sqlx::query("DROP TABLE tasks").execute(&pool).await.unwrap();
    let (status, body) = request(&router, "GET", &format!("/tasks/{}", uuid::Uuid::new_v4()), None).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(body, json!("Database operation failed"));
}

#[tokio::test]
async fn trims_titles_and_accepts_optional_fields_without_cross_project_leakage() {
    let dir = tempfile::tempdir().unwrap();
    let database = format!("sqlite://{}", dir.path().join("todo.db").display());
    let router = app(DbService::new(&database).await.unwrap());
    let (status, project) = request(
        &router, "POST", "/projects",
        Some(json!({"title": "   Personal   ", "description": "Weekend errands"})),
    ).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(project["title"], "Personal");
    assert_eq!(project["description"], "Weekend errands");
    let project_id = project["id"].as_str().unwrap();
    let (_, other) = request(&router, "POST", "/projects", Some(json!({"title": "Work"}))).await;
    let other_id = other["id"].as_str().unwrap();
    let path = format!("/projects/{project_id}/tasks");

    let (status, blank) = request(&router, "POST", &path, Some(json!({"title": " \t "}))).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(blank, json!("Title is required"));
    let (status, task) = request(&router, "POST", &path, Some(json!({"title": "   Buy milk   "}))).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(task["title"], "Buy milk");
    assert!(task["description"].is_null());
    assert!(task["due_date"].is_null());
    let (_, details) = request(&router,"GET",&format!("/projects/{project_id}"),None).await;
    assert_eq!(details["tasks"], json!([task]));
    let (_, other_details) = request(&router,"GET",&format!("/projects/{other_id}"),None).await;
    assert_eq!(other_details["tasks"], json!([]));

    let missing = uuid::Uuid::new_v4();
    assert_eq!(
        request(&router,"GET",&format!("/projects/{missing}"),None).await,
        (StatusCode::NOT_FOUND, json!("Project not found"))
    );
    assert_eq!(
        request(&router,"PATCH",&format!("/tasks/{missing}"),Some(json!({"status":"IN_PROGRESS"}))).await,
        (StatusCode::NOT_FOUND, json!("Task not found"))
    );
}

#[test]
fn status_labels_and_transitions_match_the_domain_contract() {
    use crate::models::TaskStatus::{Completed, InProgress, Pending};
    let cases = [
        (Pending, "PENDING"),
        (InProgress, "IN_PROGRESS"),
        (Completed, "COMPLETED"),
    ];
    for (target, expected_label) in cases {
        assert_eq!(target.as_str(), expected_label);
        for (current, source_label) in cases {
            assert_eq!(
                target.permits_from(source_label),
                matches!((current, target), (Pending, InProgress) | (InProgress, Completed))
            );
        }
        assert!(!target.permits_from("UNKNOWN"));
    }
}

#[tokio::test]
async fn unexpected_project_write_failure_is_not_mistaken_for_a_duplicate_title() {
    let dir = tempfile::tempdir().unwrap();
    let database = format!("sqlite://{}", dir.path().join("todo.db").display());
    let router = app(DbService::new(&database).await.unwrap());
    let pool = sqlx::SqlitePool::connect(&database).await.unwrap();
    // Force a write rejection in this isolated database, not the uniqueness constraint.
    sqlx::query("CREATE TRIGGER unavailable_projects BEFORE INSERT ON projects
                  BEGIN SELECT RAISE(ABORT, 'test database deliberately unavailable'); END")
        .execute(&pool)
        .await
        .unwrap();
    let response = request(&router, "POST", "/projects", Some(json!({"title": "New project"}))).await;
    assert_eq!(response, (StatusCode::INTERNAL_SERVER_ERROR, json!("Database operation failed")));
}
