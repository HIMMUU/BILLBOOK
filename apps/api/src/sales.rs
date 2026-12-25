use std::sync::Arc;

use axum::{
    Json,
    extract::{Path as AxumPath, State},
    http::{HeaderMap, StatusCode},
};
use uuid::Uuid;

use crate::{
    auth::verified_writer_member,
    documents::{
        FinalizedInvoiceParams, Invoice, InvoiceCreate, insert_transaction_lines,
        post_finalized_invoice, resolve_document_lines,
    },
    error::{
        ApiError, AppState, bad_request, conflict, database_error, not_found, service_unavailable,
    },
    helpers::{
        AuditLogEntry, IdempotencyOutcome, complete_idempotency, extract_idempotency_key,
        hash_request_payload, post_journal_entry, reserve_idempotency, validate_payment_mode,
        write_audit_log,
    },
};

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
        &state,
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

    let resolved = resolve_document_lines(
        &mut tx,
        member.business_id,
        input.party_id,
        input.place_of_supply.as_deref(),
        &input.lines,
    )
    .await?;

    if input.amount_paid_minor > resolved.grand_total_minor {
        return Err(bad_request("Amount paid cannot exceed invoice total"));
    }

    let invoice = post_finalized_invoice(
        &mut tx,
        FinalizedInvoiceParams {
            business_id: member.business_id,
            actor_user_id: member.user_id,
            party_id: input.party_id,
            transaction_date: input.transaction_date,
            due_date: input.due_date,
            amount_paid_minor: input.amount_paid_minor,
            payment_mode,
            notes: input.notes.as_deref().map(str::trim).filter(|s| !s.is_empty()),
            source_transaction_id: None,
            resolved: &resolved,
            idempotency_key,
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
    put,
    path = "/api/v1/invoices/{invoice_id}",
    params(("invoice_id" = Uuid, Path, description = "Invoice ID to edit")),
    request_body = InvoiceCreate,
    responses((status = 200, description = "Invoice updated with stock and ledger reversal/repost", body = Invoice))
)]
pub async fn update_invoice(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(invoice_id): AxumPath<Uuid>,
    Json(input): Json<InvoiceCreate>,
) -> Result<Json<Invoice>, ApiError> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let member = verified_writer_member(
        db,
        &state,
        &headers,
        &["owner", "admin", "salesperson", "accountant"],
    )
    .await?;
    if input.lines.is_empty() {
        return Err(bad_request("Invoice must contain at least one line"));
    }

    let mut tx = db.begin().await.map_err(database_error)?;
    let existing = sqlx::query_as::<
        _,
        (
            String,
            Option<String>,
            Option<Uuid>,
            i64,
            i64,
            i64,
        ),
    >(
        r#"SELECT status, document_number, party_id,
                  grand_total_minor, amount_paid_minor, amount_returned_minor
           FROM transactions
           WHERE id = $1 AND business_id = $2 AND document_type = 'invoice'
           FOR UPDATE"#,
    )
    .bind(invoice_id)
    .bind(member.business_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(database_error)?
    .ok_or_else(|| not_found("Invoice not found"))?;

    let (
        status,
        document_number,
        old_party_id,
        old_grand_total,
        amount_paid_minor,
        amount_returned_minor,
    ) = existing;
    if status != "finalized" {
        return Err(bad_request("Only finalized invoices can be edited"));
    }

    let has_returns = amount_returned_minor > 0
        || sqlx::query_scalar::<_, bool>(
            r#"SELECT EXISTS(
                   SELECT 1 FROM sales_returns
                   WHERE invoice_transaction_id = $1 AND business_id = $2
               )"#,
        )
        .bind(invoice_id)
        .bind(member.business_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(database_error)?;
    if has_returns {
        return Err(conflict(
            "Cannot edit an invoice that already has sales returns or credit notes.",
        ));
    }

    if amount_paid_minor > 0 && input.party_id != old_party_id {
        return Err(conflict(
            "Cannot change the customer on an invoice that already has recorded payments.",
        ));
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

    let resolved = resolve_document_lines(
        &mut tx,
        member.business_id,
        input.party_id,
        input.place_of_supply.as_deref(),
        &input.lines,
    )
    .await?;

    if resolved.grand_total_minor < amount_paid_minor {
        return Err(bad_request(format!(
            "Updated invoice total cannot be less than the amount already paid ({:.2})",
            amount_paid_minor as f64 / 100.0
        )));
    }

    let doc_label = document_number
        .clone()
        .unwrap_or_else(|| invoice_id.to_string());

    // Capture the original Cash/Bank debit booked at invoice finalization so
    // subsequent standalone Payment-In journal entries stay 100% balanced.
    let old_je_id = sqlx::query_scalar::<_, Uuid>(
        r#"SELECT id FROM journal_entries
           WHERE business_id = $1 AND transaction_id = $2 AND status = 'posted'
           ORDER BY created_at DESC
           LIMIT 1
           FOR UPDATE"#,
    )
    .bind(member.business_id)
    .bind(invoice_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(database_error)?;

    let (initial_pay_account, initial_paid_minor) = if let Some(je_id) = old_je_id {
        let cash_bank = sqlx::query_as::<_, (String, i64)>(
            r#"SELECT a.code, jl.debit_minor
               FROM journal_lines AS jl
               JOIN accounts AS a ON a.id = jl.account_id
               WHERE jl.journal_entry_id = $1
                 AND a.code IN ('1000', '1010')
                 AND jl.debit_minor > 0
               LIMIT 1"#,
        )
        .bind(je_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(database_error)?;

        sqlx::query(r#"UPDATE journal_entries SET status = 'reversed' WHERE id = $1"#)
            .bind(je_id)
            .execute(&mut *tx)
            .await
            .map_err(database_error)?;

        match cash_bank {
            Some((code, amt)) if code == "1010" => ("1010", amt),
            Some((_, amt)) => ("1000", amt),
            None => ("1000", 0_i64),
        }
    } else {
        ("1000", 0_i64)
    };

    // Reverse prior stock movements and write the revised movements.
    let old_stock = sqlx::query_as::<_, (Uuid, i64, Option<i64>)>(
        r#"SELECT item_id, SUM(quantity_change_minor)::BIGINT, MAX(rate_minor)
           FROM stock_ledger
           WHERE business_id = $1 AND transaction_id = $2
           GROUP BY item_id
           HAVING SUM(quantity_change_minor) <> 0"#,
    )
    .bind(member.business_id)
    .bind(invoice_id)
    .fetch_all(&mut *tx)
    .await
    .map_err(database_error)?;

    if !old_stock.is_empty() {
        let mut rev_items = Vec::with_capacity(old_stock.len());
        let mut rev_qtys = Vec::with_capacity(old_stock.len());
        let mut rev_rates = Vec::with_capacity(old_stock.len());
        for (item_id, net_qty, rate) in old_stock {
            rev_items.push(item_id);
            rev_qtys.push(-net_qty);
            rev_rates.push(rate.unwrap_or(0));
        }
        sqlx::query(
            r#"INSERT INTO stock_ledger (
                   business_id, item_id, movement_type, quantity_change_minor,
                   rate_minor, transaction_id, created_by
               )
               SELECT $1, item_id, 'sale_reversal', quantity_minor, rate_minor, $5, $6
               FROM UNNEST($2::UUID[], $3::BIGINT[], $4::BIGINT[])
                   AS t(item_id, quantity_minor, rate_minor)"#,
        )
        .bind(member.business_id)
        .bind(&rev_items)
        .bind(&rev_qtys)
        .bind(&rev_rates)
        .bind(invoice_id)
        .bind(member.user_id)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
    }

    let mut new_stock_items = Vec::new();
    let mut new_stock_qtys = Vec::new();
    let mut new_stock_rates = Vec::new();
    for line in &resolved.lines {
        if let Some(item_id) = line.item_id {
            new_stock_items.push(item_id);
            new_stock_qtys.push(-line.quantity_minor);
            new_stock_rates.push(line.unit_cost_minor);
        }
    }
    if !new_stock_items.is_empty() {
        sqlx::query(
            r#"INSERT INTO stock_ledger (
                   business_id, item_id, movement_type, quantity_change_minor,
                   rate_minor, transaction_id, created_by
               )
               SELECT $1, item_id, 'sale', quantity_minor, rate_minor, $5, $6
               FROM UNNEST($2::UUID[], $3::BIGINT[], $4::BIGINT[])
                   AS t(item_id, quantity_minor, rate_minor)"#,
        )
        .bind(member.business_id)
        .bind(&new_stock_items)
        .bind(&new_stock_qtys)
        .bind(&new_stock_rates)
        .bind(invoice_id)
        .bind(member.user_id)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
    }

    // Update transaction header (preserving id, document_number, amount_paid_minor).
    sqlx::query(
        r#"UPDATE transactions
           SET party_id = $3,
               transaction_date = $4,
               due_date = $5,
               subtotal_minor = $6,
               discount_minor = $7,
               tax_minor = $8,
               cgst_minor = $9,
               sgst_minor = $10,
               igst_minor = $11,
               grand_total_minor = $12,
               place_of_supply = $13,
               notes = $14,
               updated_at = NOW()
           WHERE id = $1 AND business_id = $2"#,
    )
    .bind(invoice_id)
    .bind(member.business_id)
    .bind(input.party_id)
    .bind(input.transaction_date)
    .bind(input.due_date)
    .bind(resolved.subtotal_minor)
    .bind(resolved.discount_minor)
    .bind(resolved.tax_minor)
    .bind(resolved.cgst_minor)
    .bind(resolved.sgst_minor)
    .bind(resolved.igst_minor)
    .bind(resolved.grand_total_minor)
    .bind(&resolved.place_of_supply)
    .bind(input.notes.as_deref().map(str::trim).filter(|s| !s.is_empty()))
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;

    sqlx::query(r#"DELETE FROM transaction_lines WHERE transaction_id = $1"#)
        .bind(invoice_id)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;

    insert_transaction_lines(&mut tx, invoice_id, &resolved.lines).await?;

    // Reverse old party ledger invoice entry and post revised invoice entry.
    if let Some(pid) = old_party_id {
        sqlx::query(
            r#"INSERT INTO party_ledger (
                   business_id, party_id, transaction_id, entry_type,
                   debit_minor, credit_minor, entry_date, description
               )
               VALUES ($1, $2, $3, 'invoice_reversal', 0, $4, $5, $6)"#,
        )
        .bind(member.business_id)
        .bind(pid)
        .bind(invoice_id)
        .bind(old_grand_total)
        .bind(input.transaction_date)
        .bind(format!("Revision reversal for invoice {doc_label}"))
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
    }

    if let Some(pid) = input.party_id {
        sqlx::query(
            r#"INSERT INTO party_ledger (
                   business_id, party_id, transaction_id, entry_type,
                   debit_minor, credit_minor, entry_date, description
               )
               VALUES ($1, $2, $3, 'invoice', $4, 0, $5, $6)"#,
        )
        .bind(member.business_id)
        .bind(pid)
        .bind(invoice_id)
        .bind(resolved.grand_total_minor)
        .bind(input.transaction_date)
        .bind(format!("Invoice {doc_label} (edited)"))
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
    }

    // Repost balanced double-entry journal entry preserving original cash/bank debit.
    post_journal_entry(
        &mut tx,
        member.business_id,
        Some(invoice_id),
        input.transaction_date,
        &format!("Invoice {doc_label} (edited)"),
        Some(member.user_id),
        &[
            (initial_pay_account, initial_paid_minor, 0),
            ("1100", resolved.grand_total_minor - initial_paid_minor, 0),
            ("4000", 0, resolved.subtotal_minor),
            ("2100", 0, resolved.tax_minor),
            ("6000", resolved.cost_of_goods_sold_minor, 0),
            ("1200", 0, resolved.cost_of_goods_sold_minor),
        ],
    )
    .await?;

    let invoice = Invoice {
        id: invoice_id,
        document_number: document_number.clone(),
        status,
        subtotal_minor: resolved.subtotal_minor,
        cgst_minor: resolved.cgst_minor,
        sgst_minor: resolved.sgst_minor,
        igst_minor: resolved.igst_minor,
        tax_minor: resolved.tax_minor,
        grand_total_minor: resolved.grand_total_minor,
    };

    write_audit_log(
        &mut *tx,
        AuditLogEntry {
            business_id: member.business_id,
            actor_user_id: member.user_id,
            action: "update",
            entity_type: "invoice",
            entity_id: Some(invoice_id),
            before_data: Some(serde_json::json!({
                "document_number": document_number,
                "party_id": old_party_id,
                "grand_total_minor": old_grand_total,
                "amount_paid_minor": amount_paid_minor,
            })),
            after_data: serde_json::to_value(&invoice).ok(),
            idempotency_key: None,
        },
    )
    .await?;

    tx.commit().await.map_err(database_error)?;
    Ok(Json(invoice))
}
