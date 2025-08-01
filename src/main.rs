use axum::{
    Router,
    extract::{Json, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, PgPool};
use std::{fmt, sync::Arc};
use tower_http::services::ServeDir;

#[derive(Clone)]
struct AppState {
    db_pool: Arc<PgPool>,
}

#[derive(Deserialize)]
struct CreateTask {
    title: String,
    description: String,
}

#[derive(Serialize, FromRow)]
struct Task {
    id: i64,
    title: String,
    description: String,
}

// Define the AppError type
#[derive(Debug)]
enum AppError {
    InvalidInput(String),
    InternalServerError,
    NotFound,
}

// Implement IntoResponse for AppError
impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let (status, error_message) = match self {
            AppError::InvalidInput(msg) => (StatusCode::BAD_REQUEST, msg),
            AppError::InternalServerError => (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Internal server error".to_string(),
            ),
            AppError::NotFound => (StatusCode::NOT_FOUND, "Resource Not Found".to_string()),
        };

        (status, error_message).into_response()
    }
}

async fn get_tasks(State(state): State<AppState>) -> Result<Json<Vec<Task>>, AppError> {
    let tasks = sqlx::query_as::<_, Task>("SELECT id, title, description FROM tasks")
        .fetch_all(&*state.db_pool)
        .await
        .map_err(|_| AppError::InternalServerError)?;
    Ok(Json(tasks))
}

async fn create_task(
    State(state): State<AppState>,
    Json(payload): Json<CreateTask>,
) -> Result<(StatusCode, Json<Task>), AppError> {
    if payload.title.is_empty() {
        return Err(AppError::InvalidInput("Title cannot be empty".to_string()));
    }

    let task = sqlx::query_as::<_, Task>(
        "INSERT INTO tasks (title, description) VALUES ($1, $2) RETURNING id, title, description",
    )
    .bind(&payload.title)
    .bind(&payload.description)
    .fetch_one(&*state.db_pool)
    .await
    .map_err(|_| AppError::InternalServerError)?;

    Ok((StatusCode::CREATED, Json(task)))
}


//Middleware for Observability
use axum::{
    body::Body,
    http::Request,
    middleware::{self, Next},
};
use prometheus::{Counter, Histogram, HistogramOpts, Registry, TextEncoder, Encoder};
use std::time::Instant;
use tower_http::trace::TraceLayer;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

// Metrics state to be shared across handlers
#[derive(Clone)]
struct MetricsState {
    registry: Arc<Registry>,
    request_counter: Counter,
    request_duration: Histogram,
}

impl MetricsState {
    fn new() -> Self {
        let registry = Registry::new();
        
        // Create metrics
        let request_counter = Counter::new(
            "http_requests_total", 
            "Total number of HTTP requests"
        ).unwrap();
        
        let request_duration = Histogram::with_opts(
            HistogramOpts::new(
                "http_request_duration_seconds",
                "HTTP request duration in seconds"
            )
        ).unwrap();
        
        // Register metrics with the registry
        registry.register(Box::new(request_counter.clone())).unwrap();
        registry.register(Box::new(request_duration.clone())).unwrap();
        
        Self {
            registry: Arc::new(registry),
            request_counter,
            request_duration,
        }
    }
}


// Middleware to collect metrics
async fn metrics_middleware(
    State(metrics): State<MetricsState>,
    request: Request<axum::body::Body>,
    next: Next,
) -> Response {
    let start = Instant::now();
    
    // Increment request counter
    metrics.request_counter.inc();
    
    // Process the request
    let response = next.run(request).await;
    
    // Record request duration
    let duration = start.elapsed().as_secs_f64();
    metrics.request_duration.observe(duration);
    
    response
}

// Handler to expose metrics
async fn metrics_handler(State(metrics): State<MetricsState>) -> impl IntoResponse {
    let encoder = TextEncoder::new();
    let metric_families = metrics.registry.gather();
    
    match encoder.encode_to_string(&metric_families) {
        Ok(output) => (StatusCode::OK, output),
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, "Failed to encode metrics".to_string()),
    }
}

// Sample API handlers
async fn hello_world() -> &'static str {
    "Welcome to the Task API with Metrics!"
}

async fn tasks_handler() -> &'static str {
    "Tasks endpoint"
}

#[tokio::main]
async fn main() {
    let db_pool = PgPool::connect("postgres://admin:password123@localhost:5432/rust_sqlx")
        .await
        .expect("Failed to connect to database");
        
    let state = AppState { 
        db_pool: Arc::new(db_pool) 
    };

    // Initialize tracing
    tracing_subscriber::registry()
        .with(tracing_subscriber::EnvFilter::new("info,tower_http=debug"))
        .with(tracing_subscriber::fmt::layer())
        .init();

    // Create metrics state
    let metrics_state = MetricsState::new();

    // Crie uma rota separada só para métricas
    let metrics_router = Router::new()
        .route("/metrics", get(metrics_handler))
        .layer(middleware::from_fn_with_state(
            metrics_state.clone(),
            metrics_middleware,
        ))
        .with_state(metrics_state.clone());

    // Roteador principal da aplicação
    let app_router = Router::new()
        .route("/", get(hello_world))
        .route("/tasks", get(get_tasks))
        .route("/tasks", post(create_task))
        .nest_service("/wasm", ServeDir::new("wasm_validation/pkg"))
        .layer(TraceLayer::new_for_http())
        .with_state(state);

    let app = metrics_router.merge(app_router);

    let listener = tokio::net::TcpListener::bind("0.0.0.0:2000").await.unwrap();

    println!("Server running on http://0.0.0.0:2000");
    axum::serve(listener, app).await.unwrap();
}
