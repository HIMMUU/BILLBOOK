use std::{collections::HashSet, sync::Arc};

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
        ApiError, AppState, bad_request, database_error, internal_error, not_found,
        service_unavailable,
    },
    helpers::{
        AuditLogEntry, IdempotencyOutcome, calculate_invoice_line, complete_idempotency,
        extract_idempotency_key, hash_request_payload, next_document_number,
        payment_account_code, post_journal_entry, proportional_return_amount, reserve_idempotency,
        validate_payment_mode, write_audit_log,
    },
};

#[derive(Deserialize, Serialize, ToSchema)]
pub struct InvoiceLineCreate {
    pub item_id: Uuid,
    pub quantity_minor: i64,
    pub discount_minor: i64,
}

#[derive(Deserialize, Serialize, ToSchema)]
pub struct InvoiceCreate {
    pub party_id: Option<Uuid>,
    pub transaction_date: chrono::NaiveDate,
    pub due_date: Option<chrono::NaiveDate>,
    pub place_of_supply: Option<String>,
    pub amount_paid_minor: i64,
    #[serde(default)]
    pub payment_mode: Option<String>,
    pub lines: Vec<InvoiceLineCreate>,
}

#[derive(Deserialize, Serialize, ToSchema, sqlx::FromRow)]
pub struct Invoice {
    pub id: Uuid,
    pub document_number: Option<String>,
    pub status: String,
    pub subtotal_minor: i64,
    pub tax_minor: i64,
    pub grand_total_minor: i64,
}

#[derive(Deserialize, Serialize, ToSchema)]
pub struct SalesReturnLineCreate {
    pub source_line_id: Uuid,
    pub quantity_minor: i64,
}

#[derive(Deserialize, Serialize, ToSchema)]
pub struct SalesReturnCreate {
    pub invoice_id: Uuid,
    pub return_date: chrono::NaiveDate,
    pub lines: Vec<SalesReturnLineCreate>,
}

#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct SalesReturnableLine {
    pub source_line_id: Uuid,
    pub item_id: Uuid,
    pub item_name: String,
    pub source_quantity_minor: i64,
    pub returned_quantity_minor: i64,
    pub remaining_quantity_minor: i64,
    pub unit: String,
    pub unit_price_minor: i64,
    pub tax_rate_basis_points: i32,
    pub source_discount_minor: i64,
    pub returned_discount_minor: i64,
    pub source_subtotal_minor: i64,
    pub returned_subtotal_minor: i64,
    pub source_tax_minor: i64,
    pub returned_tax_minor: i64,
    pub source_total_minor: i64,
    pub returned_total_minor: i64,
    pub unit_cost_minor: Option<i64>,
    pub source_cost_minor: i64,
    pub returned_cost_minor: i64,
}

#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct TransactionSummary {
    pub id: Uuid,
    pub party_id: Option<Uuid>,
    pub document_type: String,
    pub document_number: Option<String>,
    pub transaction_date: chrono::NaiveDate,
    pub party_name: Option<String>,
    pub grand_total_minor: i64,
    pub amount_paid_minor: i64,
    pub amount_returned_minor: i64,
    pub status: String,
    pub payment_status: String,
}

#[derive(Deserialize)]
pub struct TransactionsQuery {
    pub q: Option<String>,
    pub document_type: Option<String>,
    pub payment_status: Option<String>,
}

const SALES_RETURNABLE_LINES_QUERY: &str = r#"
    SELECT
        tl.id AS source_line_id,
        tl.item_id,
        i.name AS item_name,
        tl.quantity_minor AS source_quantity_minor,
        COALESCE(SUM(srl.quantity_minor), 0)::BIGINT AS returned_quantity_minor,
        (tl.quantity_minor - COALESCE(SUM(srl.quantity_minor), 0))::BIGINT
            AS remaining_quantity_minor,
        tl.unit,
        tl.unit_price_minor,
        tl.tax_rate_basis_points,
        tl.discount_minor AS source_discount_minor,
        COALESCE(SUM(srl.discount_minor), 0)::BIGINT AS returned_discount_minor,
        (tl.line_total_minor - tl.tax_minor)::BIGINT AS source_subtotal_minor,
        COALESCE(SUM(srl.subtotal_minor), 0)::BIGINT AS returned_subtotal_minor,
        tl.tax_minor AS source_tax_minor,
        COALESCE(SUM(srl.tax_minor), 0)::BIGINT AS returned_tax_minor,
        tl.line_total_minor AS source_total_minor,
        COALESCE(SUM(srl.total_minor), 0)::BIGINT AS returned_total_minor,
        tl.unit_cost_minor,
        COALESCE(
            (tl.quantity_minor::NUMERIC * tl.unit_cost_minor / 1000)::BIGINT,
            0
        ) AS source_cost_minor,
        COALESCE(SUM(srl.cost_minor), 0)::BIGINT AS returned_cost_minor
    FROM transactions AS t
    JOIN transaction_lines AS tl ON tl.transaction_id = t.id
    JOIN items AS i ON i.id = tl.item_id AND i.business_id = t.business_id
    LEFT JOIN sales_returns AS sr ON sr.invoice_transaction_id = t.id
    LEFT JOIN sales_return_lines AS srl
        ON srl.sales_return_id = sr.id AND srl.source_line_id = tl.id
    WHERE t.id = $1 AND t.business_id = $2 AND t.party_id IS NOT NULL
      AND t.document_type = 'invoice' AND t.status = 'finalized'
    GROUP BY tl.id, tl.item_id, i.name, tl.quantity_minor, tl.unit,
        tl.unit_price_minor, tl.tax_rate_basis_points, tl.discount_minor,
        tl.line_total_minor, tl.tax_minor, tl.sort_order, tl.unit_cost_minor
    ORDER BY tl.sort_order, tl.id
"#;

#[utoipa::path(
    post,
    path = "/api/v1/invoices/finalize",
    params(("Idempotency-Key" = String, Header, description = "Unique key for safe retries")),
    request_body = InvoiceCreate,
    responses((status = 201, description = "Invoice finalized", body = Invoice))
)]
pub async fn finalize_invoice(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(input): Json<InvoiceCreate>,
) -> Result<(StatusCode, Json<Invoice>), ApiError> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let member = verified_writer_member(
        db,
        &headers,
        &["owner", "admin", "salesperson", "accountant"],
    )
    .await?;
    let idempotency_key = extract_idempotency_key(&headers)?;
    if input.lines.is_empty() {
        return Err(bad_request("Invoice must contain at least one line"));
    }
    if input.amount_paid_minor < 0 {
        return Err(bad_request("Amount paid cannot be negative"));
    }
    let payment_mode = input.payment_mode.as_deref().unwrap_or("cash");
    validate_payment_mode(payment_mode)?;

    let request_hash = hash_request_payload(&input, "invoice request")?;
    let mut tx = db.begin().await.map_err(database_error)?;
    if let IdempotencyOutcome::Replay(invoice) = reserve_idempotency::<Invoice>(
        &mut tx,
        member.business_id,
        member.user_id,
        idempotency_key,
        &request_hash,
        "invoice request",
    )
    .await?
    {
        tx.commit().await.map_err(database_error)?;
        return Ok((StatusCode::OK, Json(invoice)));
    }

    if let Some(party_id) = input.party_id {
        let party_type = sqlx::query_scalar::<_, String>(
            r#"SELECT party_type FROM parties
               WHERE id = $1 AND business_id = $2 AND deleted_at IS NULL"#,
        )
        .bind(party_id)
        .bind(member.business_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(database_error)?
        .ok_or_else(|| not_found("Party not found"))?;
        if !matches!(party_type.as_str(), "customer" | "both") {
            return Err(bad_request("An invoice can only be assigned to a customer"));
        }
    }

    let document_number = next_document_number(
        &mut tx,
        member.business_id,
        "invoice",
        "INV",
        input.transaction_date,
    )
    .await?;

    let mut subtotal_minor = 0_i64;
    let mut tax_minor = 0_i64;
    let mut discount_total_minor = 0_i64;
    let mut cost_of_goods_sold_minor = 0_i64;
    let mut line_values = Vec::with_capacity(input.lines.len());
    for line in &input.lines {
        let item = sqlx::query_as::<_, (String, i64, i64, i32)>(
            r#"SELECT unit, sale_price_minor, purchase_price_minor, tax_rate_basis_points
               FROM items
               WHERE id = $1 AND business_id = $2 AND deleted_at IS NULL"#,
        )
        .bind(line.item_id)
        .bind(member.business_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(database_error)?
        .ok_or_else(|| not_found("Item not found"))?;
        let (unit, unit_price_minor, unit_cost_minor, tax_rate_basis_points) = item;

        let (net, line_tax, line_total) = calculate_invoice_line(
            line.quantity_minor,
            unit_price_minor,
            line.discount_minor,
            tax_rate_basis_points,
        )
        .map_err(bad_request)?;
        let (_, _, line_cost_minor) =
            calculate_invoice_line(line.quantity_minor, unit_cost_minor, 0, 0)
                .map_err(bad_request)?;

        subtotal_minor = subtotal_minor
            .checked_add(net)
            .ok_or_else(|| bad_request("Invoice subtotal exceeds the supported range"))?;
        tax_minor = tax_minor
            .checked_add(line_tax)
            .ok_or_else(|| bad_request("Invoice tax exceeds the supported range"))?;
        discount_total_minor = discount_total_minor
            .checked_add(line.discount_minor)
            .ok_or_else(|| bad_request("Invoice discount exceeds the supported range"))?;
        cost_of_goods_sold_minor = cost_of_goods_sold_minor
            .checked_add(line_cost_minor)
            .ok_or_else(|| bad_request("Cost of goods sold exceeds the supported range"))?;

        line_values.push((
            line.item_id,
            line.quantity_minor,
            unit,
            unit_price_minor,
            unit_cost_minor,
            line.discount_minor,
            tax_rate_basis_points,
            line_tax,
            line_total,
        ));
    }

    let grand_total_minor = subtotal_minor
        .checked_add(tax_minor)
        .ok_or_else(|| bad_request("Invoice total exceeds the supported range"))?;
    if input.amount_paid_minor > grand_total_minor {
        return Err(bad_request("Amount paid cannot exceed invoice total"));
    }
    if grand_total_minor <= 0 {
        return Err(bad_request("Invoice total must be greater than zero"));
    }

    let invoice_id = Uuid::new_v4();
    sqlx::query(
        r#"INSERT INTO transactions (
               id, business_id, party_id, document_type, document_number,
               status, transaction_date, due_date, subtotal_minor,
               discount_minor, tax_minor, grand_total_minor,
               amount_paid_minor, place_of_supply, finalized_at, created_by
           )
           VALUES (
               $1, $2, $3, 'invoice', $4, 'finalized', $5, $6, $7,
               $8, $9, $10, $11, $12, NOW(), $13
           )"#,
    )
    .bind(invoice_id)
    .bind(member.business_id)
    .bind(input.party_id)
    .bind(&document_number)
    .bind(input.transaction_date)
    .bind(input.due_date)
    .bind(subtotal_minor)
    .bind(discount_total_minor)
    .bind(tax_minor)
    .bind(grand_total_minor)
    .bind(input.amount_paid_minor)
    .bind(input.place_of_supply)
    .bind(member.user_id)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;

    for (
        sort_order,
        (
            item_id,
            quantity_minor,
            unit,
            unit_price_minor,
            unit_cost_minor,
            discount_minor,
            tax_rate,
            line_tax,
            line_total,
        ),
    ) in line_values.into_iter().enumerate()
    {
        sqlx::query(
            r#"INSERT INTO transaction_lines (
                   transaction_id, item_id, quantity_minor, unit,
                   unit_price_minor, discount_minor, tax_rate_basis_points,
                   tax_minor, line_total_minor, unit_cost_minor, sort_order
               )
               VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)"#,
        )
        .bind(invoice_id)
        .bind(item_id)
        .bind(quantity_minor)
        .bind(unit)
        .bind(unit_price_minor)
        .bind(discount_minor)
        .bind(tax_rate)
        .bind(line_tax)
        .bind(line_total)
        .bind(unit_cost_minor)
        .bind(sort_order as i32)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;

        sqlx::query(
            r#"INSERT INTO stock_ledger (
                   business_id, item_id, movement_type, quantity_change_minor,
                   rate_minor, transaction_id, created_by
               )
               VALUES ($1, $2, 'sale', $3, $4, $5, $6)"#,
        )
        .bind(member.business_id)
        .bind(item_id)
        .bind(-quantity_minor)
        .bind(unit_cost_minor)
        .bind(invoice_id)
        .bind(member.user_id)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
    }

    let pay_account = payment_account_code(payment_mode);
    post_journal_entry(
        &mut tx,
        member.business_id,
        Some(invoice_id),
        input.transaction_date,
        &format!("Invoice {document_number}"),
        Some(member.user_id),
        &[
            (pay_account, input.amount_paid_minor, 0),
            ("1100", grand_total_minor - input.amount_paid_minor, 0),
            ("4000", 0, subtotal_minor),
            ("2100", 0, tax_minor),
            ("6000", cost_of_goods_sold_minor, 0),
            ("1200", 0, cost_of_goods_sold_minor),
        ],
    )
    .await?;

    let payment_id = if input.amount_paid_minor > 0 {
        let payment_id = sqlx::query_scalar::<_, Uuid>(
            r#"INSERT INTO payments (
                   business_id, party_id, payment_type, payment_mode,
                   amount_minor, payment_date, created_by
               )
               VALUES ($1, $2, 'payment_in', $3, $4, $5, $6)
               RETURNING id"#,
        )
        .bind(member.business_id)
        .bind(input.party_id)
        .bind(payment_mode)
        .bind(input.amount_paid_minor)
        .bind(input.transaction_date)
        .bind(member.user_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(database_error)?;

        sqlx::query(
            r#"INSERT INTO payment_allocations (payment_id, transaction_id, amount_minor)
               VALUES ($1, $2, $3)"#,
        )
        .bind(payment_id)
        .bind(invoice_id)
        .bind(input.amount_paid_minor)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
        Some(payment_id)
    } else {
        None
    };

    if let Some(party_id) = input.party_id {
        sqlx::query(
            r#"INSERT INTO party_ledger (
                   business_id, party_id, transaction_id, entry_type,
                   debit_minor, credit_minor, entry_date, description
               )
               VALUES ($1, $2, $3, 'invoice', $4, 0, $5, $6)"#,
        )
        .bind(member.business_id)
        .bind(party_id)
        .bind(invoice_id)
        .bind(grand_total_minor)
        .bind(input.transaction_date)
        .bind(format!("Invoice {document_number}"))
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;

        if let Some(payment_id) = payment_id {
            sqlx::query(
                r#"INSERT INTO party_ledger (
                       business_id, party_id, payment_id, entry_type,
                       debit_minor, credit_minor, entry_date, description
                   )
                   VALUES ($1, $2, $3, 'payment', 0, $4, $5, $6)"#,
            )
            .bind(member.business_id)
            .bind(party_id)
            .bind(payment_id)
            .bind(input.amount_paid_minor)
            .bind(input.transaction_date)
            .bind(format!("Receipt against invoice {document_number}"))
            .execute(&mut *tx)
            .await
            .map_err(database_error)?;
        }
    }

    let invoice = Invoice {
        id: invoice_id,
        document_number: Some(document_number),
        status: "finalized".to_owned(),
        subtotal_minor,
        tax_minor,
        grand_total_minor,
    };

    write_audit_log(
        &mut *tx,
        AuditLogEntry {
            business_id: member.business_id,
            actor_user_id: member.user_id,
            action: "finalize",
            entity_type: "invoice",
            entity_id: Some(invoice_id),
            before_data: None,
            after_data: serde_json::to_value(&invoice).ok(),
            idempotency_key: Some(idempotency_key),
        },
    )
    .await?;

    complete_idempotency(
        &mut tx,
        member.business_id,
        idempotency_key,
        201,
        &invoice,
        "invoice",
    )
    .await?;

    tx.commit().await.map_err(database_error)?;
    Ok((StatusCode::CREATED, Json(invoice)))
}

#[utoipa::path(
    get,
    path = "/api/v1/invoices/{invoice_id}/returnable-lines",
    params(("invoice_id" = Uuid, Path, description = "Invoice ID")),
    responses((status = 200, description = "Unreturned invoice lines", body = [SalesReturnableLine]))
)]
pub async fn list_sales_returnable_lines(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(invoice_id): AxumPath<Uuid>,
) -> Result<Json<Vec<SalesReturnableLine>>, ApiError> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let member = verified_business_member(db, &headers).await?;
    let invoice_exists = sqlx::query_scalar::<_, bool>(
        r#"SELECT EXISTS(
               SELECT 1 FROM transactions
               WHERE id = $1 AND business_id = $2 AND party_id IS NOT NULL
                 AND document_type = 'invoice' AND status = 'finalized'
           )"#,
    )
    .bind(invoice_id)
    .bind(member.business_id)
    .fetch_one(db)
    .await
    .map_err(database_error)?;
    if !invoice_exists {
        return Err(not_found("Customer invoice not found"));
    }

    let mut lines = sqlx::query_as::<_, SalesReturnableLine>(SALES_RETURNABLE_LINES_QUERY)
        .bind(invoice_id)
        .bind(member.business_id)
        .fetch_all(db)
        .await
        .map_err(database_error)?;
    lines.retain(|line| line.remaining_quantity_minor > 0);
    Ok(Json(lines))
}

#[utoipa::path(
    post,
    path = "/api/v1/invoices/returns",
    params(("Idempotency-Key" = String, Header, description = "Unique key for safe retries")),
    request_body = SalesReturnCreate,
    responses((status = 201, description = "Sales credit note recorded", body = Invoice))
)]
pub async fn create_sales_return(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(input): Json<SalesReturnCreate>,
) -> Result<(StatusCode, Json<Invoice>), ApiError> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let member = verified_writer_member(
        db,
        &headers,
        &["owner", "admin", "salesperson", "accountant"],
    )
    .await?;
    let idempotency_key = extract_idempotency_key(&headers)?;
    if input.lines.is_empty() {
        return Err(bad_request("Credit note must contain at least one line"));
    }
    let mut seen_lines = HashSet::new();
    if input
        .lines
        .iter()
        .any(|line| line.quantity_minor <= 0 || !seen_lines.insert(line.source_line_id))
    {
        return Err(bad_request(
            "Return quantities must be positive and each invoice line may appear once",
        ));
    }

    let request_hash = hash_request_payload(&input, "sales return")?;
    let mut tx = db.begin().await.map_err(database_error)?;
    if let IdempotencyOutcome::Replay(credit_note) = reserve_idempotency::<Invoice>(
        &mut tx,
        member.business_id,
        member.user_id,
        idempotency_key,
        &request_hash,
        "sales return",
    )
    .await?
    {
        tx.commit().await.map_err(database_error)?;
        return Ok((StatusCode::OK, Json(credit_note)));
    }

    let invoice = sqlx::query_as::<_, (Option<Uuid>, Option<String>, i64, i64, Option<String>)>(
        r#"SELECT party_id, document_number, grand_total_minor,
                  amount_returned_minor, place_of_supply
           FROM transactions
           WHERE id = $1 AND business_id = $2 AND party_id IS NOT NULL
             AND document_type = 'invoice' AND status = 'finalized'
           FOR UPDATE"#,
    )
    .bind(input.invoice_id)
    .bind(member.business_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(database_error)?;

    let Some((
        Some(party_id),
        source_document_number,
        invoice_total,
        previously_returned,
        place_of_supply,
    )) = invoice
    else {
        return Err(not_found("Customer invoice not found"));
    };

    let source_lines = sqlx::query_as::<_, SalesReturnableLine>(SALES_RETURNABLE_LINES_QUERY)
        .bind(input.invoice_id)
        .bind(member.business_id)
        .fetch_all(&mut *tx)
        .await
        .map_err(database_error)?;

    let mut return_line_values = Vec::with_capacity(input.lines.len());
    let mut subtotal_minor = 0_i64;
    let mut discount_minor = 0_i64;
    let mut tax_minor = 0_i64;
    let mut grand_total_minor = 0_i64;
    let mut cost_of_goods_sold_reversed_minor = 0_i64;

    for requested in &input.lines {
        let Some(source) = source_lines
            .iter()
            .find(|line| line.source_line_id == requested.source_line_id)
        else {
            return Err(bad_request("Return line does not belong to this invoice"));
        };
        let line_total = proportional_return_amount(
            source.source_total_minor,
            source.returned_total_minor,
            source.source_quantity_minor,
            source.returned_quantity_minor,
            requested.quantity_minor,
        )
        .map_err(bad_request)?;
        let line_tax = proportional_return_amount(
            source.source_tax_minor,
            source.returned_tax_minor,
            source.source_quantity_minor,
            source.returned_quantity_minor,
            requested.quantity_minor,
        )
        .map_err(bad_request)?;
        let line_discount = proportional_return_amount(
            source.source_discount_minor,
            source.returned_discount_minor,
            source.source_quantity_minor,
            source.returned_quantity_minor,
            requested.quantity_minor,
        )
        .map_err(bad_request)?;
        let line_cost_minor = proportional_return_amount(
            source.source_cost_minor,
            source.returned_cost_minor,
            source.source_quantity_minor,
            source.returned_quantity_minor,
            requested.quantity_minor,
        )
        .map_err(bad_request)?;

        let line_subtotal = line_total
            .checked_sub(line_tax)
            .ok_or_else(|| internal_error("Sales return tax exceeds line total"))?;
        subtotal_minor = subtotal_minor
            .checked_add(line_subtotal)
            .ok_or_else(|| bad_request("Sales return exceeds the supported range"))?;
        discount_minor = discount_minor
            .checked_add(line_discount)
            .ok_or_else(|| bad_request("Sales return discount exceeds supported range"))?;
        tax_minor = tax_minor
            .checked_add(line_tax)
            .ok_or_else(|| bad_request("Sales return tax exceeds the supported range"))?;
        grand_total_minor = grand_total_minor
            .checked_add(line_total)
            .ok_or_else(|| bad_request("Sales return exceeds the supported range"))?;
        cost_of_goods_sold_reversed_minor = cost_of_goods_sold_reversed_minor
            .checked_add(line_cost_minor)
            .ok_or_else(|| bad_request("Sales return cost exceeds the supported range"))?;

        return_line_values.push((
            source.source_line_id,
            source.item_id,
            requested.quantity_minor,
            source.unit_cost_minor.unwrap_or(0),
            line_discount,
            line_subtotal,
            line_tax,
            line_total,
            line_cost_minor,
        ));
    }

    if grand_total_minor <= 0 {
        return Err(bad_request(
            "Credit note value rounds to zero; return a larger quantity",
        ));
    }
    let new_returned_total = previously_returned
        .checked_add(grand_total_minor)
        .filter(|amount| *amount <= invoice_total)
        .ok_or_else(|| bad_request("Return exceeds the invoice total"))?;

    let document_number = next_document_number(
        &mut tx,
        member.business_id,
        "sales_return",
        "CN",
        input.return_date,
    )
    .await?;

    let return_transaction_id = Uuid::new_v4();
    sqlx::query(
        r#"INSERT INTO transactions (
               id, business_id, party_id, document_type, document_number,
               status, transaction_date, subtotal_minor, discount_minor,
               tax_minor, grand_total_minor, place_of_supply, finalized_at, created_by
           )
           VALUES ($1, $2, $3, 'sales_return', $4, 'finalized', $5,
                   $6, $7, $8, $9, $10, NOW(), $11)"#,
    )
    .bind(return_transaction_id)
    .bind(member.business_id)
    .bind(party_id)
    .bind(&document_number)
    .bind(input.return_date)
    .bind(subtotal_minor)
    .bind(discount_minor)
    .bind(tax_minor)
    .bind(grand_total_minor)
    .bind(&place_of_supply)
    .bind(member.user_id)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;

    let sales_return_id = sqlx::query_scalar::<_, Uuid>(
        r#"INSERT INTO sales_returns (
               business_id, invoice_transaction_id, return_transaction_id, amount_minor
           )
           VALUES ($1, $2, $3, $4)
           RETURNING id"#,
    )
    .bind(member.business_id)
    .bind(input.invoice_id)
    .bind(return_transaction_id)
    .bind(grand_total_minor)
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;

    for (
        source_line_id,
        item_id,
        quantity_minor,
        cost_rate_minor,
        line_discount,
        line_subtotal,
        line_tax,
        line_total,
        line_cost_minor,
    ) in return_line_values
    {
        sqlx::query(
            r#"INSERT INTO sales_return_lines (
                   sales_return_id, source_line_id, item_id, quantity_minor,
                   subtotal_minor, discount_minor, tax_minor, total_minor, cost_minor
               )
               VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)"#,
        )
        .bind(sales_return_id)
        .bind(source_line_id)
        .bind(item_id)
        .bind(quantity_minor)
        .bind(line_subtotal)
        .bind(line_discount)
        .bind(line_tax)
        .bind(line_total)
        .bind(line_cost_minor)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;

        sqlx::query(
            r#"INSERT INTO stock_ledger (
                   business_id, item_id, movement_type, quantity_change_minor,
                   rate_minor, transaction_id, created_by
               )
               VALUES ($1, $2, 'sales_return', $3, $4, $5, $6)"#,
        )
        .bind(member.business_id)
        .bind(item_id)
        .bind(quantity_minor)
        .bind(cost_rate_minor)
        .bind(return_transaction_id)
        .bind(member.user_id)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
    }

    sqlx::query(
        r#"UPDATE transactions
           SET amount_returned_minor = $2, updated_at = NOW()
           WHERE id = $1"#,
    )
    .bind(input.invoice_id)
    .bind(new_returned_total)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;

    sqlx::query(
        r#"INSERT INTO party_ledger (
               business_id, party_id, transaction_id, entry_type,
               debit_minor, credit_minor, entry_date, description
           )
           VALUES ($1, $2, $3, 'sales_return', 0, $4, $5, $6)"#,
    )
    .bind(member.business_id)
    .bind(party_id)
    .bind(return_transaction_id)
    .bind(grand_total_minor)
    .bind(input.return_date)
    .bind(format!(
        "Credit note {document_number} against {}",
        source_document_number.unwrap_or_else(|| "invoice".to_owned())
    ))
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;

    post_journal_entry(
        &mut tx,
        member.business_id,
        Some(return_transaction_id),
        input.return_date,
        &format!("Sales credit note {document_number}"),
        Some(member.user_id),
        &[
            ("4000", subtotal_minor, 0),
            ("2100", tax_minor, 0),
            ("1100", 0, grand_total_minor),
            ("1200", cost_of_goods_sold_reversed_minor, 0),
            ("6000", 0, cost_of_goods_sold_reversed_minor),
        ],
    )
    .await?;

    let response = Invoice {
        id: return_transaction_id,
        document_number: Some(document_number),
        status: "finalized".to_owned(),
        subtotal_minor,
        tax_minor,
        grand_total_minor,
    };

    write_audit_log(
        &mut *tx,
        AuditLogEntry {
            business_id: member.business_id,
            actor_user_id: member.user_id,
            action: "create",
            entity_type: "sales_return",
            entity_id: Some(return_transaction_id),
            before_data: None,
            after_data: serde_json::to_value(&response).ok(),
            idempotency_key: Some(idempotency_key),
        },
    )
    .await?;

    complete_idempotency(
        &mut tx,
        member.business_id,
        idempotency_key,
        201,
        &response,
        "sales return",
    )
    .await?;

    tx.commit().await.map_err(database_error)?;
    Ok((StatusCode::CREATED, Json(response)))
}

#[utoipa::path(
    get,
    path = "/api/v1/transactions",
    params(
        ("q" = Option<String>, Query, description = "Search document number or party name"),
        ("document_type" = Option<String>, Query, description = "Filter by document_type"),
        ("payment_status" = Option<String>, Query, description = "Filter by payment_status")
    ),
    responses((status = 200, description = "Recent sales and purchase transactions", body = [TransactionSummary]))
)]
pub async fn list_transactions(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<TransactionsQuery>,
) -> Result<Json<Vec<TransactionSummary>>, ApiError> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let member = verified_business_member(db, &headers).await?;
    let search = query
        .q
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| format!("%{s}%"));
    let doc_type = query
        .document_type
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let payment_status = query
        .payment_status
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let transactions = sqlx::query_as::<_, TransactionSummary>(
        r#"WITH tx_list AS (
               SELECT
                   t.id,
                   t.party_id,
                   t.document_type,
                   t.document_number,
                   t.transaction_date,
                   t.created_at,
                   p.name AS party_name,
                   t.grand_total_minor,
                   t.amount_paid_minor,
                   t.amount_returned_minor,
                   t.status,
                   CASE
                       WHEN t.document_type IN ('purchase_return', 'sales_return') THEN 'returned'
                       WHEN t.amount_returned_minor >= t.grand_total_minor - t.amount_paid_minor
                           THEN CASE WHEN t.amount_returned_minor > 0 THEN 'settled' ELSE 'paid' END
                       WHEN t.amount_paid_minor > 0 OR t.amount_returned_minor > 0 THEN 'partial'
                       WHEN t.due_date < CURRENT_DATE THEN 'overdue'
                       ELSE 'unpaid'
                   END AS payment_status
               FROM transactions AS t
               LEFT JOIN parties AS p
                   ON p.id = t.party_id AND p.business_id = t.business_id
               WHERE t.business_id = $1
                 AND ($2::TEXT IS NULL
                      OR COALESCE(t.document_number, '') ILIKE $2
                      OR COALESCE(p.name, 'Walk-in') ILIKE $2)
                 AND ($3::TEXT IS NULL OR t.document_type = $3)
           )
           SELECT id, party_id, document_type, document_number, transaction_date,
                  party_name, grand_total_minor, amount_paid_minor,
                  amount_returned_minor, status, payment_status
           FROM tx_list
           WHERE ($4::TEXT IS NULL OR payment_status = $4)
           ORDER BY transaction_date DESC, created_at DESC
           LIMIT 100"#,
    )
    .bind(member.business_id)
    .bind(search)
    .bind(doc_type)
    .bind(payment_status)
    .fetch_all(db)
    .await
    .map_err(database_error)?;
    Ok(Json(transactions))
}
