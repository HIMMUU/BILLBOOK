use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use axum::{Json, http::StatusCode};
use jsonwebtoken::{DecodingKey, EncodingKey};
use sqlx::PgPool;

pub type ApiError = (StatusCode, Json<serde_json::Value>);

#[derive(Clone)]
pub struct AuthRateLimiter {
    buckets: Arc<Mutex<HashMap<String, Vec<Instant>>>>,
    max_requests: usize,
    window: Duration,
}

impl AuthRateLimiter {
    pub fn new(max_requests: usize, window: Duration) -> Self {
        Self {
            buckets: Arc::new(Mutex::new(HashMap::new())),
            max_requests,
            window,
        }
    }

    pub fn allow(&self, key: &str) -> bool {
        let now = Instant::now();
        let cutoff = now.checked_sub(self.window).unwrap_or(now);
        let mut map = match self.buckets.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };

        // Periodically prune stale buckets to keep memory bounded
        if map.len() > 2_000 {
            map.retain(|_, hits| {
                hits.retain(|&ts| ts > cutoff);
                !hits.is_empty()
            });
        }

        let hits = map.entry(key.to_owned()).or_default();
        hits.retain(|&ts| ts > cutoff);
        if hits.len() >= self.max_requests {
            return false;
        }
        hits.push(now);
        true
    }
}

#[derive(Clone)]
pub struct AppState {
    pub db: Option<PgPool>,
    pub db_error: Option<String>,
    pub jwt_encoding_key: Arc<EncodingKey>,
    pub jwt_decoding_key: Arc<DecodingKey>,
    pub is_production: bool,
    pub auth_limiter: AuthRateLimiter,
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

pub fn too_many_requests(message: impl Into<String>) -> ApiError {
    error_response(StatusCode::TOO_MANY_REQUESTS, message)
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
    match &error {
        sqlx::Error::RowNotFound => return not_found("Requested record was not found"),
        sqlx::Error::PoolTimedOut | sqlx::Error::PoolClosed | sqlx::Error::Io(_) => {
            tracing::warn!(error = %error, "database temporarily unavailable");
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(serde_json::json!({
                    "error": "Database is waking up or temporarily busy. Please try again in a moment."
                })),
            );
        }
        sqlx::Error::Database(db_err) => match db_err.code().as_deref() {
            Some("23505") => {
                tracing::warn!(error = %error, "unique constraint violation");
                return conflict("A record with these details already exists.");
            }
            Some("23503") => {
                tracing::warn!(error = %error, "foreign key constraint violation");
                return bad_request("A referenced record does not exist or is still in use.");
            }
            Some("23514") => {
                tracing::warn!(error = %error, "check constraint violation");
                return bad_request("Submitted values failed validation checks.");
            }
            Some("22P02") => {
                tracing::warn!(error = %error, "invalid input syntax");
                return bad_request("Invalid ID or input format.");
            }
            Some("22003") => {
                tracing::warn!(error = %error, "numeric value out of range");
                return bad_request("A numeric value is outside the supported range.");
            }
            _ => {}
        },
        _ => {}
    }

    tracing::error!(error = %error, "database request failed");
    internal_error("Something went wrong while saving your request. Please try again.")
}
