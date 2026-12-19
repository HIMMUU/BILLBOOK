use std::{collections::HashSet, sync::Arc};

use axum::{
    Json,
    extract::{Path as AxumPath, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use sqlx::{Postgres, Transaction};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    auth::{verified_business_member, verified_writer_member},
    error::{
        ApiError, AppState, bad_request, conflict, database_error, internal_error, not_found,
        service_unavailable,
    },
    helpers::{
        AuditLogEntry, IdempotencyOutcome, calculate_invoice_line, complete_idempotency,
        extract_idempotency_key, hash_request_payload, next_document_number,
        payment_account_code, post_journal_entry, proportional_return_amount, reserve_idempotency,
        split_gst, validate_payment_mode, validate_state_code, write_audit_log,
    },
    pdf::{
        PdfBankDetails, PdfDocument, PdfLine, PdfParty, PdfPaymentRecord, format_address_json,
        render_document_pdf,
    },
};

#[derive(Clone, Deserialize, Serialize, ToSchema)]
pub struct InvoiceLineCreate {
    #[serde(default)]
    pub item_id: Option<Uuid>,
    #[serde(default)]
    pub item_name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub hsn_sac: Option<String>,
    #[serde(default)]
    pub unit: Option<String>,
    #[serde(default)]
    pub unit_price_minor: Option<i64>,
    #[serde(default)]
    pub tax_rate_basis_points: Option<i32>,
    pub quantity_minor: i64,
    #[serde(default)]
    pub discount_minor: i64,
}

#[derive(Deserialize, Serialize, ToSchema)]
pub struct InvoiceCreate {
    pub party_id: Option<Uuid>,
    pub transaction_date: chrono::NaiveDate,
    pub due_date: Option<chrono::NaiveDate>,
    pub place_of_supply: Option<String>,
    #[serde(default)]
    pub amount_paid_minor: i64,
    #[serde(default)]
    pub payment_mode: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    pub lines: Vec<InvoiceLineCreate>,
}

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

#[derive(Clone, Deserialize, Serialize, ToSchema, sqlx::FromRow)]
pub struct Invoice {
    pub id: Uuid,
    pub document_number: Option<String>,
    pub status: String,
    pub subtotal_minor: i64,
    pub cgst_minor: i64,
    pub sgst_minor: i64,
    pub igst_minor: i64,
    pub tax_minor: i64,
    pub grand_total_minor: i64,
}

#[derive(Serialize, ToSchema)]
pub struct DocumentLineDetail {
    pub id: Uuid,
    pub item_id: Option<Uuid>,
    pub item_name: String,
    pub description: Option<String>,
    pub hsn_sac: Option<String>,
    pub quantity_minor: i64,
    pub unit: String,
    pub unit_price_minor: i64,
    pub discount_minor: i64,
    pub taxable_minor: i64,
    pub tax_rate_basis_points: i32,
    pub cgst_minor: i64,
    pub sgst_minor: i64,
    pub igst_minor: i64,
    pub tax_minor: i64,
    pub line_total_minor: i64,
}

#[derive(Serialize, ToSchema)]
pub struct DocumentPartyDetail {
    pub name: String,
    pub contact_name: Option<String>,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub gstin: Option<String>,
    pub address: Option<serde_json::Value>,
    pub state_code: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct DocumentBankDetails {
    pub account_name: Option<String>,
    pub bank_name: Option<String>,
    pub account_number: Option<String>,
    pub ifsc: Option<String>,
    pub branch: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct DocumentPaymentDetail {
    pub payment_date: chrono::NaiveDate,
    pub payment_mode: String,
    pub reference: Option<String>,
    pub amount_minor: i64,
}

#[derive(Serialize, ToSchema)]
pub struct DocumentDetail {
    pub id: Uuid,
    pub document_type: String,
    pub document_number: Option<String>,
    pub status: String,
    pub payment_status: String,
    pub transaction_date: chrono::NaiveDate,
    pub due_date: Option<chrono::NaiveDate>,
    pub place_of_supply: Option<String>,
    pub source_transaction_id: Option<Uuid>,
    pub source_quotation_number: Option<String>,
    pub subtotal_minor: i64,
    pub discount_minor: i64,
    pub cgst_minor: i64,
    pub sgst_minor: i64,
    pub igst_minor: i64,
    pub tax_minor: i64,
    pub grand_total_minor: i64,
    pub amount_paid_minor: i64,
    pub amount_returned_minor: i64,
    pub notes: Option<String>,
    pub terms_and_conditions: Option<String>,
    pub logo_data_url: Option<String>,
    pub stamp_signature_data_url: Option<String>,
    pub bank_details: DocumentBankDetails,
    pub seller: DocumentPartyDetail,
    pub buyer: Option<DocumentPartyDetail>,
    pub lines: Vec<DocumentLineDetail>,
    pub payments: Vec<DocumentPaymentDetail>,
}

#[derive(Deserialize, Serialize, ToSchema)]
pub struct SalesReturnLineCreate {
    pub source_line_id: Uuid,
    pub quantity_minor: i64,
}

#[derive(Deserialize, Serialize, ToSchema)]
pub struct SalesReturnCreate {
    pub invoice_id: Uuid,
    pub return_date: chrono::NaiveDate,
    pub lines: Vec<SalesReturnLineCreate>,
}

#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct SalesReturnableLine {
    pub source_line_id: Uuid,
    pub item_id: Option<Uuid>,
    pub item_name: String,
    pub source_quantity_minor: i64,
    pub returned_quantity_minor: i64,
    pub remaining_quantity_minor: i64,
    pub unit: String,
    pub unit_price_minor: i64,
    pub tax_rate_basis_points: i32,
    pub source_discount_minor: i64,
    pub returned_discount_minor: i64,
    pub source_subtotal_minor: i64,
    pub returned_subtotal_minor: i64,
    pub source_tax_minor: i64,
    pub returned_tax_minor: i64,
    pub source_cgst_minor: i64,
    pub returned_cgst_minor: i64,
    pub source_sgst_minor: i64,
    pub returned_sgst_minor: i64,
    pub source_igst_minor: i64,
    pub returned_igst_minor: i64,
    pub source_total_minor: i64,
    pub returned_total_minor: i64,
    pub unit_cost_minor: Option<i64>,
    pub source_cost_minor: i64,
    pub returned_cost_minor: i64,
}

#[derive(Serialize, ToSchema, sqlx::FromRow)]
pub struct TransactionSummary {
    pub id: Uuid,
    pub party_id: Option<Uuid>,
    pub document_type: String,
    pub document_number: Option<String>,
    pub transaction_date: chrono::NaiveDate,
    pub party_name: Option<String>,
    pub subtotal_minor: i64,
    pub cgst_minor: i64,
    pub sgst_minor: i64,
    pub igst_minor: i64,
    pub tax_minor: i64,
    pub grand_total_minor: i64,
    pub amount_paid_minor: i64,
    pub amount_returned_minor: i64,
    pub status: String,
    pub payment_status: String,
    pub source_transaction_id: Option<Uuid>,
}

#[derive(Deserialize)]
pub struct TransactionsQuery {
    pub q: Option<String>,
    pub document_type: Option<String>,
    pub payment_status: Option<String>,
}

struct ResolvedLine {
    item_id: Option<Uuid>,
    item_name: String,
    description: Option<String>,
    hsn_sac: Option<String>,
    quantity_minor: i64,
    unit: String,
    unit_price_minor: i64,
    unit_cost_minor: i64,
    discount_minor: i64,
    tax_rate_basis_points: i32,
    cgst_minor: i64,
    sgst_minor: i64,
    igst_minor: i64,
    tax_minor: i64,
    line_total_minor: i64,
}

struct ResolvedDocument {
    place_of_supply: Option<String>,
    subtotal_minor: i64,
    discount_minor: i64,
    cgst_minor: i64,
    sgst_minor: i64,
    igst_minor: i64,
    tax_minor: i64,
    grand_total_minor: i64,
    cost_of_goods_sold_minor: i64,
    lines: Vec<ResolvedLine>,
}

const SALES_RETURNABLE_LINES_QUERY: &str = r#"
    SELECT
        tl.id AS source_line_id,
        tl.item_id,
        COALESCE(tl.item_name, i.name, 'Custom Item') AS item_name,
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
        tl.cgst_minor AS source_cgst_minor,
        COALESCE(SUM(srl.cgst_minor), 0)::BIGINT AS returned_cgst_minor,
        tl.sgst_minor AS source_sgst_minor,
        COALESCE(SUM(srl.sgst_minor), 0)::BIGINT AS returned_sgst_minor,
        tl.igst_minor AS source_igst_minor,
        COALESCE(SUM(srl.igst_minor), 0)::BIGINT AS returned_igst_minor,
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
    LEFT JOIN items AS i ON i.id = tl.item_id AND i.business_id = t.business_id
    LEFT JOIN sales_returns AS sr ON sr.invoice_transaction_id = t.id
    LEFT JOIN sales_return_lines AS srl
        ON srl.sales_return_id = sr.id AND srl.source_line_id = tl.id
    WHERE t.id = $1 AND t.business_id = $2 AND t.party_id IS NOT NULL
      AND t.document_type = 'invoice' AND t.status = 'finalized'
    GROUP BY tl.id, tl.item_id, tl.item_name, i.name, tl.quantity_minor, tl.unit,
        tl.unit_price_minor, tl.tax_rate_basis_points, tl.discount_minor,
        tl.line_total_minor, tl.tax_minor, tl.cgst_minor, tl.sgst_minor,
        tl.igst_minor, tl.sort_order, tl.unit_cost_minor
    ORDER BY tl.sort_order, tl.id
"#;

pub async fn resolve_business_state(
    tx: &mut Transaction<'_, Postgres>,
    business_id: Uuid,
) -> Result<Option<String>, ApiError> {
    let row = sqlx::query_as::<_, (Option<String>, Option<String>)>(
        r#"SELECT state_code, gstin FROM businesses WHERE id = $1"#,
    )
    .bind(business_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(database_error)?;
    Ok(row.and_then(|(state_code, gstin)| {
        state_code
            .filter(|s| !s.trim().is_empty())
            .or_else(|| gstin.and_then(|g| if g.len() >= 2 { Some(g[..2].to_owned()) } else { None }))
    }))
}

async fn resolve_place_of_supply(
    tx: &mut Transaction<'_, Postgres>,
    business_id: Uuid,
    party_id: Option<Uuid>,
    explicit_pos: Option<&str>,
    business_state: Option<&str>,
) -> Result<Option<String>, ApiError> {
    if let Some(raw) = explicit_pos.map(str::trim).filter(|s| !s.is_empty()) {
        return Ok(Some(validate_state_code(raw).map_err(bad_request)?));
    }
    if let Some(pid) = party_id {
        let party_row = sqlx::query_as::<_, (Option<String>, Option<serde_json::Value>)>(
            r#"SELECT gstin, billing_address FROM parties
               WHERE id = $1 AND business_id = $2 AND deleted_at IS NULL"#,
        )
        .bind(pid)
        .bind(business_id)
        .fetch_optional(&mut **tx)
        .await
        .map_err(database_error)?;
        if let Some((gstin, address)) = party_row {
            if let Some(g) = gstin
                && g.len() >= 2
            {
                return Ok(Some(g[..2].to_owned()));
            }
            if let Some(code) = address
                .as_ref()
                .and_then(|v| v.get("state_code"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                return Ok(Some(code.to_owned()));
            }
        }
    }
    Ok(business_state.map(str::to_owned))
}

async fn resolve_document_lines(
    tx: &mut Transaction<'_, Postgres>,
    business_id: Uuid,
    party_id: Option<Uuid>,
    explicit_pos: Option<&str>,
    lines: &[InvoiceLineCreate],
) -> Result<ResolvedDocument, ApiError> {
    let business_state = resolve_business_state(tx, business_id).await?;
    let place_of_supply = resolve_place_of_supply(
        tx,
        business_id,
        party_id,
        explicit_pos,
        business_state.as_deref(),
    )
    .await?;

    let mut subtotal_minor = 0_i64;
    let mut discount_total_minor = 0_i64;
    let mut cgst_total_minor = 0_i64;
    let mut sgst_total_minor = 0_i64;
    let mut igst_total_minor = 0_i64;
    let mut tax_minor = 0_i64;
    let mut cost_of_goods_sold_minor = 0_i64;
    let mut resolved_lines = Vec::with_capacity(lines.len());

    for line in lines {
        let (
            item_name,
            description,
            hsn_sac,
            unit,
            unit_price_minor,
            unit_cost_minor,
            tax_rate_basis_points,
        ) = if let Some(item_id) = line.item_id {
            let row = sqlx::query_as::<
                _,
                (
                    String,
                    Option<String>,
                    Option<String>,
                    String,
                    i64,
                    i64,
                    i32,
                ),
            >(
                r#"SELECT name, description, hsn_sac, unit,
                          sale_price_minor, purchase_price_minor, tax_rate_basis_points
                   FROM items
                   WHERE id = $1 AND business_id = $2 AND deleted_at IS NULL"#,
            )
            .bind(item_id)
            .bind(business_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(database_error)?
            .ok_or_else(|| not_found("Item not found"))?;

            let name = line
                .item_name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .unwrap_or(row.0);
            let desc = line
                .description
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .or(row.1);
            let hsn = line
                .hsn_sac
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .or(row.2);
            let unit = line
                .unit
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .unwrap_or(row.3);
            let price = line.unit_price_minor.unwrap_or(row.4);
            let tax_rate = line.tax_rate_basis_points.unwrap_or(row.6);
            (name, desc, hsn, unit, price, row.5, tax_rate)
        } else {
            let name = line
                .item_name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| bad_request("Custom line item name is required"))?
                .to_owned();
            let desc = line
                .description
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            let hsn = line
                .hsn_sac
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            let unit = line
                .unit
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("pcs")
                .to_owned();
            let price = line
                .unit_price_minor
                .ok_or_else(|| bad_request("Custom line unit price is required"))?;
            let tax_rate = line.tax_rate_basis_points.unwrap_or(0);
            (name, desc, hsn, unit, price, 0_i64, tax_rate)
        };

        let (net, line_tax, line_total) = calculate_invoice_line(
            line.quantity_minor,
            unit_price_minor,
            line.discount_minor,
            tax_rate_basis_points,
        )
        .map_err(bad_request)?;
        let (_, _, line_cost_minor) =
            calculate_invoice_line(line.quantity_minor, unit_cost_minor, 0, 0)
                .map_err(bad_request)?;

        let split = split_gst(line_tax, business_state.as_deref(), place_of_supply.as_deref());

        subtotal_minor = subtotal_minor
            .checked_add(net)
            .ok_or_else(|| bad_request("Document subtotal exceeds the supported range"))?;
        tax_minor = tax_minor
            .checked_add(line_tax)
            .ok_or_else(|| bad_request("Document tax exceeds the supported range"))?;
        cgst_total_minor = cgst_total_minor
            .checked_add(split.cgst_minor)
            .ok_or_else(|| bad_request("CGST exceeds the supported range"))?;
        sgst_total_minor = sgst_total_minor
            .checked_add(split.sgst_minor)
            .ok_or_else(|| bad_request("SGST exceeds the supported range"))?;
        igst_total_minor = igst_total_minor
            .checked_add(split.igst_minor)
            .ok_or_else(|| bad_request("IGST exceeds the supported range"))?;
        discount_total_minor = discount_total_minor
            .checked_add(line.discount_minor)
            .ok_or_else(|| bad_request("Document discount exceeds the supported range"))?;
        cost_of_goods_sold_minor = cost_of_goods_sold_minor
            .checked_add(line_cost_minor)
            .ok_or_else(|| bad_request("Cost of goods sold exceeds the supported range"))?;

        resolved_lines.push(ResolvedLine {
            item_id: line.item_id,
            item_name,
            description,
            hsn_sac,
            quantity_minor: line.quantity_minor,
            unit,
            unit_price_minor,
            unit_cost_minor,
            discount_minor: line.discount_minor,
            tax_rate_basis_points,
            cgst_minor: split.cgst_minor,
            sgst_minor: split.sgst_minor,
            igst_minor: split.igst_minor,
            tax_minor: line_tax,
            line_total_minor: line_total,
        });
    }

    let grand_total_minor = subtotal_minor
        .checked_add(tax_minor)
        .ok_or_else(|| bad_request("Document total exceeds the supported range"))?;
    if grand_total_minor <= 0 {
        return Err(bad_request("Document total must be greater than zero"));
    }

    Ok(ResolvedDocument {
        place_of_supply,
        subtotal_minor,
        discount_minor: discount_total_minor,
        cgst_minor: cgst_total_minor,
        sgst_minor: sgst_total_minor,
        igst_minor: igst_total_minor,
        tax_minor,
        grand_total_minor,
        cost_of_goods_sold_minor,
        lines: resolved_lines,
    })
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

    for (sort_order, line) in resolved.lines.into_iter().enumerate() {
        sqlx::query(
            r#"INSERT INTO transaction_lines (
                   transaction_id, item_id, item_name, description, hsn_sac,
                   quantity_minor, unit, unit_price_minor, discount_minor,
                   tax_rate_basis_points, tax_minor, cgst_minor, sgst_minor,
                   igst_minor, line_total_minor, unit_cost_minor, sort_order
               )
               VALUES (
                   $1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17
               )"#,
        )
        .bind(quotation_id)
        .bind(line.item_id)
        .bind(&line.item_name)
        .bind(&line.description)
        .bind(&line.hsn_sac)
        .bind(line.quantity_minor)
        .bind(&line.unit)
        .bind(line.unit_price_minor)
        .bind(line.discount_minor)
        .bind(line.tax_rate_basis_points)
        .bind(line.tax_minor)
        .bind(line.cgst_minor)
        .bind(line.sgst_minor)
        .bind(line.igst_minor)
        .bind(line.line_total_minor)
        .bind(line.unit_cost_minor)
        .bind(sort_order as i32)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
    }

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
    let member = verified_business_member(db, &headers).await?;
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
        member.business_id,
        member.user_id,
        input.party_id,
        input.transaction_date,
        input.due_date,
        input.amount_paid_minor,
        payment_mode,
        input.notes.as_deref().map(str::trim).filter(|s| !s.is_empty()),
        None,
        &resolved,
        idempotency_key,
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
        return Err(conflict("This quotation has already been converted to an invoice"));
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
            |(item_id, item_name, description, hsn_sac, quantity_minor, unit, unit_price_minor, discount_minor, tax_rate_basis_points)| {
                InvoiceLineCreate {
                    item_id,
                    item_name,
                    description,
                    hsn_sac,
                    unit: Some(unit),
                    unit_price_minor: Some(unit_price_minor),
                    tax_rate_basis_points: Some(tax_rate_basis_points),
                    quantity_minor,
                    discount_minor,
                }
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
        member.business_id,
        member.user_id,
        party_id,
        input.transaction_date.unwrap_or(q_date),
        input.due_date.or(q_due_date),
        input.amount_paid_minor,
        payment_mode,
        notes.as_deref(),
        Some(quotation_id),
        &resolved,
        idempotency_key,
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

#[allow(clippy::too_many_arguments)]
async fn post_finalized_invoice(
    tx: &mut Transaction<'_, Postgres>,
    business_id: Uuid,
    actor_user_id: Uuid,
    party_id: Option<Uuid>,
    transaction_date: chrono::NaiveDate,
    due_date: Option<chrono::NaiveDate>,
    amount_paid_minor: i64,
    payment_mode: &str,
    notes: Option<&str>,
    source_transaction_id: Option<Uuid>,
    resolved: &ResolvedDocument,
    idempotency_key: &str,
) -> Result<Invoice, ApiError> {
    let document_number =
        next_document_number(tx, business_id, "invoice", "INV", transaction_date).await?;

    let invoice_id = Uuid::new_v4();
    sqlx::query(
        r#"INSERT INTO transactions (
               id, business_id, party_id, document_type, document_number,
               status, transaction_date, due_date, subtotal_minor,
               discount_minor, tax_minor, cgst_minor, sgst_minor, igst_minor,
               grand_total_minor, amount_paid_minor, place_of_supply,
               notes, source_transaction_id, finalized_at, created_by
           )
           VALUES (
               $1, $2, $3, 'invoice', $4, 'finalized', $5, $6, $7,
               $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, NOW(), $18
           )"#,
    )
    .bind(invoice_id)
    .bind(business_id)
    .bind(party_id)
    .bind(&document_number)
    .bind(transaction_date)
    .bind(due_date)
    .bind(resolved.subtotal_minor)
    .bind(resolved.discount_minor)
    .bind(resolved.tax_minor)
    .bind(resolved.cgst_minor)
    .bind(resolved.sgst_minor)
    .bind(resolved.igst_minor)
    .bind(resolved.grand_total_minor)
    .bind(amount_paid_minor)
    .bind(&resolved.place_of_supply)
    .bind(notes)
    .bind(source_transaction_id)
    .bind(actor_user_id)
    .execute(&mut **tx)
    .await
    .map_err(database_error)?;

    for (sort_order, line) in resolved.lines.iter().enumerate() {
        sqlx::query(
            r#"INSERT INTO transaction_lines (
                   transaction_id, item_id, item_name, description, hsn_sac,
                   quantity_minor, unit, unit_price_minor, discount_minor,
                   tax_rate_basis_points, tax_minor, cgst_minor, sgst_minor,
                   igst_minor, line_total_minor, unit_cost_minor, sort_order
               )
               VALUES (
                   $1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17
               )"#,
        )
        .bind(invoice_id)
        .bind(line.item_id)
        .bind(&line.item_name)
        .bind(&line.description)
        .bind(&line.hsn_sac)
        .bind(line.quantity_minor)
        .bind(&line.unit)
        .bind(line.unit_price_minor)
        .bind(line.discount_minor)
        .bind(line.tax_rate_basis_points)
        .bind(line.tax_minor)
        .bind(line.cgst_minor)
        .bind(line.sgst_minor)
        .bind(line.igst_minor)
        .bind(line.line_total_minor)
        .bind(line.unit_cost_minor)
        .bind(sort_order as i32)
        .execute(&mut **tx)
        .await
        .map_err(database_error)?;

        if let Some(item_id) = line.item_id {
            sqlx::query(
                r#"INSERT INTO stock_ledger (
                       business_id, item_id, movement_type, quantity_change_minor,
                       rate_minor, transaction_id, created_by
                   )
                   VALUES ($1, $2, 'sale', $3, $4, $5, $6)"#,
            )
            .bind(business_id)
            .bind(item_id)
            .bind(-line.quantity_minor)
            .bind(line.unit_cost_minor)
            .bind(invoice_id)
            .bind(actor_user_id)
            .execute(&mut **tx)
            .await
            .map_err(database_error)?;
        }
    }

    let pay_account = payment_account_code(payment_mode);
    post_journal_entry(
        tx,
        business_id,
        Some(invoice_id),
        transaction_date,
        &format!("Invoice {document_number}"),
        Some(actor_user_id),
        &[
            (pay_account, amount_paid_minor, 0),
            ("1100", resolved.grand_total_minor - amount_paid_minor, 0),
            ("4000", 0, resolved.subtotal_minor),
            ("2100", 0, resolved.tax_minor),
            ("6000", resolved.cost_of_goods_sold_minor, 0),
            ("1200", 0, resolved.cost_of_goods_sold_minor),
        ],
    )
    .await?;

    let payment_id = if amount_paid_minor > 0 {
        let payment_id = sqlx::query_scalar::<_, Uuid>(
            r#"INSERT INTO payments (
                   business_id, party_id, payment_type, payment_mode,
                   amount_minor, payment_date, created_by
               )
               VALUES ($1, $2, 'payment_in', $3, $4, $5, $6)
               RETURNING id"#,
        )
        .bind(business_id)
        .bind(party_id)
        .bind(payment_mode)
        .bind(amount_paid_minor)
        .bind(transaction_date)
        .bind(actor_user_id)
        .fetch_one(&mut **tx)
        .await
        .map_err(database_error)?;

        sqlx::query(
            r#"INSERT INTO payment_allocations (payment_id, transaction_id, amount_minor)
               VALUES ($1, $2, $3)"#,
        )
        .bind(payment_id)
        .bind(invoice_id)
        .bind(amount_paid_minor)
        .execute(&mut **tx)
        .await
        .map_err(database_error)?;
        Some(payment_id)
    } else {
        None
    };

    if let Some(pid) = party_id {
        sqlx::query(
            r#"INSERT INTO party_ledger (
                   business_id, party_id, transaction_id, entry_type,
                   debit_minor, credit_minor, entry_date, description
               )
               VALUES ($1, $2, $3, 'invoice', $4, 0, $5, $6)"#,
        )
        .bind(business_id)
        .bind(pid)
        .bind(invoice_id)
        .bind(resolved.grand_total_minor)
        .bind(transaction_date)
        .bind(format!("Invoice {document_number}"))
        .execute(&mut **tx)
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
            .bind(pid)
            .bind(payment_id)
            .bind(amount_paid_minor)
            .bind(transaction_date)
            .bind(format!("Receipt against invoice {document_number}"))
            .execute(&mut **tx)
            .await
            .map_err(database_error)?;
        }
    }

    let invoice = Invoice {
        id: invoice_id,
        document_number: Some(document_number),
        status: "finalized".to_owned(),
        subtotal_minor: resolved.subtotal_minor,
        cgst_minor: resolved.cgst_minor,
        sgst_minor: resolved.sgst_minor,
        igst_minor: resolved.igst_minor,
        tax_minor: resolved.tax_minor,
        grand_total_minor: resolved.grand_total_minor,
    };

    write_audit_log(
        &mut **tx,
        AuditLogEntry {
            business_id,
            actor_user_id,
            action: "finalize",
            entity_type: "invoice",
            entity_id: Some(invoice_id),
            before_data: None,
            after_data: serde_json::to_value(&invoice).ok(),
            idempotency_key: Some(idempotency_key),
        },
    )
    .await?;

    Ok(invoice)
}

#[derive(sqlx::FromRow)]
struct DocHeaderRow {
    id: Uuid,
    document_type: String,
    document_number: Option<String>,
    status: String,
    transaction_date: chrono::NaiveDate,
    due_date: Option<chrono::NaiveDate>,
    place_of_supply: Option<String>,
    source_transaction_id: Option<Uuid>,
    source_quotation_number: Option<String>,
    subtotal_minor: i64,
    discount_minor: i64,
    cgst_minor: i64,
    sgst_minor: i64,
    igst_minor: i64,
    tax_minor: i64,
    grand_total_minor: i64,
    amount_paid_minor: i64,
    amount_returned_minor: i64,
    notes: Option<String>,
    party_id: Option<Uuid>,
}

#[derive(sqlx::FromRow)]
struct DocBusinessRow {
    name: String,
    phone: Option<String>,
    email: Option<String>,
    gstin: Option<String>,
    state_code: Option<String>,
    address: Option<serde_json::Value>,
    logo_data_url: Option<String>,
    stamp_signature_data_url: Option<String>,
    bank_account_name: Option<String>,
    bank_name: Option<String>,
    bank_account_number: Option<String>,
    bank_ifsc: Option<String>,
    bank_branch: Option<String>,
    terms_and_conditions: Option<String>,
}

#[derive(sqlx::FromRow)]
struct DocPaymentRow {
    payment_date: chrono::NaiveDate,
    payment_mode: String,
    reference: Option<String>,
    amount_minor: i64,
}

#[derive(sqlx::FromRow)]
struct DocLineRow {
    id: Uuid,
    item_id: Option<Uuid>,
    item_name: String,
    description: Option<String>,
    hsn_sac: Option<String>,
    quantity_minor: i64,
    unit: String,
    unit_price_minor: i64,
    discount_minor: i64,
    tax_rate_basis_points: i32,
    cgst_minor: i64,
    sgst_minor: i64,
    igst_minor: i64,
    tax_minor: i64,
    line_total_minor: i64,
}

async fn load_document_detail(
    db: &sqlx::PgPool,
    business_id: Uuid,
    document_id: Uuid,
) -> Result<DocumentDetail, ApiError> {
    let header = sqlx::query_as::<_, DocHeaderRow>(
        r#"SELECT t.id, t.document_type, t.document_number, t.status,
                  t.transaction_date, t.due_date, t.place_of_supply,
                  t.source_transaction_id, src.document_number AS source_quotation_number,
                  t.subtotal_minor, t.discount_minor,
                  t.cgst_minor, t.sgst_minor, t.igst_minor, t.tax_minor,
                  t.grand_total_minor, t.amount_paid_minor, t.amount_returned_minor,
                  t.notes, t.party_id
           FROM transactions AS t
           LEFT JOIN transactions AS src ON src.id = t.source_transaction_id
           WHERE t.id = $1 AND t.business_id = $2"#,
    )
    .bind(document_id)
    .bind(business_id)
    .fetch_optional(db)
    .await
    .map_err(database_error)?
    .ok_or_else(|| not_found("Document not found"))?;

    let biz = sqlx::query_as::<_, DocBusinessRow>(
        r#"SELECT name, phone, email, gstin, state_code, address,
                  logo_data_url, stamp_signature_data_url,
                  bank_account_name, bank_name, bank_account_number,
                  bank_ifsc, bank_branch, terms_and_conditions
           FROM businesses
           WHERE id = $1"#,
    )
    .bind(business_id)
    .fetch_one(db)
    .await
    .map_err(database_error)?;

    let seller = DocumentPartyDetail {
        name: biz.name,
        contact_name: None,
        phone: biz.phone,
        email: biz.email,
        gstin: biz.gstin,
        address: biz.address,
        state_code: biz.state_code,
    };

    let bank_details = DocumentBankDetails {
        account_name: biz.bank_account_name,
        bank_name: biz.bank_name,
        account_number: biz.bank_account_number,
        ifsc: biz.bank_ifsc,
        branch: biz.bank_branch,
    };

    let buyer = if let Some(pid) = header.party_id {
        let p = sqlx::query_as::<
            _,
            (
                String,
                Option<String>,
                Option<String>,
                Option<String>,
                Option<String>,
                Option<serde_json::Value>,
            ),
        >(
            r#"SELECT name, contact_name, phone, email, gstin, billing_address
               FROM parties
               WHERE id = $1 AND business_id = $2"#,
        )
        .bind(pid)
        .bind(business_id)
        .fetch_optional(db)
        .await
        .map_err(database_error)?;

        p.map(|row| {
            let state_code = row
                .5
                .as_ref()
                .and_then(|v| v.get("state_code"))
                .and_then(|v| v.as_str())
                .map(str::to_owned)
                .or_else(|| {
                    row.4
                        .as_ref()
                        .and_then(|g| if g.len() >= 2 { Some(g[..2].to_owned()) } else { None })
                });
            DocumentPartyDetail {
                name: row.0,
                contact_name: row.1,
                phone: row.2,
                email: row.3,
                gstin: row.4,
                address: row.5,
                state_code,
            }
        })
    } else {
        None
    };

    let line_rows = sqlx::query_as::<_, DocLineRow>(
        r#"SELECT tl.id, tl.item_id,
                  COALESCE(tl.item_name, i.name, 'Custom Item') AS item_name,
                  COALESCE(tl.description, i.description) AS description,
                  COALESCE(tl.hsn_sac, i.hsn_sac) AS hsn_sac,
                  tl.quantity_minor, tl.unit, tl.unit_price_minor,
                  tl.discount_minor, tl.tax_rate_basis_points,
                  tl.cgst_minor, tl.sgst_minor, tl.igst_minor,
                  tl.tax_minor, tl.line_total_minor
           FROM transaction_lines AS tl
           LEFT JOIN items AS i ON i.id = tl.item_id
           WHERE tl.transaction_id = $1
           ORDER BY tl.sort_order, tl.id"#,
    )
    .bind(document_id)
    .fetch_all(db)
    .await
    .map_err(database_error)?;

    let lines = line_rows
        .into_iter()
        .map(|r| DocumentLineDetail {
            id: r.id,
            item_id: r.item_id,
            item_name: r.item_name,
            description: r.description,
            hsn_sac: r.hsn_sac,
            quantity_minor: r.quantity_minor,
            unit: r.unit,
            unit_price_minor: r.unit_price_minor,
            discount_minor: r.discount_minor,
            taxable_minor: r.line_total_minor - r.tax_minor,
            tax_rate_basis_points: r.tax_rate_basis_points,
            cgst_minor: r.cgst_minor,
            sgst_minor: r.sgst_minor,
            igst_minor: r.igst_minor,
            tax_minor: r.tax_minor,
            line_total_minor: r.line_total_minor,
        })
        .collect();

    let payment_rows = sqlx::query_as::<_, DocPaymentRow>(
        r#"SELECT p.payment_date, p.payment_mode, p.reference, pa.amount_minor
           FROM payment_allocations AS pa
           JOIN payments AS p ON p.id = pa.payment_id
           WHERE pa.transaction_id = $1 AND p.business_id = $2 AND p.status = 'active'
           ORDER BY p.payment_date ASC, p.created_at ASC"#,
    )
    .bind(document_id)
    .bind(business_id)
    .fetch_all(db)
    .await
    .map_err(database_error)?;

    let payments = payment_rows
        .into_iter()
        .map(|p| DocumentPaymentDetail {
            payment_date: p.payment_date,
            payment_mode: p.payment_mode,
            reference: p.reference,
            amount_minor: p.amount_minor,
        })
        .collect();

    let payment_status = if header.document_type == "quotation" {
        header.status.clone()
    } else if header.document_type == "sales_return" || header.document_type == "purchase_return" {
        "returned".to_owned()
    } else if header.amount_returned_minor >= header.grand_total_minor - header.amount_paid_minor {
        if header.amount_returned_minor > 0 {
            "settled".to_owned()
        } else {
            "paid".to_owned()
        }
    } else if header.amount_paid_minor > 0 || header.amount_returned_minor > 0 {
        "partial".to_owned()
    } else if header
        .due_date
        .is_some_and(|d| d < chrono::Utc::now().date_naive())
    {
        "overdue".to_owned()
    } else {
        "unpaid".to_owned()
    };

    Ok(DocumentDetail {
        id: header.id,
        document_type: header.document_type,
        document_number: header.document_number,
        status: header.status,
        payment_status,
        transaction_date: header.transaction_date,
        due_date: header.due_date,
        place_of_supply: header.place_of_supply,
        source_transaction_id: header.source_transaction_id,
        source_quotation_number: header.source_quotation_number,
        subtotal_minor: header.subtotal_minor,
        discount_minor: header.discount_minor,
        cgst_minor: header.cgst_minor,
        sgst_minor: header.sgst_minor,
        igst_minor: header.igst_minor,
        tax_minor: header.tax_minor,
        grand_total_minor: header.grand_total_minor,
        amount_paid_minor: header.amount_paid_minor,
        amount_returned_minor: header.amount_returned_minor,
        notes: header.notes,
        terms_and_conditions: biz.terms_and_conditions,
        logo_data_url: biz.logo_data_url,
        stamp_signature_data_url: biz.stamp_signature_data_url,
        bank_details,
        seller,
        buyer,
        lines,
        payments,
    })
}

#[utoipa::path(
    get,
    path = "/api/v1/documents/{document_id}",
    params(("document_id" = Uuid, Path, description = "Invoice or quotation ID")),
    responses((status = 200, description = "Full document detail", body = DocumentDetail))
)]
pub async fn get_document_detail(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(document_id): AxumPath<Uuid>,
) -> Result<Json<DocumentDetail>, ApiError> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let member = verified_business_member(db, &headers).await?;
    let detail = load_document_detail(db, member.business_id, document_id).await?;
    Ok(Json(detail))
}

#[utoipa::path(
    get,
    path = "/api/v1/documents/{document_id}/pdf",
    params(("document_id" = Uuid, Path, description = "Invoice or quotation ID")),
    responses((status = 200, description = "Generated A4 PDF document"))
)]
pub async fn get_document_pdf(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(document_id): AxumPath<Uuid>,
) -> Result<Response, ApiError> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let member = verified_business_member(db, &headers).await?;
    let detail = load_document_detail(db, member.business_id, document_id).await?;

    let doc_number = detail
        .document_number
        .clone()
        .unwrap_or_else(|| detail.id.to_string());
    let pdf_doc = PdfDocument {
        document_type: detail.document_type.clone(),
        document_number: doc_number.clone(),
        status: detail.status.clone(),
        payment_status: Some(detail.payment_status.clone()),
        transaction_date: detail.transaction_date.to_string(),
        due_date: detail.due_date.map(|d| d.to_string()),
        place_of_supply: detail.place_of_supply.clone(),
        source_quotation_number: detail.source_quotation_number.clone(),
        seller: PdfParty {
            name: detail.seller.name,
            contact_name: detail.seller.contact_name,
            address_lines: format_address_json(detail.seller.address.as_ref()),
            phone: detail.seller.phone,
            email: detail.seller.email,
            gstin: detail.seller.gstin,
        },
        buyer: detail.buyer.map(|b| PdfParty {
            name: b.name,
            contact_name: b.contact_name,
            address_lines: format_address_json(b.address.as_ref()),
            phone: b.phone,
            email: b.email,
            gstin: b.gstin,
        }),
        bank_details: PdfBankDetails {
            account_name: detail.bank_details.account_name,
            bank_name: detail.bank_details.bank_name,
            account_number: detail.bank_details.account_number,
            ifsc: detail.bank_details.ifsc,
            branch: detail.bank_details.branch,
        },
        logo_data_url: detail.logo_data_url,
        stamp_signature_data_url: detail.stamp_signature_data_url,
        terms_and_conditions: detail.terms_and_conditions,
        lines: detail
            .lines
            .into_iter()
            .map(|l| PdfLine {
                item_name: l.item_name,
                description: l.description,
                hsn_sac: l.hsn_sac,
                quantity_minor: l.quantity_minor,
                unit: l.unit,
                unit_price_minor: l.unit_price_minor,
                discount_minor: l.discount_minor,
                taxable_minor: l.taxable_minor,
                tax_rate_basis_points: l.tax_rate_basis_points,
                cgst_minor: l.cgst_minor,
                sgst_minor: l.sgst_minor,
                igst_minor: l.igst_minor,
                line_total_minor: l.line_total_minor,
            })
            .collect(),
        payments: detail
            .payments
            .into_iter()
            .map(|p| PdfPaymentRecord {
                payment_date: p.payment_date.to_string(),
                payment_mode: p.payment_mode,
                reference: p.reference,
                amount_minor: p.amount_minor,
            })
            .collect(),
        subtotal_minor: detail.subtotal_minor,
        discount_minor: detail.discount_minor,
        cgst_minor: detail.cgst_minor,
        sgst_minor: detail.sgst_minor,
        igst_minor: detail.igst_minor,
        tax_minor: detail.tax_minor,
        grand_total_minor: detail.grand_total_minor,
        amount_paid_minor: detail.amount_paid_minor,
        notes: detail.notes,
    };

    let bytes = render_document_pdf(&pdf_doc);
    let safe_name: String = doc_number
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' })
        .collect();
    let filename = format!("{}-{safe_name}.pdf", detail.document_type);

    let mut response = bytes.into_response();
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/pdf"),
    );
    if let Ok(disposition) =
        HeaderValue::from_str(&format!("attachment; filename=\"{filename}\""))
    {
        response
            .headers_mut()
            .insert(header::CONTENT_DISPOSITION, disposition);
    }
    Ok(response)
}

#[utoipa::path(
    get,
    path = "/api/v1/invoices/{invoice_id}/returnable-lines",
    params(("invoice_id" = Uuid, Path, description = "Invoice ID")),
    responses((status = 200, description = "Unreturned invoice lines", body = [SalesReturnableLine]))
)]
pub async fn list_sales_returnable_lines(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(invoice_id): AxumPath<Uuid>,
) -> Result<Json<Vec<SalesReturnableLine>>, ApiError> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let member = verified_business_member(db, &headers).await?;
    let invoice_exists = sqlx::query_scalar::<_, bool>(
        r#"SELECT EXISTS(
               SELECT 1 FROM transactions
               WHERE id = $1 AND business_id = $2 AND party_id IS NOT NULL
                 AND document_type = 'invoice' AND status = 'finalized'
           )"#,
    )
    .bind(invoice_id)
    .bind(member.business_id)
    .fetch_one(db)
    .await
    .map_err(database_error)?;
    if !invoice_exists {
        return Err(not_found("Customer invoice not found"));
    }

    let mut lines = sqlx::query_as::<_, SalesReturnableLine>(SALES_RETURNABLE_LINES_QUERY)
        .bind(invoice_id)
        .bind(member.business_id)
        .fetch_all(db)
        .await
        .map_err(database_error)?;
    lines.retain(|line| line.remaining_quantity_minor > 0);
    Ok(Json(lines))
}

#[utoipa::path(
    post,
    path = "/api/v1/invoices/returns",
    params(("Idempotency-Key" = String, Header, description = "Unique key for safe retries")),
    request_body = SalesReturnCreate,
    responses((status = 201, description = "Sales credit note recorded", body = Invoice))
)]
pub async fn create_sales_return(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(input): Json<SalesReturnCreate>,
) -> Result<(StatusCode, Json<Invoice>), ApiError> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let member = verified_writer_member(
        db,
        &headers,
        &["owner", "admin", "salesperson", "accountant"],
    )
    .await?;
    let idempotency_key = extract_idempotency_key(&headers)?;
    if input.lines.is_empty() {
        return Err(bad_request("Credit note must contain at least one line"));
    }
    let mut seen_lines = HashSet::new();
    if input
        .lines
        .iter()
        .any(|line| line.quantity_minor <= 0 || !seen_lines.insert(line.source_line_id))
    {
        return Err(bad_request(
            "Return quantities must be positive and each invoice line may appear once",
        ));
    }

    let request_hash = hash_request_payload(&input, "sales return")?;
    let mut tx = db.begin().await.map_err(database_error)?;
    if let IdempotencyOutcome::Replay(credit_note) = reserve_idempotency::<Invoice>(
        &mut tx,
        member.business_id,
        member.user_id,
        idempotency_key,
        &request_hash,
        "sales return",
    )
    .await?
    {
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
    .bind(member.business_id)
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
        return Err(not_found("Customer invoice not found"));
    };

    let source_lines = sqlx::query_as::<_, SalesReturnableLine>(SALES_RETURNABLE_LINES_QUERY)
        .bind(input.invoice_id)
        .bind(member.business_id)
        .fetch_all(&mut *tx)
        .await
        .map_err(database_error)?;

    let mut return_line_values = Vec::with_capacity(input.lines.len());
    let mut subtotal_minor = 0_i64;
    let mut discount_minor = 0_i64;
    let mut tax_minor = 0_i64;
    let mut cgst_minor = 0_i64;
    let mut sgst_minor = 0_i64;
    let mut igst_minor = 0_i64;
    let mut grand_total_minor = 0_i64;
    let mut cost_of_goods_sold_reversed_minor = 0_i64;

    for requested in &input.lines {
        let Some(source) = source_lines
            .iter()
            .find(|line| line.source_line_id == requested.source_line_id)
        else {
            return Err(bad_request("Return line does not belong to this invoice"));
        };
        let Some(item_id) = source.item_id else {
            return Err(bad_request("Returns are currently supported for catalog item lines only"));
        };
        let line_total = proportional_return_amount(
            source.source_total_minor,
            source.returned_total_minor,
            source.source_quantity_minor,
            source.returned_quantity_minor,
            requested.quantity_minor,
        )
        .map_err(bad_request)?;
        let line_tax = proportional_return_amount(
            source.source_tax_minor,
            source.returned_tax_minor,
            source.source_quantity_minor,
            source.returned_quantity_minor,
            requested.quantity_minor,
        )
        .map_err(bad_request)?;
        let line_cgst = proportional_return_amount(
            source.source_cgst_minor,
            source.returned_cgst_minor,
            source.source_quantity_minor,
            source.returned_quantity_minor,
            requested.quantity_minor,
        )
        .map_err(bad_request)?;
        let line_sgst = proportional_return_amount(
            source.source_sgst_minor,
            source.returned_sgst_minor,
            source.source_quantity_minor,
            source.returned_quantity_minor,
            requested.quantity_minor,
        )
        .map_err(bad_request)?;
        let line_igst = proportional_return_amount(
            source.source_igst_minor,
            source.returned_igst_minor,
            source.source_quantity_minor,
            source.returned_quantity_minor,
            requested.quantity_minor,
        )
        .map_err(bad_request)?;
        let line_discount = proportional_return_amount(
            source.source_discount_minor,
            source.returned_discount_minor,
            source.source_quantity_minor,
            source.returned_quantity_minor,
            requested.quantity_minor,
        )
        .map_err(bad_request)?;
        let line_cost_minor = proportional_return_amount(
            source.source_cost_minor,
            source.returned_cost_minor,
            source.source_quantity_minor,
            source.returned_quantity_minor,
            requested.quantity_minor,
        )
        .map_err(bad_request)?;

        let line_subtotal = line_total
            .checked_sub(line_tax)
            .ok_or_else(|| internal_error("Sales return tax exceeds line total"))?;
        subtotal_minor = subtotal_minor
            .checked_add(line_subtotal)
            .ok_or_else(|| bad_request("Sales return exceeds the supported range"))?;
        discount_minor = discount_minor
            .checked_add(line_discount)
            .ok_or_else(|| bad_request("Sales return discount exceeds supported range"))?;
        tax_minor = tax_minor
            .checked_add(line_tax)
            .ok_or_else(|| bad_request("Sales return tax exceeds the supported range"))?;
        cgst_minor += line_cgst;
        sgst_minor += line_sgst;
        igst_minor += line_igst;
        grand_total_minor = grand_total_minor
            .checked_add(line_total)
            .ok_or_else(|| bad_request("Sales return exceeds the supported range"))?;
        cost_of_goods_sold_reversed_minor = cost_of_goods_sold_reversed_minor
            .checked_add(line_cost_minor)
            .ok_or_else(|| bad_request("Sales return cost exceeds the supported range"))?;

        return_line_values.push((
            source.source_line_id,
            item_id,
            requested.quantity_minor,
            source.unit_cost_minor.unwrap_or(0),
            line_discount,
            line_subtotal,
            line_tax,
            line_cgst,
            line_sgst,
            line_igst,
            line_total,
            line_cost_minor,
        ));
    }

    if grand_total_minor <= 0 {
        return Err(bad_request(
            "Credit note value rounds to zero; return a larger quantity",
        ));
    }
    let new_returned_total = previously_returned
        .checked_add(grand_total_minor)
        .filter(|amount| *amount <= invoice_total)
        .ok_or_else(|| bad_request("Return exceeds the invoice total"))?;

    let document_number = next_document_number(
        &mut tx,
        member.business_id,
        "sales_return",
        "CN",
        input.return_date,
    )
    .await?;

    let return_transaction_id = Uuid::new_v4();
    sqlx::query(
        r#"INSERT INTO transactions (
               id, business_id, party_id, document_type, document_number,
               status, transaction_date, subtotal_minor, discount_minor,
               tax_minor, cgst_minor, sgst_minor, igst_minor,
               grand_total_minor, place_of_supply, finalized_at, created_by
           )
           VALUES ($1, $2, $3, 'sales_return', $4, 'finalized', $5,
                   $6, $7, $8, $9, $10, $11, $12, $13, NOW(), $14)"#,
    )
    .bind(return_transaction_id)
    .bind(member.business_id)
    .bind(party_id)
    .bind(&document_number)
    .bind(input.return_date)
    .bind(subtotal_minor)
    .bind(discount_minor)
    .bind(tax_minor)
    .bind(cgst_minor)
    .bind(sgst_minor)
    .bind(igst_minor)
    .bind(grand_total_minor)
    .bind(&place_of_supply)
    .bind(member.user_id)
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
    .bind(member.business_id)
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
        line_cgst,
        line_sgst,
        line_igst,
        line_total,
        line_cost_minor,
    ) in return_line_values
    {
        sqlx::query(
            r#"INSERT INTO sales_return_lines (
                   sales_return_id, source_line_id, item_id, quantity_minor,
                   subtotal_minor, discount_minor, tax_minor, cgst_minor,
                   sgst_minor, igst_minor, total_minor, cost_minor
               )
               VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)"#,
        )
        .bind(sales_return_id)
        .bind(source_line_id)
        .bind(item_id)
        .bind(quantity_minor)
        .bind(line_subtotal)
        .bind(line_discount)
        .bind(line_tax)
        .bind(line_cgst)
        .bind(line_sgst)
        .bind(line_igst)
        .bind(line_total)
        .bind(line_cost_minor)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;

        sqlx::query(
            r#"INSERT INTO stock_ledger (
                   business_id, item_id, movement_type, quantity_change_minor,
                   rate_minor, transaction_id, created_by
               )
               VALUES ($1, $2, 'sales_return', $3, $4, $5, $6)"#,
        )
        .bind(member.business_id)
        .bind(item_id)
        .bind(quantity_minor)
        .bind(cost_rate_minor)
        .bind(return_transaction_id)
        .bind(member.user_id)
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
    .bind(member.business_id)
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

    post_journal_entry(
        &mut tx,
        member.business_id,
        Some(return_transaction_id),
        input.return_date,
        &format!("Sales credit note {document_number}"),
        Some(member.user_id),
        &[
            ("4000", subtotal_minor, 0),
            ("2100", tax_minor, 0),
            ("1100", 0, grand_total_minor),
            ("1200", cost_of_goods_sold_reversed_minor, 0),
            ("6000", 0, cost_of_goods_sold_reversed_minor),
        ],
    )
    .await?;

    let response = Invoice {
        id: return_transaction_id,
        document_number: Some(document_number),
        status: "finalized".to_owned(),
        subtotal_minor,
        cgst_minor,
        sgst_minor,
        igst_minor,
        tax_minor,
        grand_total_minor,
    };

    write_audit_log(
        &mut *tx,
        AuditLogEntry {
            business_id: member.business_id,
            actor_user_id: member.user_id,
            action: "create",
            entity_type: "sales_return",
            entity_id: Some(return_transaction_id),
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
        "sales return",
    )
    .await?;

    tx.commit().await.map_err(database_error)?;
    Ok((StatusCode::CREATED, Json(response)))
}

#[utoipa::path(
    get,
    path = "/api/v1/transactions",
    params(
        ("q" = Option<String>, Query, description = "Search document number or party name"),
        ("document_type" = Option<String>, Query, description = "Filter by document_type"),
        ("payment_status" = Option<String>, Query, description = "Filter by payment_status")
    ),
    responses((status = 200, description = "Recent sales, quotation, and purchase transactions", body = [TransactionSummary]))
)]
pub async fn list_transactions(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<TransactionsQuery>,
) -> Result<Json<Vec<TransactionSummary>>, ApiError> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let member = verified_business_member(db, &headers).await?;
    let search = query
        .q
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| format!("%{s}%"));
    let doc_type = query
        .document_type
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let payment_status = query
        .payment_status
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let transactions = sqlx::query_as::<_, TransactionSummary>(
        r#"WITH tx_list AS (
               SELECT
                   t.id,
                   t.party_id,
                   t.document_type,
                   t.document_number,
                   t.transaction_date,
                   t.created_at,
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
                   t.source_transaction_id,
                   CASE
                       WHEN t.document_type = 'quotation' THEN t.status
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
                 AND ($2::TEXT IS NULL
                      OR COALESCE(t.document_number, '') ILIKE $2
                      OR COALESCE(p.name, 'Walk-in') ILIKE $2)
                 AND ($3::TEXT IS NULL OR t.document_type = $3)
           )
           SELECT id, party_id, document_type, document_number, transaction_date,
                  party_name, subtotal_minor, cgst_minor, sgst_minor, igst_minor,
                  tax_minor, grand_total_minor, amount_paid_minor,
                  amount_returned_minor, status, payment_status, source_transaction_id
           FROM tx_list
           WHERE ($4::TEXT IS NULL OR payment_status = $4)
           ORDER BY transaction_date DESC, created_at DESC
           LIMIT 100"#,
    )
    .bind(member.business_id)
    .bind(search)
    .bind(doc_type)
    .bind(payment_status)
    .fetch_all(db)
    .await
    .map_err(database_error)?;
    Ok(Json(transactions))
}
