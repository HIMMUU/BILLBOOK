use std::sync::Arc;

use axum::{
    Json,
    extract::{Query, State},
    http::{HeaderMap, HeaderValue, header},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    auth::verified_business_member,
    error::{ApiError, AppState, bad_request, database_error, internal_error, service_unavailable},
    helpers::{csv_escape, format_minor_decimal},
    pdf::{
        InvoiceStyle, PdfBankDetails, PdfParty, PdfSummary, PdfSummaryRow, format_address_json,
        render_summary_pdf,
    },
};

#[derive(Serialize, Deserialize, ToSchema, sqlx::FromRow)]
pub struct ReportSummary {
    pub sales_today_minor: i64,
    pub sales_month_minor: i64,
    pub purchases_month_minor: i64,
    pub expenses_month_minor: i64,
    pub receivables_minor: i64,
    pub payables_minor: i64,
    pub output_tax_month_minor: i64,
    pub input_tax_month_minor: i64,
    pub low_stock_items: i64,
}

#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct TrialBalanceRow {
    pub account_id: Uuid,
    pub code: String,
    pub name: String,
    pub account_type: String,
    pub debit_minor: i64,
    pub credit_minor: i64,
    pub balance_minor: i64,
}

#[derive(Deserialize)]
pub struct ReportDateRange {
    pub from: chrono::NaiveDate,
    pub to: chrono::NaiveDate,
    pub as_of: chrono::NaiveDate,
}

#[derive(Serialize, ToSchema)]
pub struct StatementLine {
    pub code: String,
    pub name: String,
    pub balance_minor: i64,
}

#[derive(Serialize, ToSchema)]
pub struct FinancialStatements {
    pub from: chrono::NaiveDate,
    pub to: chrono::NaiveDate,
    pub as_of: chrono::NaiveDate,
    pub income: Vec<StatementLine>,
    pub expenses: Vec<StatementLine>,
    pub total_income_minor: i64,
    pub total_expenses_minor: i64,
    pub net_profit_minor: i64,
    pub assets: Vec<StatementLine>,
    pub liabilities: Vec<StatementLine>,
    pub equity: Vec<StatementLine>,
    pub retained_earnings_minor: i64,
    pub total_assets_minor: i64,
    pub total_liabilities_minor: i64,
    pub total_equity_minor: i64,
    pub balance_difference_minor: i64,
    pub uncosted_invoice_count: i64,
    pub uncosted_invoice_count_as_of: i64,
}

#[derive(Deserialize)]
pub struct GstRegisterParams {
    pub register: String,
    pub from: chrono::NaiveDate,
    pub to: chrono::NaiveDate,
}

#[derive(Deserialize)]
pub struct SalesSummaryParams {
    /// "monthly" or "yearly"
    pub period: String,
    pub year: i32,
    #[serde(default)]
    pub month: Option<u32>,
}

#[derive(sqlx::FromRow)]
struct SalesSummaryRow {
    id: Uuid,
    party_name: Option<String>,
    transaction_date: chrono::NaiveDate,
    due_date: Option<chrono::NaiveDate>,
    document_number: String,
    subtotal_minor: i64,
    cgst_minor: i64,
    sgst_minor: i64,
    igst_minor: i64,
    grand_total_minor: i64,
    amount_paid_minor: i64,
    amount_returned_minor: i64,
}

#[derive(Serialize, ToSchema)]
pub struct SalesSummaryEntry {
    pub sequence: usize,
    pub id: Uuid,
    pub customer_name: String,
    pub invoice_date: chrono::NaiveDate,
    pub invoice_number: String,
    pub amount_minor: i64,
    pub cgst_minor: i64,
    pub igst_minor: i64,
    pub sgst_minor: i64,
    pub total_minor: i64,
    pub paid_minor: i64,
    pub balance_minor: i64,
    pub payment_status: String,
}

#[derive(Serialize, ToSchema)]
pub struct SalesSummaryReport {
    pub title: String,
    pub period_label: String,
    pub rows: Vec<SalesSummaryEntry>,
    pub total_amount_minor: i64,
    pub total_cgst_minor: i64,
    pub total_igst_minor: i64,
    pub total_sgst_minor: i64,
    pub total_grand_minor: i64,
    pub total_paid_minor: i64,
    pub total_balance_minor: i64,
}

#[derive(sqlx::FromRow)]
struct SummaryBusinessRow {
    name: String,
    phone: Option<String>,
    email: Option<String>,
    gstin: Option<String>,
    address: Option<serde_json::Value>,
    logo_data_url: Option<String>,
    stamp_signature_data_url: Option<String>,
    bank_account_name: Option<String>,
    bank_name: Option<String>,
    bank_account_number: Option<String>,
    bank_ifsc: Option<String>,
    bank_branch: Option<String>,
    invoice_style: serde_json::Value,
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
    cgst_minor: i64,
    sgst_minor: i64,
    igst_minor: i64,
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

#[utoipa::path(
    get,
    path = "/api/v1/reports/summary",
    responses((status = 200, description = "Monthly financial and tax summary", body = ReportSummary))
)]
pub async fn report_summary(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<ReportSummary>, ApiError> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let member = verified_business_member(db, &state, &headers).await?;
    if let Some(cached) = state
        .cache
        .get_json::<ReportSummary>(member.business_id, "report_summary")
    {
        return Ok(Json(cached));
    }
    let summary = sqlx::query_as::<_, ReportSummary>(
        r#"WITH bounds AS (
               SELECT
                   (NOW() AT TIME ZONE 'Asia/Kolkata')::DATE AS today,
                   date_trunc('month', NOW() AT TIME ZONE 'Asia/Kolkata')::DATE AS month_start
           ),
           tx_agg AS (
               SELECT
                   COALESCE(SUM(
                       CASE WHEN t.document_type = 'invoice'
                            THEN t.grand_total_minor ELSE -t.grand_total_minor END
                   ) FILTER (
                       WHERE t.document_type IN ('invoice', 'sales_return')
                         AND t.transaction_date = b.today
                   ), 0)::BIGINT AS sales_today_minor,
                   COALESCE(SUM(
                       CASE WHEN t.document_type = 'invoice'
                            THEN t.grand_total_minor ELSE -t.grand_total_minor END
                   ) FILTER (
                       WHERE t.document_type IN ('invoice', 'sales_return')
                         AND t.transaction_date >= b.month_start
                   ), 0)::BIGINT AS sales_month_minor,
                   COALESCE(SUM(
                       CASE WHEN t.document_type = 'purchase'
                            THEN t.grand_total_minor ELSE -t.grand_total_minor END
                   ) FILTER (
                       WHERE t.document_type IN ('purchase', 'purchase_return')
                         AND t.transaction_date >= b.month_start
                   ), 0)::BIGINT AS purchases_month_minor,
                   COALESCE(SUM(GREATEST(
                       t.grand_total_minor - t.amount_paid_minor - t.amount_returned_minor, 0
                   )) FILTER (
                       WHERE t.document_type = 'invoice'
                   ), 0)::BIGINT AS receivables_minor,
                   COALESCE(SUM(GREATEST(
                       t.grand_total_minor - t.amount_paid_minor - t.amount_returned_minor, 0
                   )) FILTER (
                       WHERE t.document_type = 'purchase'
                   ), 0)::BIGINT AS payables_minor,
                   COALESCE(SUM(
                       CASE WHEN t.document_type = 'invoice' THEN t.tax_minor ELSE -t.tax_minor END
                   ) FILTER (
                       WHERE t.document_type IN ('invoice', 'sales_return')
                         AND t.transaction_date >= b.month_start
                   ), 0)::BIGINT AS output_tax_month_minor,
                   COALESCE(SUM(
                       CASE WHEN t.document_type = 'purchase' THEN t.tax_minor ELSE -t.tax_minor END
                   ) FILTER (
                       WHERE t.document_type IN ('purchase', 'purchase_return')
                         AND t.transaction_date >= b.month_start
                   ), 0)::BIGINT AS input_tax_month_minor
               FROM transactions AS t
               CROSS JOIN bounds AS b
               WHERE t.business_id = $1
                 AND t.status = 'finalized'
           )
           SELECT
               tx_agg.sales_today_minor,
               tx_agg.sales_month_minor,
               tx_agg.purchases_month_minor,
               COALESCE((
                   SELECT SUM(amount_minor) FROM expenses, bounds
                   WHERE business_id = $1
                     AND expense_date >= bounds.month_start
               ), 0)::BIGINT AS expenses_month_minor,
               tx_agg.receivables_minor,
               tx_agg.payables_minor,
               tx_agg.output_tax_month_minor,
               tx_agg.input_tax_month_minor,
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
               ) AS low_stock_items
           FROM tx_agg"#,
    )
    .bind(member.business_id)
    .fetch_one(db)
    .await
    .map_err(database_error)?;
    state
        .cache
        .set_json(member.business_id, "report_summary", &summary);
    Ok(Json(summary))
}

#[utoipa::path(
    get,
    path = "/api/v1/reports/trial-balance",
    responses((status = 200, description = "Account balances for the business", body = [TrialBalanceRow]))
)]
pub async fn trial_balance(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<Vec<TrialBalanceRow>>, ApiError> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let member = verified_business_member(db, &state, &headers).await?;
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
    .bind(member.business_id)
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
pub async fn financial_statements(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(range): Query<ReportDateRange>,
) -> Result<Json<FinancialStatements>, ApiError> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let member = verified_business_member(db, &state, &headers).await?;
    if range.from > range.to {
        return Err(bad_request("'from' must be on or before 'to'"));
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
    .bind(member.business_id)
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
    .bind(member.business_id)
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

fn resolve_summary_period(
    params: &SalesSummaryParams,
) -> Result<(chrono::NaiveDate, chrono::NaiveDate, String, String, String), ApiError> {
    if !(2000..=2100).contains(&params.year) {
        return Err(bad_request("Year must be between 2000 and 2100"));
    }
    match params.period.as_str() {
        "monthly" => {
            let month = params
                .month
                .ok_or_else(|| bad_request("Month (1-12) is required for monthly summary"))?;
            if !(1..=12).contains(&month) {
                return Err(bad_request("Month must be between 1 and 12"));
            }
            let start = chrono::NaiveDate::from_ymd_opt(params.year, month, 1)
                .ok_or_else(|| bad_request("Invalid year/month"))?;
            let (next_year, next_month) = if month == 12 {
                (params.year + 1, 1)
            } else {
                (params.year, month + 1)
            };
            let end = chrono::NaiveDate::from_ymd_opt(next_year, next_month, 1)
                .and_then(|d| d.pred_opt())
                .ok_or_else(|| bad_request("Invalid date range"))?;
            Ok((
                start,
                end,
                format!("invoice-summary-{}-{month:02}", params.year),
                "MONTHLY INVOICE SUMMARY".to_owned(),
                format!("Period: {}-{month:02} ({start} to {end})", params.year),
            ))
        }
        "yearly" => {
            let start = chrono::NaiveDate::from_ymd_opt(params.year, 1, 1)
                .ok_or_else(|| bad_request("Invalid year"))?;
            let end = chrono::NaiveDate::from_ymd_opt(params.year, 12, 31)
                .ok_or_else(|| bad_request("Invalid year"))?;
            Ok((
                start,
                end,
                format!("invoice-summary-{}", params.year),
                "YEARLY INVOICE SUMMARY".to_owned(),
                format!("Period: {} ({start} to {end})", params.year),
            ))
        }
        _ => Err(bad_request("Period must be 'monthly' or 'yearly'")),
    }
}

fn derive_invoice_payment_status(row: &SalesSummaryRow) -> String {
    if row.amount_returned_minor >= row.grand_total_minor - row.amount_paid_minor {
        if row.amount_returned_minor > 0 {
            "settled".to_owned()
        } else {
            "paid".to_owned()
        }
    } else if row.amount_paid_minor > 0 || row.amount_returned_minor > 0 {
        "partial".to_owned()
    } else if row
        .due_date
        .is_some_and(|d| d < chrono::Utc::now().date_naive())
    {
        "overdue".to_owned()
    } else {
        "unpaid".to_owned()
    }
}

async fn fetch_sales_summary_rows(
    db: &sqlx::PgPool,
    business_id: Uuid,
    from: chrono::NaiveDate,
    to: chrono::NaiveDate,
) -> Result<Vec<SalesSummaryRow>, ApiError> {
    sqlx::query_as::<_, SalesSummaryRow>(
        r#"SELECT t.id,
                  p.name AS party_name,
                  t.transaction_date,
                  t.due_date,
                  COALESCE(t.document_number, t.id::TEXT) AS document_number,
                  t.subtotal_minor,
                  t.cgst_minor,
                  t.sgst_minor,
                  t.igst_minor,
                  t.grand_total_minor,
                  t.amount_paid_minor,
                  t.amount_returned_minor
           FROM transactions AS t
           LEFT JOIN parties AS p
               ON p.id = t.party_id AND p.business_id = t.business_id
           WHERE t.business_id = $1
             AND t.document_type = 'invoice'
             AND t.status = 'finalized'
             AND t.transaction_date BETWEEN $2 AND $3
           ORDER BY t.transaction_date ASC, t.document_number ASC"#,
    )
    .bind(business_id)
    .bind(from)
    .bind(to)
    .fetch_all(db)
    .await
    .map_err(database_error)
}

#[utoipa::path(
    get,
    path = "/api/v1/reports/sales-summary",
    params(
        ("period" = String, Query, description = "monthly or yearly"),
        ("year" = i32, Query, description = "Calendar year, e.g. 2026"),
        ("month" = Option<u32>, Query, description = "Month (1-12) when period=monthly")
    ),
    responses((status = 200, description = "Monthly or yearly invoice summary JSON", body = SalesSummaryReport))
)]
pub async fn sales_summary_json(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(params): Query<SalesSummaryParams>,
) -> Result<Json<SalesSummaryReport>, ApiError> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let member = verified_business_member(db, &state, &headers).await?;
    let (from, to, _base, title, period_label) = resolve_summary_period(&params)?;
    let raw_rows = fetch_sales_summary_rows(db, member.business_id, from, to).await?;

    let mut total_amount_minor = 0_i64;
    let mut total_cgst_minor = 0_i64;
    let mut total_igst_minor = 0_i64;
    let mut total_sgst_minor = 0_i64;
    let mut total_grand_minor = 0_i64;
    let mut total_paid_minor = 0_i64;
    let mut total_balance_minor = 0_i64;
    let mut rows = Vec::with_capacity(raw_rows.len());

    for (idx, row) in raw_rows.iter().enumerate() {
        let balance_minor = (row.grand_total_minor - row.amount_paid_minor - row.amount_returned_minor).max(0);
        total_amount_minor += row.subtotal_minor;
        total_cgst_minor += row.cgst_minor;
        total_igst_minor += row.igst_minor;
        total_sgst_minor += row.sgst_minor;
        total_grand_minor += row.grand_total_minor;
        total_paid_minor += row.amount_paid_minor;
        total_balance_minor += balance_minor;

        rows.push(SalesSummaryEntry {
            sequence: idx + 1,
            id: row.id,
            customer_name: row
                .party_name
                .clone()
                .unwrap_or_else(|| "Walk-in Customer".to_owned()),
            invoice_date: row.transaction_date,
            invoice_number: row.document_number.clone(),
            amount_minor: row.subtotal_minor,
            cgst_minor: row.cgst_minor,
            igst_minor: row.igst_minor,
            sgst_minor: row.sgst_minor,
            total_minor: row.grand_total_minor,
            paid_minor: row.amount_paid_minor,
            balance_minor,
            payment_status: derive_invoice_payment_status(row),
        });
    }

    Ok(Json(SalesSummaryReport {
        title,
        period_label,
        rows,
        total_amount_minor,
        total_cgst_minor,
        total_igst_minor,
        total_sgst_minor,
        total_grand_minor,
        total_paid_minor,
        total_balance_minor,
    }))
}

#[utoipa::path(
    get,
    path = "/api/v1/reports/sales-summary.pdf",
    params(
        ("period" = String, Query, description = "monthly or yearly"),
        ("year" = i32, Query, description = "Calendar year, e.g. 2026"),
        ("month" = Option<u32>, Query, description = "Month (1-12) when period=monthly")
    ),
    responses((status = 200, description = "Monthly or yearly invoice summary PDF with branding and stamp/signature"))
)]
pub async fn sales_summary_pdf(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(params): Query<SalesSummaryParams>,
) -> Result<Response, ApiError> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let member = verified_business_member(db, &state, &headers).await?;
    let (from, to, base_name, title, period_label) = resolve_summary_period(&params)?;
    let raw_rows = fetch_sales_summary_rows(db, member.business_id, from, to).await?;

    let biz = sqlx::query_as::<_, SummaryBusinessRow>(
        r#"SELECT name, phone, email, gstin, address,
                  logo_data_url, stamp_signature_data_url,
                  bank_account_name, bank_name, bank_account_number,
                  bank_ifsc, bank_branch, invoice_style
           FROM businesses
           WHERE id = $1"#,
    )
    .bind(member.business_id)
    .fetch_one(db)
    .await
    .map_err(database_error)?;

    let pdf_rows = raw_rows
        .iter()
        .enumerate()
        .map(|(idx, row)| PdfSummaryRow {
            sequence: idx + 1,
            customer_name: row
                .party_name
                .clone()
                .unwrap_or_else(|| "Walk-in".to_owned()),
            invoice_date: row.transaction_date.to_string(),
            invoice_number: row.document_number.clone(),
            amount_minor: row.subtotal_minor,
            cgst_minor: row.cgst_minor,
            igst_minor: row.igst_minor,
            sgst_minor: row.sgst_minor,
            total_minor: row.grand_total_minor,
            paid_minor: row.amount_paid_minor,
            balance_minor: (row.grand_total_minor - row.amount_paid_minor - row.amount_returned_minor).max(0),
            payment_status: derive_invoice_payment_status(row),
        })
        .collect();

    let summary = PdfSummary {
        title,
        period_label,
        seller: PdfParty {
            name: biz.name,
            contact_name: None,
            address_lines: format_address_json(biz.address.as_ref()),
            phone: biz.phone,
            email: biz.email,
            gstin: biz.gstin,
        },
        bank_details: PdfBankDetails {
            account_name: biz.bank_account_name,
            bank_name: biz.bank_name,
            account_number: biz.bank_account_number,
            ifsc: biz.bank_ifsc,
            branch: biz.bank_branch,
        },
        logo_data_url: biz.logo_data_url,
        stamp_signature_data_url: biz.stamp_signature_data_url,
        rows: pdf_rows,
        style: InvoiceStyle::from_json(Some(&biz.invoice_style)),
    };

    let _pdf_permit = state.pdf_semaphore.clone().try_acquire_owned().map_err(|_| {
        state.metrics.record_load_shed();
        (
            axum::http::StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({
                "error": "PDF renderer is busy. Please retry in a second."
            })),
        )
    })?;
    let render_started = std::time::Instant::now();
    let bytes = tokio::task::spawn_blocking(move || render_summary_pdf(&summary))
        .await
        .map_err(|_| internal_error("Failed to generate summary PDF"))?;
    state
        .metrics
        .record_pdf_render(render_started.elapsed().as_millis() as u64);
    let mut response = bytes.into_response();
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/pdf"),
    );
    if let Ok(disp) = HeaderValue::from_str(&format!("attachment; filename=\"{base_name}.pdf\"")) {
        response.headers_mut().insert(header::CONTENT_DISPOSITION, disp);
    }
    Ok(response)
}

#[utoipa::path(
    get,
    path = "/api/v1/reports/sales-summary.csv",
    params(
        ("period" = String, Query, description = "monthly or yearly"),
        ("year" = i32, Query, description = "Calendar year, e.g. 2026"),
        ("month" = Option<u32>, Query, description = "Month (1-12) when period=monthly")
    ),
    responses((status = 200, description = "Monthly or yearly invoice summary CSV"))
)]
pub async fn sales_summary_csv(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(params): Query<SalesSummaryParams>,
) -> Result<Response, ApiError> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let member = verified_business_member(db, &state, &headers).await?;
    let (from, to, base_name, _title, _label) = resolve_summary_period(&params)?;
    let filename = format!("{base_name}.csv");
    let rows = fetch_sales_summary_rows(db, member.business_id, from, to).await?;

    let mut csv = String::from(
        "Sequence No,Name,Invoice Date,Invoice Number,Amount,CGST,IGST,SGST,Total Amount,Paid,Balance,Status\n",
    );
    let mut sum_amt = 0_i64;
    let mut sum_cgst = 0_i64;
    let mut sum_igst = 0_i64;
    let mut sum_sgst = 0_i64;
    let mut sum_total = 0_i64;
    let mut sum_paid = 0_i64;
    let mut sum_balance = 0_i64;

    for (idx, row) in rows.iter().enumerate() {
        let balance_minor = (row.grand_total_minor - row.amount_paid_minor - row.amount_returned_minor).max(0);
        sum_amt += row.subtotal_minor;
        sum_cgst += row.cgst_minor;
        sum_igst += row.igst_minor;
        sum_sgst += row.sgst_minor;
        sum_total += row.grand_total_minor;
        sum_paid += row.amount_paid_minor;
        sum_balance += balance_minor;

        let values = [
            (idx + 1).to_string(),
            row.party_name.clone().unwrap_or_else(|| "Walk-in Customer".to_owned()),
            row.transaction_date.to_string(),
            row.document_number.clone(),
            format_minor_decimal(row.subtotal_minor),
            format_minor_decimal(row.cgst_minor),
            format_minor_decimal(row.igst_minor),
            format_minor_decimal(row.sgst_minor),
            format_minor_decimal(row.grand_total_minor),
            format_minor_decimal(row.amount_paid_minor),
            format_minor_decimal(balance_minor),
            derive_invoice_payment_status(row),
        ];
        csv.push_str(
            &values
                .iter()
                .map(|v| csv_escape(v))
                .collect::<Vec<_>>()
                .join(","),
        );
        csv.push('\n');
    }

    if !rows.is_empty() {
        let totals = [
            String::new(),
            "TOTAL".to_owned(),
            String::new(),
            format!("{} invoice(s)", rows.len()),
            format_minor_decimal(sum_amt),
            format_minor_decimal(sum_cgst),
            format_minor_decimal(sum_igst),
            format_minor_decimal(sum_sgst),
            format_minor_decimal(sum_total),
            format_minor_decimal(sum_paid),
            format_minor_decimal(sum_balance),
            String::new(),
        ];
        csv.push_str(
            &totals
                .iter()
                .map(|v| csv_escape(v))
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
    if let Ok(disp) = HeaderValue::from_str(&format!("attachment; filename=\"{filename}\"")) {
        response.headers_mut().insert(header::CONTENT_DISPOSITION, disp);
    }
    Ok(response)
}

#[utoipa::path(
    get,
    path = "/api/v1/reports/gst-register.csv",
    params(
        ("register" = String, Query, description = "sales or purchases"),
        ("from" = chrono::NaiveDate, Query, description = "Start date inclusive"),
        ("to" = chrono::NaiveDate, Query, description = "End date inclusive")
    ),
    responses((status = 200, description = "GST register CSV with CGST/SGST/IGST split"))
)]
pub async fn gst_register_csv(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(params): Query<GstRegisterParams>,
) -> Result<Response, ApiError> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let member = verified_business_member(db, &state, &headers).await?;
    if params.register != "sales" && params.register != "purchases" {
        return Err(bad_request("Register must be 'sales' or 'purchases'"));
    }
    if params.from > params.to {
        return Err(bad_request("'from' must be on or before 'to'"));
    }
    let is_sales = params.register == "sales";
    let rows = sqlx::query_as::<_, GstRegisterRow>(
        r#"WITH register_lines AS (
               SELECT 'invoice'::TEXT AS document_type, t.transaction_date,
                      COALESCE(t.document_number, t.id::TEXT) AS document_number,
                      p.name AS party_name, p.gstin AS party_gstin,
                      t.place_of_supply,
                      COALESCE(tl.hsn_sac, i.hsn_sac) AS hsn_sac,
                      COALESCE(tl.item_name, i.name, 'Custom Item') AS item_name,
                      tl.quantity_minor, tl.unit, tl.tax_rate_basis_points,
                      (tl.line_total_minor - tl.tax_minor)::BIGINT AS taxable_minor,
                      tl.cgst_minor, tl.sgst_minor, tl.igst_minor,
                      tl.tax_minor, tl.line_total_minor AS total_minor
               FROM transactions AS t
               JOIN transaction_lines AS tl ON tl.transaction_id = t.id
               LEFT JOIN items AS i ON i.id = tl.item_id
               LEFT JOIN parties AS p ON p.id = t.party_id
               WHERE t.business_id = $1 AND t.document_type = 'invoice'
                 AND t.status = 'finalized'
               UNION ALL
               SELECT 'sales_return'::TEXT, t.transaction_date,
                      COALESCE(t.document_number, t.id::TEXT),
                      p.name, p.gstin, t.place_of_supply,
                      COALESCE(tl.hsn_sac, i.hsn_sac),
                      COALESCE(tl.item_name, i.name, 'Item'),
                      -srl.quantity_minor, tl.unit, tl.tax_rate_basis_points,
                      -srl.subtotal_minor,
                      -srl.cgst_minor, -srl.sgst_minor, -srl.igst_minor,
                      -srl.tax_minor, -srl.total_minor
               FROM transactions AS t
               JOIN sales_returns AS sr ON sr.return_transaction_id = t.id
               JOIN sales_return_lines AS srl ON srl.sales_return_id = sr.id
               JOIN transaction_lines AS tl ON tl.id = srl.source_line_id
               LEFT JOIN items AS i ON i.id = srl.item_id
               LEFT JOIN parties AS p ON p.id = t.party_id
               WHERE t.business_id = $1 AND t.status = 'finalized'
               UNION ALL
               SELECT 'purchase'::TEXT, t.transaction_date,
                      COALESCE(t.document_number, t.id::TEXT),
                      p.name, p.gstin, t.place_of_supply,
                      COALESCE(tl.hsn_sac, i.hsn_sac),
                      COALESCE(tl.item_name, i.name, 'Item'),
                      tl.quantity_minor, tl.unit, tl.tax_rate_basis_points,
                      (tl.line_total_minor - tl.tax_minor)::BIGINT,
                      tl.cgst_minor, tl.sgst_minor, tl.igst_minor,
                      tl.tax_minor, tl.line_total_minor
               FROM transactions AS t
               JOIN transaction_lines AS tl ON tl.transaction_id = t.id
               LEFT JOIN items AS i ON i.id = tl.item_id
               LEFT JOIN parties AS p ON p.id = t.party_id
               WHERE t.business_id = $1 AND t.document_type = 'purchase'
                 AND t.status = 'finalized'
               UNION ALL
               SELECT 'purchase_return'::TEXT, t.transaction_date,
                      COALESCE(t.document_number, t.id::TEXT),
                      p.name, p.gstin, t.place_of_supply,
                      COALESCE(tl.hsn_sac, i.hsn_sac),
                      COALESCE(tl.item_name, i.name, 'Item'),
                      -prl.quantity_minor, tl.unit, tl.tax_rate_basis_points,
                      -prl.subtotal_minor,
                      -prl.cgst_minor, -prl.sgst_minor, -prl.igst_minor,
                      -prl.tax_minor, -prl.total_minor
               FROM transactions AS t
               JOIN purchase_returns AS pr ON pr.return_transaction_id = t.id
               JOIN purchase_return_lines AS prl ON prl.purchase_return_id = pr.id
               JOIN transaction_lines AS tl ON tl.id = prl.source_line_id
               LEFT JOIN items AS i ON i.id = prl.item_id
               LEFT JOIN parties AS p ON p.id = t.party_id
               WHERE t.business_id = $1 AND t.status = 'finalized'
           )
           SELECT document_type, transaction_date, document_number,
                  party_name, party_gstin, place_of_supply, hsn_sac, item_name,
                  quantity_minor, unit, tax_rate_basis_points, taxable_minor,
                  cgst_minor, sgst_minor, igst_minor, tax_minor, total_minor
           FROM register_lines
           WHERE (($2 AND document_type IN ('invoice', 'sales_return'))
               OR (NOT $2 AND document_type IN ('purchase', 'purchase_return')))
             AND transaction_date BETWEEN $3 AND $4
           ORDER BY transaction_date, document_number, item_name"#,
    )
    .bind(member.business_id)
    .bind(is_sales)
    .bind(params.from)
    .bind(params.to)
    .fetch_all(db)
    .await
    .map_err(database_error)?;

    let mut csv = String::from(
        "document_type,date,document_number,party_name,party_gstin,place_of_supply,hsn_sac,item_name,quantity_minor,unit,tax_rate_basis_points,taxable_amount,cgst,sgst,igst,total_tax,total_amount\n",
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
            format_minor_decimal(row.taxable_minor),
            format_minor_decimal(row.cgst_minor),
            format_minor_decimal(row.sgst_minor),
            format_minor_decimal(row.igst_minor),
            format_minor_decimal(row.tax_minor),
            format_minor_decimal(row.total_minor),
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
