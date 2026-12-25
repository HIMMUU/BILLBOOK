use std::{collections::HashSet, sync::Arc};

use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode},
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    auth::{verified_business_member, verified_writer_member},
    error::{ApiError, AppState, bad_request, database_error, not_found, service_unavailable},
    helpers::{
        AuditLogEntry, IdempotencyOutcome, complete_idempotency, extract_idempotency_key,
        hash_request_payload, payment_account_code, post_journal_entry, reserve_idempotency,
        validate_payment_mode, write_audit_log,
    },
};

#[derive(Deserialize, Serialize, ToSchema)]
pub struct PaymentAllocationCreate {
    pub transaction_id: Uuid,
    pub amount_minor: i64,
}

#[derive(Deserialize, Serialize, ToSchema)]
pub struct PaymentCreate {
    pub party_id: Uuid,
    pub payment_type: String,
    pub payment_mode: String,
    pub amount_minor: i64,
    pub payment_date: chrono::NaiveDate,
    pub reference: Option<String>,
    pub allocations: Vec<PaymentAllocationCreate>,
}

#[derive(Deserialize, Serialize, ToSchema)]
pub struct PaymentResponse {
    pub id: Uuid,
    pub amount_minor: i64,
    pub payment_type: String,
    pub payment_mode: String,
    pub allocated_minor: i64,
    pub unallocated_minor: i64,
}

#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct PaymentSummary {
    pub id: Uuid,
    pub party_id: Option<Uuid>,
    pub party_name: Option<String>,
    pub payment_type: String,
    pub payment_mode: String,
    pub amount_minor: i64,
    pub allocated_minor: i64,
    pub unallocated_minor: i64,
    pub payment_date: chrono::NaiveDate,
    pub reference: Option<String>,
    pub status: String,
}

#[utoipa::path(
    post,
    path = "/api/v1/payments",
    params(("Idempotency-Key" = String, Header, description = "Unique key for safe retries")),
    request_body = PaymentCreate,
    responses((status = 201, description = "Payment recorded", body = PaymentResponse))
)]
pub async fn create_payment(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(input): Json<PaymentCreate>,
) -> Result<(StatusCode, Json<PaymentResponse>), ApiError> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let member = verified_writer_member(db, &state, &headers, &["owner", "admin", "accountant"]).await?;
    let idempotency_key = extract_idempotency_key(&headers)?;

    if input.amount_minor <= 0 {
        return Err(bad_request("Payment amount must be greater than zero"));
    }
    validate_payment_mode(&input.payment_mode)?;
    if !matches!(input.payment_type.as_str(), "payment_in" | "payment_out") {
        return Err(bad_request("Unsupported payment type"));
    }

    let request_hash = hash_request_payload(&input, "payment request")?;
    let mut tx = db.begin().await.map_err(database_error)?;
    if let IdempotencyOutcome::Replay(payment) = reserve_idempotency::<PaymentResponse>(
        &mut tx,
        member.business_id,
        member.user_id,
        idempotency_key,
        &request_hash,
        "payment request",
    )
    .await?
    {
        tx.commit().await.map_err(database_error)?;
        return Ok((StatusCode::OK, Json(payment)));
    }

    let party_type = sqlx::query_scalar::<_, String>(
        r#"SELECT party_type FROM parties
           WHERE id = $1 AND business_id = $2 AND deleted_at IS NULL"#,
    )
    .bind(input.party_id)
    .bind(member.business_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(database_error)?
    .ok_or_else(|| not_found("Party not found"))?;

    if (input.payment_type == "payment_in" && !matches!(party_type.as_str(), "customer" | "both"))
        || (input.payment_type == "payment_out"
            && !matches!(party_type.as_str(), "supplier" | "both"))
    {
        return Err(bad_request("Payment direction does not match the party type"));
    }

    let mut allocated_minor = 0_i64;
    let mut seen_transactions = HashSet::new();
    for allocation in &input.allocations {
        if allocation.amount_minor <= 0 || !seen_transactions.insert(allocation.transaction_id) {
            return Err(bad_request(
                "Allocations must be positive and each transaction may appear once",
            ));
        }
        let document_type = if input.payment_type == "payment_in" {
            "invoice"
        } else {
            "purchase"
        };
        let transaction = sqlx::query_as::<_, (i64, i64, i64, Option<Uuid>)>(
            r#"SELECT grand_total_minor, amount_paid_minor, amount_returned_minor, party_id
               FROM transactions
               WHERE id = $1 AND business_id = $2
                 AND document_type = $3 AND status = 'finalized'
               FOR UPDATE"#,
        )
        .bind(allocation.transaction_id)
        .bind(member.business_id)
        .bind(document_type)
        .fetch_optional(&mut *tx)
        .await
        .map_err(database_error)?;

        let Some((grand_total, amount_paid, amount_returned, transaction_party)) = transaction
        else {
            return Err(not_found("Matching finalized transaction not found"));
        };
        if transaction_party != Some(input.party_id) {
            return Err(bad_request("Transaction belongs to a different party"));
        }
        let outstanding = grand_total
            .saturating_sub(amount_paid)
            .saturating_sub(amount_returned)
            .max(0);
        if allocation.amount_minor > outstanding {
            return Err(bad_request("Allocation exceeds transaction outstanding"));
        }
        allocated_minor = allocated_minor
            .checked_add(allocation.amount_minor)
            .ok_or_else(|| bad_request("Payment allocations exceed supported range"))?;
    }
    if allocated_minor > input.amount_minor {
        return Err(bad_request("Allocations exceed payment amount"));
    }

    let payment_id = sqlx::query_scalar::<_, Uuid>(
        r#"INSERT INTO payments (
               business_id, party_id, payment_type, payment_mode,
               amount_minor, payment_date, reference, created_by
           )
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
           RETURNING id"#,
    )
    .bind(member.business_id)
    .bind(input.party_id)
    .bind(&input.payment_type)
    .bind(&input.payment_mode)
    .bind(input.amount_minor)
    .bind(input.payment_date)
    .bind(&input.reference)
    .bind(member.user_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;

    for allocation in &input.allocations {
        sqlx::query(
            r#"INSERT INTO payment_allocations (payment_id, transaction_id, amount_minor)
               VALUES ($1, $2, $3)"#,
        )
        .bind(payment_id)
        .bind(allocation.transaction_id)
        .bind(allocation.amount_minor)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;

        sqlx::query(
            r#"UPDATE transactions
               SET amount_paid_minor = amount_paid_minor + $2, updated_at = NOW()
               WHERE id = $1"#,
        )
        .bind(allocation.transaction_id)
        .bind(allocation.amount_minor)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
    }

    sqlx::query(
        r#"INSERT INTO party_ledger (
               business_id, party_id, payment_id, entry_type,
               debit_minor, credit_minor, entry_date, description
           )
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8)"#,
    )
    .bind(member.business_id)
    .bind(input.party_id)
    .bind(payment_id)
    .bind(&input.payment_type)
    .bind(if input.payment_type == "payment_out" {
        input.amount_minor
    } else {
        0
    })
    .bind(if input.payment_type == "payment_in" {
        input.amount_minor
    } else {
        0
    })
    .bind(input.payment_date)
    .bind(
        input
            .reference
            .clone()
            .unwrap_or_else(|| format!("Payment {}", payment_id)),
    )
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;

    let unallocated_minor = input.amount_minor - allocated_minor;
    let pay_account = payment_account_code(&input.payment_mode);
    let journal_lines = if input.payment_type == "payment_in" {
        [
            (pay_account, input.amount_minor, 0_i64),
            ("1100", 0_i64, allocated_minor),
            ("2200", 0_i64, unallocated_minor),
        ]
    } else {
        [
            ("2000", allocated_minor, 0_i64),
            ("2300", unallocated_minor, 0_i64),
            (pay_account, 0_i64, input.amount_minor),
        ]
    };

    post_journal_entry(
        &mut tx,
        member.business_id,
        None,
        input.payment_date,
        &format!("{} {}", input.payment_type, payment_id),
        Some(member.user_id),
        &journal_lines,
    )
    .await?;

    let response = PaymentResponse {
        id: payment_id,
        amount_minor: input.amount_minor,
        payment_type: input.payment_type,
        payment_mode: input.payment_mode,
        allocated_minor,
        unallocated_minor,
    };

    write_audit_log(
        &mut *tx,
        AuditLogEntry {
            business_id: member.business_id,
            actor_user_id: member.user_id,
            action: "create",
            entity_type: "payment",
            entity_id: Some(payment_id),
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
        "payment",
    )
    .await?;

    tx.commit().await.map_err(database_error)?;
    Ok((StatusCode::CREATED, Json(response)))
}

#[utoipa::path(
    get,
    path = "/api/v1/payments",
    responses((status = 200, description = "Recent payments", body = [PaymentSummary]))
)]
pub async fn list_payments(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<Vec<PaymentSummary>>, ApiError> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let member = verified_business_member(db, &state, &headers).await?;
    let payments = sqlx::query_as::<_, PaymentSummary>(
        r#"SELECT
               p.id,
               p.party_id,
               pt.name AS party_name,
               p.payment_type,
               p.payment_mode,
               p.amount_minor,
               COALESCE(SUM(pa.amount_minor), 0)::BIGINT AS allocated_minor,
               (p.amount_minor - COALESCE(SUM(pa.amount_minor), 0))::BIGINT
                   AS unallocated_minor,
               p.payment_date,
               p.reference,
               p.status
           FROM payments AS p
           LEFT JOIN parties AS pt
               ON pt.id = p.party_id AND pt.business_id = p.business_id
           LEFT JOIN payment_allocations AS pa ON pa.payment_id = p.id
           WHERE p.business_id = $1
           GROUP BY p.id, pt.name
           ORDER BY p.payment_date DESC, p.created_at DESC
           LIMIT 100"#,
    )
    .bind(member.business_id)
    .fetch_all(db)
    .await
    .map_err(database_error)?;
    Ok(Json(payments))
}
