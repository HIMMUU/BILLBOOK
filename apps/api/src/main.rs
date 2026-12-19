mod auth;
mod businesses;
mod error;
mod expenses;
mod helpers;
mod items;
mod parties;
mod payments;
mod pdf;
mod purchases;
mod reports;
mod sales;

use std::{path::Path, sync::Arc, time::Duration};

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    http::{HeaderValue, Method},
    routing::{get, post, put},
};
use serde::Serialize;
use sqlx::postgres::PgPoolOptions;
use tower_http::{
    cors::{AllowOrigin, CorsLayer},
    trace::TraceLayer,
};
use utoipa::{OpenApi, ToSchema};
use utoipa_swagger_ui::SwaggerUi;

use crate::error::{ApiError, AppState, database_error};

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
        businesses::create_business,
        businesses::update_business,
        parties::create_party,
        parties::update_party,
        parties::list_parties,
        parties::party_ledger,
        items::create_item,
        items::update_item,
        items::list_items,
        items::list_inventory,
        items::list_accounts,
        sales::create_quotation,
        sales::list_quotations,
        sales::convert_quotation_to_invoice,
        sales::finalize_invoice,
        sales::get_document_detail,
        sales::get_document_pdf,
        purchases::finalize_purchase,
        purchases::list_purchase_returnable_lines,
        purchases::create_purchase_return,
        sales::list_sales_returnable_lines,
        sales::create_sales_return,
        sales::list_transactions,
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
        sales::Invoice,
        sales::InvoiceCreate,
        sales::InvoiceLineCreate,
        sales::ConvertQuotationRequest,
        sales::DocumentBankDetails,
        sales::DocumentPaymentDetail,
        sales::DocumentDetail,
        sales::DocumentLineDetail,
        sales::DocumentPartyDetail,
        purchases::PurchaseCreate,
        purchases::PurchaseReturnLineCreate,
        purchases::PurchaseReturnCreate,
        purchases::PurchaseReturnableLine,
        sales::SalesReturnLineCreate,
        sales::SalesReturnCreate,
        sales::SalesReturnableLine,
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
        sales::TransactionSummary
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

async fn database_health(State(state): State<Arc<AppState>>) -> Result<Json<serde_json::Value>, ApiError> {
    let db = state.db.as_ref().ok_or_else(|| {
        (
            axum::http::StatusCode::SERVICE_UNAVAILABLE,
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
        .route("/api/v1/auth/signup", post(auth::signup))
        .route("/api/v1/auth/login", post(auth::login))
        .route("/api/v1/auth/refresh", post(auth::refresh))
        .route("/api/v1/auth/logout", post(auth::logout))
        .route(
            "/api/v1/businesses",
            get(businesses::list_businesses).post(businesses::create_business),
        )
        .route("/api/v1/businesses/{business_id}", put(businesses::update_business))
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
            get(sales::list_quotations).post(sales::create_quotation),
        )
        .route(
            "/api/v1/quotations/{quotation_id}/convert",
            post(sales::convert_quotation_to_invoice),
        )
        .route("/api/v1/documents/{document_id}", get(sales::get_document_detail))
        .route("/api/v1/documents/{document_id}/pdf", get(sales::get_document_pdf))
        .route("/api/v1/invoices/finalize", post(sales::finalize_invoice))
        .route("/api/v1/purchases/finalize", post(purchases::finalize_purchase))
        .route(
            "/api/v1/purchases/{purchase_id}/returnable-lines",
            get(purchases::list_purchase_returnable_lines),
        )
        .route("/api/v1/purchases/returns", post(purchases::create_purchase_return))
        .route(
            "/api/v1/invoices/{invoice_id}/returnable-lines",
            get(sales::list_sales_returnable_lines),
        )
        .route("/api/v1/invoices/returns", post(sales::create_sales_return))
        .route("/api/v1/transactions", get(sales::list_transactions))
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
        .with_state(state)
        .layer(DefaultBodyLimit::max(2 * 1024 * 1024))
        .layer(cors)
        .layer(TraceLayer::new_for_http());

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
        PdfBankDetails, PdfDocument, PdfLine, PdfParty, PdfPaymentRecord, PdfSummary,
        PdfSummaryRow, render_document_pdf, render_summary_pdf,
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
}
