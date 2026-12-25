use std::sync::Arc;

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
    error::{ApiError, AppState, bad_request, database_error, service_unavailable},
    helpers::{
        AuditLogEntry, IdempotencyOutcome, complete_idempotency, extract_idempotency_key,
        hash_request_payload, payment_account_code, reserve_idempotency, validate_payment_mode,
        write_audit_log,
    },
};

#[derive(Deserialize, Serialize, ToSchema)]
pub struct ExpenseCreate {
    pub account_id: Uuid,
    pub amount_minor: i64,
    pub expense_date: chrono::NaiveDate,
    pub payment_mode: String,
    pub description: String,
    pub reference: Option<String>,
}

#[derive(Deserialize, Serialize, ToSchema, sqlx::FromRow)]
pub struct ExpenseResponse {
    pub id: Uuid,
    pub account_id: Uuid,
    pub account_name: String,
    pub amount_minor: i64,
    pub expense_date: chrono::NaiveDate,
    pub payment_mode: String,
    pub description: String,
}

#[utoipa::path(
    post,
    path = "/api/v1/expenses",
    params(("Idempotency-Key" = String, Header, description = "Unique key for safe retries")),
    request_body = ExpenseCreate,
    responses((status = 201, description = "Expense recorded", body = ExpenseResponse))
)]
pub async fn create_expense(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(input): Json<ExpenseCreate>,
) -> Result<(StatusCode, Json<ExpenseResponse>), ApiError> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let member = verified_writer_member(db, &state, &headers, &["owner", "admin", "accountant"]).await?;
    let idempotency_key = extract_idempotency_key(&headers)?;

    if input.amount_minor <= 0 {
        return Err(bad_request("Expense amount must be greater than zero"));
    }
    validate_payment_mode(&input.payment_mode)?;
    let description = input.description.trim();
    if description.is_empty() || description.len() > 500 {
        return Err(bad_request(
            "Description must be between 1 and 500 characters",
        ));
    }

    let request_hash = hash_request_payload(&input, "expense request")?;
    let mut tx = db.begin().await.map_err(database_error)?;
    if let IdempotencyOutcome::Replay(expense) = reserve_idempotency::<ExpenseResponse>(
        &mut tx,
        member.business_id,
        member.user_id,
        idempotency_key,
        &request_hash,
        "expense request",
    )
    .await?
    {
        tx.commit().await.map_err(database_error)?;
        return Ok((StatusCode::OK, Json(expense)));
    }

    let account_name = sqlx::query_scalar::<_, String>(
        r#"SELECT name FROM accounts
           WHERE id = $1 AND business_id = $2 AND active = TRUE
             AND account_type = 'expense' AND code <> '5000'"#,
    )
    .bind(input.account_id)
    .bind(member.business_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(database_error)?
    .ok_or_else(|| bad_request("Select an active expense category for this business"))?;

    let payment_account_code = payment_account_code(&input.payment_mode);
    let payment_account_id = sqlx::query_scalar::<_, Uuid>(
        r#"SELECT id FROM accounts
           WHERE business_id = $1 AND code = $2 AND active = TRUE"#,
    )
    .bind(member.business_id)
    .bind(payment_account_code)
    .fetch_optional(&mut *tx)
    .await
    .map_err(database_error)?
    .ok_or_else(|| {
        crate::error::internal_error("Required payment account is missing")
    })?;

    let journal_entry_id = sqlx::query_scalar::<_, Uuid>(
        r#"INSERT INTO journal_entries (business_id, entry_date, description, created_by)
           VALUES ($1, $2, $3, $4)
           RETURNING id"#,
    )
    .bind(member.business_id)
    .bind(input.expense_date)
    .bind(description)
    .bind(member.user_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;

    sqlx::query(
        r#"INSERT INTO journal_lines (
               journal_entry_id, account_id, debit_minor, credit_minor
           )
           SELECT $1, account_id, debit_minor, credit_minor
           FROM UNNEST($2::UUID[], $3::BIGINT[], $4::BIGINT[])
               AS t(account_id, debit_minor, credit_minor)"#,
    )
    .bind(journal_entry_id)
    .bind(&[input.account_id, payment_account_id][..])
    .bind(&[input.amount_minor, 0_i64][..])
    .bind(&[0_i64, input.amount_minor][..])
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;

    let expense_id = sqlx::query_scalar::<_, Uuid>(
        r#"INSERT INTO expenses (
               business_id, account_id, journal_entry_id, amount_minor,
               expense_date, payment_mode, description, reference
           )
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
           RETURNING id"#,
    )
    .bind(member.business_id)
    .bind(input.account_id)
    .bind(journal_entry_id)
    .bind(input.amount_minor)
    .bind(input.expense_date)
    .bind(&input.payment_mode)
    .bind(description)
    .bind(&input.reference)
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;

    let expense = ExpenseResponse {
        id: expense_id,
        account_id: input.account_id,
        account_name,
        amount_minor: input.amount_minor,
        expense_date: input.expense_date,
        payment_mode: input.payment_mode,
        description: description.to_owned(),
    };

    write_audit_log(
        &mut *tx,
        AuditLogEntry {
            business_id: member.business_id,
            actor_user_id: member.user_id,
            action: "create",
            entity_type: "expense",
            entity_id: Some(expense_id),
            before_data: None,
            after_data: serde_json::to_value(&expense).ok(),
            idempotency_key: Some(idempotency_key),
        },
    )
    .await?;

    complete_idempotency(
        &mut tx,
        member.business_id,
        idempotency_key,
        201,
        &expense,
        "expense",
    )
    .await?;

    tx.commit().await.map_err(database_error)?;
    Ok((StatusCode::CREATED, Json(expense)))
}

#[utoipa::path(
    get,
    path = "/api/v1/expenses",
    responses((status = 200, description = "Recent expenses", body = [ExpenseResponse]))
)]
pub async fn list_expenses(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<Vec<ExpenseResponse>>, ApiError> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let member = verified_business_member(db, &state, &headers).await?;
    let expenses = sqlx::query_as::<_, ExpenseResponse>(
        r#"SELECT e.id, e.account_id, a.name AS account_name,
                  e.amount_minor, e.expense_date, e.payment_mode, e.description
           FROM expenses AS e
           JOIN accounts AS a ON a.id = e.account_id AND a.business_id = e.business_id
           WHERE e.business_id = $1
           ORDER BY e.expense_date DESC, e.created_at DESC
           LIMIT 100"#,
    )
    .bind(member.business_id)
    .fetch_all(db)
    .await
    .map_err(database_error)?;
    Ok(Json(expenses))
}
