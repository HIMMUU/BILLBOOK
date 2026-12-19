use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier, password_hash::SaltString};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path as AxumPath, Query, State},
    http::StatusCode,
    http::{HeaderValue, Method, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use chrono::{Datelike, Duration as ChronoDuration, Utc};
use jsonwebtoken::{DecodingKey, EncodingKey, Header, Validation, decode, encode};
use rand_core::OsRng;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::{PgPool, postgres::PgPoolOptions};
use std::{collections::HashSet, path::Path, sync::Arc, time::Duration};
use tower_http::{
    cors::{AllowOrigin, CorsLayer},
    trace::TraceLayer,
};
use utoipa::{OpenApi, ToSchema};
use utoipa_swagger_ui::SwaggerUi;
use uuid::Uuid;

#[derive(Clone, Serialize, ToSchema)]
struct HealthResponse {
    status: &'static str,
    service: &'static str,
}

#[derive(Deserialize, Serialize, ToSchema)]
struct PurchaseCreate {
    party_id: Uuid,
    transaction_date: chrono::NaiveDate,
    due_date: Option<chrono::NaiveDate>,
    place_of_supply: Option<String>,
    amount_paid_minor: i64,
    lines: Vec<InvoiceLineCreate>,
}

#[derive(Deserialize, Serialize, ToSchema)]
struct PurchaseReturnLineCreate {
    source_line_id: Uuid,
    quantity_minor: i64,
}

#[derive(Deserialize, Serialize, ToSchema)]
struct PurchaseReturnCreate {
    purchase_id: Uuid,
    return_date: chrono::NaiveDate,
    lines: Vec<PurchaseReturnLineCreate>,
}

#[derive(Serialize, ToSchema, sqlx::FromRow)]
struct PurchaseReturnableLine {
    source_line_id: Uuid,
    item_id: Uuid,
    item_name: String,
    source_quantity_minor: i64,
    returned_quantity_minor: i64,
    remaining_quantity_minor: i64,
    unit: String,
    unit_price_minor: i64,
    tax_rate_basis_points: i32,
    source_discount_minor: i64,
    returned_discount_minor: i64,
    source_subtotal_minor: i64,
    returned_subtotal_minor: i64,
    source_tax_minor: i64,
    returned_tax_minor: i64,
    source_total_minor: i64,
    returned_total_minor: i64,
}

#[derive(Deserialize, Serialize, ToSchema)]
struct SalesReturnLineCreate {
    source_line_id: Uuid,
    quantity_minor: i64,
}

#[derive(Deserialize, Serialize, ToSchema)]
struct SalesReturnCreate {
    invoice_id: Uuid,
    return_date: chrono::NaiveDate,
    lines: Vec<SalesReturnLineCreate>,
}

#[derive(Serialize, ToSchema, sqlx::FromRow)]
struct SalesReturnableLine {
    source_line_id: Uuid,
    item_id: Uuid,
    item_name: String,
    source_quantity_minor: i64,
    returned_quantity_minor: i64,
    remaining_quantity_minor: i64,
    unit: String,
    unit_price_minor: i64,
    tax_rate_basis_points: i32,
    source_discount_minor: i64,
    returned_discount_minor: i64,
    source_subtotal_minor: i64,
    returned_subtotal_minor: i64,
    source_tax_minor: i64,
    returned_tax_minor: i64,
    source_total_minor: i64,
    returned_total_minor: i64,
    unit_cost_minor: Option<i64>,
    source_cost_minor: i64,
    returned_cost_minor: i64,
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
        tl.line_total_minor, tl.tax_minor, tl.sort_order
    ORDER BY tl.sort_order, tl.id
"#;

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

#[derive(Clone)]
struct AppState {
    db: Option<PgPool>,
    db_error: Option<String>,
}

#[derive(Deserialize, ToSchema)]
struct SignupCreate {
    email: String,
    password: String,
    display_name: String,
}

#[derive(Deserialize, ToSchema)]
struct LoginCreate {
    email: String,
    password: String,
}

#[derive(Deserialize, ToSchema)]
struct RefreshCreate {
    refresh_token: String,
}

#[derive(Serialize, ToSchema)]
struct AuthResponse {
    access_token: String,
    refresh_token: String,
    expires_in: i64,
}

#[derive(Serialize, Deserialize)]
struct AccessClaims {
    sub: String,
    exp: i64,
    iat: i64,
}

#[derive(Clone, Serialize, Deserialize, ToSchema, sqlx::FromRow)]
struct Party {
    id: Uuid,
    name: String,
    phone: Option<String>,
    email: Option<String>,
    gstin: Option<String>,
    party_type: String,
}

#[derive(Serialize, ToSchema, sqlx::FromRow)]
struct PartyLedgerEntry {
    id: Uuid,
    entry_date: chrono::NaiveDate,
    entry_type: String,
    description: Option<String>,
    debit_minor: i64,
    credit_minor: i64,
    balance_minor: i64,
}

#[derive(Deserialize, ToSchema)]
struct PartyCreate {
    name: String,
    phone: Option<String>,
    email: Option<String>,
    gstin: Option<String>,
    party_type: Option<String>,
}

#[derive(Clone, Serialize, Deserialize, ToSchema, sqlx::FromRow)]
struct Item {
    id: Uuid,
    name: String,
    item_code: Option<String>,
    barcode: Option<String>,
    hsn_sac: Option<String>,
    unit: String,
    sale_price_minor: i64,
    purchase_price_minor: i64,
    tax_rate_basis_points: i32,
}

#[derive(Serialize, ToSchema, sqlx::FromRow)]
struct Account {
    id: Uuid,
    code: String,
    name: String,
    account_type: String,
}

#[derive(Deserialize, ToSchema)]
struct ItemCreate {
    name: String,
    item_code: Option<String>,
    barcode: Option<String>,
    hsn_sac: Option<String>,
    unit: Option<String>,
    sale_price_minor: i64,
    purchase_price_minor: Option<i64>,
    tax_rate_basis_points: Option<i32>,
    low_stock_quantity_minor: Option<i64>,
}

#[derive(Serialize, ToSchema, sqlx::FromRow)]
struct StockSummary {
    item_id: Uuid,
    name: String,
    item_code: Option<String>,
    unit: String,
    on_hand_quantity_minor: i64,
    low_stock_quantity_minor: i64,
    is_low_stock: bool,
}

#[derive(Deserialize, Serialize, ToSchema)]
struct InvoiceLineCreate {
    item_id: Uuid,
    quantity_minor: i64,
    discount_minor: i64,
}

#[derive(Deserialize, Serialize, ToSchema)]
struct InvoiceCreate {
    party_id: Option<Uuid>,
    transaction_date: chrono::NaiveDate,
    due_date: Option<chrono::NaiveDate>,
    place_of_supply: Option<String>,
    amount_paid_minor: i64,
    lines: Vec<InvoiceLineCreate>,
}

#[derive(Deserialize, Serialize, ToSchema, sqlx::FromRow)]
struct Invoice {
    id: Uuid,
    document_number: Option<String>,
    status: String,
    subtotal_minor: i64,
    tax_minor: i64,
    grand_total_minor: i64,
}

#[derive(Deserialize, Serialize, ToSchema)]
struct PaymentAllocationCreate {
    transaction_id: Uuid,
    amount_minor: i64,
}

#[derive(Deserialize, Serialize, ToSchema)]
struct PaymentCreate {
    party_id: Uuid,
    payment_type: String,
    payment_mode: String,
    amount_minor: i64,
    payment_date: chrono::NaiveDate,
    reference: Option<String>,
    allocations: Vec<PaymentAllocationCreate>,
}

#[derive(Deserialize, Serialize, ToSchema)]
struct PaymentResponse {
    id: Uuid,
    amount_minor: i64,
    payment_type: String,
    payment_mode: String,
    allocated_minor: i64,
    unallocated_minor: i64,
}

#[derive(Deserialize, Serialize, ToSchema)]
struct ExpenseCreate {
    account_id: Uuid,
    amount_minor: i64,
    expense_date: chrono::NaiveDate,
    payment_mode: String,
    description: String,
    reference: Option<String>,
}

#[derive(Deserialize, Serialize, ToSchema, sqlx::FromRow)]
struct ExpenseResponse {
    id: Uuid,
    account_id: Uuid,
    account_name: String,
    amount_minor: i64,
    expense_date: chrono::NaiveDate,
    payment_mode: String,
    description: String,
}

#[derive(Serialize, ToSchema, sqlx::FromRow)]
struct ReportSummary {
    sales_today_minor: i64,
    sales_month_minor: i64,
    purchases_month_minor: i64,
    expenses_month_minor: i64,
    receivables_minor: i64,
    payables_minor: i64,
    output_tax_month_minor: i64,
    input_tax_month_minor: i64,
    low_stock_items: i64,
}

#[derive(Serialize, ToSchema, sqlx::FromRow)]
struct TrialBalanceRow {
    account_id: Uuid,
    code: String,
    name: String,
    account_type: String,
    debit_minor: i64,
    credit_minor: i64,
    balance_minor: i64,
}

#[derive(Deserialize)]
struct ReportDateRange {
    from: chrono::NaiveDate,
    to: chrono::NaiveDate,
    as_of: chrono::NaiveDate,
}

#[derive(Serialize, ToSchema)]
struct StatementLine {
    code: String,
    name: String,
    balance_minor: i64,
}

#[derive(Serialize, ToSchema)]
struct FinancialStatements {
    from: chrono::NaiveDate,
    to: chrono::NaiveDate,
    as_of: chrono::NaiveDate,
    income: Vec<StatementLine>,
    expenses: Vec<StatementLine>,
    total_income_minor: i64,
    total_expenses_minor: i64,
    net_profit_minor: i64,
    assets: Vec<StatementLine>,
    liabilities: Vec<StatementLine>,
    equity: Vec<StatementLine>,
    retained_earnings_minor: i64,
    total_assets_minor: i64,
    total_liabilities_minor: i64,
    total_equity_minor: i64,
    balance_difference_minor: i64,
    uncosted_invoice_count: i64,
    uncosted_invoice_count_as_of: i64,
}

#[derive(Deserialize)]
struct GstRegisterParams {
    register: String,
    from: chrono::NaiveDate,
    to: chrono::NaiveDate,
}

#[derive(sqlx::FromRow)]
struct GstRegisterRow {
    document_type: String,
    transaction_date: chrono::NaiveDate,
    document_number: String,
    party_name: Option<String>,
    party_gstin: Option<String>,
    place_of_supply: Option<String>,
    hsn_sac: Option<String>,
    item_name: String,
    quantity_minor: i64,
    unit: String,
    tax_rate_basis_points: i32,
    taxable_minor: i64,
    tax_minor: i64,
    total_minor: i64,
}

#[derive(sqlx::FromRow)]
struct StatementBalance {
    code: String,
    name: String,
    account_type: String,
    period_debit_minor: i64,
    period_credit_minor: i64,
    through_debit_minor: i64,
    through_credit_minor: i64,
}

#[derive(Serialize, ToSchema, sqlx::FromRow)]
struct TransactionSummary {
    id: Uuid,
    party_id: Option<Uuid>,
    document_type: String,
    document_number: Option<String>,
    transaction_date: chrono::NaiveDate,
    party_name: Option<String>,
    grand_total_minor: i64,
    amount_paid_minor: i64,
    amount_returned_minor: i64,
    status: String,
    payment_status: String,
}

#[derive(Deserialize, ToSchema)]
struct BusinessCreate {
    name: String,
    gstin: Option<String>,
    pan: Option<String>,
    state_code: Option<String>,
}

#[derive(Serialize, ToSchema, sqlx::FromRow)]
struct Business {
    id: Uuid,
    name: String,
    gstin: Option<String>,
    pan: Option<String>,
    state_code: Option<String>,
}

#[derive(OpenApi)]
#[openapi(
    paths(
        health,
        signup,
        login,
        refresh,
        create_business,
        create_party,
        list_parties,
        party_ledger,
        create_item,
        list_items,
        list_inventory,
        list_accounts,
        finalize_invoice,
        finalize_purchase,
        list_purchase_returnable_lines,
        create_purchase_return,
        list_sales_returnable_lines,
        create_sales_return,
        list_transactions,
        create_payment,
        create_expense,
        list_expenses,
        report_summary,
        trial_balance,
        financial_statements,
        gst_register_csv
    ),
    components(schemas(
        HealthResponse,
        Business,
        BusinessCreate,
        SignupCreate,
        LoginCreate,
        RefreshCreate,
        AuthResponse,
        Party,
        PartyCreate,
        PartyLedgerEntry,
        Item,
        ItemCreate,
        StockSummary,
        Account,
        Invoice,
        InvoiceCreate,
        InvoiceLineCreate,
        PurchaseCreate,
        PurchaseReturnLineCreate,
        PurchaseReturnCreate,
        PurchaseReturnableLine,
        SalesReturnLineCreate,
        SalesReturnCreate,
        SalesReturnableLine,
        PaymentAllocationCreate,
        PaymentCreate,
        PaymentResponse,
        ExpenseCreate,
        ExpenseResponse,
        ReportSummary,
        TrialBalanceRow,
        FinancialStatements,
        StatementLine,
        TransactionSummary
    )),
    info(title = "BillBook API", version = "0.1.0")
)]
struct ApiDoc;

#[utoipa::path(
    get,
    path = "/api/v1/health",
    responses(
        (status = 200, description = "Service is healthy", body = HealthResponse)
    )
)]
async fn health() -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok",
        service: "billbook-api",
    })
}

async fn database_health(
    State(state): State<Arc<AppState>>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let db = state.db.as_ref().ok_or_else(|| {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({
                "error": "PostgreSQL is unavailable",
                "detail": state.db_error.as_deref()
            })),
        )
    })?;
    sqlx::query_scalar::<_, i32>("SELECT 1")
        .fetch_one(db)
        .await
        .map_err(database_error)?;
    Ok(Json(serde_json::json!({
        "status": "ok",
        "database": "connected"
    })))
}

fn jwt_secret() -> String {
    std::env::var("JWT_SECRET").expect("JWT_SECRET must be configured")
}

fn normalize_postgres_url(database_url: &str) -> String {
    let Some((base, query)) = database_url.split_once('?') else {
        return database_url.to_owned();
    };
    let query = query
        .split('&')
        .filter(|part| !part.starts_with("channel_binding="))
        .collect::<Vec<_>>()
        .join("&");
    if query.is_empty() {
        base.to_owned()
    } else {
        format!("{base}?{query}")
    }
}

fn calculate_invoice_line(
    quantity_minor: i64,
    unit_price_minor: i64,
    discount_minor: i64,
    tax_rate_basis_points: i32,
) -> Result<(i64, i64, i64), &'static str> {
    if quantity_minor <= 0 {
        return Err("Line quantity must be positive");
    }
    if unit_price_minor < 0 {
        return Err("Item price cannot be negative");
    }
    if discount_minor < 0 {
        return Err("Line discount cannot be negative");
    }
    if !(0..=10_000).contains(&tax_rate_basis_points) {
        return Err("Tax rate must be between 0 and 100 percent");
    }

    let gross = quantity_minor
        .checked_mul(unit_price_minor)
        .ok_or("Line amount exceeds the supported range")?
        / 1_000;
    if discount_minor > gross {
        return Err("Line discount cannot exceed the line amount");
    }
    let net = gross - discount_minor;
    let tax_product = net
        .checked_mul(i64::from(tax_rate_basis_points))
        .ok_or("Tax amount exceeds the supported range")?;
    let tax = tax_product
        .checked_add(5_000)
        .ok_or("Tax amount exceeds the supported range")?
        / 10_000;
    let total = net
        .checked_add(tax)
        .ok_or("Line total exceeds the supported range")?;
    Ok((net, tax, total))
}

fn proportional_return_amount(
    source_amount_minor: i64,
    returned_amount_minor: i64,
    source_quantity_minor: i64,
    returned_quantity_minor: i64,
    requested_quantity_minor: i64,
) -> Result<i64, &'static str> {
    if source_amount_minor < 0
        || returned_amount_minor < 0
        || source_quantity_minor <= 0
        || returned_quantity_minor < 0
        || returned_quantity_minor >= source_quantity_minor
        || requested_quantity_minor <= 0
        || requested_quantity_minor > source_quantity_minor - returned_quantity_minor
        || returned_amount_minor > source_amount_minor
    {
        return Err("Return quantity or value is outside the source line");
    }

    let remaining_quantity = source_quantity_minor - returned_quantity_minor;
    let remaining_amount = source_amount_minor - returned_amount_minor;
    if requested_quantity_minor == remaining_quantity {
        return Ok(remaining_amount);
    }
    let amount = i128::from(source_amount_minor)
        .checked_mul(i128::from(requested_quantity_minor))
        .ok_or("Return amount exceeds the supported range")?
        / i128::from(source_quantity_minor);
    i64::try_from(amount).map_err(|_| "Return amount exceeds the supported range")
}

fn refresh_hash(token: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(token.as_bytes());
    format!("{:x}", hasher.finalize())
}

fn new_access_token(user_id: Uuid) -> Result<String, jsonwebtoken::errors::Error> {
    let now = Utc::now();
    let claims = AccessClaims {
        sub: user_id.to_string(),
        iat: now.timestamp(),
        exp: (now + ChronoDuration::minutes(15)).timestamp(),
    };
    encode(
        &Header::default(),
        &claims,
        &EncodingKey::from_secret(jwt_secret().as_bytes()),
    )
}

async fn new_auth_response(
    db: &PgPool,
    user_id: Uuid,
) -> Result<AuthResponse, (StatusCode, Json<serde_json::Value>)> {
    let access_token = new_access_token(user_id).map_err(|error| {
        tracing::error!(error = %error, "failed to issue access token");
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"error": "Failed to create session"})),
        )
    })?;
    let refresh_token = Uuid::new_v4().to_string();
    let token_hash = refresh_hash(&refresh_token);
    let expires_at = Utc::now() + ChronoDuration::days(30);

    sqlx::query(
        r#"INSERT INTO refresh_sessions (user_id, token_hash, expires_at)
           VALUES ($1, $2, $3)"#,
    )
    .bind(user_id)
    .bind(token_hash)
    .bind(expires_at)
    .execute(db)
    .await
    .map_err(database_error)?;

    Ok(AuthResponse {
        access_token,
        refresh_token,
        expires_in: 15 * 60,
    })
}

async fn authenticated_user(
    db: &PgPool,
    headers: &axum::http::HeaderMap,
) -> Result<Uuid, (StatusCode, Json<serde_json::Value>)> {
    let token = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .ok_or_else(|| {
            (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({"error": "Bearer access token is required"})),
            )
        })?;
    let decoded = decode::<AccessClaims>(
        token,
        &DecodingKey::from_secret(jwt_secret().as_bytes()),
        &Validation::default(),
    )
    .map_err(|_| {
        (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({"error": "Access token is invalid or expired"})),
        )
    })?;
    let user_id = Uuid::parse_str(&decoded.claims.sub).map_err(|_| {
        (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({"error": "Access token subject is invalid"})),
        )
    })?;
    let exists = sqlx::query_scalar::<_, Uuid>(
        r#"SELECT id FROM users WHERE id = $1 AND deleted_at IS NULL"#,
    )
    .bind(user_id)
    .fetch_optional(db)
    .await
    .map_err(database_error)?;
    exists.ok_or_else(|| {
        (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({"error": "Access token user is no longer active"})),
        )
    })
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/signup",
    request_body = SignupCreate,
    responses((status = 201, description = "Account created", body = AuthResponse))
)]
async fn signup(
    State(state): State<Arc<AppState>>,
    Json(input): Json<SignupCreate>,
) -> Result<(StatusCode, Json<AuthResponse>), (StatusCode, Json<serde_json::Value>)> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    if input.password.len() < 8 {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": "Password must be at least 8 characters"})),
        ));
    }
    let salt = SaltString::generate(&mut OsRng);
    let password_hash = Argon2::default()
        .hash_password(input.password.as_bytes(), &salt)
        .map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error": "Failed to secure password"})),
            )
        })?
        .to_string();
    let email = input.email.trim().to_lowercase();

    let user_id = sqlx::query_scalar::<_, Uuid>(
        r#"INSERT INTO users (email, password_hash, display_name)
           VALUES ($1, $2, $3)
           RETURNING id"#,
    )
    .bind(email)
    .bind(password_hash)
    .bind(input.display_name)
    .fetch_one(db)
    .await
    .map_err(|error| {
        if matches!(error.as_database_error().and_then(|e| e.code()), Some(code) if code == "23505")
        {
            (
                StatusCode::CONFLICT,
                Json(serde_json::json!({"error": "An account with this email already exists"})),
            )
        } else {
            database_error(error)
        }
    })?;

    let auth = new_auth_response(db, user_id).await?;
    Ok((StatusCode::CREATED, Json(auth)))
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/login",
    request_body = LoginCreate,
    responses((status = 200, description = "Signed in", body = AuthResponse))
)]
async fn login(
    State(state): State<Arc<AppState>>,
    Json(input): Json<LoginCreate>,
) -> Result<Json<AuthResponse>, (StatusCode, Json<serde_json::Value>)> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let user = sqlx::query_as::<_, (Uuid, String)>(
        r#"SELECT id, password_hash
           FROM users
           WHERE email = $1 AND deleted_at IS NULL"#,
    )
    .bind(input.email.trim().to_lowercase())
    .fetch_optional(db)
    .await
    .map_err(database_error)?;
    let Some((user_id, password_hash)) = user else {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({"error": "Invalid email or password"})),
        ));
    };
    let parsed = PasswordHash::new(&password_hash).map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"error": "Stored password is invalid"})),
        )
    })?;
    if Argon2::default()
        .verify_password(input.password.as_bytes(), &parsed)
        .is_err()
    {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({"error": "Invalid email or password"})),
        ));
    }
    let auth = new_auth_response(db, user_id).await?;
    Ok(Json(auth))
}

#[utoipa::path(
    post,
    path = "/api/v1/auth/refresh",
    request_body = RefreshCreate,
    responses((status = 200, description = "Session refreshed", body = AuthResponse))
)]
async fn refresh(
    State(state): State<Arc<AppState>>,
    Json(input): Json<RefreshCreate>,
) -> Result<Json<AuthResponse>, (StatusCode, Json<serde_json::Value>)> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let token_hash = refresh_hash(&input.refresh_token);
    let mut tx = db.begin().await.map_err(database_error)?;
    let session = sqlx::query_as::<_, (Uuid, Uuid, chrono::DateTime<Utc>)>(
        r#"SELECT id, user_id, expires_at
           FROM refresh_sessions
           WHERE token_hash = $1
             AND revoked_at IS NULL
             AND expires_at > NOW()"#,
    )
    .bind(token_hash)
    .fetch_optional(&mut *tx)
    .await
    .map_err(database_error)?;
    let Some((session_id, user_id, _)) = session else {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({"error": "Refresh token is invalid or expired"})),
        ));
    };

    let access_token = new_access_token(user_id).map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"error": "Failed to create session"})),
        )
    })?;
    let refresh_token = Uuid::new_v4().to_string();
    let replacement_hash = refresh_hash(&refresh_token);
    let expires_at = Utc::now() + ChronoDuration::days(30);
    let replacement_id = sqlx::query_scalar::<_, Uuid>(
        r#"INSERT INTO refresh_sessions (user_id, token_hash, expires_at)
           VALUES ($1, $2, $3)
           RETURNING id"#,
    )
    .bind(user_id)
    .bind(replacement_hash)
    .bind(expires_at)
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;
    sqlx::query(
        r#"UPDATE refresh_sessions
           SET revoked_at = NOW(), replaced_by = $2
           WHERE id = $1"#,
    )
    .bind(session_id)
    .bind(replacement_id)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;
    tx.commit().await.map_err(database_error)?;

    Ok(Json(AuthResponse {
        access_token,
        refresh_token,
        expires_in: 15 * 60,
    }))
}

#[utoipa::path(
    post,
    path = "/api/v1/businesses",
    request_body = BusinessCreate,
    responses((status = 201, description = "Business created", body = Business))
)]
async fn create_business(
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
    Json(input): Json<BusinessCreate>,
) -> Result<(StatusCode, Json<Business>), (StatusCode, Json<serde_json::Value>)> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let user_id = authenticated_user(db, &headers).await?;
    let mut tx = db.begin().await.map_err(database_error)?;
    let business = sqlx::query_as::<_, Business>(
        r#"INSERT INTO businesses (name, gstin, pan, state_code)
           VALUES ($1, $2, $3, $4)
           RETURNING id, name, gstin, pan, state_code"#,
    )
    .bind(input.name)
    .bind(input.gstin)
    .bind(input.pan)
    .bind(input.state_code)
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;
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
    tx.commit().await.map_err(database_error)?;
    Ok((StatusCode::CREATED, Json(business)))
}

fn business_id(
    headers: &axum::http::HeaderMap,
) -> Result<Uuid, (StatusCode, Json<serde_json::Value>)> {
    headers
        .get("x-business-id")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| Uuid::parse_str(value).ok())
        .ok_or_else(|| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"error": "X-Business-ID header is required"})),
            )
        })
}

async fn verified_business_id(
    db: &PgPool,
    headers: &axum::http::HeaderMap,
) -> Result<Uuid, (StatusCode, Json<serde_json::Value>)> {
    let user_id = authenticated_user(db, headers).await?;
    let business_id = business_id(headers)?;
    let allowed = sqlx::query_scalar::<_, Uuid>(
        r#"SELECT business_id
           FROM memberships
           WHERE user_id = $1
             AND business_id = $2
             AND deleted_at IS NULL"#,
    )
    .bind(user_id)
    .bind(business_id)
    .fetch_optional(db)
    .await
    .map_err(database_error)?;
    allowed.ok_or_else(|| {
        (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({"error": "User is not a member of this business"})),
        )
    })
}

async fn verified_writer_business_id(
    db: &PgPool,
    headers: &axum::http::HeaderMap,
    allowed_roles: &[&str],
) -> Result<Uuid, (StatusCode, Json<serde_json::Value>)> {
    let user_id = authenticated_user(db, headers).await?;
    let business_id = business_id(headers)?;
    let role = sqlx::query_scalar::<_, String>(
        r#"SELECT role
           FROM memberships
           WHERE user_id = $1 AND business_id = $2 AND deleted_at IS NULL"#,
    )
    .bind(user_id)
    .bind(business_id)
    .fetch_optional(db)
    .await
    .map_err(database_error)?;
    match role {
        Some(role) if allowed_roles.contains(&role.as_str()) => Ok(business_id),
        Some(_) => Err((
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({"error": "Your business role cannot perform this write"})),
        )),
        None => Err((
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({"error": "User is not a member of this business"})),
        )),
    }
}

#[utoipa::path(
    post,
    path = "/api/v1/parties",
    request_body = PartyCreate,
    responses((status = 201, description = "Party created", body = Party))
)]
async fn create_party(
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
    Json(input): Json<PartyCreate>,
) -> Result<(StatusCode, Json<Party>), (StatusCode, Json<serde_json::Value>)> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let business_id = verified_writer_business_id(
        db,
        &headers,
        &["owner", "admin", "salesperson", "accountant"],
    )
    .await?;
    if input
        .party_type
        .as_deref()
        .is_some_and(|party_type| !matches!(party_type, "customer" | "supplier" | "both"))
    {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": "Unsupported party type"})),
        ));
    }
    if input.name.trim().is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": "Party name is required"})),
        ));
    }
    let party = sqlx::query_as::<_, Party>(
        r#"INSERT INTO parties (
               business_id, name, phone, email, gstin, party_type
           )
           VALUES ($1, $2, $3, $4, $5, $6)
           RETURNING id, name, phone, email, gstin, party_type"#,
    )
    .bind(business_id)
    .bind(input.name)
    .bind(input.phone)
    .bind(input.email)
    .bind(input.gstin)
    .bind(input.party_type.unwrap_or_else(|| "customer".to_owned()))
    .fetch_one(db)
    .await
    .map_err(database_error)?;
    Ok((StatusCode::CREATED, Json(party)))
}

#[utoipa::path(
    get,
    path = "/api/v1/parties",
    responses((status = 200, description = "List parties", body = [Party]))
)]
async fn list_parties(
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
) -> Result<Json<Vec<Party>>, (StatusCode, Json<serde_json::Value>)> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let business_id = verified_business_id(db, &headers).await?;
    let parties = sqlx::query_as::<_, Party>(
        r#"SELECT id, name, phone, email, gstin, party_type
           FROM parties
           WHERE business_id = $1 AND deleted_at IS NULL
           ORDER BY name"#,
    )
    .bind(business_id)
    .fetch_all(db)
    .await
    .map_err(database_error)?;
    Ok(Json(parties))
}

#[utoipa::path(
    get,
    path = "/api/v1/parties/{party_id}/ledger",
    params(
        ("party_id" = Uuid, Path, description = "Party identifier")
    ),
    responses((status = 200, description = "Latest 500 party ledger entries", body = [PartyLedgerEntry]))
)]
async fn party_ledger(
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
    AxumPath(party_id): AxumPath<Uuid>,
) -> Result<Json<Vec<PartyLedgerEntry>>, (StatusCode, Json<serde_json::Value>)> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let business_id = verified_business_id(db, &headers).await?;
    let party_exists = sqlx::query_scalar::<_, bool>(
        r#"SELECT EXISTS(
               SELECT 1 FROM parties
               WHERE id = $1 AND business_id = $2 AND deleted_at IS NULL
           )"#,
    )
    .bind(party_id)
    .bind(business_id)
    .fetch_one(db)
    .await
    .map_err(database_error)?;
    if !party_exists {
        return Err((
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error": "Party not found"})),
        ));
    }
    let entries = sqlx::query_as::<_, PartyLedgerEntry>(
        r#"WITH ledger AS (
               SELECT id, created_at, entry_date, entry_type, description,
                      debit_minor, credit_minor,
                      SUM(debit_minor - credit_minor) OVER (
                          ORDER BY entry_date, created_at,
                                   CASE WHEN entry_type IN ('invoice', 'purchase')
                                        THEN 0 ELSE 1 END,
                                   id
                          ROWS BETWEEN UNBOUNDED PRECEDING AND CURRENT ROW
                      )::BIGINT AS balance_minor
               FROM party_ledger
               WHERE business_id = $1 AND party_id = $2
           ), recent AS (
               SELECT ledger.*,
                      ROW_NUMBER() OVER (
                          ORDER BY entry_date DESC, created_at DESC,
                                   CASE WHEN entry_type IN ('invoice', 'purchase')
                                        THEN 1 ELSE 0 END,
                                   id DESC
                      ) AS recency
               FROM ledger
           )
           SELECT id, entry_date, entry_type, description,
                  debit_minor, credit_minor, balance_minor
           FROM recent
           WHERE recency <= 500
           ORDER BY entry_date, created_at,
                    CASE WHEN entry_type IN ('invoice', 'purchase')
                         THEN 0 ELSE 1 END,
                    id"#,
    )
    .bind(business_id)
    .bind(party_id)
    .fetch_all(db)
    .await
    .map_err(database_error)?;
    Ok(Json(entries))
}

#[utoipa::path(
    post,
    path = "/api/v1/items",
    request_body = ItemCreate,
    responses((status = 201, description = "Item created", body = Item))
)]
async fn create_item(
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
    Json(input): Json<ItemCreate>,
) -> Result<(StatusCode, Json<Item>), (StatusCode, Json<serde_json::Value>)> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let business_id = verified_writer_business_id(
        db,
        &headers,
        &["owner", "admin", "salesperson", "accountant"],
    )
    .await?;
    let tax_rate_basis_points = input.tax_rate_basis_points.unwrap_or(0);
    if input.sale_price_minor < 0
        || input.purchase_price_minor.unwrap_or(0) < 0
        || !(0..=10_000).contains(&tax_rate_basis_points)
    {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(
                serde_json::json!({"error": "Prices must be non-negative and GST rate must be between 0 and 100 percent"}),
            ),
        ));
    }
    if input.low_stock_quantity_minor.unwrap_or(0) < 0 {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": "Low-stock quantity cannot be negative"})),
        ));
    }
    let item = sqlx::query_as::<_, Item>(
        r#"INSERT INTO items (
               business_id, name, item_code, barcode, hsn_sac, unit,
               sale_price_minor, purchase_price_minor, tax_rate_basis_points,
               low_stock_quantity
           )
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10::BIGINT::NUMERIC / 1000)
           RETURNING id, name, item_code, barcode, hsn_sac, unit,
                     sale_price_minor, purchase_price_minor, tax_rate_basis_points"#,
    )
    .bind(business_id)
    .bind(input.name)
    .bind(input.item_code)
    .bind(input.barcode)
    .bind(input.hsn_sac)
    .bind(input.unit.unwrap_or_else(|| "pcs".to_owned()))
    .bind(input.sale_price_minor)
    .bind(input.purchase_price_minor.unwrap_or(0))
    .bind(tax_rate_basis_points)
    .bind(input.low_stock_quantity_minor.unwrap_or(0))
    .fetch_one(db)
    .await
    .map_err(database_error)?;
    Ok((StatusCode::CREATED, Json(item)))
}

#[utoipa::path(
    get,
    path = "/api/v1/items",
    responses((status = 200, description = "List items", body = [Item]))
)]
async fn list_items(
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
) -> Result<Json<Vec<Item>>, (StatusCode, Json<serde_json::Value>)> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let business_id = verified_business_id(db, &headers).await?;
    let items = sqlx::query_as::<_, Item>(
        r#"SELECT id, name, item_code, barcode, hsn_sac, unit,
                  sale_price_minor, purchase_price_minor, tax_rate_basis_points
           FROM items
           WHERE business_id = $1 AND deleted_at IS NULL
           ORDER BY name"#,
    )
    .bind(business_id)
    .fetch_all(db)
    .await
    .map_err(database_error)?;
    Ok(Json(items))
}

#[utoipa::path(
    get,
    path = "/api/v1/inventory",
    responses((status = 200, description = "Current item quantities from stock movements", body = [StockSummary]))
)]
async fn list_inventory(
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
) -> Result<Json<Vec<StockSummary>>, (StatusCode, Json<serde_json::Value>)> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let business_id = verified_business_id(db, &headers).await?;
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
           ORDER BY i.name"#,
    )
    .bind(business_id)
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
async fn list_accounts(
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
) -> Result<Json<Vec<Account>>, (StatusCode, Json<serde_json::Value>)> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let business_id = verified_business_id(db, &headers).await?;
    let accounts = sqlx::query_as::<_, Account>(
        r#"SELECT id, code, name, account_type
           FROM accounts
           WHERE business_id = $1 AND active = TRUE
           ORDER BY code"#,
    )
    .bind(business_id)
    .fetch_all(db)
    .await
    .map_err(database_error)?;
    Ok(Json(accounts))
}

#[utoipa::path(
    post,
    path = "/api/v1/invoices/finalize",
    params(
        ("Idempotency-Key" = String, Header, description = "Unique key for safe retries")
    ),
    request_body = InvoiceCreate,
    responses((status = 201, description = "Invoice finalized", body = Invoice))
)]
async fn finalize_invoice(
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
    Json(input): Json<InvoiceCreate>,
) -> Result<(StatusCode, Json<Invoice>), (StatusCode, Json<serde_json::Value>)> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let business_id = verified_writer_business_id(
        db,
        &headers,
        &["owner", "admin", "salesperson", "accountant"],
    )
    .await?;
    let idempotency_key = headers
        .get("idempotency-key")
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty() && value.len() <= 200)
        .ok_or_else(|| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({
                    "error": "A valid Idempotency-Key header is required"
                })),
            )
        })?;
    if input.lines.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": "Invoice must contain at least one line"})),
        ));
    }
    if input.amount_paid_minor < 0 {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": "Amount paid cannot be negative"})),
        ));
    }

    let mut tx = db.begin().await.map_err(database_error)?;
    let serialized_request = serde_json::to_vec(&input).map_err(|error| {
        tracing::error!(error = %error, "failed to serialize invoice request");
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"error": "Could not process invoice request"})),
        )
    })?;
    let request_hash = format!("{:x}", Sha256::digest(serialized_request));
    let reservation = sqlx::query(
        r#"INSERT INTO idempotency_records (business_id, key, request_hash)
           VALUES ($1, $2, $3)
           ON CONFLICT (business_id, key) DO NOTHING"#,
    )
    .bind(business_id)
    .bind(idempotency_key)
    .bind(&request_hash)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;
    if reservation.rows_affected() == 0 {
        let prior = sqlx::query_as::<_, (String, Option<serde_json::Value>, Option<i16>)>(
            r#"SELECT request_hash, response_body, response_status
               FROM idempotency_records
               WHERE business_id = $1 AND key = $2
               FOR UPDATE"#,
        )
        .bind(business_id)
        .bind(idempotency_key)
        .fetch_one(&mut *tx)
        .await
        .map_err(database_error)?;
        if prior.0 != request_hash {
            return Err((
                StatusCode::CONFLICT,
                Json(serde_json::json!({
                    "error": "Idempotency-Key was already used with a different request"
                })),
            ));
        }
        let Some(response_body) = prior.1 else {
            return Err((
                StatusCode::CONFLICT,
                Json(serde_json::json!({
                    "error": "Matching invoice request is still in progress"
                })),
            ));
        };
        let invoice: Invoice = serde_json::from_value(response_body).map_err(|error| {
            tracing::error!(error = %error, "stored idempotency response is invalid");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error": "Stored invoice response is invalid"})),
            )
        })?;
        tx.commit().await.map_err(database_error)?;
        return Ok((StatusCode::OK, Json(invoice)));
    }

    if let Some(party_id) = input.party_id {
        let party_type = sqlx::query_scalar::<_, String>(
            r#"SELECT party_type FROM parties
               WHERE id = $1 AND business_id = $2 AND deleted_at IS NULL"#,
        )
        .bind(party_id)
        .bind(business_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(database_error)?;
        let Some(party_type) = party_type else {
            return Err((
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({"error": "Party not found"})),
            ));
        };
        if !matches!(party_type.as_str(), "customer" | "both") {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"error": "An invoice can only be assigned to a customer"})),
            ));
        }
    }

    let calendar_year = input.transaction_date.year();
    let (year, next_year) = if input.transaction_date.month() >= 4 {
        (calendar_year, calendar_year + 1)
    } else {
        (calendar_year - 1, calendar_year)
    };
    let financial_year = format!("{}/{}", year, next_year % 100);
    let series = sqlx::query_as::<_, (i64, String, i32)>(
        r#"INSERT INTO number_series (
               business_id, document_type, prefix, financial_year, next_number, padding
           )
           VALUES ($1, 'invoice', 'INV', $2, 2, 4)
           ON CONFLICT (business_id, document_type, financial_year)
           DO UPDATE SET next_number = number_series.next_number + 1
           RETURNING next_number - 1, prefix, padding"#,
    )
    .bind(business_id)
    .bind(&financial_year)
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;

    let document_number = format!(
        "{}/{}/{:0width$}",
        series.1,
        financial_year,
        series.0,
        width = series.2 as usize
    );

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
        .bind(business_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(database_error)?;
        let Some((unit, unit_price_minor, unit_cost_minor, tax_rate_basis_points)) = item else {
            return Err((
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({"error": "Item not found"})),
            ));
        };

        let (net, line_tax, line_total) = calculate_invoice_line(
            line.quantity_minor,
            unit_price_minor,
            line.discount_minor,
            tax_rate_basis_points,
        )
        .map_err(|error| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"error": error})),
            )
        })?;
        let (_, _, line_cost_minor) =
            calculate_invoice_line(line.quantity_minor, unit_cost_minor, 0, 0).map_err(
                |error| {
                    (
                        StatusCode::BAD_REQUEST,
                        Json(serde_json::json!({"error": error})),
                    )
                },
            )?;
        subtotal_minor = subtotal_minor.checked_add(net).ok_or_else(|| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"error": "Invoice subtotal exceeds the supported range"})),
            )
        })?;
        tax_minor = tax_minor.checked_add(line_tax).ok_or_else(|| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"error": "Invoice tax exceeds the supported range"})),
            )
        })?;
        discount_total_minor = discount_total_minor
            .checked_add(line.discount_minor)
            .ok_or_else(|| {
                (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({"error": "Invoice discount exceeds the supported range"})),
                )
            })?;
        cost_of_goods_sold_minor = cost_of_goods_sold_minor
            .checked_add(line_cost_minor)
            .ok_or_else(|| {
                (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({"error": "Cost of goods sold exceeds the supported range"})),
                )
            })?;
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

    let grand_total_minor = subtotal_minor.checked_add(tax_minor).ok_or_else(|| {
        (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": "Invoice total exceeds the supported range"})),
        )
    })?;
    if input.amount_paid_minor > grand_total_minor {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": "Amount paid cannot exceed invoice total"})),
        ));
    }
    if grand_total_minor <= 0 {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": "Invoice total must be greater than zero"})),
        ));
    }
    let invoice_id = Uuid::new_v4();
    sqlx::query(
        r#"INSERT INTO transactions (
               id, business_id, party_id, document_type, document_number,
               status, transaction_date, due_date, subtotal_minor,
               discount_minor, tax_minor, grand_total_minor,
               amount_paid_minor, place_of_supply, finalized_at
           )
           VALUES (
               $1, $2, $3, 'invoice', $4, 'finalized', $5, $6, $7,
               $8, $9, $10, $11, $12, NOW()
           )"#,
    )
    .bind(invoice_id)
    .bind(business_id)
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
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;

    for (
        item_id,
        quantity_minor,
        unit,
        unit_price_minor,
        unit_cost_minor,
        discount_minor,
        tax_rate,
        line_tax,
        line_total,
    ) in line_values
    {
        sqlx::query(
            r#"INSERT INTO transaction_lines (
                   transaction_id, item_id, quantity_minor, unit,
                   unit_price_minor, discount_minor, tax_rate_basis_points,
                   tax_minor, line_total_minor, unit_cost_minor
               )
               VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)"#,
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
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;

        sqlx::query(
            r#"INSERT INTO stock_ledger (
                   business_id, item_id, movement_type, quantity_change_minor,
                   rate_minor, transaction_id
               )
               VALUES ($1, $2, 'sale', $3, $4, $5)"#,
        )
        .bind(business_id)
        .bind(item_id)
        .bind(-quantity_minor)
        .bind(unit_cost_minor)
        .bind(invoice_id)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
    }

    let journal_entry_id = sqlx::query_scalar::<_, Uuid>(
        r#"INSERT INTO journal_entries (
               business_id, transaction_id, entry_date, description, created_by
           )
           VALUES ($1, $2, $3, $4, NULL)
           RETURNING id"#,
    )
    .bind(business_id)
    .bind(invoice_id)
    .bind(input.transaction_date)
    .bind(format!("Invoice {document_number}"))
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;

    let journal_lines = [
        ("1000", input.amount_paid_minor, 0_i64),
        ("1100", grand_total_minor - input.amount_paid_minor, 0_i64),
        ("4000", 0_i64, subtotal_minor),
        ("2100", 0_i64, tax_minor),
        ("6000", cost_of_goods_sold_minor, 0_i64),
        ("1200", 0_i64, cost_of_goods_sold_minor),
    ];
    for (account_code, debit_minor, credit_minor) in journal_lines {
        if debit_minor == 0 && credit_minor == 0 {
            continue;
        }
        let account_id = sqlx::query_scalar::<_, Uuid>(
            r#"SELECT id FROM accounts
               WHERE business_id = $1 AND code = $2 AND active = TRUE"#,
        )
        .bind(business_id)
        .bind(account_code)
        .fetch_optional(&mut *tx)
        .await
        .map_err(database_error)?
        .ok_or_else(|| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error": "Required accounting account is missing"})),
            )
        })?;
        sqlx::query(
            r#"INSERT INTO journal_lines (
                   journal_entry_id, account_id, debit_minor, credit_minor
               )
               VALUES ($1, $2, $3, $4)"#,
        )
        .bind(journal_entry_id)
        .bind(account_id)
        .bind(debit_minor)
        .bind(credit_minor)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
    }

    let payment_id = if input.amount_paid_minor > 0 {
        let payment_id = sqlx::query_scalar::<_, Uuid>(
            r#"INSERT INTO payments (
                   business_id, party_id, payment_type, payment_mode,
                   amount_minor, payment_date, created_by
               )
               VALUES ($1, $2, 'payment_in', 'cash', $3, $4, NULL)
               RETURNING id"#,
        )
        .bind(business_id)
        .bind(input.party_id)
        .bind(input.amount_paid_minor)
        .bind(input.transaction_date)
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
        .bind(business_id)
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
            .bind(business_id)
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
    let response_body = serde_json::to_value(&invoice).map_err(|error| {
        tracing::error!(error = %error, "failed to serialize invoice response");
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"error": "Could not save invoice response"})),
        )
    })?;
    sqlx::query(
        r#"UPDATE idempotency_records
           SET response_status = 201, response_body = $3
           WHERE business_id = $1 AND key = $2"#,
    )
    .bind(business_id)
    .bind(idempotency_key)
    .bind(response_body)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;
    tx.commit().await.map_err(database_error)?;
    Ok((StatusCode::CREATED, Json(invoice)))
}

#[utoipa::path(
    post,
    path = "/api/v1/purchases/finalize",
    params(
        ("Idempotency-Key" = String, Header, description = "Unique key for safe retries")
    ),
    request_body = PurchaseCreate,
    responses((status = 201, description = "Purchase bill finalized", body = Invoice))
)]
async fn finalize_purchase(
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
    Json(input): Json<PurchaseCreate>,
) -> Result<(StatusCode, Json<Invoice>), (StatusCode, Json<serde_json::Value>)> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let business_id =
        verified_writer_business_id(db, &headers, &["owner", "admin", "accountant"]).await?;
    let idempotency_key = headers
        .get("idempotency-key")
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty() && value.len() <= 200)
        .ok_or_else(|| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"error": "A valid Idempotency-Key header is required"})),
            )
        })?;
    if input.lines.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": "Purchase must contain at least one line"})),
        ));
    }
    if input.amount_paid_minor < 0 {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": "Amount paid cannot be negative"})),
        ));
    }

    let mut tx = db.begin().await.map_err(database_error)?;
    let serialized_request = serde_json::to_vec(&input).map_err(|error| {
        tracing::error!(error = %error, "failed to serialize purchase request");
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"error": "Could not process purchase request"})),
        )
    })?;
    let request_hash = format!("{:x}", Sha256::digest(serialized_request));
    let reservation = sqlx::query(
        r#"INSERT INTO idempotency_records (business_id, key, request_hash)
           VALUES ($1, $2, $3)
           ON CONFLICT (business_id, key) DO NOTHING"#,
    )
    .bind(business_id)
    .bind(idempotency_key)
    .bind(&request_hash)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;
    if reservation.rows_affected() == 0 {
        let prior = sqlx::query_as::<_, (String, Option<serde_json::Value>)>(
            r#"SELECT request_hash, response_body
               FROM idempotency_records
               WHERE business_id = $1 AND key = $2
               FOR UPDATE"#,
        )
        .bind(business_id)
        .bind(idempotency_key)
        .fetch_one(&mut *tx)
        .await
        .map_err(database_error)?;
        if prior.0 != request_hash {
            return Err((
                StatusCode::CONFLICT,
                Json(serde_json::json!({
                    "error": "Idempotency-Key was already used with a different request"
                })),
            ));
        }
        let Some(response_body) = prior.1 else {
            return Err((
                StatusCode::CONFLICT,
                Json(
                    serde_json::json!({"error": "Matching purchase request is still in progress"}),
                ),
            ));
        };
        let purchase: Invoice = serde_json::from_value(response_body).map_err(|error| {
            tracing::error!(error = %error, "stored idempotency response is invalid");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error": "Stored purchase response is invalid"})),
            )
        })?;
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
    .bind(business_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;
    if !supplier_exists {
        return Err((
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error": "Supplier not found"})),
        ));
    }

    let calendar_year = input.transaction_date.year();
    let (year, next_year) = if input.transaction_date.month() >= 4 {
        (calendar_year, calendar_year + 1)
    } else {
        (calendar_year - 1, calendar_year)
    };
    let financial_year = format!("{}/{}", year, next_year % 100);
    let series = sqlx::query_as::<_, (i64, String, i32)>(
        r#"INSERT INTO number_series (
               business_id, document_type, prefix, financial_year, next_number, padding
           )
           VALUES ($1, 'purchase', 'PUR', $2, 2, 4)
           ON CONFLICT (business_id, document_type, financial_year)
           DO UPDATE SET next_number = number_series.next_number + 1
           RETURNING next_number - 1, prefix, padding"#,
    )
    .bind(business_id)
    .bind(&financial_year)
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;
    let document_number = format!(
        "{}/{}/{:0width$}",
        series.1,
        financial_year,
        series.0,
        width = series.2 as usize
    );

    let mut subtotal_minor = 0_i64;
    let mut tax_minor = 0_i64;
    let mut discount_total_minor = 0_i64;
    let mut line_values = Vec::with_capacity(input.lines.len());
    for line in &input.lines {
        let item = sqlx::query_as::<_, (String, i64, i32)>(
            r#"SELECT unit, purchase_price_minor, tax_rate_basis_points
               FROM items
               WHERE id = $1 AND business_id = $2 AND deleted_at IS NULL"#,
        )
        .bind(line.item_id)
        .bind(business_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(database_error)?;
        let Some((unit, unit_price_minor, tax_rate_basis_points)) = item else {
            return Err((
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({"error": "Item not found"})),
            ));
        };
        let (net, line_tax, line_total) = calculate_invoice_line(
            line.quantity_minor,
            unit_price_minor,
            line.discount_minor,
            tax_rate_basis_points,
        )
        .map_err(|error| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"error": error})),
            )
        })?;
        subtotal_minor = subtotal_minor.checked_add(net).ok_or_else(|| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"error": "Purchase subtotal exceeds the supported range"})),
            )
        })?;
        tax_minor = tax_minor.checked_add(line_tax).ok_or_else(|| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"error": "Purchase tax exceeds the supported range"})),
            )
        })?;
        discount_total_minor = discount_total_minor
            .checked_add(line.discount_minor)
            .ok_or_else(|| {
                (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({"error": "Purchase discount exceeds the supported range"})),
                )
            })?;
        line_values.push((
            line.item_id,
            line.quantity_minor,
            unit,
            unit_price_minor,
            line.discount_minor,
            tax_rate_basis_points,
            line_tax,
            line_total,
        ));
    }
    let grand_total_minor = subtotal_minor.checked_add(tax_minor).ok_or_else(|| {
        (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": "Purchase total exceeds the supported range"})),
        )
    })?;
    if grand_total_minor <= 0 || input.amount_paid_minor > grand_total_minor {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": "Purchase total must be positive and amount paid cannot exceed it"
            })),
        ));
    }

    let purchase_id = Uuid::new_v4();
    sqlx::query(
        r#"INSERT INTO transactions (
               id, business_id, party_id, document_type, document_number,
               status, transaction_date, due_date, subtotal_minor,
               discount_minor, tax_minor, grand_total_minor,
               amount_paid_minor, place_of_supply, finalized_at
           )
           VALUES (
               $1, $2, $3, 'purchase', $4, 'finalized', $5, $6, $7,
               $8, $9, $10, $11, $12, NOW()
           )"#,
    )
    .bind(purchase_id)
    .bind(business_id)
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
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;

    for (
        item_id,
        quantity_minor,
        unit,
        unit_price_minor,
        discount_minor,
        tax_rate,
        line_tax,
        line_total,
    ) in line_values
    {
        sqlx::query(
            r#"INSERT INTO transaction_lines (
                   transaction_id, item_id, quantity_minor, unit,
                   unit_price_minor, discount_minor, tax_rate_basis_points,
                   tax_minor, line_total_minor, unit_cost_minor
               )
               VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)"#,
        )
        .bind(purchase_id)
        .bind(item_id)
        .bind(quantity_minor)
        .bind(unit)
        .bind(unit_price_minor)
        .bind(discount_minor)
        .bind(tax_rate)
        .bind(line_tax)
        .bind(line_total)
        .bind(unit_price_minor)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;

        sqlx::query(
            r#"INSERT INTO stock_ledger (
                   business_id, item_id, movement_type, quantity_change_minor,
                   rate_minor, transaction_id
               )
               VALUES ($1, $2, 'purchase', $3, $4, $5)"#,
        )
        .bind(business_id)
        .bind(item_id)
        .bind(quantity_minor)
        .bind(unit_price_minor)
        .bind(purchase_id)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
    }

    let journal_entry_id = sqlx::query_scalar::<_, Uuid>(
        r#"INSERT INTO journal_entries (
               business_id, transaction_id, entry_date, description
           )
           VALUES ($1, $2, $3, $4)
           RETURNING id"#,
    )
    .bind(business_id)
    .bind(purchase_id)
    .bind(input.transaction_date)
    .bind(format!("Purchase {document_number}"))
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;
    let journal_lines = [
        ("1200", subtotal_minor, 0_i64),
        ("1300", tax_minor, 0_i64),
        ("2000", 0_i64, grand_total_minor - input.amount_paid_minor),
        ("1000", 0_i64, input.amount_paid_minor),
    ];
    for (account_code, debit_minor, credit_minor) in journal_lines {
        if debit_minor == 0 && credit_minor == 0 {
            continue;
        }
        let account_id = sqlx::query_scalar::<_, Uuid>(
            r#"SELECT id FROM accounts
               WHERE business_id = $1 AND code = $2 AND active = TRUE"#,
        )
        .bind(business_id)
        .bind(account_code)
        .fetch_optional(&mut *tx)
        .await
        .map_err(database_error)?
        .ok_or_else(|| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error": "Required accounting account is missing"})),
            )
        })?;
        sqlx::query(
            r#"INSERT INTO journal_lines (
                   journal_entry_id, account_id, debit_minor, credit_minor
               )
               VALUES ($1, $2, $3, $4)"#,
        )
        .bind(journal_entry_id)
        .bind(account_id)
        .bind(debit_minor)
        .bind(credit_minor)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
    }

    let payment_id = if input.amount_paid_minor > 0 {
        let id = sqlx::query_scalar::<_, Uuid>(
            r#"INSERT INTO payments (
                   business_id, party_id, payment_type, payment_mode,
                   amount_minor, payment_date
               )
               VALUES ($1, $2, 'payment_out', 'cash', $3, $4)
               RETURNING id"#,
        )
        .bind(business_id)
        .bind(input.party_id)
        .bind(input.amount_paid_minor)
        .bind(input.transaction_date)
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
    .bind(business_id)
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
        .bind(business_id)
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
        tax_minor,
        grand_total_minor,
    };
    let response_body = serde_json::to_value(&purchase).map_err(|error| {
        tracing::error!(error = %error, "failed to serialize purchase response");
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"error": "Could not save purchase response"})),
        )
    })?;
    sqlx::query(
        r#"UPDATE idempotency_records
           SET response_status = 201, response_body = $3
           WHERE business_id = $1 AND key = $2"#,
    )
    .bind(business_id)
    .bind(idempotency_key)
    .bind(response_body)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;
    tx.commit().await.map_err(database_error)?;
    Ok((StatusCode::CREATED, Json(purchase)))
}

#[utoipa::path(
    get,
    path = "/api/v1/purchases/{purchase_id}/returnable-lines",
    params(("purchase_id" = Uuid, Path, description = "Purchase bill ID")),
    responses(
        (status = 200, description = "Unreturned purchase lines", body = [PurchaseReturnableLine])
    )
)]
async fn list_purchase_returnable_lines(
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
    AxumPath(purchase_id): AxumPath<Uuid>,
) -> Result<Json<Vec<PurchaseReturnableLine>>, (StatusCode, Json<serde_json::Value>)> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let business_id = verified_business_id(db, &headers).await?;
    let purchase_exists = sqlx::query_scalar::<_, bool>(
        r#"SELECT EXISTS(
               SELECT 1 FROM transactions
               WHERE id = $1 AND business_id = $2
                 AND document_type = 'purchase' AND status = 'finalized'
           )"#,
    )
    .bind(purchase_id)
    .bind(business_id)
    .fetch_one(db)
    .await
    .map_err(database_error)?;
    if !purchase_exists {
        return Err((
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error": "Purchase bill not found"})),
        ));
    }

    let mut lines = sqlx::query_as::<_, PurchaseReturnableLine>(PURCHASE_RETURNABLE_LINES_QUERY)
        .bind(purchase_id)
        .bind(business_id)
        .fetch_all(db)
        .await
        .map_err(database_error)?;
    lines.retain(|line| line.remaining_quantity_minor > 0);
    Ok(Json(lines))
}

#[utoipa::path(
    post,
    path = "/api/v1/purchases/returns",
    params(
        ("Idempotency-Key" = String, Header, description = "Unique key for safe retries")
    ),
    request_body = PurchaseReturnCreate,
    responses((status = 201, description = "Purchase return recorded", body = Invoice))
)]
async fn create_purchase_return(
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
    Json(input): Json<PurchaseReturnCreate>,
) -> Result<(StatusCode, Json<Invoice>), (StatusCode, Json<serde_json::Value>)> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let business_id =
        verified_writer_business_id(db, &headers, &["owner", "admin", "accountant"]).await?;
    let idempotency_key = headers
        .get("idempotency-key")
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty() && value.len() <= 200)
        .ok_or_else(|| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"error": "A valid Idempotency-Key header is required"})),
            )
        })?;
    if input.lines.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": "Return must contain at least one line"})),
        ));
    }
    let mut seen_lines = HashSet::new();
    if input
        .lines
        .iter()
        .any(|line| line.quantity_minor <= 0 || !seen_lines.insert(line.source_line_id))
    {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": "Return quantities must be positive and each source line may appear once"
            })),
        ));
    }

    let serialized_request = serde_json::to_vec(&input).map_err(|error| {
        tracing::error!(error = %error, "failed to serialize purchase return request");
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"error": "Could not process purchase return"})),
        )
    })?;
    let request_hash = format!("{:x}", Sha256::digest(serialized_request));
    let mut tx = db.begin().await.map_err(database_error)?;
    let reservation = sqlx::query(
        r#"INSERT INTO idempotency_records (business_id, key, request_hash)
           VALUES ($1, $2, $3)
           ON CONFLICT (business_id, key) DO NOTHING"#,
    )
    .bind(business_id)
    .bind(idempotency_key)
    .bind(&request_hash)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;
    if reservation.rows_affected() == 0 {
        let prior = sqlx::query_as::<_, (String, Option<serde_json::Value>)>(
            r#"SELECT request_hash, response_body
               FROM idempotency_records
               WHERE business_id = $1 AND key = $2
               FOR UPDATE"#,
        )
        .bind(business_id)
        .bind(idempotency_key)
        .fetch_one(&mut *tx)
        .await
        .map_err(database_error)?;
        if prior.0 != request_hash {
            return Err((
                StatusCode::CONFLICT,
                Json(serde_json::json!({
                    "error": "Idempotency-Key was already used with a different request"
                })),
            ));
        }
        let Some(response_body) = prior.1 else {
            return Err((
                StatusCode::CONFLICT,
                Json(serde_json::json!({"error": "Matching return request is still in progress"})),
            ));
        };
        let purchase_return: Invoice = serde_json::from_value(response_body).map_err(|error| {
            tracing::error!(error = %error, "stored purchase return response is invalid");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error": "Stored purchase return response is invalid"})),
            )
        })?;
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
    .bind(business_id)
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
        return Err((
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error": "Purchase bill not found"})),
        ));
    };

    let source_lines = sqlx::query_as::<_, PurchaseReturnableLine>(PURCHASE_RETURNABLE_LINES_QUERY)
        .bind(input.purchase_id)
        .bind(business_id)
        .fetch_all(&mut *tx)
        .await
        .map_err(database_error)?;
    let mut return_line_values = Vec::with_capacity(input.lines.len());
    let mut subtotal_minor = 0_i64;
    let mut discount_minor = 0_i64;
    let mut tax_minor = 0_i64;
    let mut grand_total_minor = 0_i64;
    for requested in &input.lines {
        let Some(source) = source_lines
            .iter()
            .find(|line| line.source_line_id == requested.source_line_id)
        else {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"error": "Return line does not belong to this purchase"})),
            ));
        };
        let line_total = proportional_return_amount(
            source.source_total_minor,
            source.returned_total_minor,
            source.source_quantity_minor,
            source.returned_quantity_minor,
            requested.quantity_minor,
        )
        .map_err(|error| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"error": error})),
            )
        })?;
        let line_tax = proportional_return_amount(
            source.source_tax_minor,
            source.returned_tax_minor,
            source.source_quantity_minor,
            source.returned_quantity_minor,
            requested.quantity_minor,
        )
        .map_err(|error| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"error": error})),
            )
        })?;
        let line_discount = proportional_return_amount(
            source.source_discount_minor,
            source.returned_discount_minor,
            source.source_quantity_minor,
            source.returned_quantity_minor,
            requested.quantity_minor,
        )
        .map_err(|error| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"error": error})),
            )
        })?;
        let line_subtotal = line_total.checked_sub(line_tax).ok_or_else(|| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error": "Purchase return tax exceeds line total"})),
            )
        })?;
        subtotal_minor = subtotal_minor.checked_add(line_subtotal).ok_or_else(|| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"error": "Purchase return exceeds the supported range"})),
            )
        })?;
        discount_minor = discount_minor.checked_add(line_discount).ok_or_else(|| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"error": "Purchase return discount exceeds the supported range"})),
            )
        })?;
        tax_minor = tax_minor.checked_add(line_tax).ok_or_else(|| {
            (
                StatusCode::BAD_REQUEST,
                Json(
                    serde_json::json!({"error": "Purchase return tax exceeds the supported range"}),
                ),
            )
        })?;
        grand_total_minor = grand_total_minor.checked_add(line_total).ok_or_else(|| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"error": "Purchase return exceeds the supported range"})),
            )
        })?;
        return_line_values.push((
            source.source_line_id,
            source.item_id,
            requested.quantity_minor,
            source.unit_price_minor,
            line_discount,
            line_subtotal,
            line_tax,
            line_total,
        ));
    }
    if grand_total_minor <= 0 {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": "Return value rounds to zero; return a larger quantity"
            })),
        ));
    }
    let new_returned_total = previously_returned
        .checked_add(grand_total_minor)
        .filter(|amount| *amount <= purchase_total)
        .ok_or_else(|| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"error": "Return exceeds the purchase total"})),
            )
        })?;

    let calendar_year = input.return_date.year();
    let (year, next_year) = if input.return_date.month() >= 4 {
        (calendar_year, calendar_year + 1)
    } else {
        (calendar_year - 1, calendar_year)
    };
    let financial_year = format!("{}/{}", year, next_year % 100);
    let series = sqlx::query_as::<_, (i64, String, i32)>(
        r#"INSERT INTO number_series (
               business_id, document_type, prefix, financial_year, next_number, padding
           )
           VALUES ($1, 'purchase_return', 'PR', $2, 2, 4)
           ON CONFLICT (business_id, document_type, financial_year)
           DO UPDATE SET next_number = number_series.next_number + 1
           RETURNING next_number - 1, prefix, padding"#,
    )
    .bind(business_id)
    .bind(&financial_year)
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;
    let document_number = format!(
        "{}/{}/{:0width$}",
        series.1,
        financial_year,
        series.0,
        width = series.2 as usize
    );
    let return_transaction_id = Uuid::new_v4();
    sqlx::query(
        r#"INSERT INTO transactions (
               id, business_id, party_id, document_type, document_number,
               status, transaction_date, subtotal_minor, discount_minor,
               tax_minor, grand_total_minor, place_of_supply, finalized_at
           )
           VALUES ($1, $2, $3, 'purchase_return', $4, 'finalized', $5,
                   $6, $7, $8, $9, $10, NOW())"#,
    )
    .bind(return_transaction_id)
    .bind(business_id)
    .bind(party_id)
    .bind(&document_number)
    .bind(input.return_date)
    .bind(subtotal_minor)
    .bind(discount_minor)
    .bind(tax_minor)
    .bind(grand_total_minor)
    .bind(&place_of_supply)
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
    .bind(business_id)
    .bind(input.purchase_id)
    .bind(return_transaction_id)
    .bind(grand_total_minor)
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;
    for (
        source_line_id,
        item_id,
        quantity_minor,
        unit_price_minor,
        line_discount,
        line_subtotal,
        line_tax,
        line_total,
    ) in return_line_values
    {
        sqlx::query(
            r#"INSERT INTO purchase_return_lines (
                   purchase_return_id, source_line_id, item_id, quantity_minor,
                   subtotal_minor, discount_minor, tax_minor, total_minor
               )
               VALUES ($1, $2, $3, $4, $5, $6, $7, $8)"#,
        )
        .bind(purchase_return_id)
        .bind(source_line_id)
        .bind(item_id)
        .bind(quantity_minor)
        .bind(line_subtotal)
        .bind(line_discount)
        .bind(line_tax)
        .bind(line_total)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
        sqlx::query(
            r#"INSERT INTO stock_ledger (
                   business_id, item_id, movement_type, quantity_change_minor,
                   rate_minor, transaction_id
               )
               VALUES ($1, $2, 'purchase_return', $3, $4, $5)"#,
        )
        .bind(business_id)
        .bind(item_id)
        .bind(-quantity_minor)
        .bind(unit_price_minor)
        .bind(return_transaction_id)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
    }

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
    .bind(business_id)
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

    let journal_entry_id = sqlx::query_scalar::<_, Uuid>(
        r#"INSERT INTO journal_entries (
               business_id, transaction_id, entry_date, description
           )
           VALUES ($1, $2, $3, $4)
           RETURNING id"#,
    )
    .bind(business_id)
    .bind(return_transaction_id)
    .bind(input.return_date)
    .bind(format!("Purchase return {document_number}"))
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;
    let journal_lines = [
        ("2000", grand_total_minor, 0_i64),
        ("1200", 0_i64, subtotal_minor),
        ("1300", 0_i64, tax_minor),
    ];
    for (account_code, debit_minor, credit_minor) in journal_lines {
        if debit_minor == 0 && credit_minor == 0 {
            continue;
        }
        let account_id = sqlx::query_scalar::<_, Uuid>(
            r#"SELECT id FROM accounts
               WHERE business_id = $1 AND code = $2 AND active = TRUE"#,
        )
        .bind(business_id)
        .bind(account_code)
        .fetch_optional(&mut *tx)
        .await
        .map_err(database_error)?
        .ok_or_else(|| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error": "Required accounting account is missing"})),
            )
        })?;
        sqlx::query(
            r#"INSERT INTO journal_lines (
                   journal_entry_id, account_id, debit_minor, credit_minor
               )
               VALUES ($1, $2, $3, $4)"#,
        )
        .bind(journal_entry_id)
        .bind(account_id)
        .bind(debit_minor)
        .bind(credit_minor)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
    }

    let response = Invoice {
        id: return_transaction_id,
        document_number: Some(document_number),
        status: "finalized".to_owned(),
        subtotal_minor,
        tax_minor,
        grand_total_minor,
    };
    let response_body = serde_json::to_value(&response).map_err(|error| {
        tracing::error!(error = %error, "failed to serialize purchase return response");
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"error": "Could not save purchase return response"})),
        )
    })?;
    sqlx::query(
        r#"UPDATE idempotency_records
           SET response_status = 201, response_body = $3
           WHERE business_id = $1 AND key = $2"#,
    )
    .bind(business_id)
    .bind(idempotency_key)
    .bind(response_body)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;
    tx.commit().await.map_err(database_error)?;
    Ok((StatusCode::CREATED, Json(response)))
}

#[utoipa::path(
    get,
    path = "/api/v1/invoices/{invoice_id}/returnable-lines",
    params(("invoice_id" = Uuid, Path, description = "Invoice ID")),
    responses(
        (status = 200, description = "Unreturned invoice lines", body = [SalesReturnableLine])
    )
)]
async fn list_sales_returnable_lines(
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
    AxumPath(invoice_id): AxumPath<Uuid>,
) -> Result<Json<Vec<SalesReturnableLine>>, (StatusCode, Json<serde_json::Value>)> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let business_id = verified_business_id(db, &headers).await?;
    let invoice_exists = sqlx::query_scalar::<_, bool>(
        r#"SELECT EXISTS(
               SELECT 1 FROM transactions
               WHERE id = $1 AND business_id = $2 AND party_id IS NOT NULL
                 AND document_type = 'invoice' AND status = 'finalized'
           )"#,
    )
    .bind(invoice_id)
    .bind(business_id)
    .fetch_one(db)
    .await
    .map_err(database_error)?;
    if !invoice_exists {
        return Err((
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error": "Customer invoice not found"})),
        ));
    }

    let mut lines = sqlx::query_as::<_, SalesReturnableLine>(SALES_RETURNABLE_LINES_QUERY)
        .bind(invoice_id)
        .bind(business_id)
        .fetch_all(db)
        .await
        .map_err(database_error)?;
    lines.retain(|line| line.remaining_quantity_minor > 0);
    Ok(Json(lines))
}

#[utoipa::path(
    post,
    path = "/api/v1/invoices/returns",
    params(
        ("Idempotency-Key" = String, Header, description = "Unique key for safe retries")
    ),
    request_body = SalesReturnCreate,
    responses((status = 201, description = "Sales credit note recorded", body = Invoice))
)]
async fn create_sales_return(
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
    Json(input): Json<SalesReturnCreate>,
) -> Result<(StatusCode, Json<Invoice>), (StatusCode, Json<serde_json::Value>)> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let business_id = verified_writer_business_id(
        db,
        &headers,
        &["owner", "admin", "salesperson", "accountant"],
    )
    .await?;
    let idempotency_key = headers
        .get("idempotency-key")
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty() && value.len() <= 200)
        .ok_or_else(|| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"error": "A valid Idempotency-Key header is required"})),
            )
        })?;
    if input.lines.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": "Credit note must contain at least one line"})),
        ));
    }
    let mut seen_lines = HashSet::new();
    if input
        .lines
        .iter()
        .any(|line| line.quantity_minor <= 0 || !seen_lines.insert(line.source_line_id))
    {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": "Return quantities must be positive and each invoice line may appear once"
            })),
        ));
    }

    let serialized_request = serde_json::to_vec(&input).map_err(|error| {
        tracing::error!(error = %error, "failed to serialize sales return request");
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"error": "Could not process sales return"})),
        )
    })?;
    let request_hash = format!("{:x}", Sha256::digest(serialized_request));
    let mut tx = db.begin().await.map_err(database_error)?;
    let reservation = sqlx::query(
        r#"INSERT INTO idempotency_records (business_id, key, request_hash)
           VALUES ($1, $2, $3)
           ON CONFLICT (business_id, key) DO NOTHING"#,
    )
    .bind(business_id)
    .bind(idempotency_key)
    .bind(&request_hash)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;
    if reservation.rows_affected() == 0 {
        let prior = sqlx::query_as::<_, (String, Option<serde_json::Value>)>(
            r#"SELECT request_hash, response_body
               FROM idempotency_records
               WHERE business_id = $1 AND key = $2
               FOR UPDATE"#,
        )
        .bind(business_id)
        .bind(idempotency_key)
        .fetch_one(&mut *tx)
        .await
        .map_err(database_error)?;
        if prior.0 != request_hash {
            return Err((
                StatusCode::CONFLICT,
                Json(serde_json::json!({
                    "error": "Idempotency-Key was already used with a different request"
                })),
            ));
        }
        let Some(response_body) = prior.1 else {
            return Err((
                StatusCode::CONFLICT,
                Json(serde_json::json!({"error": "Matching credit note is still in progress"})),
            ));
        };
        let credit_note: Invoice = serde_json::from_value(response_body).map_err(|error| {
            tracing::error!(error = %error, "stored sales return response is invalid");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error": "Stored sales return response is invalid"})),
            )
        })?;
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
    .bind(business_id)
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
        return Err((
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error": "Customer invoice not found"})),
        ));
    };

    let source_lines = sqlx::query_as::<_, SalesReturnableLine>(SALES_RETURNABLE_LINES_QUERY)
        .bind(input.invoice_id)
        .bind(business_id)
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
            return Err((
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"error": "Return line does not belong to this invoice"})),
            ));
        };
        let line_total = proportional_return_amount(
            source.source_total_minor,
            source.returned_total_minor,
            source.source_quantity_minor,
            source.returned_quantity_minor,
            requested.quantity_minor,
        )
        .map_err(|error| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"error": error})),
            )
        })?;
        let line_tax = proportional_return_amount(
            source.source_tax_minor,
            source.returned_tax_minor,
            source.source_quantity_minor,
            source.returned_quantity_minor,
            requested.quantity_minor,
        )
        .map_err(|error| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"error": error})),
            )
        })?;
        let line_discount = proportional_return_amount(
            source.source_discount_minor,
            source.returned_discount_minor,
            source.source_quantity_minor,
            source.returned_quantity_minor,
            requested.quantity_minor,
        )
        .map_err(|error| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"error": error})),
            )
        })?;
        let line_cost_minor = proportional_return_amount(
            source.source_cost_minor,
            source.returned_cost_minor,
            source.source_quantity_minor,
            source.returned_quantity_minor,
            requested.quantity_minor,
        )
        .map_err(|error| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"error": error})),
            )
        })?;
        let line_subtotal = line_total.checked_sub(line_tax).ok_or_else(|| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error": "Sales return tax exceeds line total"})),
            )
        })?;
        subtotal_minor = subtotal_minor.checked_add(line_subtotal).ok_or_else(|| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"error": "Sales return exceeds the supported range"})),
            )
        })?;
        discount_minor = discount_minor.checked_add(line_discount).ok_or_else(|| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"error": "Sales return discount exceeds supported range"})),
            )
        })?;
        tax_minor = tax_minor.checked_add(line_tax).ok_or_else(|| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"error": "Sales return tax exceeds the supported range"})),
            )
        })?;
        grand_total_minor = grand_total_minor.checked_add(line_total).ok_or_else(|| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"error": "Sales return exceeds the supported range"})),
            )
        })?;
        cost_of_goods_sold_reversed_minor = cost_of_goods_sold_reversed_minor
            .checked_add(line_cost_minor)
            .ok_or_else(|| {
                (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({"error": "Sales return cost exceeds the supported range"})),
                )
            })?;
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
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": "Credit note value rounds to zero; return a larger quantity"
            })),
        ));
    }
    let new_returned_total = previously_returned
        .checked_add(grand_total_minor)
        .filter(|amount| *amount <= invoice_total)
        .ok_or_else(|| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"error": "Return exceeds the invoice total"})),
            )
        })?;

    let calendar_year = input.return_date.year();
    let (year, next_year) = if input.return_date.month() >= 4 {
        (calendar_year, calendar_year + 1)
    } else {
        (calendar_year - 1, calendar_year)
    };
    let financial_year = format!("{}/{}", year, next_year % 100);
    let series = sqlx::query_as::<_, (i64, String, i32)>(
        r#"INSERT INTO number_series (
               business_id, document_type, prefix, financial_year, next_number, padding
           )
           VALUES ($1, 'sales_return', 'CN', $2, 2, 4)
           ON CONFLICT (business_id, document_type, financial_year)
           DO UPDATE SET next_number = number_series.next_number + 1
           RETURNING next_number - 1, prefix, padding"#,
    )
    .bind(business_id)
    .bind(&financial_year)
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;
    let document_number = format!(
        "{}/{}/{:0width$}",
        series.1,
        financial_year,
        series.0,
        width = series.2 as usize
    );
    let return_transaction_id = Uuid::new_v4();
    sqlx::query(
        r#"INSERT INTO transactions (
               id, business_id, party_id, document_type, document_number,
               status, transaction_date, subtotal_minor, discount_minor,
               tax_minor, grand_total_minor, place_of_supply, finalized_at
           )
           VALUES ($1, $2, $3, 'sales_return', $4, 'finalized', $5,
                   $6, $7, $8, $9, $10, NOW())"#,
    )
    .bind(return_transaction_id)
    .bind(business_id)
    .bind(party_id)
    .bind(&document_number)
    .bind(input.return_date)
    .bind(subtotal_minor)
    .bind(discount_minor)
    .bind(tax_minor)
    .bind(grand_total_minor)
    .bind(&place_of_supply)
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
    .bind(business_id)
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
                   rate_minor, transaction_id
               )
               VALUES ($1, $2, 'sales_return', $3, $4, $5)"#,
        )
        .bind(business_id)
        .bind(item_id)
        .bind(quantity_minor)
        .bind(cost_rate_minor)
        .bind(return_transaction_id)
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
    .bind(business_id)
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

    let journal_entry_id = sqlx::query_scalar::<_, Uuid>(
        r#"INSERT INTO journal_entries (
               business_id, transaction_id, entry_date, description
           )
           VALUES ($1, $2, $3, $4)
           RETURNING id"#,
    )
    .bind(business_id)
    .bind(return_transaction_id)
    .bind(input.return_date)
    .bind(format!("Sales credit note {document_number}"))
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;
    let journal_lines = [
        ("4000", subtotal_minor, 0_i64),
        ("2100", tax_minor, 0_i64),
        ("1100", 0_i64, grand_total_minor),
        ("1200", cost_of_goods_sold_reversed_minor, 0_i64),
        ("6000", 0_i64, cost_of_goods_sold_reversed_minor),
    ];
    for (account_code, debit_minor, credit_minor) in journal_lines {
        if debit_minor == 0 && credit_minor == 0 {
            continue;
        }
        let account_id = sqlx::query_scalar::<_, Uuid>(
            r#"SELECT id FROM accounts
               WHERE business_id = $1 AND code = $2 AND active = TRUE"#,
        )
        .bind(business_id)
        .bind(account_code)
        .fetch_optional(&mut *tx)
        .await
        .map_err(database_error)?
        .ok_or_else(|| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error": "Required accounting account is missing"})),
            )
        })?;
        sqlx::query(
            r#"INSERT INTO journal_lines (
                   journal_entry_id, account_id, debit_minor, credit_minor
               )
               VALUES ($1, $2, $3, $4)"#,
        )
        .bind(journal_entry_id)
        .bind(account_id)
        .bind(debit_minor)
        .bind(credit_minor)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
    }

    let response = Invoice {
        id: return_transaction_id,
        document_number: Some(document_number),
        status: "finalized".to_owned(),
        subtotal_minor,
        tax_minor,
        grand_total_minor,
    };
    let response_body = serde_json::to_value(&response).map_err(|error| {
        tracing::error!(error = %error, "failed to serialize sales return response");
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"error": "Could not save sales return response"})),
        )
    })?;
    sqlx::query(
        r#"UPDATE idempotency_records
           SET response_status = 201, response_body = $3
           WHERE business_id = $1 AND key = $2"#,
    )
    .bind(business_id)
    .bind(idempotency_key)
    .bind(response_body)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;
    tx.commit().await.map_err(database_error)?;
    Ok((StatusCode::CREATED, Json(response)))
}

#[utoipa::path(
    get,
    path = "/api/v1/transactions",
    responses(
        (status = 200, description = "Recent sales and purchase transactions", body = [TransactionSummary])
    )
)]
async fn list_transactions(
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
) -> Result<Json<Vec<TransactionSummary>>, (StatusCode, Json<serde_json::Value>)> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let business_id = verified_business_id(db, &headers).await?;
    let transactions = sqlx::query_as::<_, TransactionSummary>(
        r#"SELECT
               t.id,
               t.party_id,
               t.document_type,
               t.document_number,
               t.transaction_date,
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
           ORDER BY t.transaction_date DESC, t.created_at DESC
           LIMIT 100"#,
    )
    .bind(business_id)
    .fetch_all(db)
    .await
    .map_err(database_error)?;
    Ok(Json(transactions))
}

#[utoipa::path(
    post,
    path = "/api/v1/payments",
    params(
        ("Idempotency-Key" = String, Header, description = "Unique key for safe retries")
    ),
    request_body = PaymentCreate,
    responses((status = 201, description = "Payment recorded", body = PaymentResponse))
)]
async fn create_payment(
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
    Json(input): Json<PaymentCreate>,
) -> Result<(StatusCode, Json<PaymentResponse>), (StatusCode, Json<serde_json::Value>)> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let business_id =
        verified_writer_business_id(db, &headers, &["owner", "admin", "accountant"]).await?;
    let idempotency_key = headers
        .get("idempotency-key")
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty() && value.len() <= 200)
        .ok_or_else(|| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"error": "A valid Idempotency-Key header is required"})),
            )
        })?;

    if input.amount_minor <= 0 {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": "Payment amount must be greater than zero"})),
        ));
    }
    if !matches!(
        input.payment_mode.as_str(),
        "cash" | "upi" | "card" | "bank" | "cheque"
    ) {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": "Unsupported payment mode"})),
        ));
    }
    if !matches!(input.payment_type.as_str(), "payment_in" | "payment_out") {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": "Unsupported payment type"})),
        ));
    }
    let serialized_request = serde_json::to_vec(&input).map_err(|error| {
        tracing::error!(error = %error, "failed to serialize payment request");
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"error": "Could not process payment request"})),
        )
    })?;
    let request_hash = format!("{:x}", Sha256::digest(serialized_request));
    let mut tx = db.begin().await.map_err(database_error)?;
    let reservation = sqlx::query(
        r#"INSERT INTO idempotency_records (business_id, key, request_hash)
           VALUES ($1, $2, $3)
           ON CONFLICT (business_id, key) DO NOTHING"#,
    )
    .bind(business_id)
    .bind(idempotency_key)
    .bind(&request_hash)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;
    if reservation.rows_affected() == 0 {
        let prior = sqlx::query_as::<_, (String, Option<serde_json::Value>)>(
            r#"SELECT request_hash, response_body
               FROM idempotency_records
               WHERE business_id = $1 AND key = $2
               FOR UPDATE"#,
        )
        .bind(business_id)
        .bind(idempotency_key)
        .fetch_one(&mut *tx)
        .await
        .map_err(database_error)?;
        if prior.0 != request_hash {
            return Err((
                StatusCode::CONFLICT,
                Json(serde_json::json!({
                    "error": "Idempotency-Key was already used with a different request"
                })),
            ));
        }
        let Some(response_body) = prior.1 else {
            return Err((
                StatusCode::CONFLICT,
                Json(serde_json::json!({"error": "Matching payment request is still in progress"})),
            ));
        };
        let payment: PaymentResponse = serde_json::from_value(response_body).map_err(|error| {
            tracing::error!(error = %error, "stored payment response is invalid");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error": "Stored payment response is invalid"})),
            )
        })?;
        tx.commit().await.map_err(database_error)?;
        return Ok((StatusCode::OK, Json(payment)));
    }

    let party_type = sqlx::query_scalar::<_, String>(
        r#"SELECT party_type FROM parties
           WHERE id = $1 AND business_id = $2 AND deleted_at IS NULL"#,
    )
    .bind(input.party_id)
    .bind(business_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(database_error)?;
    let Some(party_type) = party_type else {
        return Err((
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({"error": "Party not found"})),
        ));
    };
    if (input.payment_type == "payment_in" && !matches!(party_type.as_str(), "customer" | "both"))
        || (input.payment_type == "payment_out"
            && !matches!(party_type.as_str(), "supplier" | "both"))
    {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": "Payment direction does not match the party type"})),
        ));
    }

    let mut allocated_minor = 0_i64;
    let mut seen_transactions = HashSet::new();
    for allocation in &input.allocations {
        if allocation.amount_minor <= 0 || !seen_transactions.insert(allocation.transaction_id) {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({
                    "error": "Allocations must be positive and each transaction may appear once"
                })),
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
        .bind(business_id)
        .bind(document_type)
        .fetch_optional(&mut *tx)
        .await
        .map_err(database_error)?;
        let Some((grand_total, amount_paid, amount_returned, transaction_party)) = transaction
        else {
            return Err((
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({"error": "Matching finalized transaction not found"})),
            ));
        };
        if transaction_party != Some(input.party_id) {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"error": "Transaction belongs to a different party"})),
            ));
        }
        let outstanding = grand_total
            .saturating_sub(amount_paid)
            .saturating_sub(amount_returned)
            .max(0);
        if allocation.amount_minor > outstanding {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"error": "Allocation exceeds transaction outstanding"})),
            ));
        }
        allocated_minor = allocated_minor
            .checked_add(allocation.amount_minor)
            .ok_or_else(|| {
                (
                    StatusCode::BAD_REQUEST,
                    Json(
                        serde_json::json!({"error": "Payment allocations exceed supported range"}),
                    ),
                )
            })?;
    }
    if allocated_minor > input.amount_minor {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": "Allocations exceed payment amount"})),
        ));
    }

    let payment_id = sqlx::query_scalar::<_, Uuid>(
        r#"INSERT INTO payments (
               business_id, party_id, payment_type, payment_mode,
               amount_minor, payment_date, reference
           )
           VALUES ($1, $2, $3, $4, $5, $6, $7)
           RETURNING id"#,
    )
    .bind(business_id)
    .bind(input.party_id)
    .bind(&input.payment_type)
    .bind(&input.payment_mode)
    .bind(input.amount_minor)
    .bind(input.payment_date)
    .bind(&input.reference)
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
    .bind(business_id)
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

    let journal_entry_id = sqlx::query_scalar::<_, Uuid>(
        r#"INSERT INTO journal_entries (business_id, entry_date, description)
           VALUES ($1, $2, $3)
           RETURNING id"#,
    )
    .bind(business_id)
    .bind(input.payment_date)
    .bind(format!("{} {}", input.payment_type, payment_id))
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;

    let unallocated_minor = input.amount_minor - allocated_minor;
    let journal_lines = if input.payment_type == "payment_in" {
        vec![
            ("1000", input.amount_minor, 0_i64),
            ("1100", 0_i64, allocated_minor),
            ("2200", 0_i64, unallocated_minor),
        ]
    } else {
        vec![
            ("2000", allocated_minor, 0_i64),
            ("2300", unallocated_minor, 0_i64),
            ("1000", 0_i64, input.amount_minor),
        ]
    };
    for (account_code, debit_minor, credit_minor) in journal_lines {
        if debit_minor == 0 && credit_minor == 0 {
            continue;
        }
        let account_id = sqlx::query_scalar::<_, Uuid>(
            r#"SELECT id FROM accounts
               WHERE business_id = $1 AND code = $2 AND active = TRUE"#,
        )
        .bind(business_id)
        .bind(account_code)
        .fetch_optional(&mut *tx)
        .await
        .map_err(database_error)?
        .ok_or_else(|| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error": "Required accounting account is missing"})),
            )
        })?;
        sqlx::query(
            r#"INSERT INTO journal_lines (
                   journal_entry_id, account_id, debit_minor, credit_minor
               )
               VALUES ($1, $2, $3, $4)"#,
        )
        .bind(journal_entry_id)
        .bind(account_id)
        .bind(debit_minor)
        .bind(credit_minor)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
    }

    let response = PaymentResponse {
        id: payment_id,
        amount_minor: input.amount_minor,
        payment_type: input.payment_type,
        payment_mode: input.payment_mode,
        allocated_minor,
        unallocated_minor,
    };
    let response_body = serde_json::to_value(&response).map_err(|error| {
        tracing::error!(error = %error, "failed to serialize payment response");
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"error": "Could not save payment response"})),
        )
    })?;
    sqlx::query(
        r#"UPDATE idempotency_records
           SET response_status = 201, response_body = $3
           WHERE business_id = $1 AND key = $2"#,
    )
    .bind(business_id)
    .bind(idempotency_key)
    .bind(response_body)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;
    tx.commit().await.map_err(database_error)?;
    Ok((StatusCode::CREATED, Json(response)))
}

#[utoipa::path(
    post,
    path = "/api/v1/expenses",
    params(
        ("Idempotency-Key" = String, Header, description = "Unique key for safe retries")
    ),
    request_body = ExpenseCreate,
    responses((status = 201, description = "Expense recorded", body = ExpenseResponse))
)]
async fn create_expense(
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
    Json(input): Json<ExpenseCreate>,
) -> Result<(StatusCode, Json<ExpenseResponse>), (StatusCode, Json<serde_json::Value>)> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let business_id =
        verified_writer_business_id(db, &headers, &["owner", "admin", "accountant"]).await?;
    let idempotency_key = headers
        .get("idempotency-key")
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty() && value.len() <= 200)
        .ok_or_else(|| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"error": "A valid Idempotency-Key header is required"})),
            )
        })?;
    if input.amount_minor <= 0 {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": "Expense amount must be greater than zero"})),
        ));
    }
    if !matches!(
        input.payment_mode.as_str(),
        "cash" | "upi" | "card" | "bank" | "cheque"
    ) {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": "Unsupported payment mode"})),
        ));
    }
    let description = input.description.trim();
    if description.is_empty() || description.len() > 500 {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": "Description must be between 1 and 500 characters"})),
        ));
    }

    let serialized_request = serde_json::to_vec(&input).map_err(|error| {
        tracing::error!(error = %error, "failed to serialize expense request");
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"error": "Could not process expense request"})),
        )
    })?;
    let request_hash = format!("{:x}", Sha256::digest(serialized_request));
    let mut tx = db.begin().await.map_err(database_error)?;
    let reservation = sqlx::query(
        r#"INSERT INTO idempotency_records (business_id, key, request_hash)
           VALUES ($1, $2, $3)
           ON CONFLICT (business_id, key) DO NOTHING"#,
    )
    .bind(business_id)
    .bind(idempotency_key)
    .bind(&request_hash)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;
    if reservation.rows_affected() == 0 {
        let prior = sqlx::query_as::<_, (String, Option<serde_json::Value>)>(
            r#"SELECT request_hash, response_body
               FROM idempotency_records
               WHERE business_id = $1 AND key = $2
               FOR UPDATE"#,
        )
        .bind(business_id)
        .bind(idempotency_key)
        .fetch_one(&mut *tx)
        .await
        .map_err(database_error)?;
        if prior.0 != request_hash {
            return Err((
                StatusCode::CONFLICT,
                Json(serde_json::json!({
                    "error": "Idempotency-Key was already used with a different request"
                })),
            ));
        }
        let Some(response_body) = prior.1 else {
            return Err((
                StatusCode::CONFLICT,
                Json(serde_json::json!({"error": "Matching expense request is still in progress"})),
            ));
        };
        let expense: ExpenseResponse = serde_json::from_value(response_body).map_err(|error| {
            tracing::error!(error = %error, "stored expense response is invalid");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({"error": "Stored expense response is invalid"})),
            )
        })?;
        tx.commit().await.map_err(database_error)?;
        return Ok((StatusCode::OK, Json(expense)));
    }

    let account_name = sqlx::query_scalar::<_, String>(
        r#"SELECT name FROM accounts
           WHERE id = $1 AND business_id = $2 AND active = TRUE
             AND account_type = 'expense' AND code <> '5000'"#,
    )
    .bind(input.account_id)
    .bind(business_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(database_error)?
    .ok_or_else(|| {
        (
            StatusCode::BAD_REQUEST,
            Json(
                serde_json::json!({"error": "Select an active expense category for this business"}),
            ),
        )
    })?;
    let payment_account_code = if input.payment_mode == "cash" {
        "1000"
    } else {
        "1010"
    };
    let payment_account_id = sqlx::query_scalar::<_, Uuid>(
        r#"SELECT id FROM accounts
           WHERE business_id = $1 AND code = $2 AND active = TRUE"#,
    )
    .bind(business_id)
    .bind(payment_account_code)
    .fetch_optional(&mut *tx)
    .await
    .map_err(database_error)?
    .ok_or_else(|| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"error": "Required payment account is missing"})),
        )
    })?;

    let journal_entry_id = sqlx::query_scalar::<_, Uuid>(
        r#"INSERT INTO journal_entries (business_id, entry_date, description)
           VALUES ($1, $2, $3)
           RETURNING id"#,
    )
    .bind(business_id)
    .bind(input.expense_date)
    .bind(description)
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;
    for (account_id, debit_minor, credit_minor) in [
        (input.account_id, input.amount_minor, 0_i64),
        (payment_account_id, 0_i64, input.amount_minor),
    ] {
        sqlx::query(
            r#"INSERT INTO journal_lines (
                   journal_entry_id, account_id, debit_minor, credit_minor
               )
               VALUES ($1, $2, $3, $4)"#,
        )
        .bind(journal_entry_id)
        .bind(account_id)
        .bind(debit_minor)
        .bind(credit_minor)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
    }
    let expense_id = sqlx::query_scalar::<_, Uuid>(
        r#"INSERT INTO expenses (
               business_id, account_id, journal_entry_id, amount_minor,
               expense_date, payment_mode, description, reference
           )
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
           RETURNING id"#,
    )
    .bind(business_id)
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
    let response_body = serde_json::to_value(&expense).map_err(|error| {
        tracing::error!(error = %error, "failed to serialize expense response");
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"error": "Could not save expense response"})),
        )
    })?;
    sqlx::query(
        r#"UPDATE idempotency_records
           SET response_status = 201, response_body = $3
           WHERE business_id = $1 AND key = $2"#,
    )
    .bind(business_id)
    .bind(idempotency_key)
    .bind(response_body)
    .execute(&mut *tx)
    .await
    .map_err(database_error)?;
    tx.commit().await.map_err(database_error)?;
    Ok((StatusCode::CREATED, Json(expense)))
}

#[utoipa::path(
    get,
    path = "/api/v1/expenses",
    responses((status = 200, description = "Recent expenses", body = [ExpenseResponse]))
)]
async fn list_expenses(
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
) -> Result<Json<Vec<ExpenseResponse>>, (StatusCode, Json<serde_json::Value>)> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let business_id = verified_business_id(db, &headers).await?;
    let expenses = sqlx::query_as::<_, ExpenseResponse>(
        r#"SELECT e.id, e.account_id, a.name AS account_name,
                  e.amount_minor, e.expense_date, e.payment_mode, e.description
           FROM expenses AS e
           JOIN accounts AS a ON a.id = e.account_id AND a.business_id = e.business_id
           WHERE e.business_id = $1
           ORDER BY e.expense_date DESC, e.created_at DESC
           LIMIT 100"#,
    )
    .bind(business_id)
    .fetch_all(db)
    .await
    .map_err(database_error)?;
    Ok(Json(expenses))
}

#[utoipa::path(
    get,
    path = "/api/v1/reports/summary",
    responses((status = 200, description = "Monthly financial and tax summary", body = ReportSummary))
)]
async fn report_summary(
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
) -> Result<Json<ReportSummary>, (StatusCode, Json<serde_json::Value>)> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let business_id = verified_business_id(db, &headers).await?;
    let summary = sqlx::query_as::<_, ReportSummary>(
        r#"SELECT
               COALESCE((
                   SELECT SUM(
                       CASE WHEN document_type = 'invoice'
                            THEN grand_total_minor ELSE -grand_total_minor END
                   ) FROM transactions
                   WHERE business_id = $1
                     AND document_type IN ('invoice', 'sales_return')
                     AND status = 'finalized'
                     AND transaction_date = (NOW() AT TIME ZONE 'Asia/Kolkata')::DATE
               ), 0)::BIGINT AS sales_today_minor,
               COALESCE((
                   SELECT SUM(
                       CASE WHEN document_type = 'invoice'
                            THEN grand_total_minor ELSE -grand_total_minor END
                   ) FROM transactions
                   WHERE business_id = $1
                     AND document_type IN ('invoice', 'sales_return')
                     AND status = 'finalized'
                     AND transaction_date >= date_trunc(
                         'month', NOW() AT TIME ZONE 'Asia/Kolkata'
                     )::DATE
               ), 0)::BIGINT AS sales_month_minor,
               COALESCE((
                   SELECT SUM(
                       CASE WHEN document_type = 'purchase'
                            THEN grand_total_minor ELSE -grand_total_minor END
                   ) FROM transactions
                   WHERE business_id = $1
                     AND document_type IN ('purchase', 'purchase_return')
                     AND status = 'finalized'
                     AND transaction_date >= date_trunc(
                         'month', NOW() AT TIME ZONE 'Asia/Kolkata'
                     )::DATE
               ), 0)::BIGINT AS purchases_month_minor,
               COALESCE((
                   SELECT SUM(amount_minor) FROM expenses
                   WHERE business_id = $1
                     AND expense_date >= date_trunc(
                         'month', NOW() AT TIME ZONE 'Asia/Kolkata'
                     )::DATE
               ), 0)::BIGINT AS expenses_month_minor,
               COALESCE((
                   SELECT SUM(GREATEST(
                       grand_total_minor - amount_paid_minor - amount_returned_minor, 0
                   )) FROM transactions
                   WHERE business_id = $1 AND document_type = 'invoice'
                     AND status = 'finalized'
               ), 0)::BIGINT AS receivables_minor,
               COALESCE((
                   SELECT SUM(GREATEST(
                       grand_total_minor - amount_paid_minor - amount_returned_minor, 0
                   )) FROM transactions
                   WHERE business_id = $1 AND document_type = 'purchase'
                     AND status = 'finalized'
               ), 0)::BIGINT AS payables_minor,
               COALESCE((
                   SELECT SUM(
                       CASE WHEN document_type = 'invoice' THEN tax_minor ELSE -tax_minor END
                   ) FROM transactions
                   WHERE business_id = $1
                     AND document_type IN ('invoice', 'sales_return')
                     AND status = 'finalized'
                     AND transaction_date >= date_trunc(
                         'month', NOW() AT TIME ZONE 'Asia/Kolkata'
                     )::DATE
               ), 0)::BIGINT AS output_tax_month_minor,
               COALESCE((
                   SELECT SUM(
                       CASE WHEN document_type = 'purchase' THEN tax_minor ELSE -tax_minor END
                   ) FROM transactions
                   WHERE business_id = $1
                     AND document_type IN ('purchase', 'purchase_return')
                     AND status = 'finalized'
                     AND transaction_date >= date_trunc(
                         'month', NOW() AT TIME ZONE 'Asia/Kolkata'
                     )::DATE
               ), 0)::BIGINT AS input_tax_month_minor,
               (
                   SELECT COUNT(*)::BIGINT
                   FROM items AS i
                   LEFT JOIN (
                       SELECT item_id, SUM(quantity_change_minor) AS quantity_minor
                       FROM stock_ledger
                       WHERE business_id = $1
                       GROUP BY item_id
                   ) AS stock ON stock.item_id = i.id
                   WHERE i.business_id = $1 AND i.deleted_at IS NULL
                     AND (
                         (i.low_stock_quantity > 0
                          AND COALESCE(stock.quantity_minor, 0)::NUMERIC / 1000
                              <= i.low_stock_quantity)
                         OR COALESCE(stock.quantity_minor, 0) < 0
                     )
               ) AS low_stock_items"#,
    )
    .bind(business_id)
    .fetch_one(db)
    .await
    .map_err(database_error)?;
    Ok(Json(summary))
}

#[utoipa::path(
    get,
    path = "/api/v1/reports/trial-balance",
    responses((status = 200, description = "Account balances for the business", body = [TrialBalanceRow]))
)]
async fn trial_balance(
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
) -> Result<Json<Vec<TrialBalanceRow>>, (StatusCode, Json<serde_json::Value>)> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let business_id = verified_business_id(db, &headers).await?;
    let rows = sqlx::query_as::<_, TrialBalanceRow>(
        r#"SELECT a.id AS account_id, a.code, a.name, a.account_type,
                  COALESCE(tb.debit_minor, 0)::BIGINT AS debit_minor,
                  COALESCE(tb.credit_minor, 0)::BIGINT AS credit_minor,
                  (COALESCE(tb.debit_minor, 0)
                   - COALESCE(tb.credit_minor, 0))::BIGINT AS balance_minor
           FROM accounts AS a
           LEFT JOIN (
               SELECT jl.account_id, SUM(jl.debit_minor) AS debit_minor,
                      SUM(jl.credit_minor) AS credit_minor
               FROM journal_lines AS jl
               JOIN journal_entries AS je ON je.id = jl.journal_entry_id
               WHERE je.business_id = $1 AND je.status = 'posted'
               GROUP BY jl.account_id
           ) AS tb ON tb.account_id = a.id
           WHERE a.business_id = $1 AND a.active = TRUE
           ORDER BY a.code"#,
    )
    .bind(business_id)
    .fetch_all(db)
    .await
    .map_err(database_error)?;
    Ok(Json(rows))
}

#[utoipa::path(
    get,
    path = "/api/v1/reports/financial-statements",
    params(
        ("from" = chrono::NaiveDate, Query, description = "Profit and loss start date"),
        ("to" = chrono::NaiveDate, Query, description = "Profit and loss end date"),
        ("as_of" = chrono::NaiveDate, Query, description = "Balance sheet date")
    ),
    responses((status = 200, description = "Profit and loss and balance sheet", body = FinancialStatements))
)]
async fn financial_statements(
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
    Query(range): Query<ReportDateRange>,
) -> Result<Json<FinancialStatements>, (StatusCode, Json<serde_json::Value>)> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let business_id = verified_business_id(db, &headers).await?;
    if range.from > range.to {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": "'from' must be on or before 'to'"})),
        ));
    }

    let balances = sqlx::query_as::<_, StatementBalance>(
        r#"SELECT a.code, a.name, a.account_type,
                  COALESCE(SUM(jl.debit_minor) FILTER (
                      WHERE je.entry_date BETWEEN $2 AND $3
                  ), 0)::BIGINT AS period_debit_minor,
                  COALESCE(SUM(jl.credit_minor) FILTER (
                      WHERE je.entry_date BETWEEN $2 AND $3
                  ), 0)::BIGINT AS period_credit_minor,
                  COALESCE(SUM(jl.debit_minor) FILTER (
                      WHERE je.entry_date <= $4
                  ), 0)::BIGINT AS through_debit_minor,
                  COALESCE(SUM(jl.credit_minor) FILTER (
                      WHERE je.entry_date <= $4
                  ), 0)::BIGINT AS through_credit_minor
           FROM accounts AS a
           LEFT JOIN journal_lines AS jl ON jl.account_id = a.id
           LEFT JOIN journal_entries AS je
             ON je.id = jl.journal_entry_id
            AND je.business_id = $1
            AND je.status = 'posted'
           WHERE a.business_id = $1 AND a.active = TRUE
           GROUP BY a.id
           ORDER BY a.code"#,
    )
    .bind(business_id)
    .bind(range.from)
    .bind(range.to)
    .bind(range.as_of)
    .fetch_all(db)
    .await
    .map_err(database_error)?;

    let mut income = Vec::new();
    let mut expenses = Vec::new();
    let mut assets = Vec::new();
    let mut liabilities = Vec::new();
    let mut equity = Vec::new();
    let mut total_income_minor = 0_i64;
    let mut total_expenses_minor = 0_i64;
    let mut retained_earnings_minor = 0_i64;
    let mut total_assets_minor = 0_i64;
    let mut total_liabilities_minor = 0_i64;
    let mut total_equity_minor = 0_i64;

    for row in balances {
        let period_debit = row.period_debit_minor;
        let period_credit = row.period_credit_minor;
        let through_debit = row.through_debit_minor;
        let through_credit = row.through_credit_minor;
        match row.account_type.as_str() {
            "income" => {
                let period_balance = period_credit - period_debit;
                let through_balance = through_credit - through_debit;
                total_income_minor += period_balance;
                retained_earnings_minor += through_balance;
                income.push(StatementLine {
                    code: row.code,
                    name: row.name,
                    balance_minor: period_balance,
                });
            }
            "expense" => {
                let period_balance = period_debit - period_credit;
                let through_balance = through_debit - through_credit;
                total_expenses_minor += period_balance;
                retained_earnings_minor -= through_balance;
                expenses.push(StatementLine {
                    code: row.code,
                    name: row.name,
                    balance_minor: period_balance,
                });
            }
            "asset" | "cash" | "bank" | "receivable" => {
                let balance_minor = through_debit - through_credit;
                total_assets_minor += balance_minor;
                assets.push(StatementLine {
                    code: row.code,
                    name: row.name,
                    balance_minor,
                });
            }
            "liability" | "payable" => {
                let balance_minor = through_credit - through_debit;
                total_liabilities_minor += balance_minor;
                liabilities.push(StatementLine {
                    code: row.code,
                    name: row.name,
                    balance_minor,
                });
            }
            "equity" => {
                let balance_minor = through_credit - through_debit;
                total_equity_minor += balance_minor;
                equity.push(StatementLine {
                    code: row.code,
                    name: row.name,
                    balance_minor,
                });
            }
            _ => {}
        }
    }
    total_equity_minor += retained_earnings_minor;

    let (uncosted_invoice_count, uncosted_invoice_count_as_of) = sqlx::query_as::<_, (i64, i64)>(
        r#"SELECT
               COUNT(DISTINCT t.id) FILTER (
                   WHERE t.transaction_date BETWEEN $2 AND $3
               )::BIGINT,
               COUNT(DISTINCT t.id) FILTER (
                   WHERE t.transaction_date <= $4
               )::BIGINT
           FROM transactions AS t
           JOIN transaction_lines AS tl ON tl.transaction_id = t.id
           WHERE t.business_id = $1
             AND t.document_type = 'invoice'
             AND t.status = 'finalized'
             AND (tl.unit_cost_minor IS NULL OR tl.unit_cost_minor = 0)"#,
    )
    .bind(business_id)
    .bind(range.from)
    .bind(range.to)
    .bind(range.as_of)
    .fetch_one(db)
    .await
    .map_err(database_error)?;

    Ok(Json(FinancialStatements {
        from: range.from,
        to: range.to,
        as_of: range.as_of,
        income,
        expenses,
        total_income_minor,
        total_expenses_minor,
        net_profit_minor: total_income_minor - total_expenses_minor,
        assets,
        liabilities,
        equity,
        retained_earnings_minor,
        total_assets_minor,
        total_liabilities_minor,
        total_equity_minor,
        balance_difference_minor: total_assets_minor - total_liabilities_minor - total_equity_minor,
        uncosted_invoice_count,
        uncosted_invoice_count_as_of,
    }))
}

fn csv_escape(value: &str) -> String {
    format!("\"{}\"", value.replace('"', "\"\""))
}

#[utoipa::path(
    get,
    path = "/api/v1/reports/gst-register.csv",
    params(
        ("register" = String, Query, description = "sales or purchases"),
        ("from" = chrono::NaiveDate, Query, description = "Start date inclusive"),
        ("to" = chrono::NaiveDate, Query, description = "End date inclusive")
    ),
    responses((status = 200, description = "Internal GST register CSV"))
)]
async fn gst_register_csv(
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
    Query(params): Query<GstRegisterParams>,
) -> Result<Response, (StatusCode, Json<serde_json::Value>)> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let business_id = verified_business_id(db, &headers).await?;
    if params.register != "sales" && params.register != "purchases" {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": "Register must be 'sales' or 'purchases'"})),
        ));
    }
    if params.from > params.to {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": "'from' must be on or before 'to'"})),
        ));
    }
    let is_sales = params.register == "sales";
    let rows = sqlx::query_as::<_, GstRegisterRow>(
        r#"WITH register_lines AS (
               SELECT 'invoice'::TEXT AS document_type, t.transaction_date,
                      COALESCE(t.document_number, t.id::TEXT) AS document_number,
                      p.name AS party_name, p.gstin AS party_gstin,
                      t.place_of_supply, i.hsn_sac, i.name AS item_name,
                      tl.quantity_minor, tl.unit, tl.tax_rate_basis_points,
                      (tl.line_total_minor - tl.tax_minor)::BIGINT AS taxable_minor,
                      tl.tax_minor, tl.line_total_minor AS total_minor
               FROM transactions AS t
               JOIN transaction_lines AS tl ON tl.transaction_id = t.id
               JOIN items AS i ON i.id = tl.item_id
               LEFT JOIN parties AS p ON p.id = t.party_id
               WHERE t.business_id = $1 AND t.document_type = 'invoice'
                 AND t.status = 'finalized'
               UNION ALL
               SELECT 'sales_return'::TEXT, t.transaction_date,
                      COALESCE(t.document_number, t.id::TEXT),
                      p.name, p.gstin, t.place_of_supply, i.hsn_sac, i.name,
                      -srl.quantity_minor, tl.unit, tl.tax_rate_basis_points,
                      -srl.subtotal_minor, -srl.tax_minor, -srl.total_minor
               FROM transactions AS t
               JOIN sales_returns AS sr ON sr.return_transaction_id = t.id
               JOIN sales_return_lines AS srl ON srl.sales_return_id = sr.id
               JOIN transaction_lines AS tl ON tl.id = srl.source_line_id
               JOIN items AS i ON i.id = srl.item_id
               LEFT JOIN parties AS p ON p.id = t.party_id
               WHERE t.business_id = $1 AND t.status = 'finalized'
               UNION ALL
               SELECT 'purchase'::TEXT, t.transaction_date,
                      COALESCE(t.document_number, t.id::TEXT),
                      p.name, p.gstin, t.place_of_supply, i.hsn_sac, i.name,
                      tl.quantity_minor, tl.unit, tl.tax_rate_basis_points,
                      (tl.line_total_minor - tl.tax_minor)::BIGINT,
                      tl.tax_minor, tl.line_total_minor
               FROM transactions AS t
               JOIN transaction_lines AS tl ON tl.transaction_id = t.id
               JOIN items AS i ON i.id = tl.item_id
               LEFT JOIN parties AS p ON p.id = t.party_id
               WHERE t.business_id = $1 AND t.document_type = 'purchase'
                 AND t.status = 'finalized'
               UNION ALL
               SELECT 'purchase_return'::TEXT, t.transaction_date,
                      COALESCE(t.document_number, t.id::TEXT),
                      p.name, p.gstin, t.place_of_supply, i.hsn_sac, i.name,
                      -prl.quantity_minor, tl.unit, tl.tax_rate_basis_points,
                      -prl.subtotal_minor, -prl.tax_minor, -prl.total_minor
               FROM transactions AS t
               JOIN purchase_returns AS pr ON pr.return_transaction_id = t.id
               JOIN purchase_return_lines AS prl ON prl.purchase_return_id = pr.id
               JOIN transaction_lines AS tl ON tl.id = prl.source_line_id
               JOIN items AS i ON i.id = prl.item_id
               LEFT JOIN parties AS p ON p.id = t.party_id
               WHERE t.business_id = $1 AND t.status = 'finalized'
           )
           SELECT document_type, transaction_date, document_number,
                  party_name, party_gstin, place_of_supply, hsn_sac, item_name,
                  quantity_minor, unit, tax_rate_basis_points, taxable_minor,
                  tax_minor, total_minor
           FROM register_lines
           WHERE (($2 AND document_type IN ('invoice', 'sales_return'))
               OR (NOT $2 AND document_type IN ('purchase', 'purchase_return')))
             AND transaction_date BETWEEN $3 AND $4
           ORDER BY transaction_date, document_number, item_name"#,
    )
    .bind(business_id)
    .bind(is_sales)
    .bind(params.from)
    .bind(params.to)
    .fetch_all(db)
    .await
    .map_err(database_error)?;

    let mut csv = String::from(
        "document_type,date,document_number,party_name,party_gstin,place_of_supply,hsn_sac,item_name,quantity_minor,unit,tax_rate_basis_points,taxable_minor,aggregate_tax_minor_not_split_by_component,total_minor\n",
    );
    for row in rows {
        let values = [
            row.document_type,
            row.transaction_date.to_string(),
            row.document_number,
            row.party_name.unwrap_or_default(),
            row.party_gstin.unwrap_or_default(),
            row.place_of_supply.unwrap_or_default(),
            row.hsn_sac.unwrap_or_default(),
            row.item_name,
            row.quantity_minor.to_string(),
            row.unit,
            row.tax_rate_basis_points.to_string(),
            row.taxable_minor.to_string(),
            row.tax_minor.to_string(),
            row.total_minor.to_string(),
        ];
        csv.push_str(
            &values
                .iter()
                .map(|value| csv_escape(value))
                .collect::<Vec<_>>()
                .join(","),
        );
        csv.push('\n');
    }

    let mut response = csv.into_response();
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/csv; charset=utf-8"),
    );
    response.headers_mut().insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_static(if is_sales {
            "attachment; filename=\"gst-sales-register.csv\""
        } else {
            "attachment; filename=\"gst-purchase-register.csv\""
        }),
    );
    Ok(response)
}

fn service_unavailable() -> (StatusCode, Json<serde_json::Value>) {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(serde_json::json!({
            "error": "PostgreSQL is unavailable",
            "hint": "Start PostgreSQL and set DATABASE_URL"
        })),
    )
}

fn database_error(error: sqlx::Error) -> (StatusCode, Json<serde_json::Value>) {
    tracing::error!(error = %error, "database request failed");
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(serde_json::json!({"error": "Database operation failed"})),
    )
}

#[tokio::main]
async fn main() {
    for path in [".env.local", ".env"] {
        if Path::new(path).is_file() {
            dotenvy::from_filename(path)
                .unwrap_or_else(|error| panic!("failed to load {path}: {error}"));
        }
    }
    let jwt_secret = std::env::var("JWT_SECRET")
        .expect("JWT_SECRET must be configured before starting BillBook API");
    if jwt_secret.len() < 32 {
        panic!("JWT_SECRET must be at least 32 bytes");
    }
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "billbook_api=debug,tower_http=debug".into()),
        )
        .init();

    let (db, db_error) = if let Ok(database_url) = std::env::var("DATABASE_URL") {
        let database_url = normalize_postgres_url(&database_url);
        match PgPoolOptions::new()
            .max_connections(10)
            .acquire_timeout(Duration::from_secs(3))
            .connect(&database_url)
            .await
        {
            Ok(pool) => {
                sqlx::migrate!("./migrations")
                    .run(&pool)
                    .await
                    .unwrap_or_else(|error| panic!("database migrations failed: {error}"));
                tracing::info!("database migrations verified");
                (Some(pool), None)
            }
            Err(error) => {
                tracing::warn!(error = %error, "PostgreSQL unavailable; database routes disabled");
                (None, Some(format!("connection: {error}")))
            }
        }
    } else {
        tracing::warn!("DATABASE_URL is not set; database routes disabled");
        (None, Some("DATABASE_URL is not set".to_owned()))
    };

    let state = Arc::new(AppState { db, db_error });

    let is_production = std::env::var("BILLBOOK_ENV")
        .is_ok_and(|environment| environment.eq_ignore_ascii_case("production"));
    let mut allowed_origins = Vec::new();
    if !is_production {
        allowed_origins.extend([
            "http://localhost:5173".parse::<HeaderValue>().unwrap(),
            "http://127.0.0.1:5173".parse::<HeaderValue>().unwrap(),
        ]);
    }
    if let Ok(configured_origins) = std::env::var("CORS_ALLOWED_ORIGINS") {
        allowed_origins.extend(
            configured_origins
                .split(',')
                .map(str::trim)
                .filter(|origin| !origin.is_empty())
                .map(|origin| {
                    origin
                        .parse::<HeaderValue>()
                        .unwrap_or_else(|error| panic!("invalid CORS origin {origin}: {error}"))
                }),
        );
    }
    let cors = CorsLayer::new()
        .allow_origin(AllowOrigin::list(allowed_origins))
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PUT,
            Method::PATCH,
            Method::DELETE,
        ])
        .allow_headers(tower_http::cors::Any);

    let app = Router::new()
        .route("/healthz", get(health))
        .route("/api/v1/health", get(health))
        .route("/api/v1/health/database", get(database_health))
        .route("/api/v1/auth/signup", post(signup))
        .route("/api/v1/auth/login", post(login))
        .route("/api/v1/auth/refresh", post(refresh))
        .route("/api/v1/businesses", post(create_business))
        .route("/api/v1/parties", get(list_parties).post(create_party))
        .route("/api/v1/parties/{party_id}/ledger", get(party_ledger))
        .route("/api/v1/items", get(list_items).post(create_item))
        .route("/api/v1/inventory", get(list_inventory))
        .route("/api/v1/accounts", get(list_accounts))
        .route("/api/v1/invoices/finalize", post(finalize_invoice))
        .route("/api/v1/purchases/finalize", post(finalize_purchase))
        .route(
            "/api/v1/purchases/{purchase_id}/returnable-lines",
            get(list_purchase_returnable_lines),
        )
        .route("/api/v1/purchases/returns", post(create_purchase_return))
        .route(
            "/api/v1/invoices/{invoice_id}/returnable-lines",
            get(list_sales_returnable_lines),
        )
        .route("/api/v1/invoices/returns", post(create_sales_return))
        .route("/api/v1/transactions", get(list_transactions))
        .route("/api/v1/payments", post(create_payment))
        .route("/api/v1/expenses", get(list_expenses).post(create_expense))
        .route("/api/v1/reports/summary", get(report_summary))
        .route("/api/v1/reports/trial-balance", get(trial_balance))
        .route(
            "/api/v1/reports/financial-statements",
            get(financial_statements),
        )
        .route("/api/v1/reports/gst-register.csv", get(gst_register_csv))
        .merge(SwaggerUi::new("/docs").url("/openapi.json", ApiDoc::openapi()))
        .with_state(state)
        .layer(DefaultBodyLimit::max(1024 * 1024))
        .layer(cors)
        .layer(TraceLayer::new_for_http());

    let address = std::env::var("API_ADDRESS").unwrap_or_else(|_| "0.0.0.0:3000".to_owned());
    let listener = tokio::net::TcpListener::bind(&address)
        .await
        .expect("failed to bind API address");

    tracing::info!(address = %address, "BillBook API listening");
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .expect("API server stopped unexpectedly");
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
}

#[cfg(test)]
mod tests {
    use super::{calculate_invoice_line, proportional_return_amount};

    #[test]
    fn calculates_tax_and_rounds_to_minor_unit() {
        assert_eq!(
            calculate_invoice_line(1_000, 10_000, 500, 1_800),
            Ok((9_500, 1_710, 11_210))
        );
    }

    #[test]
    fn rejects_discount_above_line_value() {
        assert_eq!(
            calculate_invoice_line(1_000, 10_000, 10_001, 0),
            Err("Line discount cannot exceed the line amount")
        );
    }

    #[test]
    fn rejects_overflowing_quantities() {
        assert_eq!(
            calculate_invoice_line(i64::MAX, 2, 0, 0),
            Err("Line amount exceeds the supported range")
        );
    }

    #[test]
    fn allocates_fractional_return_rounding_without_losing_minor_units() {
        let first = proportional_return_amount(10, 0, 3, 0, 1).unwrap();
        let second = proportional_return_amount(10, first, 3, 1, 1).unwrap();
        let final_return = proportional_return_amount(10, first + second, 3, 2, 1).unwrap();
        assert_eq!([first, second, final_return], [3, 3, 4]);
    }

    #[test]
    fn rejects_return_quantity_beyond_remaining_source_quantity() {
        assert_eq!(
            proportional_return_amount(10, 4, 3, 2, 2),
            Err("Return quantity or value is outside the source line")
        );
    }
}
