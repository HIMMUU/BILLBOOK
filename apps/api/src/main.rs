mod auth;
mod businesses;
mod documents;
mod error;
mod expenses;
mod helpers;
mod items;
mod parties;
mod payments;
mod pdf;
mod purchases;
mod quotations;
mod reports;
mod sales;
mod sales_returns;

use std::{path::Path, sync::Arc, time::Duration};

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Request, State},
    http::{HeaderName, HeaderValue, Method, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post, put},
};
use jsonwebtoken::{DecodingKey, EncodingKey};
use serde::Serialize;
use sqlx::postgres::PgPoolOptions;
use tower_http::{
    cors::{AllowOrigin, CorsLayer},
    trace::TraceLayer,
};
use utoipa::{OpenApi, ToSchema};
use utoipa_swagger_ui::SwaggerUi;
use uuid::Uuid;

use crate::error::{ApiError, AppState, AuthRateLimiter, database_error};

#[derive(Clone, Serialize, ToSchema)]
struct HealthResponse {
    status: &'static str,
    service: &'static str,
}

#[derive(OpenApi)]
#[openapi(
    paths(
        health,
        auth::signup,
        auth::login,
        auth::refresh,
        auth::logout,
        businesses::list_businesses,
        businesses::get_business,
        businesses::create_business,
        businesses::update_business,
        businesses::update_invoice_style,
        parties::create_party,
        parties::update_party,
        parties::list_parties,
        parties::party_ledger,
        items::create_item,
        items::update_item,
        items::list_items,
        items::list_inventory,
        items::list_accounts,
        quotations::create_quotation,
        quotations::update_quotation,
        quotations::list_quotations,
        quotations::convert_quotation_to_invoice,
        sales::finalize_invoice,
        sales::update_invoice,
        documents::get_document_detail,
        documents::get_document_pdf,
        purchases::finalize_purchase,
        purchases::list_purchase_returnable_lines,
        purchases::create_purchase_return,
        sales_returns::list_sales_returnable_lines,
        sales_returns::create_sales_return,
        documents::list_transactions,
        payments::create_payment,
        payments::list_payments,
        expenses::create_expense,
        expenses::list_expenses,
        reports::report_summary,
        reports::trial_balance,
        reports::financial_statements,
        reports::sales_summary_json,
        reports::sales_summary_pdf,
        reports::sales_summary_csv,
        reports::gst_register_csv
    ),
    components(schemas(
        HealthResponse,
        businesses::Business,
        businesses::BusinessMembership,
        businesses::BusinessCreate,
        pdf::InvoiceStyle,
        auth::SignupCreate,
        auth::LoginCreate,
        auth::RefreshCreate,
        auth::LogoutCreate,
        auth::AuthResponse,
        parties::Address,
        parties::Party,
        parties::PartyCreate,
        parties::PartyLedgerEntry,
        items::Item,
        items::ItemCreate,
        items::StockSummary,
        items::Account,
        documents::Invoice,
        documents::InvoiceCreate,
        documents::InvoiceLineCreate,
        quotations::ConvertQuotationRequest,
        documents::DocumentBankDetails,
        documents::DocumentPaymentDetail,
        documents::DocumentDetail,
        documents::DocumentLineDetail,
        documents::DocumentPartyDetail,
        purchases::PurchaseCreate,
        purchases::PurchaseReturnLineCreate,
        purchases::PurchaseReturnCreate,
        purchases::PurchaseReturnableLine,
        sales_returns::SalesReturnLineCreate,
        sales_returns::SalesReturnCreate,
        sales_returns::SalesReturnableLine,
        payments::PaymentAllocationCreate,
        payments::PaymentCreate,
        payments::PaymentResponse,
        payments::PaymentSummary,
        expenses::ExpenseCreate,
        expenses::ExpenseResponse,
        reports::ReportSummary,
        reports::TrialBalanceRow,
        reports::FinancialStatements,
        reports::StatementLine,
        reports::SalesSummaryEntry,
        reports::SalesSummaryReport,
        documents::TransactionSummary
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
) -> Result<Json<serde_json::Value>, ApiError> {
    let db = state.db.as_ref().ok_or_else(|| {
        if state.is_production {
            tracing::error!(detail = ?state.db_error, "database health check failed");
            (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(serde_json::json!({
                    "error": "PostgreSQL is unavailable"
                })),
            )
        } else {
            (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(serde_json::json!({
                    "error": "PostgreSQL is unavailable",
                    "detail": state.db_error.as_deref()
                })),
            )
        }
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

async fn api_not_found() -> ApiError {
    crate::error::not_found("API endpoint not found")
}

async fn request_id_middleware(mut request: Request, next: Next) -> Response {
    let header_name = HeaderName::from_static("x-request-id");
    let request_id = request
        .headers()
        .get(&header_name)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty() && value.len() <= 128 && value.is_ascii())
        .map(str::to_owned)
        .unwrap_or_else(|| Uuid::new_v4().to_string());

    if let Ok(value) = HeaderValue::from_str(&request_id) {
        request.headers_mut().insert(header_name.clone(), value);
    }
    let mut response = next.run(request).await;
    if let Ok(value) = HeaderValue::from_str(&request_id) {
        response.headers_mut().insert(header_name, value);
    }
    response
}

async fn security_headers_middleware(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("strict-origin-when-cross-origin"),
    );
    headers.insert(
        HeaderName::from_static("permissions-policy"),
        HeaderValue::from_static("camera=(), microphone=(), geolocation=()"),
    );
    response
}

async fn timeout_middleware(request: Request, next: Next) -> Response {
    match tokio::time::timeout(Duration::from_secs(30), next.run(request)).await {
        Ok(response) => response,
        Err(_) => (
            StatusCode::GATEWAY_TIMEOUT,
            Json(serde_json::json!({ "error": "Request timed out. Please try again." })),
        )
            .into_response(),
    }
}

async fn connect_database_with_retry(database_url: &str) -> (Option<sqlx::PgPool>, Option<String>) {
    let normalized = normalize_postgres_url(database_url);
    let backoffs = [1_u64, 2, 4, 6, 8];
    let mut last_error = String::new();

    for (idx, delay_secs) in backoffs.iter().enumerate() {
        let attempt = idx + 1;
        match PgPoolOptions::new()
            .min_connections(0)
            .max_connections(10)
            .acquire_timeout(Duration::from_secs(10))
            .idle_timeout(Duration::from_secs(300))
            .connect(&normalized)
            .await
        {
            Ok(pool) => match sqlx::migrate!("./migrations").run(&pool).await {
                Ok(()) => {
                    tracing::info!(attempt, "database connected and migrations verified");
                    return (Some(pool), None);
                }
                Err(error) => {
                    last_error = format!("migrations: {error}");
                    tracing::warn!(attempt, error = %error, "database migration attempt failed");
                }
            },
            Err(error) => {
                last_error = format!("connection: {error}");
                tracing::warn!(attempt, error = %error, "PostgreSQL connection attempt failed");
            }
        }
        if attempt < backoffs.len() {
            tokio::time::sleep(Duration::from_secs(*delay_secs)).await;
        }
    }

    tracing::error!(error = %last_error, "PostgreSQL unavailable after retries; database routes disabled");
    (None, Some(last_error))
}

fn spawn_maintenance_task(pool: sqlx::PgPool) {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(6 * 60 * 60));
        // Skip immediate startup tick so cold boot stays lightweight.
        ticker.tick().await;
        loop {
            ticker.tick().await;
            match sqlx::query(
                r#"DELETE FROM refresh_sessions
                   WHERE (revoked_at IS NOT NULL AND revoked_at < NOW() - INTERVAL '30 days')
                      OR expires_at < NOW() - INTERVAL '30 days'"#,
            )
            .execute(&pool)
            .await
            {
                Ok(result) => {
                    tracing::info!(
                        deleted = result.rows_affected(),
                        "pruned stale refresh sessions"
                    );
                }
                Err(error) => {
                    tracing::warn!(error = %error, "failed to prune refresh sessions");
                }
            }
            match sqlx::query(
                r#"DELETE FROM idempotency_records
                   WHERE created_at < NOW() - INTERVAL '14 days'"#,
            )
            .execute(&pool)
            .await
            {
                Ok(result) => {
                    tracing::info!(
                        deleted = result.rows_affected(),
                        "pruned stale idempotency records"
                    );
                }
                Err(error) => {
                    tracing::warn!(error = %error, "failed to prune idempotency records");
                }
            }
        }
    });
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
    let is_production = std::env::var("BILLBOOK_ENV")
        .is_ok_and(|environment| environment.eq_ignore_ascii_case("production"));

    let env_filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| "api=info,billbook_api=debug,tower_http=info".into());
    if is_production {
        tracing_subscriber::fmt()
            .json()
            .with_env_filter(env_filter)
            .init();
    } else {
        tracing_subscriber::fmt().with_env_filter(env_filter).init();
    }

    let (db, db_error) = if let Ok(database_url) = std::env::var("DATABASE_URL") {
        connect_database_with_retry(&database_url).await
    } else {
        tracing::warn!("DATABASE_URL is not set; database routes disabled");
        (None, Some("DATABASE_URL is not set".to_owned()))
    };

    if let Some(pool) = db.as_ref() {
        spawn_maintenance_task(pool.clone());
    }

    let jwt_encoding_key = Arc::new(EncodingKey::from_secret(jwt_secret.as_bytes()));
    let jwt_decoding_key = Arc::new(DecodingKey::from_secret(jwt_secret.as_bytes()));
    let state = Arc::new(AppState {
        db,
        db_error,
        jwt_encoding_key,
        jwt_decoding_key,
        is_production,
        auth_limiter: AuthRateLimiter::new(20, Duration::from_secs(60)),
    });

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
        .allow_headers([
            header::AUTHORIZATION,
            header::CONTENT_TYPE,
            HeaderName::from_static("x-business-id"),
            HeaderName::from_static("idempotency-key"),
            HeaderName::from_static("x-request-id"),
        ])
        .expose_headers([
            header::CONTENT_DISPOSITION,
            HeaderName::from_static("x-request-id"),
        ]);

    let app = Router::new()
        .route("/healthz", get(health))
        .route("/api/v1/health", get(health))
        .route("/api/v1/health/database", get(database_health))
        .route("/api/v1/auth/signup", post(auth::signup))
        .route("/api/v1/auth/login", post(auth::login))
        .route("/api/v1/auth/refresh", post(auth::refresh))
        .route("/api/v1/auth/logout", post(auth::logout))
        .route(
            "/api/v1/businesses",
            get(businesses::list_businesses).post(businesses::create_business),
        )
        .route(
            "/api/v1/businesses/{business_id}",
            get(businesses::get_business).put(businesses::update_business),
        )
        .route(
            "/api/v1/businesses/{business_id}/invoice-style",
            put(businesses::update_invoice_style),
        )
        .route(
            "/api/v1/parties",
            get(parties::list_parties).post(parties::create_party),
        )
        .route("/api/v1/parties/{party_id}", put(parties::update_party))
        .route("/api/v1/parties/{party_id}/ledger", get(parties::party_ledger))
        .route("/api/v1/items", get(items::list_items).post(items::create_item))
        .route("/api/v1/items/{item_id}", put(items::update_item))
        .route("/api/v1/inventory", get(items::list_inventory))
        .route("/api/v1/accounts", get(items::list_accounts))
        .route(
            "/api/v1/quotations",
            get(quotations::list_quotations).post(quotations::create_quotation),
        )
        .route(
            "/api/v1/quotations/{quotation_id}",
            put(quotations::update_quotation),
        )
        .route(
            "/api/v1/quotations/{quotation_id}/convert",
            post(quotations::convert_quotation_to_invoice),
        )
        .route(
            "/api/v1/documents/{document_id}",
            get(documents::get_document_detail),
        )
        .route(
            "/api/v1/documents/{document_id}/pdf",
            get(documents::get_document_pdf),
        )
        .route("/api/v1/invoices/finalize", post(sales::finalize_invoice))
        .route("/api/v1/invoices/{invoice_id}", put(sales::update_invoice))
        .route("/api/v1/purchases/finalize", post(purchases::finalize_purchase))
        .route(
            "/api/v1/purchases/{purchase_id}/returnable-lines",
            get(purchases::list_purchase_returnable_lines),
        )
        .route("/api/v1/purchases/returns", post(purchases::create_purchase_return))
        .route(
            "/api/v1/invoices/{invoice_id}/returnable-lines",
            get(sales_returns::list_sales_returnable_lines),
        )
        .route(
            "/api/v1/invoices/returns",
            post(sales_returns::create_sales_return),
        )
        .route("/api/v1/transactions", get(documents::list_transactions))
        .route(
            "/api/v1/payments",
            get(payments::list_payments).post(payments::create_payment),
        )
        .route(
            "/api/v1/expenses",
            get(expenses::list_expenses).post(expenses::create_expense),
        )
        .route("/api/v1/reports/summary", get(reports::report_summary))
        .route("/api/v1/reports/trial-balance", get(reports::trial_balance))
        .route(
            "/api/v1/reports/financial-statements",
            get(reports::financial_statements),
        )
        .route("/api/v1/reports/sales-summary", get(reports::sales_summary_json))
        .route("/api/v1/reports/sales-summary.pdf", get(reports::sales_summary_pdf))
        .route("/api/v1/reports/sales-summary.csv", get(reports::sales_summary_csv))
        .route("/api/v1/reports/gst-register.csv", get(reports::gst_register_csv))
        .merge(SwaggerUi::new("/docs").url("/openapi.json", ApiDoc::openapi()))
        .fallback(api_not_found)
        .with_state(state)
        .layer(DefaultBodyLimit::max(2 * 1024 * 1024))
        .layer(middleware::from_fn(timeout_middleware))
        .layer(middleware::from_fn(security_headers_middleware))
        .layer(cors)
        .layer(TraceLayer::new_for_http())
        .layer(middleware::from_fn(request_id_middleware));

    let address = std::env::var("API_ADDRESS").unwrap_or_else(|_| {
        let port = std::env::var("PORT").unwrap_or_else(|_| "3000".to_owned());
        format!("0.0.0.0:{port}")
    });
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
    use chrono::NaiveDate;

    use crate::helpers::{
        amount_in_words_inr, calculate_invoice_line, decode_base64, indian_financial_year,
        payment_account_code, proportional_return_amount, split_gst, validate_gstin,
        validate_ifsc, validate_pan, validate_pincode,
    };
    use crate::pdf::{
        InvoiceStyle, PdfBankDetails, PdfDocument, PdfLine, PdfParty, PdfPaymentRecord,
        PdfSummary, PdfSummaryRow, VALID_TEMPLATE_IDS, render_document_pdf, render_summary_pdf,
    };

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

    #[test]
    fn validates_gstin_checksum_and_derives_state() {
        assert_eq!(
            validate_gstin("27aapfu0939f1zv"),
            Ok(("27AAPFU0939F1ZV".to_owned(), "27".to_owned()))
        );
        assert_eq!(
            validate_gstin("29GGGGG1314R9ZA"),
            Ok(("29GGGGG1314R9ZA".to_owned(), "29".to_owned()))
        );
        assert!(validate_gstin("29GGGGG1314R9Z6").is_err());
        assert!(validate_gstin("27AAPFU0939F1ZW").is_err());
        assert!(validate_gstin("98AAPFU0939F1Z5").is_err());
    }

    #[test]
    fn validates_pan_format() {
        assert_eq!(validate_pan("aapfu0939f"), Ok("AAPFU0939F".to_owned()));
        assert!(validate_pan("INVALID").is_err());
    }

    #[test]
    fn computes_indian_financial_year_correctly() {
        assert_eq!(
            indian_financial_year(NaiveDate::from_ymd_opt(2026, 3, 31).unwrap()),
            "2025/26"
        );
        assert_eq!(
            indian_financial_year(NaiveDate::from_ymd_opt(2026, 4, 1).unwrap()),
            "2026/27"
        );
    }

    #[test]
    fn routes_payment_modes_to_cash_or_bank_account() {
        assert_eq!(payment_account_code("cash"), "1000");
        assert_eq!(payment_account_code("upi"), "1010");
        assert_eq!(payment_account_code("bank"), "1010");
        assert_eq!(payment_account_code("card"), "1010");
        assert_eq!(payment_account_code("cheque"), "1010");
    }

    #[test]
    fn splits_gst_intra_state_and_inter_state_without_rounding_loss() {
        let intra = split_gst(1_001, Some("27"), Some("27"));
        assert_eq!((intra.cgst_minor, intra.sgst_minor, intra.igst_minor), (500, 501, 0));
        assert!(!intra.is_inter_state);

        let inter = split_gst(1_800, Some("27"), Some("29"));
        assert_eq!((inter.cgst_minor, inter.sgst_minor, inter.igst_minor), (0, 0, 1_800));
        assert!(inter.is_inter_state);

        let none = split_gst(0, Some("27"), Some("29"));
        assert_eq!((none.cgst_minor, none.sgst_minor, none.igst_minor), (0, 0, 0));
    }

    #[test]
    fn validates_indian_pincode() {
        assert_eq!(validate_pincode("400001"), Ok("400001".to_owned()));
        assert!(validate_pincode("012345").is_err());
        assert!(validate_pincode("40001").is_err());
    }

    #[test]
    fn formats_amount_in_indian_words() {
        assert_eq!(amount_in_words_inr(0), "Rupees Zero Only");
        assert_eq!(
            amount_in_words_inr(125_050),
            "Rupees One Thousand Two Hundred Fifty and Fifty Paise Only"
        );
        assert_eq!(
            amount_in_words_inr(1_50_00_000),
            "Rupees One Lakh Fifty Thousand Only"
        );
    }

    #[test]
    fn generates_valid_pdf_for_invoice_and_quotation() {
        let doc = PdfDocument {
            document_type: "invoice".to_owned(),
            document_number: "INV/2026/27/0001".to_owned(),
            status: "finalized".to_owned(),
            payment_status: Some("partial".to_owned()),
            transaction_date: "2026-12-19".to_owned(),
            due_date: Some("2027-01-05".to_owned()),
            place_of_supply: Some("27".to_owned()),
            source_quotation_number: Some("QTN/2026/27/0001".to_owned()),
            seller: PdfParty {
                name: "Apex Traders".to_owned(),
                contact_name: None,
                address_lines: vec!["12 MG Road".to_owned(), "Maharashtra - 400001".to_owned()],
                phone: Some("9876543210".to_owned()),
                email: Some("billing@apextraders.in".to_owned()),
                gstin: Some("27AAPFU0939F1ZV".to_owned()),
            },
            buyer: Some(PdfParty {
                name: "Client Corp".to_owned(),
                contact_name: Some("Himesh".to_owned()),
                address_lines: vec![
                    "Line 1".to_owned(),
                    "Line 2".to_owned(),
                    "Maharashtra - 400001".to_owned(),
                ],
                phone: Some("9123456789".to_owned()),
                email: Some("client@corp.in".to_owned()),
                gstin: None,
            }),
            bank_details: PdfBankDetails {
                account_name: Some("Apex Traders".to_owned()),
                bank_name: Some("HDFC Bank".to_owned()),
                account_number: Some("123456789012".to_owned()),
                ifsc: Some("HDFC0001234".to_owned()),
                branch: Some("Fort Mumbai".to_owned()),
            },
            logo_data_url: None,
            stamp_signature_data_url: None,
            terms_and_conditions: Some("Payment due within 15 days. Goods once sold will not be taken back.".to_owned()),
            lines: vec![PdfLine {
                item_name: "Custom Consulting Package".to_owned(),
                description: Some("Four-line short summary of the product deliverable.\nIncludes setup, testing, training, and post-launch support.".to_owned()),
                hsn_sac: Some("9983".to_owned()),
                quantity_minor: 1_000,
                unit: "pcs".to_owned(),
                unit_price_minor: 100_000,
                discount_minor: 0,
                taxable_minor: 100_000,
                tax_rate_basis_points: 1_800,
                cgst_minor: 9_000,
                sgst_minor: 9_000,
                igst_minor: 0,
                line_total_minor: 118_000,
            }],
            payments: vec![PdfPaymentRecord {
                payment_date: "2026-12-19".to_owned(),
                payment_mode: "upi".to_owned(),
                reference: Some("UTR12345".to_owned()),
                amount_minor: 50_000,
            }],
            subtotal_minor: 100_000,
            discount_minor: 0,
            cgst_minor: 9_000,
            sgst_minor: 9_000,
            igst_minor: 0,
            tax_minor: 18_000,
            grand_total_minor: 118_000,
            amount_paid_minor: 50_000,
            notes: Some("Thank you.".to_owned()),
            style: InvoiceStyle::default(),
        };

        let bytes = render_document_pdf(&doc);
        assert!(bytes.starts_with(b"%PDF-1.4\n"));
        assert!(bytes.ends_with(b"%%EOF\n"));
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("TAX INVOICE"));
        assert!(text.contains("Client Corp"));
        assert!(text.contains("HDFC0001234"));
        assert!(text.contains("TERMS & CONDITIONS"));
        assert!(text.contains("PAYMENTS RECEIVED"));
        assert!(text.contains("Authorized Signatory"));
        assert!(text.contains("PARTIAL"));
        assert!(text.contains("CGST"));
        assert!(text.contains("SGST"));
    }

    #[test]
    fn generates_valid_summary_pdf_with_totals_and_signature() {
        let summary = PdfSummary {
            title: "MONTHLY INVOICE SUMMARY".to_owned(),
            period_label: "Period: 2026-12 (2026-12-01 to 2026-12-31)".to_owned(),
            seller: PdfParty {
                name: "Apex Traders".to_owned(),
                contact_name: None,
                address_lines: vec!["12 MG Road, Maharashtra - 400001".to_owned()],
                phone: Some("9876543210".to_owned()),
                email: None,
                gstin: None,
            },
            bank_details: PdfBankDetails::default(),
            logo_data_url: None,
            stamp_signature_data_url: None,
            style: InvoiceStyle::default(),
            rows: vec![PdfSummaryRow {
                sequence: 1,
                customer_name: "Client Corp".to_owned(),
                invoice_date: "2026-12-19".to_owned(),
                invoice_number: "INV/2026/27/0001".to_owned(),
                amount_minor: 100_000,
                cgst_minor: 9_000,
                igst_minor: 0,
                sgst_minor: 9_000,
                total_minor: 118_000,
                paid_minor: 50_000,
                balance_minor: 68_000,
                payment_status: "partial".to_owned(),
            }],
        };

        let bytes = render_summary_pdf(&summary);
        assert!(bytes.starts_with(b"%PDF-1.4\n"));
        assert!(bytes.ends_with(b"%%EOF\n"));
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("MONTHLY INVOICE SUMMARY"));
        assert!(text.contains("Authorized Signatory"));
        assert!(!text.contains("GSTIN:")); // Omitted when tenant has no GSTIN
    }

    #[test]
    fn validates_ifsc_and_decodes_base64() {
        assert_eq!(validate_ifsc("hdfc0001234"), Ok("HDFC0001234".to_owned()));
        assert!(validate_ifsc("HDFC1001234").is_err());
        assert!(validate_ifsc("SHORT").is_err());
        assert_eq!(decode_base64("SGVsbG8=").as_deref(), Some(&b"Hello"[..]));
    }

    #[test]
    fn rate_limiter_enforces_window_and_pagination_clamps() {
        let limiter = crate::error::AuthRateLimiter::new(2, std::time::Duration::from_secs(60));
        assert!(limiter.allow("login:1.2.3.4"));
        assert!(limiter.allow("login:1.2.3.4"));
        assert!(!limiter.allow("login:1.2.3.4"));
        assert!(limiter.allow("login:5.6.7.8"));

        assert_eq!(crate::helpers::normalize_pagination(None, None), (100, 0));
        assert_eq!(crate::helpers::normalize_pagination(Some(0), Some(-5)), (1, 0));
        assert_eq!(crate::helpers::normalize_pagination(Some(9999), Some(20)), (500, 20));
    }

    #[test]
    fn pdf_handles_corrupt_logo_and_unicode_names_gracefully() {
        let doc = PdfDocument {
            document_type: "invoice".to_owned(),
            document_number: "INV/2026/27/0099".to_owned(),
            status: "finalized".to_owned(),
            payment_status: Some("unpaid".to_owned()),
            transaction_date: "2026-12-26".to_owned(),
            due_date: None,
            place_of_supply: Some("27".to_owned()),
            source_quotation_number: None,
            seller: PdfParty {
                name: "श्री गणेश ट्रेडर्स एंड कंपनी लिमिटेड".to_owned(),
                contact_name: None,
                address_lines: vec!["मुंबई - 400001".to_owned()],
                phone: None,
                email: None,
                gstin: None,
            },
            buyer: None,
            bank_details: PdfBankDetails::default(),
            // Valid JPEG header but truncated / missing EOI & SOF — must skip gracefully
            logo_data_url: Some("data:image/jpeg;base64,/9j/4AAQ".to_owned()),
            // Non-JPEG data URL — must skip gracefully
            stamp_signature_data_url: Some("data:image/png;base64,iVBORw0KGgo=".to_owned()),
            terms_and_conditions: None,
            lines: vec![],
            payments: vec![],
            subtotal_minor: 1000,
            discount_minor: 0,
            cgst_minor: 90,
            sgst_minor: 90,
            igst_minor: 0,
            tax_minor: 180,
            grand_total_minor: 1180,
            amount_paid_minor: 0,
            notes: None,
            style: InvoiceStyle::default(),
        };
        let bytes = render_document_pdf(&doc);
        assert!(bytes.starts_with(b"%PDF-1.4\n"));
        assert!(bytes.ends_with(b"%%EOF\n"));
        let text = String::from_utf8_lossy(&bytes);
        assert!(!text.contains("/ImLogo"));
        assert!(!text.contains("/ImStamp"));
    }

    #[test]
    fn generates_all_ten_invoice_templates_with_custom_styles() {
        assert_eq!(VALID_TEMPLATE_IDS.len(), 10);
        for (idx, template_id) in VALID_TEMPLATE_IDS.iter().enumerate() {
            let font_family = match idx % 3 {
                1 => "times",
                2 => "courier",
                _ => "helvetica",
            };
            let style = InvoiceStyle {
                template_id: (*template_id).to_owned(),
                primary_color: "#1e3a8a".to_owned(),
                accent_color: "#eff6ff".to_owned(),
                font_family: font_family.to_owned(),
                font_scale: 1.15,
                logo_size: "lg".to_owned(),
                show_logo: false,
                show_bank_details: idx % 2 == 0,
                show_stamp: idx % 2 == 0,
                show_terms: false,
                show_amount_in_words: idx % 2 == 0,
                show_payment_history: false,
                compact_rows: idx % 2 == 1,
                footer_note: Some("Custom studio footer note".to_owned()),
            };
            assert!(style.validate().is_ok(), "template {template_id} should validate");

            let doc = PdfDocument {
                document_type: "invoice".to_owned(),
                document_number: format!("INV/2026/27/{:04}", idx + 1),
                status: "finalized".to_owned(),
                payment_status: Some("unpaid".to_owned()),
                transaction_date: "2026-12-26".to_owned(),
                due_date: None,
                place_of_supply: Some("27".to_owned()),
                source_quotation_number: None,
                seller: PdfParty {
                    name: "Apex Traders".to_owned(),
                    contact_name: None,
                    address_lines: vec!["Mumbai - 400001".to_owned()],
                    phone: Some("9876543210".to_owned()),
                    email: None,
                    gstin: Some("27AAPFU0939F1ZV".to_owned()),
                },
                buyer: None,
                bank_details: PdfBankDetails {
                    account_name: Some("Apex Traders".to_owned()),
                    bank_name: Some("HDFC Bank".to_owned()),
                    account_number: Some("1234567890".to_owned()),
                    ifsc: Some("HDFC0001234".to_owned()),
                    branch: None,
                },
                logo_data_url: None,
                stamp_signature_data_url: None,
                terms_and_conditions: Some("Hidden terms text".to_owned()),
                lines: vec![PdfLine {
                    item_name: "Web Design".to_owned(),
                    description: Some("Responsive website".to_owned()),
                    hsn_sac: Some("9983".to_owned()),
                    quantity_minor: 1_000,
                    unit: "pcs".to_owned(),
                    unit_price_minor: 50_000,
                    discount_minor: 0,
                    taxable_minor: 50_000,
                    tax_rate_basis_points: 1_800,
                    cgst_minor: 4_500,
                    sgst_minor: 4_500,
                    igst_minor: 0,
                    line_total_minor: 59_000,
                }],
                payments: vec![PdfPaymentRecord {
                    payment_date: "2026-12-26".to_owned(),
                    payment_mode: "upi".to_owned(),
                    reference: None,
                    amount_minor: 10_000,
                }],
                subtotal_minor: 50_000,
                discount_minor: 0,
                cgst_minor: 4_500,
                sgst_minor: 4_500,
                igst_minor: 0,
                tax_minor: 9_000,
                grand_total_minor: 59_000,
                amount_paid_minor: 10_000,
                notes: None,
                style,
            };
            let bytes = render_document_pdf(&doc);
            assert!(bytes.starts_with(b"%PDF-1.4\n"), "header failed for {template_id}");
            assert!(bytes.ends_with(b"%%EOF\n"), "footer failed for {template_id}");
            let text = String::from_utf8_lossy(&bytes);
            assert!(text.contains("Custom studio footer note"), "footer note missing for {template_id}");
            assert!(!text.contains("Hidden terms text"), "terms should be hidden for {template_id}");
            assert!(!text.contains("PAYMENTS RECEIVED"), "payments should be hidden for {template_id}");
            let expected_font = match font_family {
                "times" => "/BaseFont /Times-Roman",
                "courier" => "/BaseFont /Courier",
                _ => "/BaseFont /Helvetica",
            };
            assert!(text.contains(expected_font), "font missing for {template_id}");
        }
    }

    #[test]
    fn pdf_query_accepts_bool_and_numeric_inline_flags() {
        let q1 = crate::documents::PdfQuery {
            inline: Some("1".to_owned()),
        };
        let q2 = crate::documents::PdfQuery {
            inline: Some("true".to_owned()),
        };
        let q3 = crate::documents::PdfQuery {
            inline: Some("false".to_owned()),
        };
        let q4 = crate::documents::PdfQuery { inline: None };
        assert!(q1.is_inline());
        assert!(q2.is_inline());
        assert!(!q3.is_inline());
        assert!(!q4.is_inline());
    }
}
