use std::sync::Arc;

use axum::{
    Json,
    extract::{Path as AxumPath, Query, State},
    http::{HeaderMap, StatusCode},
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    auth::{verified_business_member, verified_writer_member},
    error::{ApiError, AppState, bad_request, database_error, not_found, service_unavailable},
    helpers::{AuditLogEntry, validate_gstin, write_audit_log},
};

#[derive(Clone, Serialize, Deserialize, ToSchema, sqlx::FromRow)]
pub struct Party {
    pub id: Uuid,
    pub name: String,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub gstin: Option<String>,
    pub party_type: String,
    pub credit_limit_minor: i64,
    pub credit_period_days: i32,
    pub notes: Option<String>,
}

#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct PartyLedgerEntry {
    pub id: Uuid,
    pub entry_date: chrono::NaiveDate,
    pub entry_type: String,
    pub description: Option<String>,
    pub debit_minor: i64,
    pub credit_minor: i64,
    pub balance_minor: i64,
}

#[derive(Deserialize, ToSchema)]
pub struct PartyCreate {
    pub name: String,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub gstin: Option<String>,
    pub party_type: Option<String>,
    #[serde(default)]
    pub credit_limit_minor: Option<i64>,
    #[serde(default)]
    pub credit_period_days: Option<i32>,
    #[serde(default)]
    pub notes: Option<String>,
}

#[derive(Deserialize)]
pub struct PartyListQuery {
    pub q: Option<String>,
}

#[utoipa::path(
    post,
    path = "/api/v1/parties",
    request_body = PartyCreate,
    responses((status = 201, description = "Party created", body = Party))
)]
pub async fn create_party(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(input): Json<PartyCreate>,
) -> Result<(StatusCode, Json<Party>), ApiError> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let member = verified_writer_member(
        db,
        &headers,
        &["owner", "admin", "salesperson", "accountant"],
    )
    .await?;

    let party_type = input.party_type.unwrap_or_else(|| "customer".to_owned());
    if !matches!(party_type.as_str(), "customer" | "supplier" | "both") {
        return Err(bad_request("Unsupported party type"));
    }
    let name = input.name.trim();
    if name.is_empty() || name.len() > 200 {
        return Err(bad_request("Party name must be between 1 and 200 characters"));
    }
    let gstin = match input.gstin.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => Some(validate_gstin(raw).map_err(bad_request)?.0),
        None => None,
    };
    let credit_limit_minor = input.credit_limit_minor.unwrap_or(0);
    let credit_period_days = input.credit_period_days.unwrap_or(0);
    if credit_limit_minor < 0 || credit_period_days < 0 {
        return Err(bad_request("Credit limit and credit period cannot be negative"));
    }

    let mut tx = db.begin().await.map_err(database_error)?;
    let party = sqlx::query_as::<_, Party>(
        r#"INSERT INTO parties (
               business_id, name, phone, email, gstin, party_type,
               credit_limit_minor, credit_period_days, notes
           )
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
           RETURNING id, name, phone, email, gstin, party_type,
                     credit_limit_minor, credit_period_days, notes"#,
    )
    .bind(member.business_id)
    .bind(name)
    .bind(input.phone.as_deref().map(str::trim).filter(|s| !s.is_empty()))
    .bind(input.email.as_deref().map(str::trim).filter(|s| !s.is_empty()))
    .bind(gstin)
    .bind(party_type)
    .bind(credit_limit_minor)
    .bind(credit_period_days)
    .bind(input.notes.as_deref().map(str::trim).filter(|s| !s.is_empty()))
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;

    write_audit_log(
        &mut *tx,
        AuditLogEntry {
            business_id: member.business_id,
            actor_user_id: member.user_id,
            action: "create",
            entity_type: "party",
            entity_id: Some(party.id),
            before_data: None,
            after_data: serde_json::to_value(&party).ok(),
            idempotency_key: None,
        },
    )
    .await?;

    tx.commit().await.map_err(database_error)?;
    Ok((StatusCode::CREATED, Json(party)))
}

#[utoipa::path(
    put,
    path = "/api/v1/parties/{party_id}",
    params(("party_id" = Uuid, Path, description = "Party identifier")),
    request_body = PartyCreate,
    responses((status = 200, description = "Party updated", body = Party))
)]
pub async fn update_party(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(party_id): AxumPath<Uuid>,
    Json(input): Json<PartyCreate>,
) -> Result<Json<Party>, ApiError> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let member = verified_writer_member(
        db,
        &headers,
        &["owner", "admin", "salesperson", "accountant"],
    )
    .await?;

    let party_type = input.party_type.unwrap_or_else(|| "customer".to_owned());
    if !matches!(party_type.as_str(), "customer" | "supplier" | "both") {
        return Err(bad_request("Unsupported party type"));
    }
    let name = input.name.trim();
    if name.is_empty() || name.len() > 200 {
        return Err(bad_request("Party name must be between 1 and 200 characters"));
    }
    let gstin = match input.gstin.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => Some(validate_gstin(raw).map_err(bad_request)?.0),
        None => None,
    };
    let credit_limit_minor = input.credit_limit_minor.unwrap_or(0);
    let credit_period_days = input.credit_period_days.unwrap_or(0);
    if credit_limit_minor < 0 || credit_period_days < 0 {
        return Err(bad_request("Credit limit and credit period cannot be negative"));
    }

    let mut tx = db.begin().await.map_err(database_error)?;
    let before = sqlx::query_as::<_, Party>(
        r#"SELECT id, name, phone, email, gstin, party_type,
                  credit_limit_minor, credit_period_days, notes
           FROM parties
           WHERE id = $1 AND business_id = $2 AND deleted_at IS NULL
           FOR UPDATE"#,
    )
    .bind(party_id)
    .bind(member.business_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(database_error)?
    .ok_or_else(|| not_found("Party not found"))?;

    let updated = sqlx::query_as::<_, Party>(
        r#"UPDATE parties
           SET name = $3,
               phone = $4,
               email = $5,
               gstin = $6,
               party_type = $7,
               credit_limit_minor = $8,
               credit_period_days = $9,
               notes = $10,
               updated_at = NOW()
           WHERE id = $1 AND business_id = $2 AND deleted_at IS NULL
           RETURNING id, name, phone, email, gstin, party_type,
                     credit_limit_minor, credit_period_days, notes"#,
    )
    .bind(party_id)
    .bind(member.business_id)
    .bind(name)
    .bind(input.phone.as_deref().map(str::trim).filter(|s| !s.is_empty()))
    .bind(input.email.as_deref().map(str::trim).filter(|s| !s.is_empty()))
    .bind(gstin)
    .bind(party_type)
    .bind(credit_limit_minor)
    .bind(credit_period_days)
    .bind(input.notes.as_deref().map(str::trim).filter(|s| !s.is_empty()))
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;

    write_audit_log(
        &mut *tx,
        AuditLogEntry {
            business_id: member.business_id,
            actor_user_id: member.user_id,
            action: "update",
            entity_type: "party",
            entity_id: Some(updated.id),
            before_data: serde_json::to_value(&before).ok(),
            after_data: serde_json::to_value(&updated).ok(),
            idempotency_key: None,
        },
    )
    .await?;

    tx.commit().await.map_err(database_error)?;
    Ok(Json(updated))
}

#[utoipa::path(
    get,
    path = "/api/v1/parties",
    params(("q" = Option<String>, Query, description = "Optional search filter on name, phone, or GSTIN")),
    responses((status = 200, description = "List parties", body = [Party]))
)]
pub async fn list_parties(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<PartyListQuery>,
) -> Result<Json<Vec<Party>>, ApiError> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let member = verified_business_member(db, &headers).await?;
    let search = query
        .q
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| format!("%{s}%"));

    let parties = sqlx::query_as::<_, Party>(
        r#"SELECT id, name, phone, email, gstin, party_type,
                  credit_limit_minor, credit_period_days, notes
           FROM parties
           WHERE business_id = $1 AND deleted_at IS NULL
             AND ($2::TEXT IS NULL
                  OR name ILIKE $2
                  OR COALESCE(phone, '') ILIKE $2
                  OR COALESCE(gstin, '') ILIKE $2)
           ORDER BY name"#,
    )
    .bind(member.business_id)
    .bind(search)
    .fetch_all(db)
    .await
    .map_err(database_error)?;
    Ok(Json(parties))
}

#[utoipa::path(
    get,
    path = "/api/v1/parties/{party_id}/ledger",
    params(("party_id" = Uuid, Path, description = "Party identifier")),
    responses((status = 200, description = "Latest 500 party ledger entries", body = [PartyLedgerEntry]))
)]
pub async fn party_ledger(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(party_id): AxumPath<Uuid>,
) -> Result<Json<Vec<PartyLedgerEntry>>, ApiError> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let member = verified_business_member(db, &headers).await?;
    let party_exists = sqlx::query_scalar::<_, bool>(
        r#"SELECT EXISTS(
               SELECT 1 FROM parties
               WHERE id = $1 AND business_id = $2 AND deleted_at IS NULL
           )"#,
    )
    .bind(party_id)
    .bind(member.business_id)
    .fetch_one(db)
    .await
    .map_err(database_error)?;

    if !party_exists {
        return Err(not_found("Party not found"));
    }

    let entries = sqlx::query_as::<_, PartyLedgerEntry>(
        r#"WITH ledger AS (
               SELECT id, created_at, entry_date, entry_type, description,
                      debit_minor, credit_minor,
                      SUM(debit_minor - credit_minor) OVER (
                          ORDER BY entry_date, created_at,
                                   CASE WHEN entry_type IN ('invoice', 'purchase')
                                        THEN 0 ELSE 1 END,
                                   id
                          ROWS BETWEEN UNBOUNDED PRECEDING AND CURRENT ROW
                      )::BIGINT AS balance_minor
               FROM party_ledger
               WHERE business_id = $1 AND party_id = $2
           ), recent AS (
               SELECT ledger.*,
                      ROW_NUMBER() OVER (
                          ORDER BY entry_date DESC, created_at DESC,
                                   CASE WHEN entry_type IN ('invoice', 'purchase')
                                        THEN 1 ELSE 0 END,
                                   id DESC
                      ) AS recency
               FROM ledger
           )
           SELECT id, entry_date, entry_type, description,
                  debit_minor, credit_minor, balance_minor
           FROM recent
           WHERE recency <= 500
           ORDER BY entry_date, created_at,
                    CASE WHEN entry_type IN ('invoice', 'purchase')
                         THEN 0 ELSE 1 END,
                    id"#,
    )
    .bind(member.business_id)
    .bind(party_id)
    .fetch_all(db)
    .await
    .map_err(database_error)?;
    Ok(Json(entries))
}
