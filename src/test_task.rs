use axum::{routing::{get, post}, Router};
use axum_test::TestServer;

#[tokio::test]
async fn test_create_task() {
    let app = Router::new().route("/tasks", post(create_task));
    let server = TestServer::new(app).unwrap();
    let response = server
        .post("/tasks")
        .json(&serde_json::json!({"title": "Test", "description": "Test task"}))
        .await;
    assert_eq!(response.status_code(), StatusCode::CREATED);
}