# kata-to_do_list-sqlite-cargo-rust-axum-rest-node-typescript-astro-deepseek-google-gemma-4-e4b

## Run locally

`cargo run --locked` opens the API on `127.0.0.1:8080` and creates or migrates `todo.db` in the working directory. Set `DATABASE_URL` (for example, `sqlite://scratch.db`) and `BIND_ADDR` to use another file or local address. Existing files should use this repository's migration history.

Send JSON to these endpoints:

- `POST /projects`: `{"title":"Release"}`; an optional `description` is accepted.
- `GET /projects/{id}`: read a project and its tasks.
- `POST /projects/{id}/tasks`: `{"title":"Ship"}`; optional `description` and ISO local `due_date` are accepted. New tasks are always `PENDING`.
- `GET /tasks/{id}`: read the task.
- `PATCH /tasks/{id}`: send `{"status":"IN_PROGRESS"}`, then `{"status":"COMPLETED","resolution_note":"Verified"}`. No skipping or reopening a completed task; create a new task if more work is needed.

## Continuous integration

CI builds the server and tests the API and SQLite lifecycle using temporary database files.

The workflows are read-only and do not deploy. Action dependencies are recorded in
`.github/workflows/actions.lock`. After changing action references, run
`gh actions-lock` and `gh actions-lock --verify` with official
`github/gh-actions-lock` v0.4.1, then commit the workflow and lockfile together.
