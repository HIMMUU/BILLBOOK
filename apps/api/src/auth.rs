use std::sync::Arc;

use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier, password_hash::SaltString};
use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode},
};
use chrono::{Duration as ChronoDuration, Utc};
use jsonwebtoken::{EncodingKey, Header, Validation, decode, encode};
use rand_core::OsRng;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    error::{
        ApiError, AppState, bad_request, conflict, database_error, forbidden, internal_error,
        service_unavailable, too_many_requests, unauthorized,
    },
    resilience::{extract_client_ip, is_transient_db_error},
};

const MAX_PASSWORD_BYTES: usize = 128;

#[derive(Deserialize, ToSchema)]
pub struct SignupCreate {
    pub email: String,
    pub password: String,
    pub display_name: String,
}

#[derive(Deserialize, ToSchema)]
pub struct LoginCreate {
    pub email: String,
    pub password: String,
}

#[derive(Deserialize, ToSchema)]
pub struct RefreshCreate {
    pub refresh_token: String,
}

#[derive(Deserialize, ToSchema)]
pub struct LogoutCreate {
    pub refresh_token: String,
}

#[derive(Serialize, ToSchema)]
pub struct AuthResponse {
    pub access_token: String,
    pub refresh_token: String,
    pub expires_in: i64,
}

#[derive(Serialize, Deserialize)]
pub struct AccessClaims {
    pub sub: String,
    pub exp: i64,
    pub iat: i64,
}

#[derive(Clone, Copy)]
pub struct MemberContext {
    pub business_id: Uuid,
    pub user_id: Uuid,
}

fn client_rate_key(headers: &HeaderMap, action: &str) -> String {
    format!("{action}:{}", extract_client_ip(headers))
}

fn check_auth_rate_limit(state: &AppState, headers: &HeaderMap, action: &str) -> Result<(), ApiError> {
    let key = client_rate_key(headers, action);
    if !state.auth_limiter.allow(&key) {
        state.metrics.record_rate_limited();
        return Err(too_many_requests(
            "Too many authentication attempts. Please wait a minute and try again.",
        ));
    }
    Ok(())
}

fn refresh_hash(token: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(token.as_bytes());
    format!("{:x}", hasher.finalize())
}

fn new_access_token(
    encoding_key: &EncodingKey,
    user_id: Uuid,
) -> Result<String, jsonwebtoken::errors::Error> {
    let now = Utc::now();
    let claims = AccessClaims {
        sub: user_id.to_string(),
        iat: now.timestamp(),
        exp: (now + ChronoDuration::minutes(15)).timestamp(),
    };
    encode(&Header::default(), &claims, encoding_key)
}

async fn new_auth_response(
    db: &PgPool,
    encoding_key: &EncodingKey,
    user_id: Uuid,
) -> Result<AuthResponse, ApiError> {
    let access_token = new_access_token(encoding_key, user_id).map_err(|error| {
        tracing::error!(error = %error, "failed to issue access token");
        internal_error("Failed to create session")
    })?;
    let refresh_token = Uuid::new_v4().to_string();
    let token_hash = refresh_hash(&refresh_token);
    let expires_at = Utc::now() + ChronoDuration::days(30);

    sqlx::query(
        r#"INSERT INTO refresh_sessions (user_id, token_hash, expires_at)
           VALUES ($1, $2, $3)"#,
    )
    .bind(user_id)
    .bind(token_hash)
    .bind(expires_at)
    .execute(db)
    .await
    .map_err(database_error)?;

    Ok(AuthResponse {
        access_token,
        refresh_token,
        expires_in: 15 * 60,
    })
}

fn decode_access_user_id(state: &AppState, headers: &HeaderMap) -> Result<Uuid, ApiError> {
    let token = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .ok_or_else(|| unauthorized("Bearer access token is required"))?;

    let decoded = decode::<AccessClaims>(token, &state.jwt_decoding_key, &Validation::default())
        .map_err(|_| unauthorized("Access token is invalid or expired"))?;

    Uuid::parse_str(&decoded.claims.sub)
        .map_err(|_| unauthorized("Access token subject is invalid"))
}

pub async fn authenticated_user(
    db: &PgPool,
    state: &AppState,
    headers: &HeaderMap,
) -> Result<Uuid, ApiError> {
    let user_id = decode_access_user_id(state, headers)?;
    let exists = sqlx::query_scalar::<_, Uuid>(
        r#"SELECT id FROM users WHERE id = $1 AND deleted_at IS NULL"#,
    )
    .bind(user_id)
    .fetch_optional(db)
    .await
    .map_err(database_error)?;

    exists.ok_or_else(|| unauthorized("Access token user is no longer active"))
}

fn header_business_id(headers: &HeaderMap) -> Result<Uuid, ApiError> {
    headers
        .get("x-business-id")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| Uuid::parse_str(value).ok())
        .ok_or_else(|| bad_request("X-Business-ID header is required"))
}

/// Single-round-trip user + membership check protected by the DB circuit breaker.
async fn fetch_member_role(
    db: &PgPool,
    state: &AppState,
    user_id: Uuid,
    business_id: Uuid,
) -> Result<String, ApiError> {
    if !state.db_breaker.allow_request() {
        state.metrics.record_circuit_open();
        return Err((
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({
                "error": "Database is temporarily unavailable. Please retry in a few seconds."
            })),
        ));
    }

    let result = sqlx::query_as::<_, (Option<String>,)>(
        r#"SELECT m.role
           FROM users AS u
           LEFT JOIN memberships AS m
             ON m.user_id = u.id
            AND m.business_id = $2
            AND m.deleted_at IS NULL
           WHERE u.id = $1 AND u.deleted_at IS NULL"#,
    )
    .bind(user_id)
    .bind(business_id)
    .fetch_optional(db)
    .await;

    let row = match result {
        Ok(row) => {
            state.db_breaker.record_success();
            row
        }
        Err(err) => {
            if is_transient_db_error(&err) {
                state.db_breaker.record_failure();
            }
            return Err(database_error(err));
        }
    };

    match row {
        None => Err(unauthorized("Access token user is no longer active")),
        Some((None,)) => Err(forbidden("User is not a member of this business")),
        Some((Some(role),)) => Ok(role),
    }
}

pub async fn verified_business_member(
    db: &PgPool,
    state: &AppState,
    headers: &HeaderMap,
) -> Result<MemberContext, ApiError> {
    let user_id = decode_access_user_id(state, headers)?;
    let business_id = header_business_id(headers)?;
    let _role = fetch_member_role(db, state, user_id, business_id).await?;
    Ok(MemberContext {
        business_id,
        user_id,
    })
}

pub async fn verified_writer_member(
    db: &PgPool,
    state: &AppState,
    headers: &HeaderMap,
    allowed_roles: &[&str],
) -> Result<MemberContext, ApiError> {
    let user_id = decode_access_user_id(state, headers)?;
    let business_id = header_business_id(headers)?;
    let role = fetch_member_role(db, state, user_id, business_id).await?;
    if allowed_roles.contains(&role.as_str()) {
        Ok(MemberContext {
            business_id,
            user_id,
        })
    } else {
        Err(forbidden("Your business role cannot perform this write"))
    }
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/signup",
    request_body = SignupCreate,
    responses((status = 201, description = "Account created", body = AuthResponse))
)]
pub async fn signup(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(input): Json<SignupCreate>,
) -> Result<(StatusCode, Json<AuthResponse>), ApiError> {
    check_auth_rate_limit(&state, &headers, "signup")?;
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    if input.password.len() < 8 {
        return Err(bad_request("Password must be at least 8 characters"));
    }
    if input.password.len() > MAX_PASSWORD_BYTES {
        return Err(bad_request("Password must be 128 characters or fewer"));
    }
    let display_name = input.display_name.trim();
    if display_name.is_empty() {
        return Err(bad_request("Display name is required"));
    }
    let email = input.email.trim().to_lowercase();
    if email.is_empty() || !email.contains('@') {
        return Err(bad_request("Valid email is required"));
    }

    let password = input.password;
    let password_hash = tokio::task::spawn_blocking(move || {
        let salt = SaltString::generate(&mut OsRng);
        Argon2::default()
            .hash_password(password.as_bytes(), &salt)
            .map(|h| h.to_string())
    })
    .await
    .map_err(|_| internal_error("Failed to secure password"))?
    .map_err(|_| internal_error("Failed to secure password"))?;

    let user_id = sqlx::query_scalar::<_, Uuid>(
        r#"INSERT INTO users (email, password_hash, display_name)
           VALUES ($1, $2, $3)
           RETURNING id"#,
    )
    .bind(email)
    .bind(password_hash)
    .bind(display_name)
    .fetch_one(db)
    .await
    .map_err(|error| {
        if matches!(error.as_database_error().and_then(|e| e.code()), Some(code) if code == "23505")
        {
            conflict("An account with this email already exists")
        } else {
            database_error(error)
        }
    })?;

    let auth = new_auth_response(db, &state.jwt_encoding_key, user_id).await?;
    Ok((StatusCode::CREATED, Json(auth)))
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/login",
    request_body = LoginCreate,
    responses((status = 200, description = "Signed in", body = AuthResponse))
)]
pub async fn login(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(input): Json<LoginCreate>,
) -> Result<Json<AuthResponse>, ApiError> {
    check_auth_rate_limit(&state, &headers, "login")?;
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    if input.password.len() > MAX_PASSWORD_BYTES {
        return Err(unauthorized("Invalid email or password"));
    }
    let user = sqlx::query_as::<_, (Uuid, Option<String>)>(
        r#"SELECT id, password_hash
           FROM users
           WHERE email = $1 AND deleted_at IS NULL"#,
    )
    .bind(input.email.trim().to_lowercase())
    .fetch_optional(db)
    .await
    .map_err(database_error)?;

    let Some((user_id, Some(password_hash))) = user else {
        return Err(unauthorized("Invalid email or password"));
    };

    let password = input.password;
    let verified = tokio::task::spawn_blocking(move || {
        let parsed = PasswordHash::new(&password_hash).ok()?;
        Some(
            Argon2::default()
                .verify_password(password.as_bytes(), &parsed)
                .is_ok(),
        )
    })
    .await
    .map_err(|_| internal_error("Failed to verify password"))?
    .ok_or_else(|| internal_error("Stored password is invalid"))?;

    if !verified {
        return Err(unauthorized("Invalid email or password"));
    }

    let auth = new_auth_response(db, &state.jwt_encoding_key, user_id).await?;
    Ok(Json(auth))
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/refresh",
    request_body = RefreshCreate,
    responses((status = 200, description = "Session refreshed", body = AuthResponse))
)]
pub async fn refresh(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(input): Json<RefreshCreate>,
) -> Result<Json<AuthResponse>, ApiError> {
    check_auth_rate_limit(&state, &headers, "refresh")?;
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let token_hash = refresh_hash(&input.refresh_token);
    let mut tx = db.begin().await.map_err(database_error)?;
    let session = sqlx::query_as::<_, (Uuid, Uuid, chrono::DateTime<Utc>)>(
        r#"SELECT id, user_id, expires_at
           FROM refresh_sessions
           WHERE token_hash = $1
             AND revoked_at IS NULL
             AND expires_at > NOW()
           FOR UPDATE"#,
    )
    .bind(token_hash)
    .fetch_optional(&mut *tx)
    .await
    .map_err(database_error)?;

    let Some((session_id, user_id, _)) = session else {
        return Err(unauthorized("Refresh token is invalid or expired"));
    };

    let access_token = new_access_token(&state.jwt_encoding_key, user_id)
        .map_err(|_| internal_error("Failed to create session"))?;
    let refresh_token = Uuid::new_v4().to_string();
    let replacement_hash = refresh_hash(&refresh_token);
    let expires_at = Utc::now() + ChronoDuration::days(30);
    let replacement_id = sqlx::query_scalar::<_, Uuid>(
        r#"INSERT INTO refresh_sessions (user_id, token_hash, expires_at)
           VALUES ($1, $2, $3)
           RETURNING id"#,
    )
    .bind(user_id)
    .bind(replacement_hash)
    .bind(expires_at)
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;

    sqlx::query(
        r#"UPDATE refresh_sessions
           SET revoked_at = NOW(), replaced_by = $2
           WHERE id = $1"#,
    )
    .bind(session_id)
    .bind(replacement_id)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;

    tx.commit().await.map_err(database_error)?;

    Ok(Json(AuthResponse {
        access_token,
        refresh_token,
        expires_in: 15 * 60,
    }))
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/logout",
    request_body = LogoutCreate,
    responses((status = 200, description = "Session revoked"))
)]
pub async fn logout(
    State(state): State<Arc<AppState>>,
    Json(input): Json<LogoutCreate>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let token_hash = refresh_hash(&input.refresh_token);
    sqlx::query(
        r#"UPDATE refresh_sessions
           SET revoked_at = NOW()
           WHERE token_hash = $1 AND revoked_at IS NULL"#,
    )
    .bind(token_hash)
    .execute(db)
    .await
    .map_err(database_error)?;
    Ok(Json(serde_json::json!({ "status": "signed_out" })))
}
