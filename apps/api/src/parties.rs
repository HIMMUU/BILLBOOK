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
    helpers::{
        AuditLogEntry, indian_state_name, normalize_pagination, state_code_from_name,
        validate_gstin, validate_pincode, validate_state_code, write_audit_log,
    },
};

#[derive(Clone, Serialize, Deserialize, ToSchema, Default)]
pub struct Address {
    #[serde(default)]
    pub line1: String,
    #[serde(default)]
    pub line2: Option<String>,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub state_code: Option<String>,
    #[serde(default)]
    pub pincode: String,
}

pub fn normalize_address(addr: &Address) -> Result<Option<serde_json::Value>, ApiError> {
    let line1 = addr.line1.trim();
    let line2 = addr.line2.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let state_raw = addr.state.trim();
    let code_raw = addr
        .state_code
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let pincode_raw = addr.pincode.trim();

    if line1.is_empty() && line2.is_none() && state_raw.is_empty() && code_raw.is_none() && pincode_raw.is_empty() {
        return Ok(None);
    }

    let state_code = if let Some(code) = code_raw {
        Some(validate_state_code(code).map_err(bad_request)?)
    } else if !state_raw.is_empty() {
        state_code_from_name(state_raw).map(str::to_owned)
    } else {
        None
    };

    let state = if !state_raw.is_empty() {
        state_raw.to_owned()
    } else if let Some(ref code) = state_code {
        indian_state_name(code).unwrap_or(code).to_owned()
    } else {
        String::new()
    };

    let pincode = if !pincode_raw.is_empty() {
        validate_pincode(pincode_raw).map_err(bad_request)?
    } else {
        String::new()
    };

    let normalized = Address {
        line1: line1.to_owned(),
        line2: line2.map(str::to_owned),
        state,
        state_code,
        pincode,
    };

    let value = serde_json::to_value(normalized)
        .map_err(|_| bad_request("Invalid address payload"))?;
    Ok(Some(value))
}

#[derive(Clone, Serialize, Deserialize, ToSchema, sqlx::FromRow)]
pub struct Party {
    pub id: Uuid,
    pub name: String,
    pub contact_name: Option<String>,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub gstin: Option<String>,
    pub party_type: String,
    pub billing_address: Option<serde_json::Value>,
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
    #[serde(default)]
    pub contact_name: Option<String>,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub gstin: Option<String>,
    pub party_type: Option<String>,
    #[serde(default)]
    pub billing_address: Option<Address>,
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
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

struct ValidatedParty {
    name: String,
    contact_name: Option<String>,
    phone: Option<String>,
    email: Option<String>,
    gstin: Option<String>,
    party_type: String,
    billing_address: Option<serde_json::Value>,
    credit_limit_minor: i64,
    credit_period_days: i32,
    notes: Option<String>,
}

fn validate_party_input(input: &PartyCreate) -> Result<ValidatedParty, ApiError> {
    let party_type = input
        .party_type
        .clone()
        .unwrap_or_else(|| "customer".to_owned());
    if !matches!(party_type.as_str(), "customer" | "supplier" | "both") {
        return Err(bad_request("Unsupported party type"));
    }
    let name = input.name.trim().to_owned();
    if name.is_empty() || name.len() > 200 {
        return Err(bad_request("Client / party name must be between 1 and 200 characters"));
    }
    let contact_name = input
        .contact_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let phone = input
        .phone
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let email = input
        .email
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    if let Some(ref e) = email
        && !e.contains('@')
    {
        return Err(bad_request("Enter a valid email address"));
    }
    let gstin = match input
        .gstin
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => Some(validate_gstin(raw).map_err(bad_request)?.0),
        None => None,
    };

    let billing_address = match &input.billing_address {
        Some(addr) => normalize_address(addr)?,
        None => None,
    };

    let credit_limit_minor = input.credit_limit_minor.unwrap_or(0);
    let credit_period_days = input.credit_period_days.unwrap_or(0);
    if credit_limit_minor < 0 || credit_period_days < 0 {
        return Err(bad_request("Credit limit and credit period cannot be negative"));
    }
    let notes = input
        .notes
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);

    Ok(ValidatedParty {
        name,
        contact_name,
        phone,
        email,
        gstin,
        party_type,
        billing_address,
        credit_limit_minor,
        credit_period_days,
        notes,
    })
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
        &state,
        &headers,
        &["owner", "admin", "salesperson", "accountant"],
    )
    .await?;

    let valid = validate_party_input(&input)?;

    let mut tx = db.begin().await.map_err(database_error)?;
    let party = sqlx::query_as::<_, Party>(
        r#"INSERT INTO parties (
               business_id, name, contact_name, phone, email, gstin, party_type,
               billing_address, credit_limit_minor, credit_period_days, notes
           )
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
           RETURNING id, name, contact_name, phone, email, gstin, party_type,
                     billing_address, credit_limit_minor, credit_period_days, notes"#,
    )
    .bind(member.business_id)
    .bind(valid.name)
    .bind(valid.contact_name)
    .bind(valid.phone)
    .bind(valid.email)
    .bind(valid.gstin)
    .bind(valid.party_type)
    .bind(valid.billing_address)
    .bind(valid.credit_limit_minor)
    .bind(valid.credit_period_days)
    .bind(valid.notes)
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
        &state,
        &headers,
        &["owner", "admin", "salesperson", "accountant"],
    )
    .await?;

    let valid = validate_party_input(&input)?;

    let mut tx = db.begin().await.map_err(database_error)?;
    let before = sqlx::query_as::<_, Party>(
        r#"SELECT id, name, contact_name, phone, email, gstin, party_type,
                  billing_address, credit_limit_minor, credit_period_days, notes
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
               contact_name = $4,
               phone = $5,
               email = $6,
               gstin = $7,
               party_type = $8,
               billing_address = $9,
               credit_limit_minor = $10,
               credit_period_days = $11,
               notes = $12,
               updated_at = NOW()
           WHERE id = $1 AND business_id = $2 AND deleted_at IS NULL
           RETURNING id, name, contact_name, phone, email, gstin, party_type,
                     billing_address, credit_limit_minor, credit_period_days, notes"#,
    )
    .bind(party_id)
    .bind(member.business_id)
    .bind(valid.name)
    .bind(valid.contact_name)
    .bind(valid.phone)
    .bind(valid.email)
    .bind(valid.gstin)
    .bind(valid.party_type)
    .bind(valid.billing_address)
    .bind(valid.credit_limit_minor)
    .bind(valid.credit_period_days)
    .bind(valid.notes)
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
    params(
        ("q" = Option<String>, Query, description = "Optional search filter on name, contact, phone, email, or GSTIN"),
        ("limit" = Option<i64>, Query, description = "Page size (default 100, max 500)"),
        ("offset" = Option<i64>, Query, description = "Offset for pagination (default 0)")
    ),
    responses((status = 200, description = "List parties", body = [Party]))
)]
pub async fn list_parties(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<PartyListQuery>,
) -> Result<Json<Vec<Party>>, ApiError> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let member = verified_business_member(db, &state, &headers).await?;
    let (limit, offset) = normalize_pagination(query.limit, query.offset);
    let search = query
        .q
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| format!("%{s}%"));

    let parties = sqlx::query_as::<_, Party>(
        r#"SELECT id, name, contact_name, phone, email, gstin, party_type,
                  billing_address, credit_limit_minor, credit_period_days, notes
           FROM parties
           WHERE business_id = $1 AND deleted_at IS NULL
             AND ($2::TEXT IS NULL
                  OR name ILIKE $2
                  OR COALESCE(contact_name, '') ILIKE $2
                  OR COALESCE(phone, '') ILIKE $2
                  OR COALESCE(email, '') ILIKE $2
                  OR COALESCE(gstin, '') ILIKE $2)
           ORDER BY name
           LIMIT $3 OFFSET $4"#,
    )
    .bind(member.business_id)
    .bind(search)
    .bind(limit)
    .bind(offset)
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
    let member = verified_business_member(db, &state, &headers).await?;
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
