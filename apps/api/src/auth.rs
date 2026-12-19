use std::sync::Arc;

use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier, password_hash::SaltString};
use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode},
};
use chrono::{Duration as ChronoDuration, Utc};
use jsonwebtoken::{DecodingKey, EncodingKey, Header, Validation, decode, encode};
use rand_core::OsRng;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::error::{
    ApiError, AppState, bad_request, conflict, database_error, forbidden, internal_error,
    service_unavailable, unauthorized,
};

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

fn jwt_secret() -> String {
    std::env::var("JWT_SECRET").expect("JWT_SECRET must be configured")
}

fn refresh_hash(token: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(token.as_bytes());
    format!("{:x}", hasher.finalize())
}

fn new_access_token(user_id: Uuid) -> Result<String, jsonwebtoken::errors::Error> {
    let now = Utc::now();
    let claims = AccessClaims {
        sub: user_id.to_string(),
        iat: now.timestamp(),
        exp: (now + ChronoDuration::minutes(15)).timestamp(),
    };
    encode(
        &Header::default(),
        &claims,
        &EncodingKey::from_secret(jwt_secret().as_bytes()),
    )
}

async fn new_auth_response(db: &PgPool, user_id: Uuid) -> Result<AuthResponse, ApiError> {
    let access_token = new_access_token(user_id).map_err(|error| {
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

pub async fn authenticated_user(db: &PgPool, headers: &HeaderMap) -> Result<Uuid, ApiError> {
    let token = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .ok_or_else(|| unauthorized("Bearer access token is required"))?;

    let decoded = decode::<AccessClaims>(
        token,
        &DecodingKey::from_secret(jwt_secret().as_bytes()),
        &Validation::default(),
    )
    .map_err(|_| unauthorized("Access token is invalid or expired"))?;

    let user_id = Uuid::parse_str(&decoded.claims.sub)
        .map_err(|_| unauthorized("Access token subject is invalid"))?;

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

pub async fn verified_business_member(
    db: &PgPool,
    headers: &HeaderMap,
) -> Result<MemberContext, ApiError> {
    let user_id = authenticated_user(db, headers).await?;
    let business_id = header_business_id(headers)?;
    let allowed = sqlx::query_scalar::<_, Uuid>(
        r#"SELECT business_id
           FROM memberships
           WHERE user_id = $1
             AND business_id = $2
             AND deleted_at IS NULL"#,
    )
    .bind(user_id)
    .bind(business_id)
    .fetch_optional(db)
    .await
    .map_err(database_error)?;

    allowed
        .map(|business_id| MemberContext {
            business_id,
            user_id,
        })
        .ok_or_else(|| forbidden("User is not a member of this business"))
}

pub async fn verified_writer_member(
    db: &PgPool,
    headers: &HeaderMap,
    allowed_roles: &[&str],
) -> Result<MemberContext, ApiError> {
    let user_id = authenticated_user(db, headers).await?;
    let business_id = header_business_id(headers)?;
    let role = sqlx::query_scalar::<_, String>(
        r#"SELECT role
           FROM memberships
           WHERE user_id = $1 AND business_id = $2 AND deleted_at IS NULL"#,
    )
    .bind(user_id)
    .bind(business_id)
    .fetch_optional(db)
    .await
    .map_err(database_error)?;

    match role {
        Some(role) if allowed_roles.contains(&role.as_str()) => Ok(MemberContext {
            business_id,
            user_id,
        }),
        Some(_) => Err(forbidden("Your business role cannot perform this write")),
        None => Err(forbidden("User is not a member of this business")),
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
    Json(input): Json<SignupCreate>,
) -> Result<(StatusCode, Json<AuthResponse>), ApiError> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    if input.password.len() < 8 {
        return Err(bad_request("Password must be at least 8 characters"));
    }
    let display_name = input.display_name.trim();
    if display_name.is_empty() {
        return Err(bad_request("Display name is required"));
    }
    let email = input.email.trim().to_lowercase();
    if email.is_empty() || !email.contains('@') {
        return Err(bad_request("Valid email is required"));
    }

    let salt = SaltString::generate(&mut OsRng);
    let password_hash = Argon2::default()
        .hash_password(input.password.as_bytes(), &salt)
        .map_err(|_| internal_error("Failed to secure password"))?
        .to_string();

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

    let auth = new_auth_response(db, user_id).await?;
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
    Json(input): Json<LoginCreate>,
) -> Result<Json<AuthResponse>, ApiError> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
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
    let parsed = PasswordHash::new(&password_hash)
        .map_err(|_| internal_error("Stored password is invalid"))?;
    if Argon2::default()
        .verify_password(input.password.as_bytes(), &parsed)
        .is_err()
    {
        return Err(unauthorized("Invalid email or password"));
    }

    let auth = new_auth_response(db, user_id).await?;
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
    Json(input): Json<RefreshCreate>,
) -> Result<Json<AuthResponse>, ApiError> {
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

    let access_token = new_access_token(user_id).map_err(|_| internal_error("Failed to create session"))?;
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
