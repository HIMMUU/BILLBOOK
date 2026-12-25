use std::{collections::HashSet, sync::Arc};

use axum::{
    Json,
    extract::{Path as AxumPath, State},
    http::{HeaderMap, StatusCode},
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    auth::{verified_business_member, verified_writer_member},
    documents::Invoice,
    error::{
        ApiError, AppState, bad_request, database_error, internal_error, not_found,
        service_unavailable,
    },
    helpers::{
        AuditLogEntry, IdempotencyOutcome, complete_idempotency, extract_idempotency_key,
        hash_request_payload, next_document_number, post_journal_entry, proportional_return_amount,
        reserve_idempotency, write_audit_log,
    },
};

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
    pub item_id: Option<Uuid>,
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
    pub source_cgst_minor: i64,
    pub returned_cgst_minor: i64,
    pub source_sgst_minor: i64,
    pub returned_sgst_minor: i64,
    pub source_igst_minor: i64,
    pub returned_igst_minor: i64,
    pub source_total_minor: i64,
    pub returned_total_minor: i64,
    pub unit_cost_minor: Option<i64>,
    pub source_cost_minor: i64,
    pub returned_cost_minor: i64,
}

const SALES_RETURNABLE_LINES_QUERY: &str = r#"
    SELECT
        tl.id AS source_line_id,
        tl.item_id,
        COALESCE(tl.item_name, i.name, 'Custom Item') AS item_name,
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
        tl.cgst_minor AS source_cgst_minor,
        COALESCE(SUM(srl.cgst_minor), 0)::BIGINT AS returned_cgst_minor,
        tl.sgst_minor AS source_sgst_minor,
        COALESCE(SUM(srl.sgst_minor), 0)::BIGINT AS returned_sgst_minor,
        tl.igst_minor AS source_igst_minor,
        COALESCE(SUM(srl.igst_minor), 0)::BIGINT AS returned_igst_minor,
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
    LEFT JOIN items AS i ON i.id = tl.item_id AND i.business_id = t.business_id
    LEFT JOIN sales_returns AS sr ON sr.invoice_transaction_id = t.id
    LEFT JOIN sales_return_lines AS srl
        ON srl.sales_return_id = sr.id AND srl.source_line_id = tl.id
    WHERE t.id = $1 AND t.business_id = $2 AND t.party_id IS NOT NULL
      AND t.document_type = 'invoice' AND t.status = 'finalized'
    GROUP BY tl.id, tl.item_id, tl.item_name, i.name, tl.quantity_minor, tl.unit,
        tl.unit_price_minor, tl.tax_rate_basis_points, tl.discount_minor,
        tl.line_total_minor, tl.tax_minor, tl.cgst_minor, tl.sgst_minor,
        tl.igst_minor, tl.sort_order, tl.unit_cost_minor
    ORDER BY tl.sort_order, tl.id
"#;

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
    let member = verified_business_member(db, &state, &headers).await?;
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
        &state,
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

    let cap = input.lines.len();
    let mut source_line_ids = Vec::with_capacity(cap);
    let mut item_ids = Vec::with_capacity(cap);
    let mut quantities = Vec::with_capacity(cap);
    let mut cost_rates = Vec::with_capacity(cap);
    let mut discounts = Vec::with_capacity(cap);
    let mut subtotals = Vec::with_capacity(cap);
    let mut taxes = Vec::with_capacity(cap);
    let mut cgsts = Vec::with_capacity(cap);
    let mut sgsts = Vec::with_capacity(cap);
    let mut igsts = Vec::with_capacity(cap);
    let mut totals = Vec::with_capacity(cap);
    let mut line_costs = Vec::with_capacity(cap);

    let mut subtotal_minor = 0_i64;
    let mut discount_minor = 0_i64;
    let mut tax_minor = 0_i64;
    let mut cgst_minor = 0_i64;
    let mut sgst_minor = 0_i64;
    let mut igst_minor = 0_i64;
    let mut grand_total_minor = 0_i64;
    let mut cost_of_goods_sold_reversed_minor = 0_i64;

    for requested in &input.lines {
        let Some(source) = source_lines
            .iter()
            .find(|line| line.source_line_id == requested.source_line_id)
        else {
            return Err(bad_request("Return line does not belong to this invoice"));
        };
        let Some(item_id) = source.item_id else {
            return Err(bad_request(
                "Returns are currently supported for catalog item lines only",
            ));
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
        let line_cgst = proportional_return_amount(
            source.source_cgst_minor,
            source.returned_cgst_minor,
            source.source_quantity_minor,
            source.returned_quantity_minor,
            requested.quantity_minor,
        )
        .map_err(bad_request)?;
        let line_sgst = proportional_return_amount(
            source.source_sgst_minor,
            source.returned_sgst_minor,
            source.source_quantity_minor,
            source.returned_quantity_minor,
            requested.quantity_minor,
        )
        .map_err(bad_request)?;
        let line_igst = proportional_return_amount(
            source.source_igst_minor,
            source.returned_igst_minor,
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
        cgst_minor += line_cgst;
        sgst_minor += line_sgst;
        igst_minor += line_igst;
        grand_total_minor = grand_total_minor
            .checked_add(line_total)
            .ok_or_else(|| bad_request("Sales return exceeds the supported range"))?;
        cost_of_goods_sold_reversed_minor = cost_of_goods_sold_reversed_minor
            .checked_add(line_cost_minor)
            .ok_or_else(|| bad_request("Sales return cost exceeds the supported range"))?;

        source_line_ids.push(source.source_line_id);
        item_ids.push(item_id);
        quantities.push(requested.quantity_minor);
        cost_rates.push(source.unit_cost_minor.unwrap_or(0));
        discounts.push(line_discount);
        subtotals.push(line_subtotal);
        taxes.push(line_tax);
        cgsts.push(line_cgst);
        sgsts.push(line_sgst);
        igsts.push(line_igst);
        totals.push(line_total);
        line_costs.push(line_cost_minor);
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
               tax_minor, cgst_minor, sgst_minor, igst_minor,
               grand_total_minor, place_of_supply, finalized_at, created_by
           )
           VALUES ($1, $2, $3, 'sales_return', $4, 'finalized', $5,
                   $6, $7, $8, $9, $10, $11, $12, $13, NOW(), $14)"#,
    )
    .bind(return_transaction_id)
    .bind(member.business_id)
    .bind(party_id)
    .bind(&document_number)
    .bind(input.return_date)
    .bind(subtotal_minor)
    .bind(discount_minor)
    .bind(tax_minor)
    .bind(cgst_minor)
    .bind(sgst_minor)
    .bind(igst_minor)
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

    sqlx::query(
        r#"INSERT INTO sales_return_lines (
               sales_return_id, source_line_id, item_id, quantity_minor,
               subtotal_minor, discount_minor, tax_minor, cgst_minor,
               sgst_minor, igst_minor, total_minor, cost_minor
           )
           SELECT
               $1, source_line_id, item_id, quantity_minor,
               subtotal_minor, discount_minor, tax_minor, cgst_minor,
               sgst_minor, igst_minor, total_minor, cost_minor
           FROM UNNEST(
               $2::UUID[], $3::UUID[], $4::BIGINT[],
               $5::BIGINT[], $6::BIGINT[], $7::BIGINT[],
               $8::BIGINT[], $9::BIGINT[], $10::BIGINT[],
               $11::BIGINT[], $12::BIGINT[]
           ) AS t(
               source_line_id, item_id, quantity_minor,
               subtotal_minor, discount_minor, tax_minor,
               cgst_minor, sgst_minor, igst_minor, total_minor, cost_minor
           )"#,
    )
    .bind(sales_return_id)
    .bind(&source_line_ids)
    .bind(&item_ids)
    .bind(&quantities)
    .bind(&subtotals)
    .bind(&discounts)
    .bind(&taxes)
    .bind(&cgsts)
    .bind(&sgsts)
    .bind(&igsts)
    .bind(&totals)
    .bind(&line_costs)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;

    sqlx::query(
        r#"INSERT INTO stock_ledger (
               business_id, item_id, movement_type, quantity_change_minor,
               rate_minor, transaction_id, created_by
           )
           SELECT $1, item_id, 'sales_return', quantity_minor, rate_minor, $5, $6
           FROM UNNEST($2::UUID[], $3::BIGINT[], $4::BIGINT[])
               AS t(item_id, quantity_minor, rate_minor)"#,
    )
    .bind(member.business_id)
    .bind(&item_ids)
    .bind(&quantities)
    .bind(&cost_rates)
    .bind(return_transaction_id)
    .bind(member.user_id)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;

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
        cgst_minor,
        sgst_minor,
        igst_minor,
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
