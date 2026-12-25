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
    error::{
        ApiError, AppState, bad_request, conflict, database_error, not_found, service_unavailable,
    },
    helpers::{AuditLogEntry, normalize_pagination, write_audit_log},
};

#[derive(Clone, Serialize, Deserialize, ToSchema, sqlx::FromRow)]
pub struct Item {
    pub id: Uuid,
    pub name: String,
    pub description: Option<String>,
    pub item_code: Option<String>,
    pub barcode: Option<String>,
    pub hsn_sac: Option<String>,
    pub item_type: String,
    pub unit: String,
    pub sale_price_minor: i64,
    pub purchase_price_minor: i64,
    pub mrp_minor: i64,
    pub tax_rate_basis_points: i32,
    pub low_stock_quantity_minor: i64,
}

#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct Account {
    pub id: Uuid,
    pub code: String,
    pub name: String,
    pub account_type: String,
}

#[derive(Deserialize, ToSchema)]
pub struct ItemCreate {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    pub item_code: Option<String>,
    pub barcode: Option<String>,
    pub hsn_sac: Option<String>,
    #[serde(default)]
    pub item_type: Option<String>,
    pub unit: Option<String>,
    pub sale_price_minor: i64,
    pub purchase_price_minor: Option<i64>,
    #[serde(default)]
    pub mrp_minor: Option<i64>,
    pub tax_rate_basis_points: Option<i32>,
    pub low_stock_quantity_minor: Option<i64>,
}

#[derive(Deserialize)]
pub struct ItemListQuery {
    pub q: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Deserialize)]
pub struct PaginationQuery {
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct StockSummary {
    pub item_id: Uuid,
    pub name: String,
    pub item_code: Option<String>,
    pub unit: String,
    pub on_hand_quantity_minor: i64,
    pub low_stock_quantity_minor: i64,
    pub is_low_stock: bool,
}

fn map_item_db_error(error: sqlx::Error) -> ApiError {
    if matches!(error.as_database_error().and_then(|e| e.code()), Some(code) if code == "23505") {
        conflict("An item with this item code or barcode already exists")
    } else {
        database_error(error)
    }
}

fn validate_item_input(input: &ItemCreate) -> Result<(&str, String, i64, i64, i32, i64), ApiError> {
    let name = input.name.trim();
    if name.is_empty() || name.len() > 200 {
        return Err(bad_request("Item name must be between 1 and 200 characters"));
    }
    let item_type = input.item_type.clone().unwrap_or_else(|| "product".to_owned());
    if !matches!(item_type.as_str(), "product" | "service") {
        return Err(bad_request("Item type must be 'product' or 'service'"));
    }
    let purchase_price_minor = input.purchase_price_minor.unwrap_or(0);
    let mrp_minor = input.mrp_minor.unwrap_or(0);
    let tax_rate_basis_points = input.tax_rate_basis_points.unwrap_or(0);
    let low_stock_quantity_minor = input.low_stock_quantity_minor.unwrap_or(0);

    if input.sale_price_minor < 0
        || purchase_price_minor < 0
        || mrp_minor < 0
        || !(0..=10_000).contains(&tax_rate_basis_points)
    {
        return Err(bad_request(
            "Prices must be non-negative and GST rate must be between 0 and 100 percent",
        ));
    }
    if low_stock_quantity_minor < 0 {
        return Err(bad_request("Low-stock quantity cannot be negative"));
    }
    Ok((
        name,
        item_type,
        purchase_price_minor,
        mrp_minor,
        tax_rate_basis_points,
        low_stock_quantity_minor,
    ))
}

#[utoipa::path(
    post,
    path = "/api/v1/items",
    request_body = ItemCreate,
    responses((status = 201, description = "Item created", body = Item))
)]
pub async fn create_item(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(input): Json<ItemCreate>,
) -> Result<(StatusCode, Json<Item>), ApiError> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let member = verified_writer_member(
        db,
        &state,
        &headers,
        &["owner", "admin", "salesperson", "accountant"],
    )
    .await?;

    let (
        name,
        item_type,
        purchase_price_minor,
        mrp_minor,
        tax_rate_basis_points,
        low_stock_quantity_minor,
    ) = validate_item_input(&input)?;

    let mut tx = db.begin().await.map_err(database_error)?;
    let item = sqlx::query_as::<_, Item>(
        r#"INSERT INTO items (
               business_id, name, description, item_code, barcode, hsn_sac, item_type, unit,
               sale_price_minor, purchase_price_minor, mrp_minor,
               tax_rate_basis_points, low_stock_quantity
           )
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13::BIGINT::NUMERIC / 1000)
           RETURNING id, name, description, item_code, barcode, hsn_sac, item_type, unit,
                     sale_price_minor, purchase_price_minor, mrp_minor,
                     tax_rate_basis_points,
                     ROUND(low_stock_quantity * 1000)::BIGINT AS low_stock_quantity_minor"#,
    )
    .bind(member.business_id)
    .bind(name)
    .bind(input.description.as_deref().map(str::trim).filter(|s| !s.is_empty()))
    .bind(input.item_code.as_deref().map(str::trim).filter(|s| !s.is_empty()))
    .bind(input.barcode.as_deref().map(str::trim).filter(|s| !s.is_empty()))
    .bind(input.hsn_sac.as_deref().map(str::trim).filter(|s| !s.is_empty()))
    .bind(item_type)
    .bind(
        input
            .unit
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("pcs"),
    )
    .bind(input.sale_price_minor)
    .bind(purchase_price_minor)
    .bind(mrp_minor)
    .bind(tax_rate_basis_points)
    .bind(low_stock_quantity_minor)
    .fetch_one(&mut *tx)
    .await
    .map_err(map_item_db_error)?;

    write_audit_log(
        &mut *tx,
        AuditLogEntry {
            business_id: member.business_id,
            actor_user_id: member.user_id,
            action: "create",
            entity_type: "item",
            entity_id: Some(item.id),
            before_data: None,
            after_data: serde_json::to_value(&item).ok(),
            idempotency_key: None,
        },
    )
    .await?;

    tx.commit().await.map_err(database_error)?;
    Ok((StatusCode::CREATED, Json(item)))
}

#[utoipa::path(
    put,
    path = "/api/v1/items/{item_id}",
    params(("item_id" = Uuid, Path, description = "Item identifier")),
    request_body = ItemCreate,
    responses((status = 200, description = "Item updated", body = Item))
)]
pub async fn update_item(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(item_id): AxumPath<Uuid>,
    Json(input): Json<ItemCreate>,
) -> Result<Json<Item>, ApiError> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let member = verified_writer_member(
        db,
        &state,
        &headers,
        &["owner", "admin", "salesperson", "accountant"],
    )
    .await?;

    let (
        name,
        item_type,
        purchase_price_minor,
        mrp_minor,
        tax_rate_basis_points,
        low_stock_quantity_minor,
    ) = validate_item_input(&input)?;

    let mut tx = db.begin().await.map_err(database_error)?;
    let before = sqlx::query_as::<_, Item>(
        r#"SELECT id, name, description, item_code, barcode, hsn_sac, item_type, unit,
                  sale_price_minor, purchase_price_minor, mrp_minor,
                  tax_rate_basis_points,
                  ROUND(low_stock_quantity * 1000)::BIGINT AS low_stock_quantity_minor
           FROM items
           WHERE id = $1 AND business_id = $2 AND deleted_at IS NULL
           FOR UPDATE"#,
    )
    .bind(item_id)
    .bind(member.business_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(database_error)?
    .ok_or_else(|| not_found("Item not found"))?;

    let updated = sqlx::query_as::<_, Item>(
        r#"UPDATE items
           SET name = $3,
               description = $4,
               item_code = $5,
               barcode = $6,
               hsn_sac = $7,
               item_type = $8,
               unit = $9,
               sale_price_minor = $10,
               purchase_price_minor = $11,
               mrp_minor = $12,
               tax_rate_basis_points = $13,
               low_stock_quantity = $14::BIGINT::NUMERIC / 1000,
               updated_at = NOW()
           WHERE id = $1 AND business_id = $2 AND deleted_at IS NULL
           RETURNING id, name, description, item_code, barcode, hsn_sac, item_type, unit,
                     sale_price_minor, purchase_price_minor, mrp_minor,
                     tax_rate_basis_points,
                     ROUND(low_stock_quantity * 1000)::BIGINT AS low_stock_quantity_minor"#,
    )
    .bind(item_id)
    .bind(member.business_id)
    .bind(name)
    .bind(input.description.as_deref().map(str::trim).filter(|s| !s.is_empty()))
    .bind(input.item_code.as_deref().map(str::trim).filter(|s| !s.is_empty()))
    .bind(input.barcode.as_deref().map(str::trim).filter(|s| !s.is_empty()))
    .bind(input.hsn_sac.as_deref().map(str::trim).filter(|s| !s.is_empty()))
    .bind(item_type)
    .bind(
        input
            .unit
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("pcs"),
    )
    .bind(input.sale_price_minor)
    .bind(purchase_price_minor)
    .bind(mrp_minor)
    .bind(tax_rate_basis_points)
    .bind(low_stock_quantity_minor)
    .fetch_one(&mut *tx)
    .await
    .map_err(map_item_db_error)?;

    write_audit_log(
        &mut *tx,
        AuditLogEntry {
            business_id: member.business_id,
            actor_user_id: member.user_id,
            action: "update",
            entity_type: "item",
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
    path = "/api/v1/items",
    params(
        ("q" = Option<String>, Query, description = "Optional search filter on name, item code, barcode, or HSN/SAC"),
        ("limit" = Option<i64>, Query, description = "Page size (default 100, max 500)"),
        ("offset" = Option<i64>, Query, description = "Offset for pagination (default 0)")
    ),
    responses((status = 200, description = "List items", body = [Item]))
)]
pub async fn list_items(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<ItemListQuery>,
) -> Result<Json<Vec<Item>>, ApiError> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let member = verified_business_member(db, &state, &headers).await?;
    let (limit, offset) = normalize_pagination(query.limit, query.offset);
    let search = query
        .q
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| format!("%{s}%"));

    let items = sqlx::query_as::<_, Item>(
        r#"SELECT id, name, description, item_code, barcode, hsn_sac, item_type, unit,
                  sale_price_minor, purchase_price_minor, mrp_minor,
                  tax_rate_basis_points,
                  ROUND(low_stock_quantity * 1000)::BIGINT AS low_stock_quantity_minor
           FROM items
           WHERE business_id = $1 AND deleted_at IS NULL
             AND ($2::TEXT IS NULL
                  OR name ILIKE $2
                  OR COALESCE(description, '') ILIKE $2
                  OR COALESCE(item_code, '') ILIKE $2
                  OR COALESCE(barcode, '') ILIKE $2
                  OR COALESCE(hsn_sac, '') ILIKE $2)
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
    Ok(Json(items))
}

#[utoipa::path(
    get,
    path = "/api/v1/inventory",
    params(
        ("limit" = Option<i64>, Query, description = "Page size (default 100, max 500)"),
        ("offset" = Option<i64>, Query, description = "Offset for pagination (default 0)")
    ),
    responses((status = 200, description = "Current item quantities from stock movements", body = [StockSummary]))
)]
pub async fn list_inventory(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<PaginationQuery>,
) -> Result<Json<Vec<StockSummary>>, ApiError> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let member = verified_business_member(db, &state, &headers).await?;
    let (limit, offset) = normalize_pagination(query.limit, query.offset);
    let stock = sqlx::query_as::<_, StockSummary>(
        r#"SELECT i.id AS item_id, i.name, i.item_code, i.unit,
                  COALESCE(SUM(sl.quantity_change_minor), 0)::BIGINT
                      AS on_hand_quantity_minor,
                  ROUND(i.low_stock_quantity * 1000)::BIGINT
                      AS low_stock_quantity_minor,
                  ((i.low_stock_quantity > 0
                    AND COALESCE(SUM(sl.quantity_change_minor), 0)::NUMERIC / 1000
                        <= i.low_stock_quantity)
                   OR COALESCE(SUM(sl.quantity_change_minor), 0) < 0) AS is_low_stock
           FROM items AS i
           LEFT JOIN stock_ledger AS sl
               ON sl.item_id = i.id AND sl.business_id = i.business_id
           WHERE i.business_id = $1 AND i.deleted_at IS NULL
           GROUP BY i.id
           ORDER BY i.name
           LIMIT $2 OFFSET $3"#,
    )
    .bind(member.business_id)
    .bind(limit)
    .bind(offset)
    .fetch_all(db)
    .await
    .map_err(database_error)?;
    Ok(Json(stock))
}

#[utoipa::path(
    get,
    path = "/api/v1/accounts",
    responses((status = 200, description = "List active accounting accounts", body = [Account]))
)]
pub async fn list_accounts(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<Vec<Account>>, ApiError> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let member = verified_business_member(db, &state, &headers).await?;
    let accounts = sqlx::query_as::<_, Account>(
        r#"SELECT id, code, name, account_type
           FROM accounts
           WHERE business_id = $1 AND active = TRUE
           ORDER BY code"#,
    )
    .bind(member.business_id)
    .fetch_all(db)
    .await
    .map_err(database_error)?;
    Ok(Json(accounts))
}
