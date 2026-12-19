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
    error::{ApiError, AppState, bad_request, database_error, service_unavailable},
    helpers::{csv_escape, format_minor_decimal},
};

#[derive(Serialize, ToSchema, sqlx::FromRow)]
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
    party_name: Option<String>,
    transaction_date: chrono::NaiveDate,
    document_number: String,
    subtotal_minor: i64,
    cgst_minor: i64,
    sgst_minor: i64,
    igst_minor: i64,
    grand_total_minor: i64,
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
    let member = verified_business_member(db, &headers).await?;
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
    .bind(member.business_id)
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
pub async fn trial_balance(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<Vec<TrialBalanceRow>>, ApiError> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let member = verified_business_member(db, &headers).await?;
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
    let member = verified_business_member(db, &headers).await?;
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
    let member = verified_business_member(db, &headers).await?;

    if !(2000..=2100).contains(&params.year) {
        return Err(bad_request("Year must be between 2000 and 2100"));
    }

    let (from, to, filename) = match params.period.as_str() {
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
            (
                start,
                end,
                format!("invoice-summary-{}-{month:02}.csv", params.year),
            )
        }
        "yearly" => {
            let start = chrono::NaiveDate::from_ymd_opt(params.year, 1, 1)
                .ok_or_else(|| bad_request("Invalid year"))?;
            let end = chrono::NaiveDate::from_ymd_opt(params.year, 12, 31)
                .ok_or_else(|| bad_request("Invalid year"))?;
            (start, end, format!("invoice-summary-{}.csv", params.year))
        }
        _ => {
            return Err(bad_request("Period must be 'monthly' or 'yearly'"));
        }
    };

    let rows = sqlx::query_as::<_, SalesSummaryRow>(
        r#"SELECT p.name AS party_name,
                  t.transaction_date,
                  COALESCE(t.document_number, t.id::TEXT) AS document_number,
                  t.subtotal_minor,
                  t.cgst_minor,
                  t.sgst_minor,
                  t.igst_minor,
                  t.grand_total_minor
           FROM transactions AS t
           LEFT JOIN parties AS p
               ON p.id = t.party_id AND p.business_id = t.business_id
           WHERE t.business_id = $1
             AND t.document_type = 'invoice'
             AND t.status = 'finalized'
             AND t.transaction_date BETWEEN $2 AND $3
           ORDER BY t.transaction_date ASC, t.document_number ASC"#,
    )
    .bind(member.business_id)
    .bind(from)
    .bind(to)
    .fetch_all(db)
    .await
    .map_err(database_error)?;

    let mut csv = String::from(
        "Sequence No,Name,Invoice Date,Invoice Number,Amount,CGST,IGST,SGST,Total Amount\n",
    );
    let mut sum_amt = 0_i64;
    let mut sum_cgst = 0_i64;
    let mut sum_igst = 0_i64;
    let mut sum_sgst = 0_i64;
    let mut sum_total = 0_i64;

    for (idx, row) in rows.iter().enumerate() {
        sum_amt += row.subtotal_minor;
        sum_cgst += row.cgst_minor;
        sum_igst += row.igst_minor;
        sum_sgst += row.sgst_minor;
        sum_total += row.grand_total_minor;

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
    let member = verified_business_member(db, &headers).await?;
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
