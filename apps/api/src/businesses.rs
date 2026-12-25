use std::sync::Arc;

use axum::{
    Json,
    extract::{Path as AxumPath, State},
    http::{HeaderMap, StatusCode},
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    auth::{authenticated_user, verified_business_member, verified_writer_member},
    error::{
        ApiError, AppState, bad_request, database_error, forbidden, service_unavailable,
    },
    helpers::{
        AuditLogEntry, validate_gstin, validate_ifsc, validate_image_data_url, validate_pan,
        validate_state_code, write_audit_log,
    },
    parties::{Address, normalize_address},
    pdf::InvoiceStyle,
};

#[derive(Deserialize, ToSchema)]
pub struct BusinessCreate {
    pub name: String,
    pub gstin: Option<String>,
    pub pan: Option<String>,
    pub state_code: Option<String>,
    #[serde(default)]
    pub phone: Option<String>,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub address: Option<Address>,
    #[serde(default)]
    pub logo_data_url: Option<String>,
    #[serde(default)]
    pub stamp_signature_data_url: Option<String>,
    #[serde(default)]
    pub bank_account_name: Option<String>,
    #[serde(default)]
    pub bank_name: Option<String>,
    #[serde(default)]
    pub bank_account_number: Option<String>,
    #[serde(default)]
    pub bank_ifsc: Option<String>,
    #[serde(default)]
    pub bank_branch: Option<String>,
    #[serde(default)]
    pub terms_and_conditions: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct Business {
    pub id: Uuid,
    pub name: String,
    pub gstin: Option<String>,
    pub pan: Option<String>,
    pub state_code: Option<String>,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub address: Option<serde_json::Value>,
    pub logo_data_url: Option<String>,
    pub stamp_signature_data_url: Option<String>,
    pub bank_account_name: Option<String>,
    pub bank_name: Option<String>,
    pub bank_account_number: Option<String>,
    pub bank_ifsc: Option<String>,
    pub bank_branch: Option<String>,
    pub terms_and_conditions: Option<String>,
    pub invoice_style: InvoiceStyle,
}

#[derive(sqlx::FromRow)]
struct BusinessRow {
    id: Uuid,
    name: String,
    gstin: Option<String>,
    pan: Option<String>,
    state_code: Option<String>,
    phone: Option<String>,
    email: Option<String>,
    address: Option<serde_json::Value>,
    logo_data_url: Option<String>,
    stamp_signature_data_url: Option<String>,
    bank_account_name: Option<String>,
    bank_name: Option<String>,
    bank_account_number: Option<String>,
    bank_ifsc: Option<String>,
    bank_branch: Option<String>,
    terms_and_conditions: Option<String>,
    invoice_style: serde_json::Value,
}

impl From<BusinessRow> for Business {
    fn from(row: BusinessRow) -> Self {
        Self {
            id: row.id,
            name: row.name,
            gstin: row.gstin,
            pan: row.pan,
            state_code: row.state_code,
            phone: row.phone,
            email: row.email,
            address: row.address,
            logo_data_url: row.logo_data_url,
            stamp_signature_data_url: row.stamp_signature_data_url,
            bank_account_name: row.bank_account_name,
            bank_name: row.bank_name,
            bank_account_number: row.bank_account_number,
            bank_ifsc: row.bank_ifsc,
            bank_branch: row.bank_branch,
            terms_and_conditions: row.terms_and_conditions,
            invoice_style: InvoiceStyle::from_json(Some(&row.invoice_style)),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct BusinessMembership {
    pub id: Uuid,
    pub name: String,
    pub gstin: Option<String>,
    pub pan: Option<String>,
    pub state_code: Option<String>,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub address: Option<serde_json::Value>,
    pub has_logo: bool,
    pub has_stamp_signature: bool,
    pub bank_account_name: Option<String>,
    pub bank_name: Option<String>,
    pub bank_account_number: Option<String>,
    pub bank_ifsc: Option<String>,
    pub bank_branch: Option<String>,
    pub terms_and_conditions: Option<String>,
    pub invoice_style: InvoiceStyle,
    pub role: String,
}

#[derive(sqlx::FromRow)]
struct BusinessMembershipRow {
    id: Uuid,
    name: String,
    gstin: Option<String>,
    pan: Option<String>,
    state_code: Option<String>,
    phone: Option<String>,
    email: Option<String>,
    address: Option<serde_json::Value>,
    has_logo: bool,
    has_stamp_signature: bool,
    bank_account_name: Option<String>,
    bank_name: Option<String>,
    bank_account_number: Option<String>,
    bank_ifsc: Option<String>,
    bank_branch: Option<String>,
    terms_and_conditions: Option<String>,
    invoice_style: serde_json::Value,
    role: String,
}

impl From<BusinessMembershipRow> for BusinessMembership {
    fn from(row: BusinessMembershipRow) -> Self {
        Self {
            id: row.id,
            name: row.name,
            gstin: row.gstin,
            pan: row.pan,
            state_code: row.state_code,
            phone: row.phone,
            email: row.email,
            address: row.address,
            has_logo: row.has_logo,
            has_stamp_signature: row.has_stamp_signature,
            bank_account_name: row.bank_account_name,
            bank_name: row.bank_name,
            bank_account_number: row.bank_account_number,
            bank_ifsc: row.bank_ifsc,
            bank_branch: row.bank_branch,
            terms_and_conditions: row.terms_and_conditions,
            invoice_style: InvoiceStyle::from_json(Some(&row.invoice_style)),
            role: row.role,
        }
    }
}

struct ValidatedBusiness {
    name: String,
    gstin: Option<String>,
    pan: Option<String>,
    state_code: Option<String>,
    phone: Option<String>,
    email: Option<String>,
    address: Option<serde_json::Value>,
    logo_data_url: Option<String>,
    stamp_signature_data_url: Option<String>,
    bank_account_name: Option<String>,
    bank_name: Option<String>,
    bank_account_number: Option<String>,
    bank_ifsc: Option<String>,
    bank_branch: Option<String>,
    terms_and_conditions: Option<String>,
}

fn clean_opt(value: &Option<String>) -> Option<String> {
    value
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn validate_business_fields(input: &BusinessCreate) -> Result<ValidatedBusiness, ApiError> {
    let name = input.name.trim().to_owned();
    if name.is_empty() || name.len() > 200 {
        return Err(bad_request("Business name must be between 1 and 200 characters"));
    }

    let (gstin, derived_state) = match clean_opt(&input.gstin) {
        Some(raw) => {
            let (normalized, state_code) = validate_gstin(&raw).map_err(bad_request)?;
            (Some(normalized), Some(state_code))
        }
        None => (None, None),
    };

    let pan = match clean_opt(&input.pan) {
        Some(raw) => Some(validate_pan(&raw).map_err(bad_request)?),
        None => gstin.as_ref().map(|g| g[2..12].to_owned()),
    };

    let explicit_state = match clean_opt(&input.state_code) {
        Some(raw) => Some(validate_state_code(&raw).map_err(bad_request)?),
        None => None,
    };

    if let (Some(explicit), Some(derived)) = (&explicit_state, &derived_state)
        && explicit != derived
    {
        return Err(bad_request("State code does not match the GSTIN prefix"));
    }

    let address = match &input.address {
        Some(addr) => normalize_address(addr)?,
        None => None,
    };
    let addr_state = address
        .as_ref()
        .and_then(|v| v.get("state_code"))
        .and_then(|v| v.as_str())
        .map(str::to_owned);

    let state_code = explicit_state.or(derived_state).or(addr_state);

    let logo_data_url = match clean_opt(&input.logo_data_url) {
        Some(raw) => Some(validate_image_data_url(&raw, "Logo").map_err(bad_request)?),
        None => None,
    };
    let stamp_signature_data_url = match clean_opt(&input.stamp_signature_data_url) {
        Some(raw) => {
            Some(validate_image_data_url(&raw, "Stamp & signature").map_err(bad_request)?)
        }
        None => None,
    };
    let bank_ifsc = match clean_opt(&input.bank_ifsc) {
        Some(raw) => Some(validate_ifsc(&raw).map_err(bad_request)?),
        None => None,
    };

    Ok(ValidatedBusiness {
        name,
        gstin,
        pan,
        state_code,
        phone: clean_opt(&input.phone),
        email: clean_opt(&input.email),
        address,
        logo_data_url,
        stamp_signature_data_url,
        bank_account_name: clean_opt(&input.bank_account_name),
        bank_name: clean_opt(&input.bank_name),
        bank_account_number: clean_opt(&input.bank_account_number),
        bank_ifsc,
        bank_branch: clean_opt(&input.bank_branch),
        terms_and_conditions: clean_opt(&input.terms_and_conditions),
    })
}

fn redacted_audit(business: &Business) -> serde_json::Value {
    serde_json::json!({
        "id": business.id,
        "name": business.name,
        "gstin": business.gstin,
        "pan": business.pan,
        "state_code": business.state_code,
        "phone": business.phone,
        "email": business.email,
        "has_logo": business.logo_data_url.is_some(),
        "has_stamp_signature": business.stamp_signature_data_url.is_some(),
        "bank_name": business.bank_name,
        "bank_ifsc": business.bank_ifsc,
    })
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
    let user_id = authenticated_user(db, &state, &headers).await?;
    let rows = sqlx::query_as::<_, BusinessMembershipRow>(
        r#"SELECT b.id, b.name, b.gstin, b.pan, b.state_code, b.phone, b.email, b.address,
                  (b.logo_data_url IS NOT NULL) AS has_logo,
                  (b.stamp_signature_data_url IS NOT NULL) AS has_stamp_signature,
                  b.bank_account_name, b.bank_name, b.bank_account_number,
                  b.bank_ifsc, b.bank_branch, b.terms_and_conditions, b.invoice_style, m.role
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
    Ok(Json(rows.into_iter().map(Into::into).collect()))
}

#[utoipa::path(
    get,
    path = "/api/v1/businesses/{business_id}",
    params(("business_id" = Uuid, Path, description = "Business identifier")),
    responses((status = 200, description = "Full business profile including branding images", body = Business))
)]
pub async fn get_business(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(target_id): AxumPath<Uuid>,
) -> Result<Json<Business>, ApiError> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let member = verified_business_member(db, &state, &headers).await?;
    if member.business_id != target_id {
        return Err(forbidden("Business ID does not match active business header"));
    }
    let row = sqlx::query_as::<_, BusinessRow>(
        r#"SELECT id, name, gstin, pan, state_code, phone, email, address,
                  logo_data_url, stamp_signature_data_url,
                  bank_account_name, bank_name, bank_account_number,
                  bank_ifsc, bank_branch, terms_and_conditions, invoice_style
           FROM businesses
           WHERE id = $1 AND deleted_at IS NULL"#,
    )
    .bind(member.business_id)
    .fetch_one(db)
    .await
    .map_err(database_error)?;
    Ok(Json(row.into()))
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
    let user_id = authenticated_user(db, &state, &headers).await?;
    let valid = validate_business_fields(&input)?;

    let mut tx = db.begin().await.map_err(database_error)?;
    let row = sqlx::query_as::<_, BusinessRow>(
        r#"INSERT INTO businesses (
               name, gstin, pan, state_code, phone, email, address,
               logo_data_url, stamp_signature_data_url,
               bank_account_name, bank_name, bank_account_number,
               bank_ifsc, bank_branch, terms_and_conditions
           )
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15)
           RETURNING id, name, gstin, pan, state_code, phone, email, address,
                     logo_data_url, stamp_signature_data_url,
                     bank_account_name, bank_name, bank_account_number,
                     bank_ifsc, bank_branch, terms_and_conditions, invoice_style"#,
    )
    .bind(valid.name)
    .bind(valid.gstin)
    .bind(valid.pan)
    .bind(valid.state_code)
    .bind(valid.phone)
    .bind(valid.email)
    .bind(valid.address)
    .bind(valid.logo_data_url)
    .bind(valid.stamp_signature_data_url)
    .bind(valid.bank_account_name)
    .bind(valid.bank_name)
    .bind(valid.bank_account_number)
    .bind(valid.bank_ifsc)
    .bind(valid.bank_branch)
    .bind(valid.terms_and_conditions)
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;
    let business: Business = row.into();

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
            after_data: Some(redacted_audit(&business)),
            idempotency_key: None,
        },
    )
    .await?;

    tx.commit().await.map_err(database_error)?;
    Ok((StatusCode::CREATED, Json(business)))
}

#[utoipa::path(
    put,
    path = "/api/v1/businesses/{business_id}",
    params(("business_id" = Uuid, Path, description = "Business identifier")),
    request_body = BusinessCreate,
    responses((status = 200, description = "Business updated", body = Business))
)]
pub async fn update_business(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(target_id): AxumPath<Uuid>,
    Json(input): Json<BusinessCreate>,
) -> Result<Json<Business>, ApiError> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let member = verified_writer_member(db, &state, &headers, &["owner", "admin"]).await?;
    if member.business_id != target_id {
        return Err(forbidden("Business ID does not match active business header"));
    }
    let valid = validate_business_fields(&input)?;

    let mut tx = db.begin().await.map_err(database_error)?;
    let before_row = sqlx::query_as::<_, BusinessRow>(
        r#"SELECT id, name, gstin, pan, state_code, phone, email, address,
                  logo_data_url, stamp_signature_data_url,
                  bank_account_name, bank_name, bank_account_number,
                  bank_ifsc, bank_branch, terms_and_conditions, invoice_style
           FROM businesses
           WHERE id = $1 AND deleted_at IS NULL
           FOR UPDATE"#,
    )
    .bind(member.business_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;
    let before: Business = before_row.into();

    let updated_row = sqlx::query_as::<_, BusinessRow>(
        r#"UPDATE businesses
           SET name = $2,
               gstin = $3,
               pan = $4,
               state_code = $5,
               phone = $6,
               email = $7,
               address = $8,
               logo_data_url = $9,
               stamp_signature_data_url = $10,
               bank_account_name = $11,
               bank_name = $12,
               bank_account_number = $13,
               bank_ifsc = $14,
               bank_branch = $15,
               terms_and_conditions = $16,
               updated_at = NOW()
           WHERE id = $1 AND deleted_at IS NULL
           RETURNING id, name, gstin, pan, state_code, phone, email, address,
                     logo_data_url, stamp_signature_data_url,
                     bank_account_name, bank_name, bank_account_number,
                     bank_ifsc, bank_branch, terms_and_conditions, invoice_style"#,
    )
    .bind(member.business_id)
    .bind(valid.name)
    .bind(valid.gstin)
    .bind(valid.pan)
    .bind(valid.state_code)
    .bind(valid.phone)
    .bind(valid.email)
    .bind(valid.address)
    .bind(valid.logo_data_url)
    .bind(valid.stamp_signature_data_url)
    .bind(valid.bank_account_name)
    .bind(valid.bank_name)
    .bind(valid.bank_account_number)
    .bind(valid.bank_ifsc)
    .bind(valid.bank_branch)
    .bind(valid.terms_and_conditions)
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;
    let updated: Business = updated_row.into();

    write_audit_log(
        &mut *tx,
        AuditLogEntry {
            business_id: member.business_id,
            actor_user_id: member.user_id,
            action: "update",
            entity_type: "business",
            entity_id: Some(updated.id),
            before_data: Some(redacted_audit(&before)),
            after_data: Some(redacted_audit(&updated)),
            idempotency_key: None,
        },
    )
    .await?;

    tx.commit().await.map_err(database_error)?;
    Ok(Json(updated))
}

#[utoipa::path(
    put,
    path = "/api/v1/businesses/{business_id}/invoice-style",
    params(("business_id" = Uuid, Path, description = "Business identifier")),
    request_body = InvoiceStyle,
    responses((status = 200, description = "Invoice design style updated", body = InvoiceStyle))
)]
pub async fn update_invoice_style(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(target_id): AxumPath<Uuid>,
    Json(input): Json<InvoiceStyle>,
) -> Result<Json<InvoiceStyle>, ApiError> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let member = verified_writer_member(db, &state, &headers, &["owner", "admin"]).await?;
    if member.business_id != target_id {
        return Err(forbidden("Business ID does not match active business header"));
    }
    let style = input.validate().map_err(bad_request)?;
    let style_json = serde_json::to_value(&style)
        .map_err(|_| bad_request("Invalid invoice style payload"))?;

    let mut tx = db.begin().await.map_err(database_error)?;
    let before_json = sqlx::query_scalar::<_, serde_json::Value>(
        r#"SELECT invoice_style FROM businesses WHERE id = $1 AND deleted_at IS NULL FOR UPDATE"#,
    )
    .bind(member.business_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;

    sqlx::query(
        r#"UPDATE businesses SET invoice_style = $2, updated_at = NOW()
           WHERE id = $1 AND deleted_at IS NULL"#,
    )
    .bind(member.business_id)
    .bind(&style_json)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;

    write_audit_log(
        &mut *tx,
        AuditLogEntry {
            business_id: member.business_id,
            actor_user_id: member.user_id,
            action: "update_style",
            entity_type: "business",
            entity_id: Some(member.business_id),
            before_data: Some(before_json),
            after_data: Some(style_json),
            idempotency_key: None,
        },
    )
    .await?;

    tx.commit().await.map_err(database_error)?;
    Ok(Json(style))
}
