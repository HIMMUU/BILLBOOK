use std::sync::Arc;

use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode},
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    auth::authenticated_user,
    error::{ApiError, AppState, bad_request, database_error, service_unavailable},
    helpers::{AuditLogEntry, validate_gstin, validate_pan, validate_state_code, write_audit_log},
};

#[derive(Deserialize, ToSchema)]
pub struct BusinessCreate {
    pub name: String,
    pub gstin: Option<String>,
    pub pan: Option<String>,
    pub state_code: Option<String>,
}

#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct Business {
    pub id: Uuid,
    pub name: String,
    pub gstin: Option<String>,
    pub pan: Option<String>,
    pub state_code: Option<String>,
}

#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct BusinessMembership {
    pub id: Uuid,
    pub name: String,
    pub gstin: Option<String>,
    pub pan: Option<String>,
    pub state_code: Option<String>,
    pub role: String,
}

#[utoipa::path(
    get,
    path = "/api/v1/businesses",
    responses((status = 200, description = "List businesses for authenticated user", body = [BusinessMembership]))
)]
pub async fn list_businesses(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<Vec<BusinessMembership>>, ApiError> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let user_id = authenticated_user(db, &headers).await?;
    let businesses = sqlx::query_as::<_, BusinessMembership>(
        r#"SELECT b.id, b.name, b.gstin, b.pan, b.state_code, m.role
           FROM businesses AS b
           JOIN memberships AS m ON m.business_id = b.id
           WHERE m.user_id = $1
             AND m.deleted_at IS NULL
             AND b.deleted_at IS NULL
           ORDER BY b.created_at, b.name"#,
    )
    .bind(user_id)
    .fetch_all(db)
    .await
    .map_err(database_error)?;
    Ok(Json(businesses))
}

#[utoipa::path(
    post,
    path = "/api/v1/businesses",
    request_body = BusinessCreate,
    responses((status = 201, description = "Business created", body = Business))
)]
pub async fn create_business(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(input): Json<BusinessCreate>,
) -> Result<(StatusCode, Json<Business>), ApiError> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let user_id = authenticated_user(db, &headers).await?;
    let name = input.name.trim();
    if name.is_empty() || name.len() > 200 {
        return Err(bad_request("Business name must be between 1 and 200 characters"));
    }

    let (gstin, derived_state) = match input.gstin.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => {
            let (normalized, state_code) = validate_gstin(raw).map_err(bad_request)?;
            (Some(normalized), Some(state_code))
        }
        None => (None, None),
    };

    let pan = match input.pan.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => Some(validate_pan(raw).map_err(bad_request)?),
        None => gstin.as_ref().map(|g| g[2..12].to_owned()),
    };

    let explicit_state = match input
        .state_code
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => Some(validate_state_code(raw).map_err(bad_request)?),
        None => None,
    };

    if let (Some(explicit), Some(derived)) = (&explicit_state, &derived_state)
        && explicit != derived
    {
        return Err(bad_request("State code does not match the GSTIN prefix"));
    }
    let state_code = explicit_state.or(derived_state);

    let mut tx = db.begin().await.map_err(database_error)?;
    let business = sqlx::query_as::<_, Business>(
        r#"INSERT INTO businesses (name, gstin, pan, state_code)
           VALUES ($1, $2, $3, $4)
           RETURNING id, name, gstin, pan, state_code"#,
    )
    .bind(name)
    .bind(gstin)
    .bind(pan)
    .bind(state_code)
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;

    sqlx::query(
        r#"INSERT INTO accounts (business_id, code, name, account_type)
           VALUES
               ($1, '1000', 'Cash in hand', 'cash'),
               ($1, '1100', 'Accounts receivable', 'receivable'),
               ($1, '2100', 'GST payable', 'liability'),
               ($1, '4000', 'Sales', 'income'),
               ($1, '1200', 'Inventory', 'asset'),
               ($1, '1300', 'GST input credit', 'asset'),
               ($1, '2000', 'Accounts payable', 'payable'),
               ($1, '2200', 'Customer advances', 'liability'),
               ($1, '2300', 'Supplier advances', 'asset'),
               ($1, '5000', 'Purchases', 'expense'),
               ($1, '6000', 'Cost of goods sold', 'expense'),
               ($1, '1010', 'Bank account', 'bank'),
               ($1, '5100', 'Rent', 'expense'),
               ($1, '5200', 'Salaries', 'expense'),
               ($1, '5300', 'Utilities', 'expense'),
               ($1, '5400', 'Transport', 'expense'),
               ($1, '5500', 'Other expenses', 'expense')"#,
    )
    .bind(business.id)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;

    sqlx::query(
        r#"INSERT INTO memberships (business_id, user_id, role)
           VALUES ($1, $2, 'owner')"#,
    )
    .bind(business.id)
    .bind(user_id)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;

    write_audit_log(
        &mut *tx,
        AuditLogEntry {
            business_id: business.id,
            actor_user_id: user_id,
            action: "create",
            entity_type: "business",
            entity_id: Some(business.id),
            before_data: None,
            after_data: serde_json::to_value(&business).ok(),
            idempotency_key: None,
        },
    )
    .await?;

    tx.commit().await.map_err(database_error)?;
    Ok((StatusCode::CREATED, Json(business)))
}
