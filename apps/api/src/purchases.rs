use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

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
    error::{
        ApiError, AppState, bad_request, database_error, internal_error, not_found,
        service_unavailable,
    },
    helpers::{
        AuditLogEntry, IdempotencyOutcome, calculate_invoice_line, complete_idempotency,
        extract_idempotency_key, hash_request_payload, next_document_number,
        payment_account_code, post_journal_entry, proportional_return_amount, reserve_idempotency,
        split_gst, validate_payment_mode, write_audit_log,
    },
    documents::{Invoice, InvoiceLineCreate, resolve_business_state},
};

#[derive(Deserialize, Serialize, ToSchema)]
pub struct PurchaseCreate {
    pub party_id: Uuid,
    pub transaction_date: chrono::NaiveDate,
    pub due_date: Option<chrono::NaiveDate>,
    pub place_of_supply: Option<String>,
    pub amount_paid_minor: i64,
    #[serde(default)]
    pub payment_mode: Option<String>,
    pub lines: Vec<InvoiceLineCreate>,
}

#[derive(Deserialize, Serialize, ToSchema)]
pub struct PurchaseReturnLineCreate {
    pub source_line_id: Uuid,
    pub quantity_minor: i64,
}

#[derive(Deserialize, Serialize, ToSchema)]
pub struct PurchaseReturnCreate {
    pub purchase_id: Uuid,
    pub return_date: chrono::NaiveDate,
    pub lines: Vec<PurchaseReturnLineCreate>,
}

#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct PurchaseReturnableLine {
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
    pub source_cgst_minor: i64,
    pub returned_cgst_minor: i64,
    pub source_sgst_minor: i64,
    pub returned_sgst_minor: i64,
    pub source_igst_minor: i64,
    pub returned_igst_minor: i64,
    pub source_total_minor: i64,
    pub returned_total_minor: i64,
}

const PURCHASE_RETURNABLE_LINES_QUERY: &str = r#"
    SELECT
        tl.id AS source_line_id,
        tl.item_id,
        i.name AS item_name,
        tl.quantity_minor AS source_quantity_minor,
        COALESCE(SUM(prl.quantity_minor), 0)::BIGINT AS returned_quantity_minor,
        (tl.quantity_minor - COALESCE(SUM(prl.quantity_minor), 0))::BIGINT
            AS remaining_quantity_minor,
        tl.unit,
        tl.unit_price_minor,
        tl.tax_rate_basis_points,
        tl.discount_minor AS source_discount_minor,
        COALESCE(SUM(prl.discount_minor), 0)::BIGINT AS returned_discount_minor,
        (tl.line_total_minor - tl.tax_minor)::BIGINT AS source_subtotal_minor,
        COALESCE(SUM(prl.subtotal_minor), 0)::BIGINT AS returned_subtotal_minor,
        tl.tax_minor AS source_tax_minor,
        COALESCE(SUM(prl.tax_minor), 0)::BIGINT AS returned_tax_minor,
        tl.cgst_minor AS source_cgst_minor,
        COALESCE(SUM(prl.cgst_minor), 0)::BIGINT AS returned_cgst_minor,
        tl.sgst_minor AS source_sgst_minor,
        COALESCE(SUM(prl.sgst_minor), 0)::BIGINT AS returned_sgst_minor,
        tl.igst_minor AS source_igst_minor,
        COALESCE(SUM(prl.igst_minor), 0)::BIGINT AS returned_igst_minor,
        tl.line_total_minor AS source_total_minor,
        COALESCE(SUM(prl.total_minor), 0)::BIGINT AS returned_total_minor
    FROM transactions AS t
    JOIN transaction_lines AS tl ON tl.transaction_id = t.id
    JOIN items AS i ON i.id = tl.item_id AND i.business_id = t.business_id
    LEFT JOIN purchase_returns AS pr ON pr.purchase_transaction_id = t.id
    LEFT JOIN purchase_return_lines AS prl
        ON prl.purchase_return_id = pr.id AND prl.source_line_id = tl.id
    WHERE t.id = $1 AND t.business_id = $2
      AND t.document_type = 'purchase' AND t.status = 'finalized'
    GROUP BY tl.id, tl.item_id, i.name, tl.quantity_minor, tl.unit,
        tl.unit_price_minor, tl.tax_rate_basis_points, tl.discount_minor,
        tl.line_total_minor, tl.tax_minor, tl.cgst_minor, tl.sgst_minor,
        tl.igst_minor, tl.sort_order
    ORDER BY tl.sort_order, tl.id
"#;

#[utoipa::path(
    post,
    path = "/api/v1/purchases/finalize",
    params(("Idempotency-Key" = String, Header, description = "Unique key for safe retries")),
    request_body = PurchaseCreate,
    responses((status = 201, description = "Purchase bill finalized", body = Invoice))
)]
pub async fn finalize_purchase(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(input): Json<PurchaseCreate>,
) -> Result<(StatusCode, Json<Invoice>), ApiError> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let member = verified_writer_member(db, &state, &headers, &["owner", "admin", "accountant"]).await?;
    let idempotency_key = extract_idempotency_key(&headers)?;
    if input.lines.is_empty() {
        return Err(bad_request("Purchase must contain at least one line"));
    }
    if input.amount_paid_minor < 0 {
        return Err(bad_request("Amount paid cannot be negative"));
    }
    let payment_mode = input.payment_mode.as_deref().unwrap_or("cash");
    validate_payment_mode(payment_mode)?;

    let request_hash = hash_request_payload(&input, "purchase request")?;
    let mut tx = db.begin().await.map_err(database_error)?;
    if let IdempotencyOutcome::Replay(purchase) = reserve_idempotency::<Invoice>(
        &mut tx,
        member.business_id,
        member.user_id,
        idempotency_key,
        &request_hash,
        "purchase request",
    )
    .await?
    {
        tx.commit().await.map_err(database_error)?;
        return Ok((StatusCode::OK, Json(purchase)));
    }

    let supplier_exists = sqlx::query_scalar::<_, bool>(
        r#"SELECT EXISTS(
               SELECT 1 FROM parties
               WHERE id = $1 AND business_id = $2 AND deleted_at IS NULL
                 AND party_type IN ('supplier', 'both')
           )"#,
    )
    .bind(input.party_id)
    .bind(member.business_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;
    if !supplier_exists {
        return Err(not_found("Supplier not found"));
    }

    let document_number = next_document_number(
        &mut tx,
        member.business_id,
        "purchase",
        "PUR",
        input.transaction_date,
    )
    .await?;

    let business_state = resolve_business_state(&mut tx, member.business_id).await?;

    let mut requested_item_ids: Vec<Uuid> = Vec::with_capacity(input.lines.len());
    let mut seen_item_ids = HashSet::new();
    for line in &input.lines {
        let item_id = line
            .item_id
            .ok_or_else(|| bad_request("Purchase lines require a catalog item"))?;
        if seen_item_ids.insert(item_id) {
            requested_item_ids.push(item_id);
        }
    }

    let item_rows = sqlx::query_as::<
        _,
        (
            Uuid,
            String,
            Option<String>,
            Option<String>,
            String,
            i64,
            i32,
        ),
    >(
        r#"SELECT id, name, description, hsn_sac, unit, purchase_price_minor, tax_rate_basis_points
           FROM items
           WHERE business_id = $1 AND deleted_at IS NULL AND id = ANY($2)"#,
    )
    .bind(member.business_id)
    .bind(&requested_item_ids)
    .fetch_all(&mut *tx)
    .await
    .map_err(database_error)?;
    let item_map: HashMap<Uuid, _> = item_rows
        .into_iter()
        .map(|row| (row.0, (row.1, row.2, row.3, row.4, row.5, row.6)))
        .collect();

    let mut subtotal_minor = 0_i64;
    let mut tax_minor = 0_i64;
    let mut cgst_minor = 0_i64;
    let mut sgst_minor = 0_i64;
    let mut igst_minor = 0_i64;
    let mut discount_total_minor = 0_i64;
    let mut line_values = Vec::with_capacity(input.lines.len());
    for line in &input.lines {
        let item_id = line
            .item_id
            .ok_or_else(|| bad_request("Purchase lines require a catalog item"))?;
        let Some((item_name, description, hsn_sac, unit, default_price, default_tax)) =
            item_map.get(&item_id)
        else {
            return Err(not_found("Item not found"));
        };
        let unit_price_minor = line.unit_price_minor.unwrap_or(*default_price);
        let tax_rate_basis_points = line.tax_rate_basis_points.unwrap_or(*default_tax);
        let (net, line_tax, line_total) = calculate_invoice_line(
            line.quantity_minor,
            unit_price_minor,
            line.discount_minor,
            tax_rate_basis_points,
        )
        .map_err(bad_request)?;
        let split = split_gst(
            line_tax,
            business_state.as_deref(),
            input.place_of_supply.as_deref(),
        );

        subtotal_minor = subtotal_minor
            .checked_add(net)
            .ok_or_else(|| bad_request("Purchase subtotal exceeds the supported range"))?;
        tax_minor = tax_minor
            .checked_add(line_tax)
            .ok_or_else(|| bad_request("Purchase tax exceeds the supported range"))?;
        cgst_minor += split.cgst_minor;
        sgst_minor += split.sgst_minor;
        igst_minor += split.igst_minor;
        discount_total_minor = discount_total_minor
            .checked_add(line.discount_minor)
            .ok_or_else(|| bad_request("Purchase discount exceeds the supported range"))?;
        line_values.push((
            item_id,
            item_name.clone(),
            description.clone(),
            hsn_sac.clone(),
            line.quantity_minor,
            unit.clone(),
            unit_price_minor,
            line.discount_minor,
            tax_rate_basis_points,
            line_tax,
            split.cgst_minor,
            split.sgst_minor,
            split.igst_minor,
            line_total,
        ));
    }

    let grand_total_minor = subtotal_minor
        .checked_add(tax_minor)
        .ok_or_else(|| bad_request("Purchase total exceeds the supported range"))?;
    if grand_total_minor <= 0 || input.amount_paid_minor > grand_total_minor {
        return Err(bad_request(
            "Purchase total must be positive and amount paid cannot exceed it",
        ));
    }

    let purchase_id = Uuid::new_v4();
    sqlx::query(
        r#"INSERT INTO transactions (
               id, business_id, party_id, document_type, document_number,
               status, transaction_date, due_date, subtotal_minor,
               discount_minor, tax_minor, cgst_minor, sgst_minor, igst_minor,
               grand_total_minor, amount_paid_minor, place_of_supply,
               finalized_at, created_by
           )
           VALUES (
               $1, $2, $3, 'purchase', $4, 'finalized', $5, $6, $7,
               $8, $9, $10, $11, $12, $13, $14, $15, NOW(), $16
           )"#,
    )
    .bind(purchase_id)
    .bind(member.business_id)
    .bind(input.party_id)
    .bind(&document_number)
    .bind(input.transaction_date)
    .bind(input.due_date)
    .bind(subtotal_minor)
    .bind(discount_total_minor)
    .bind(tax_minor)
    .bind(cgst_minor)
    .bind(sgst_minor)
    .bind(igst_minor)
    .bind(grand_total_minor)
    .bind(input.amount_paid_minor)
    .bind(input.place_of_supply)
    .bind(member.user_id)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;

    let line_count = line_values.len();
    let mut item_ids = Vec::with_capacity(line_count);
    let mut item_names = Vec::with_capacity(line_count);
    let mut descriptions = Vec::with_capacity(line_count);
    let mut hsn_sacs = Vec::with_capacity(line_count);
    let mut quantities = Vec::with_capacity(line_count);
    let mut units = Vec::with_capacity(line_count);
    let mut unit_prices = Vec::with_capacity(line_count);
    let mut discounts = Vec::with_capacity(line_count);
    let mut tax_rates = Vec::with_capacity(line_count);
    let mut line_taxes = Vec::with_capacity(line_count);
    let mut line_cgsts = Vec::with_capacity(line_count);
    let mut line_sgsts = Vec::with_capacity(line_count);
    let mut line_igsts = Vec::with_capacity(line_count);
    let mut line_totals = Vec::with_capacity(line_count);
    let mut sort_orders = Vec::with_capacity(line_count);

    for (
        sort_order,
        (
            item_id,
            item_name,
            description,
            hsn_sac,
            quantity_minor,
            unit,
            unit_price_minor,
            discount_minor,
            tax_rate,
            line_tax,
            line_cgst,
            line_sgst,
            line_igst,
            line_total,
        ),
    ) in line_values.into_iter().enumerate()
    {
        item_ids.push(item_id);
        item_names.push(item_name);
        descriptions.push(description);
        hsn_sacs.push(hsn_sac);
        quantities.push(quantity_minor);
        units.push(unit);
        unit_prices.push(unit_price_minor);
        discounts.push(discount_minor);
        tax_rates.push(tax_rate);
        line_taxes.push(line_tax);
        line_cgsts.push(line_cgst);
        line_sgsts.push(line_sgst);
        line_igsts.push(line_igst);
        line_totals.push(line_total);
        sort_orders.push(sort_order as i32);
    }

    sqlx::query(
        r#"INSERT INTO transaction_lines (
               transaction_id, item_id, item_name, description, hsn_sac,
               quantity_minor, unit, unit_price_minor, discount_minor,
               tax_rate_basis_points, tax_minor, cgst_minor, sgst_minor,
               igst_minor, line_total_minor, unit_cost_minor, sort_order
           )
           SELECT
               $1, item_id, item_name, description, hsn_sac,
               quantity_minor, unit, unit_price_minor, discount_minor,
               tax_rate_basis_points, tax_minor, cgst_minor, sgst_minor,
               igst_minor, line_total_minor, unit_price_minor, sort_order
           FROM UNNEST(
               $2::UUID[], $3::TEXT[], $4::TEXT[], $5::TEXT[],
               $6::BIGINT[], $7::TEXT[], $8::BIGINT[], $9::BIGINT[],
               $10::INTEGER[], $11::BIGINT[], $12::BIGINT[], $13::BIGINT[],
               $14::BIGINT[], $15::BIGINT[], $16::INTEGER[]
           ) AS t(
               item_id, item_name, description, hsn_sac,
               quantity_minor, unit, unit_price_minor, discount_minor,
               tax_rate_basis_points, tax_minor, cgst_minor, sgst_minor,
               igst_minor, line_total_minor, sort_order
           )"#,
    )
    .bind(purchase_id)
    .bind(&item_ids)
    .bind(&item_names)
    .bind(&descriptions)
    .bind(&hsn_sacs)
    .bind(&quantities)
    .bind(&units)
    .bind(&unit_prices)
    .bind(&discounts)
    .bind(&tax_rates)
    .bind(&line_taxes)
    .bind(&line_cgsts)
    .bind(&line_sgsts)
    .bind(&line_igsts)
    .bind(&line_totals)
    .bind(&sort_orders)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;

    sqlx::query(
        r#"INSERT INTO stock_ledger (
               business_id, item_id, movement_type, quantity_change_minor,
               rate_minor, transaction_id, created_by
           )
           SELECT $1, item_id, 'purchase', quantity_minor, rate_minor, $4, $5
           FROM UNNEST($2::UUID[], $3::BIGINT[], $6::BIGINT[])
               AS t(item_id, quantity_minor, rate_minor)"#,
    )
    .bind(member.business_id)
    .bind(&item_ids)
    .bind(&quantities)
    .bind(purchase_id)
    .bind(member.user_id)
    .bind(&unit_prices)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;

    let pay_account = payment_account_code(payment_mode);
    post_journal_entry(
        &mut tx,
        member.business_id,
        Some(purchase_id),
        input.transaction_date,
        &format!("Purchase {document_number}"),
        Some(member.user_id),
        &[
            ("1200", subtotal_minor, 0),
            ("1300", tax_minor, 0),
            ("2000", 0, grand_total_minor - input.amount_paid_minor),
            (pay_account, 0, input.amount_paid_minor),
        ],
    )
    .await?;

    let payment_id = if input.amount_paid_minor > 0 {
        let id = sqlx::query_scalar::<_, Uuid>(
            r#"INSERT INTO payments (
                   business_id, party_id, payment_type, payment_mode,
                   amount_minor, payment_date, created_by
               )
               VALUES ($1, $2, 'payment_out', $3, $4, $5, $6)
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
        .bind(id)
        .bind(purchase_id)
        .bind(input.amount_paid_minor)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
        Some(id)
    } else {
        None
    };

    sqlx::query(
        r#"INSERT INTO party_ledger (
               business_id, party_id, transaction_id, entry_type,
               debit_minor, credit_minor, entry_date, description
           )
           VALUES ($1, $2, $3, 'purchase', 0, $4, $5, $6)"#,
    )
    .bind(member.business_id)
    .bind(input.party_id)
    .bind(purchase_id)
    .bind(grand_total_minor)
    .bind(input.transaction_date)
    .bind(format!("Purchase {document_number}"))
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;

    if let Some(payment_id) = payment_id {
        sqlx::query(
            r#"INSERT INTO party_ledger (
                   business_id, party_id, payment_id, entry_type,
                   debit_minor, credit_minor, entry_date, description
               )
               VALUES ($1, $2, $3, 'payment_out', $4, 0, $5, $6)"#,
        )
        .bind(member.business_id)
        .bind(input.party_id)
        .bind(payment_id)
        .bind(input.amount_paid_minor)
        .bind(input.transaction_date)
        .bind(format!("Payment against purchase {document_number}"))
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
    }

    let purchase = Invoice {
        id: purchase_id,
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
            action: "finalize",
            entity_type: "purchase",
            entity_id: Some(purchase_id),
            before_data: None,
            after_data: serde_json::to_value(&purchase).ok(),
            idempotency_key: Some(idempotency_key),
        },
    )
    .await?;

    complete_idempotency(
        &mut tx,
        member.business_id,
        idempotency_key,
        201,
        &purchase,
        "purchase",
    )
    .await?;

    tx.commit().await.map_err(database_error)?;
    Ok((StatusCode::CREATED, Json(purchase)))
}

#[utoipa::path(
    get,
    path = "/api/v1/purchases/{purchase_id}/returnable-lines",
    params(("purchase_id" = Uuid, Path, description = "Purchase bill ID")),
    responses((status = 200, description = "Unreturned purchase lines", body = [PurchaseReturnableLine]))
)]
pub async fn list_purchase_returnable_lines(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(purchase_id): AxumPath<Uuid>,
) -> Result<Json<Vec<PurchaseReturnableLine>>, ApiError> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let member = verified_business_member(db, &state, &headers).await?;
    let purchase_exists = sqlx::query_scalar::<_, bool>(
        r#"SELECT EXISTS(
               SELECT 1 FROM transactions
               WHERE id = $1 AND business_id = $2
                 AND document_type = 'purchase' AND status = 'finalized'
           )"#,
    )
    .bind(purchase_id)
    .bind(member.business_id)
    .fetch_one(db)
    .await
    .map_err(database_error)?;
    if !purchase_exists {
        return Err(not_found("Purchase bill not found"));
    }

    let mut lines = sqlx::query_as::<_, PurchaseReturnableLine>(PURCHASE_RETURNABLE_LINES_QUERY)
        .bind(purchase_id)
        .bind(member.business_id)
        .fetch_all(db)
        .await
        .map_err(database_error)?;
    lines.retain(|line| line.remaining_quantity_minor > 0);
    Ok(Json(lines))
}

#[utoipa::path(
    post,
    path = "/api/v1/purchases/returns",
    params(("Idempotency-Key" = String, Header, description = "Unique key for safe retries")),
    request_body = PurchaseReturnCreate,
    responses((status = 201, description = "Purchase return recorded", body = Invoice))
)]
pub async fn create_purchase_return(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(input): Json<PurchaseReturnCreate>,
) -> Result<(StatusCode, Json<Invoice>), ApiError> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let member = verified_writer_member(db, &state, &headers, &["owner", "admin", "accountant"]).await?;
    let idempotency_key = extract_idempotency_key(&headers)?;
    if input.lines.is_empty() {
        return Err(bad_request("Return must contain at least one line"));
    }
    let mut seen_lines = HashSet::new();
    if input
        .lines
        .iter()
        .any(|line| line.quantity_minor <= 0 || !seen_lines.insert(line.source_line_id))
    {
        return Err(bad_request(
            "Return quantities must be positive and each source line may appear once",
        ));
    }

    let request_hash = hash_request_payload(&input, "purchase return")?;
    let mut tx = db.begin().await.map_err(database_error)?;
    if let IdempotencyOutcome::Replay(purchase_return) = reserve_idempotency::<Invoice>(
        &mut tx,
        member.business_id,
        member.user_id,
        idempotency_key,
        &request_hash,
        "purchase return",
    )
    .await?
    {
        tx.commit().await.map_err(database_error)?;
        return Ok((StatusCode::OK, Json(purchase_return)));
    }

    let purchase = sqlx::query_as::<_, (Option<Uuid>, Option<String>, i64, i64, Option<String>)>(
        r#"SELECT party_id, document_number, grand_total_minor,
                  amount_returned_minor, place_of_supply
           FROM transactions
           WHERE id = $1 AND business_id = $2
             AND document_type = 'purchase' AND status = 'finalized'
           FOR UPDATE"#,
    )
    .bind(input.purchase_id)
    .bind(member.business_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(database_error)?;

    let Some((
        Some(party_id),
        source_document_number,
        purchase_total,
        previously_returned,
        place_of_supply,
    )) = purchase
    else {
        return Err(not_found("Purchase bill not found"));
    };

    let source_lines = sqlx::query_as::<_, PurchaseReturnableLine>(PURCHASE_RETURNABLE_LINES_QUERY)
        .bind(input.purchase_id)
        .bind(member.business_id)
        .fetch_all(&mut *tx)
        .await
        .map_err(database_error)?;

    let mut return_line_values = Vec::with_capacity(input.lines.len());
    let mut subtotal_minor = 0_i64;
    let mut discount_minor = 0_i64;
    let mut tax_minor = 0_i64;
    let mut cgst_minor = 0_i64;
    let mut sgst_minor = 0_i64;
    let mut igst_minor = 0_i64;
    let mut grand_total_minor = 0_i64;
    for requested in &input.lines {
        let Some(source) = source_lines
            .iter()
            .find(|line| line.source_line_id == requested.source_line_id)
        else {
            return Err(bad_request("Return line does not belong to this purchase"));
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

        let line_subtotal = line_total
            .checked_sub(line_tax)
            .ok_or_else(|| internal_error("Purchase return tax exceeds line total"))?;
        subtotal_minor = subtotal_minor
            .checked_add(line_subtotal)
            .ok_or_else(|| bad_request("Purchase return exceeds the supported range"))?;
        discount_minor = discount_minor
            .checked_add(line_discount)
            .ok_or_else(|| bad_request("Purchase return discount exceeds the supported range"))?;
        tax_minor = tax_minor
            .checked_add(line_tax)
            .ok_or_else(|| bad_request("Purchase return tax exceeds the supported range"))?;
        cgst_minor += line_cgst;
        sgst_minor += line_sgst;
        igst_minor += line_igst;
        grand_total_minor = grand_total_minor
            .checked_add(line_total)
            .ok_or_else(|| bad_request("Purchase return exceeds the supported range"))?;
        return_line_values.push((
            source.source_line_id,
            source.item_id,
            requested.quantity_minor,
            source.unit_price_minor,
            line_discount,
            line_subtotal,
            line_tax,
            line_cgst,
            line_sgst,
            line_igst,
            line_total,
        ));
    }

    if grand_total_minor <= 0 {
        return Err(bad_request(
            "Return value rounds to zero; return a larger quantity",
        ));
    }
    let new_returned_total = previously_returned
        .checked_add(grand_total_minor)
        .filter(|amount| *amount <= purchase_total)
        .ok_or_else(|| bad_request("Return exceeds the purchase total"))?;

    let document_number = next_document_number(
        &mut tx,
        member.business_id,
        "purchase_return",
        "PR",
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
           VALUES ($1, $2, $3, 'purchase_return', $4, 'finalized', $5,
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

    let purchase_return_id = sqlx::query_scalar::<_, Uuid>(
        r#"INSERT INTO purchase_returns (
               business_id, purchase_transaction_id, return_transaction_id, amount_minor
           )
           VALUES ($1, $2, $3, $4)
           RETURNING id"#,
    )
    .bind(member.business_id)
    .bind(input.purchase_id)
    .bind(return_transaction_id)
    .bind(grand_total_minor)
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;

    let ret_count = return_line_values.len();
    let mut source_line_ids = Vec::with_capacity(ret_count);
    let mut ret_item_ids = Vec::with_capacity(ret_count);
    let mut ret_qtys = Vec::with_capacity(ret_count);
    let mut neg_ret_qtys = Vec::with_capacity(ret_count);
    let mut ret_rates = Vec::with_capacity(ret_count);
    let mut ret_subtotals = Vec::with_capacity(ret_count);
    let mut ret_discounts = Vec::with_capacity(ret_count);
    let mut ret_taxes = Vec::with_capacity(ret_count);
    let mut ret_cgsts = Vec::with_capacity(ret_count);
    let mut ret_sgsts = Vec::with_capacity(ret_count);
    let mut ret_igsts = Vec::with_capacity(ret_count);
    let mut ret_totals = Vec::with_capacity(ret_count);

    for (
        source_line_id,
        item_id,
        quantity_minor,
        unit_price_minor,
        line_discount,
        line_subtotal,
        line_tax,
        line_cgst,
        line_sgst,
        line_igst,
        line_total,
    ) in return_line_values
    {
        source_line_ids.push(source_line_id);
        ret_item_ids.push(item_id);
        ret_qtys.push(quantity_minor);
        neg_ret_qtys.push(-quantity_minor);
        ret_rates.push(unit_price_minor);
        ret_subtotals.push(line_subtotal);
        ret_discounts.push(line_discount);
        ret_taxes.push(line_tax);
        ret_cgsts.push(line_cgst);
        ret_sgsts.push(line_sgst);
        ret_igsts.push(line_igst);
        ret_totals.push(line_total);
    }

    sqlx::query(
        r#"INSERT INTO purchase_return_lines (
               purchase_return_id, source_line_id, item_id, quantity_minor,
               subtotal_minor, discount_minor, tax_minor, cgst_minor,
               sgst_minor, igst_minor, total_minor
           )
           SELECT
               $1, source_line_id, item_id, quantity_minor,
               subtotal_minor, discount_minor, tax_minor, cgst_minor,
               sgst_minor, igst_minor, total_minor
           FROM UNNEST(
               $2::UUID[], $3::UUID[], $4::BIGINT[],
               $5::BIGINT[], $6::BIGINT[], $7::BIGINT[],
               $8::BIGINT[], $9::BIGINT[], $10::BIGINT[], $11::BIGINT[]
           ) AS t(
               source_line_id, item_id, quantity_minor,
               subtotal_minor, discount_minor, tax_minor,
               cgst_minor, sgst_minor, igst_minor, total_minor
           )"#,
    )
    .bind(purchase_return_id)
    .bind(&source_line_ids)
    .bind(&ret_item_ids)
    .bind(&ret_qtys)
    .bind(&ret_subtotals)
    .bind(&ret_discounts)
    .bind(&ret_taxes)
    .bind(&ret_cgsts)
    .bind(&ret_sgsts)
    .bind(&ret_igsts)
    .bind(&ret_totals)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;

    sqlx::query(
        r#"INSERT INTO stock_ledger (
               business_id, item_id, movement_type, quantity_change_minor,
               rate_minor, transaction_id, created_by
           )
           SELECT $1, item_id, 'purchase_return', quantity_minor, rate_minor, $4, $5
           FROM UNNEST($2::UUID[], $3::BIGINT[], $6::BIGINT[])
               AS t(item_id, quantity_minor, rate_minor)"#,
    )
    .bind(member.business_id)
    .bind(&ret_item_ids)
    .bind(&neg_ret_qtys)
    .bind(return_transaction_id)
    .bind(member.user_id)
    .bind(&ret_rates)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;

    sqlx::query(
        r#"UPDATE transactions
           SET amount_returned_minor = $2, updated_at = NOW()
           WHERE id = $1"#,
    )
    .bind(input.purchase_id)
    .bind(new_returned_total)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;

    sqlx::query(
        r#"INSERT INTO party_ledger (
               business_id, party_id, transaction_id, entry_type,
               debit_minor, credit_minor, entry_date, description
           )
           VALUES ($1, $2, $3, 'purchase_return', $4, 0, $5, $6)"#,
    )
    .bind(member.business_id)
    .bind(party_id)
    .bind(return_transaction_id)
    .bind(grand_total_minor)
    .bind(input.return_date)
    .bind(format!(
        "Purchase return {document_number} against {}",
        source_document_number.unwrap_or_else(|| "purchase".to_owned())
    ))
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;

    post_journal_entry(
        &mut tx,
        member.business_id,
        Some(return_transaction_id),
        input.return_date,
        &format!("Purchase return {document_number}"),
        Some(member.user_id),
        &[
            ("2000", grand_total_minor, 0),
            ("1200", 0, subtotal_minor),
            ("1300", 0, tax_minor),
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
            entity_type: "purchase_return",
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
        "purchase return",
    )
    .await?;

    tx.commit().await.map_err(database_error)?;
    Ok((StatusCode::CREATED, Json(response)))
}
