use axum::{Json, http::StatusCode};
use sqlx::PgPool;

pub type ApiError = (StatusCode, Json<serde_json::Value>);

#[derive(Clone)]
pub struct AppState {
    pub db: Option<PgPool>,
    pub db_error: Option<String>,
}

pub fn error_response(status: StatusCode, message: impl Into<String>) -> ApiError {
    (status, Json(serde_json::json!({ "error": message.into() })))
}

pub fn bad_request(message: impl Into<String>) -> ApiError {
    error_response(StatusCode::BAD_REQUEST, message)
}

pub fn unauthorized(message: impl Into<String>) -> ApiError {
    error_response(StatusCode::UNAUTHORIZED, message)
}

pub fn forbidden(message: impl Into<String>) -> ApiError {
    error_response(StatusCode::FORBIDDEN, message)
}

pub fn not_found(message: impl Into<String>) -> ApiError {
    error_response(StatusCode::NOT_FOUND, message)
}

pub fn conflict(message: impl Into<String>) -> ApiError {
    error_response(StatusCode::CONFLICT, message)
}

pub fn internal_error(message: impl Into<String>) -> ApiError {
    error_response(StatusCode::INTERNAL_SERVER_ERROR, message)
}

pub fn service_unavailable() -> ApiError {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(serde_json::json!({
            "error": "PostgreSQL is unavailable",
            "hint": "Start PostgreSQL and set DATABASE_URL"
        })),
    )
}

pub fn database_error(error: sqlx::Error) -> ApiError {
    tracing::error!(error = %error, "database request failed");
    internal_error("Database operation failed")
}
