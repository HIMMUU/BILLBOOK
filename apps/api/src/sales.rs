use std::sync::Arc;

use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode},
};

use crate::{
    auth::verified_writer_member,
    documents::{
        FinalizedInvoiceParams, Invoice, InvoiceCreate, post_finalized_invoice,
        resolve_document_lines,
    },
    error::{ApiError, AppState, bad_request, database_error, not_found, service_unavailable},
    helpers::{
        IdempotencyOutcome, complete_idempotency, extract_idempotency_key, hash_request_payload,
        reserve_idempotency, validate_payment_mode,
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
