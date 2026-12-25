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
    auth::{verified_business_member, verified_writer_member},
    documents::{
        FinalizedInvoiceParams, Invoice, InvoiceCreate, InvoiceLineCreate, TransactionSummary,
        insert_transaction_lines, post_finalized_invoice, resolve_document_lines,
    },
    error::{
        ApiError, AppState, bad_request, conflict, database_error, not_found, service_unavailable,
    },
    helpers::{
        AuditLogEntry, IdempotencyOutcome, complete_idempotency, extract_idempotency_key,
        hash_request_payload, next_document_number, reserve_idempotency, validate_payment_mode,
        write_audit_log,
    },
};

#[derive(Deserialize, Serialize, ToSchema, Default)]
pub struct ConvertQuotationRequest {
    #[serde(default)]
    pub transaction_date: Option<chrono::NaiveDate>,
    #[serde(default)]
    pub due_date: Option<chrono::NaiveDate>,
    #[serde(default)]
    pub amount_paid_minor: i64,
    #[serde(default)]
    pub payment_mode: Option<String>,
}

#[utoipa::path(
    post,
    path = "/api/v1/quotations",
    params(("Idempotency-Key" = String, Header, description = "Unique key for safe retries")),
    request_body = InvoiceCreate,
    responses((status = 201, description = "Quotation created", body = Invoice))
)]
pub async fn create_quotation(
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
        return Err(bad_request("Quotation must contain at least one line"));
    }

    let request_hash = hash_request_payload(&input, "quotation request")?;
    let mut tx = db.begin().await.map_err(database_error)?;
    if let IdempotencyOutcome::Replay(quotation) = reserve_idempotency::<Invoice>(
        &mut tx,
        member.business_id,
        member.user_id,
        idempotency_key,
        &request_hash,
        "quotation request",
    )
    .await?
    {
        tx.commit().await.map_err(database_error)?;
        return Ok((StatusCode::OK, Json(quotation)));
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
            return Err(bad_request("A quotation can only be assigned to a customer"));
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

    let document_number = next_document_number(
        &mut tx,
        member.business_id,
        "quotation",
        "QTN",
        input.transaction_date,
    )
    .await?;

    let quotation_id = Uuid::new_v4();
    sqlx::query(
        r#"INSERT INTO transactions (
               id, business_id, party_id, document_type, document_number,
               status, transaction_date, due_date, subtotal_minor,
               discount_minor, tax_minor, cgst_minor, sgst_minor, igst_minor,
               grand_total_minor, amount_paid_minor, place_of_supply,
               notes, created_by
           )
           VALUES (
               $1, $2, $3, 'quotation', $4, 'draft', $5, $6, $7,
               $8, $9, $10, $11, $12, $13, 0, $14, $15, $16
           )"#,
    )
    .bind(quotation_id)
    .bind(member.business_id)
    .bind(input.party_id)
    .bind(&document_number)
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
    .bind(member.user_id)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;

    insert_transaction_lines(&mut tx, quotation_id, &resolved.lines).await?;

    let quotation = Invoice {
        id: quotation_id,
        document_number: Some(document_number),
        status: "draft".to_owned(),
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
            action: "create",
            entity_type: "quotation",
            entity_id: Some(quotation_id),
            before_data: None,
            after_data: serde_json::to_value(&quotation).ok(),
            idempotency_key: Some(idempotency_key),
        },
    )
    .await?;

    complete_idempotency(
        &mut tx,
        member.business_id,
        idempotency_key,
        201,
        &quotation,
        "quotation",
    )
    .await?;

    tx.commit().await.map_err(database_error)?;
    Ok((StatusCode::CREATED, Json(quotation)))
}

#[utoipa::path(
    get,
    path = "/api/v1/quotations",
    responses((status = 200, description = "List quotations", body = [TransactionSummary]))
)]
pub async fn list_quotations(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<Vec<TransactionSummary>>, ApiError> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let member = verified_business_member(db, &state, &headers).await?;
    let rows = sqlx::query_as::<_, TransactionSummary>(
        r#"SELECT
               t.id,
               t.party_id,
               t.document_type,
               t.document_number,
               t.transaction_date,
               p.name AS party_name,
               t.subtotal_minor,
               t.cgst_minor,
               t.sgst_minor,
               t.igst_minor,
               t.tax_minor,
               t.grand_total_minor,
               t.amount_paid_minor,
               t.amount_returned_minor,
               t.status,
               t.status AS payment_status,
               t.source_transaction_id
           FROM transactions AS t
           LEFT JOIN parties AS p
               ON p.id = t.party_id AND p.business_id = t.business_id
           WHERE t.business_id = $1 AND t.document_type = 'quotation'
           ORDER BY t.transaction_date DESC, t.created_at DESC
           LIMIT 100"#,
    )
    .bind(member.business_id)
    .fetch_all(db)
    .await
    .map_err(database_error)?;
    Ok(Json(rows))
}

#[utoipa::path(
    post,
    path = "/api/v1/quotations/{quotation_id}/convert",
    params(
        ("quotation_id" = Uuid, Path, description = "Quotation ID to convert"),
        ("Idempotency-Key" = String, Header, description = "Unique key for safe retries")
    ),
    request_body = ConvertQuotationRequest,
    responses((status = 201, description = "Quotation converted to finalized invoice", body = Invoice))
)]
pub async fn convert_quotation_to_invoice(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(quotation_id): AxumPath<Uuid>,
    Json(input): Json<ConvertQuotationRequest>,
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
    if input.amount_paid_minor < 0 {
        return Err(bad_request("Amount paid cannot be negative"));
    }
    let payment_mode = input.payment_mode.as_deref().unwrap_or("cash");
    validate_payment_mode(payment_mode)?;

    let request_hash = hash_request_payload(&(&quotation_id, &input), "convert quotation")?;
    let mut tx = db.begin().await.map_err(database_error)?;
    if let IdempotencyOutcome::Replay(invoice) = reserve_idempotency::<Invoice>(
        &mut tx,
        member.business_id,
        member.user_id,
        idempotency_key,
        &request_hash,
        "convert quotation",
    )
    .await?
    {
        tx.commit().await.map_err(database_error)?;
        return Ok((StatusCode::OK, Json(invoice)));
    }

    let q_row = sqlx::query_as::<
        _,
        (
            Option<Uuid>,
            String,
            Option<String>,
            chrono::NaiveDate,
            Option<chrono::NaiveDate>,
            Option<String>,
            Option<String>,
        ),
    >(
        r#"SELECT party_id, status, document_number, transaction_date, due_date,
                  place_of_supply, notes
           FROM transactions
           WHERE id = $1 AND business_id = $2 AND document_type = 'quotation'
           FOR UPDATE"#,
    )
    .bind(quotation_id)
    .bind(member.business_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(database_error)?
    .ok_or_else(|| not_found("Quotation not found"))?;

    let (party_id, status, _q_number, q_date, q_due_date, place_of_supply, notes) = q_row;
    if status == "converted" {
        return Err(conflict(
            "This quotation has already been converted to an invoice",
        ));
    }
    if status == "cancelled" {
        return Err(bad_request("Cannot convert a cancelled quotation"));
    }

    let q_lines = sqlx::query_as::<
        _,
        (
            Option<Uuid>,
            Option<String>,
            Option<String>,
            Option<String>,
            i64,
            String,
            i64,
            i64,
            i32,
        ),
    >(
        r#"SELECT item_id, item_name, description, hsn_sac, quantity_minor,
                  unit, unit_price_minor, discount_minor, tax_rate_basis_points
           FROM transaction_lines
           WHERE transaction_id = $1
           ORDER BY sort_order, id"#,
    )
    .bind(quotation_id)
    .fetch_all(&mut *tx)
    .await
    .map_err(database_error)?;

    if q_lines.is_empty() {
        return Err(bad_request("Quotation has no lines to convert"));
    }

    let line_inputs: Vec<InvoiceLineCreate> = q_lines
        .into_iter()
        .map(
            |(
                item_id,
                item_name,
                description,
                hsn_sac,
                quantity_minor,
                unit,
                unit_price_minor,
                discount_minor,
                tax_rate_basis_points,
            )| InvoiceLineCreate {
                item_id,
                item_name,
                description,
                hsn_sac,
                unit: Some(unit),
                unit_price_minor: Some(unit_price_minor),
                tax_rate_basis_points: Some(tax_rate_basis_points),
                quantity_minor,
                discount_minor,
            },
        )
        .collect();

    let resolved = resolve_document_lines(
        &mut tx,
        member.business_id,
        party_id,
        place_of_supply.as_deref(),
        &line_inputs,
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
            party_id,
            transaction_date: input.transaction_date.unwrap_or(q_date),
            due_date: input.due_date.or(q_due_date),
            amount_paid_minor: input.amount_paid_minor,
            payment_mode,
            notes: notes.as_deref(),
            source_transaction_id: Some(quotation_id),
            resolved: &resolved,
            idempotency_key,
        },
    )
    .await?;

    sqlx::query(
        r#"UPDATE transactions
           SET status = 'converted', updated_at = NOW()
           WHERE id = $1 AND business_id = $2"#,
    )
    .bind(quotation_id)
    .bind(member.business_id)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;

    write_audit_log(
        &mut *tx,
        AuditLogEntry {
            business_id: member.business_id,
            actor_user_id: member.user_id,
            action: "convert",
            entity_type: "quotation",
            entity_id: Some(quotation_id),
            before_data: Some(serde_json::json!({ "status": status })),
            after_data: Some(serde_json::json!({
                "status": "converted",
                "invoice_id": invoice.id,
                "invoice_number": invoice.document_number,
            })),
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
        "convert quotation",
    )
    .await?;

    tx.commit().await.map_err(database_error)?;
    Ok((StatusCode::CREATED, Json(invoice)))
}

#[utoipa::path(
    put,
    path = "/api/v1/quotations/{quotation_id}",
    params(("quotation_id" = Uuid, Path, description = "Quotation ID to update")),
    request_body = InvoiceCreate,
    responses((status = 200, description = "Quotation updated", body = Invoice))
)]
pub async fn update_quotation(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(quotation_id): AxumPath<Uuid>,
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
        return Err(bad_request("Quotation must contain at least one line"));
    }

    let mut tx = db.begin().await.map_err(database_error)?;
    let existing = sqlx::query_as::<_, (String, Option<String>, Option<Uuid>, i64)>(
        r#"SELECT status, document_number, party_id, grand_total_minor
           FROM transactions
           WHERE id = $1 AND business_id = $2 AND document_type = 'quotation'
           FOR UPDATE"#,
    )
    .bind(quotation_id)
    .bind(member.business_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(database_error)?
    .ok_or_else(|| not_found("Quotation not found"))?;

    let (status, document_number, old_party_id, old_grand_total) = existing;
    if status == "converted" {
        return Err(conflict(
            "Converted quotations cannot be edited. Edit the resulting invoice instead.",
        ));
    }
    if status == "cancelled" {
        return Err(bad_request("Cannot edit a cancelled quotation"));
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
            return Err(bad_request("A quotation can only be assigned to a customer"));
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
    .bind(quotation_id)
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
        .bind(quotation_id)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;

    insert_transaction_lines(&mut tx, quotation_id, &resolved.lines).await?;

    let quotation = Invoice {
        id: quotation_id,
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
            entity_type: "quotation",
            entity_id: Some(quotation_id),
            before_data: Some(serde_json::json!({
                "document_number": document_number,
                "party_id": old_party_id,
                "grand_total_minor": old_grand_total,
            })),
            after_data: serde_json::to_value(&quotation).ok(),
            idempotency_key: None,
        },
    )
    .await?;

    tx.commit().await.map_err(database_error)?;
    Ok(Json(quotation))
}
