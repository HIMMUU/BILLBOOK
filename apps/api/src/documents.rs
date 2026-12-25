use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use axum::{
    Json,
    extract::{Path as AxumPath, Query, State},
    http::{HeaderMap, HeaderValue, header},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use sqlx::{Postgres, Transaction};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    auth::verified_business_member,
    error::{
        ApiError, AppState, bad_request, database_error, internal_error, not_found,
        service_unavailable,
    },
    helpers::{
        AuditLogEntry, calculate_invoice_line, next_document_number, normalize_pagination,
        payment_account_code, post_journal_entry, split_gst, validate_state_code, write_audit_log,
    },
    pdf::{
        InvoiceStyle, PdfBankDetails, PdfDocument, PdfLine, PdfParty, PdfPaymentRecord,
        format_address_json, render_document_pdf,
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
    pub party_id: Option<Uuid>,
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
    pub invoice_style: InvoiceStyle,
    pub bank_details: DocumentBankDetails,
    pub seller: DocumentPartyDetail,
    pub buyer: Option<DocumentPartyDetail>,
    pub lines: Vec<DocumentLineDetail>,
    pub payments: Vec<DocumentPaymentDetail>,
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
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

pub struct ResolvedLine {
    pub item_id: Option<Uuid>,
    pub item_name: String,
    pub description: Option<String>,
    pub hsn_sac: Option<String>,
    pub quantity_minor: i64,
    pub unit: String,
    pub unit_price_minor: i64,
    pub unit_cost_minor: i64,
    pub discount_minor: i64,
    pub tax_rate_basis_points: i32,
    pub cgst_minor: i64,
    pub sgst_minor: i64,
    pub igst_minor: i64,
    pub tax_minor: i64,
    pub line_total_minor: i64,
}

pub struct ResolvedDocument {
    pub place_of_supply: Option<String>,
    pub subtotal_minor: i64,
    pub discount_minor: i64,
    pub cgst_minor: i64,
    pub sgst_minor: i64,
    pub igst_minor: i64,
    pub tax_minor: i64,
    pub grand_total_minor: i64,
    pub cost_of_goods_sold_minor: i64,
    pub lines: Vec<ResolvedLine>,
}

#[derive(sqlx::FromRow)]
struct CatalogItemRow {
    id: Uuid,
    name: String,
    description: Option<String>,
    hsn_sac: Option<String>,
    unit: String,
    sale_price_minor: i64,
    purchase_price_minor: i64,
    tax_rate_basis_points: i32,
}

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
        state_code.filter(|s| !s.trim().is_empty()).or_else(|| {
            gstin.and_then(|g| if g.len() >= 2 { Some(g[..2].to_owned()) } else { None })
        })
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

pub async fn resolve_document_lines(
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

    let mut item_ids: Vec<Uuid> = Vec::new();
    let mut seen_ids = HashSet::new();
    for line in lines {
        if let Some(item_id) = line.item_id
            && seen_ids.insert(item_id)
        {
            item_ids.push(item_id);
        }
    }

    let catalog_map: HashMap<Uuid, CatalogItemRow> = if item_ids.is_empty() {
        HashMap::new()
    } else {
        let rows = sqlx::query_as::<_, CatalogItemRow>(
            r#"SELECT id, name, description, hsn_sac, unit,
                      sale_price_minor, purchase_price_minor, tax_rate_basis_points
               FROM items
               WHERE business_id = $1 AND deleted_at IS NULL AND id = ANY($2)"#,
        )
        .bind(business_id)
        .bind(&item_ids)
        .fetch_all(&mut **tx)
        .await
        .map_err(database_error)?;
        rows.into_iter().map(|row| (row.id, row)).collect()
    };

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
            let Some(row) = catalog_map.get(&item_id) else {
                return Err(not_found("Item not found"));
            };

            let name = line
                .item_name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| row.name.clone());
            let desc = line
                .description
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .or_else(|| row.description.clone());
            let hsn = line
                .hsn_sac
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .or_else(|| row.hsn_sac.clone());
            let unit = line
                .unit
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| row.unit.clone());
            let price = line.unit_price_minor.unwrap_or(row.sale_price_minor);
            let tax_rate = line
                .tax_rate_basis_points
                .unwrap_or(row.tax_rate_basis_points);
            (name, desc, hsn, unit, price, row.purchase_price_minor, tax_rate)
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

pub async fn insert_transaction_lines(
    tx: &mut Transaction<'_, Postgres>,
    transaction_id: Uuid,
    lines: &[ResolvedLine],
) -> Result<(), ApiError> {
    if lines.is_empty() {
        return Ok(());
    }
    let count = lines.len();
    let mut item_ids = Vec::with_capacity(count);
    let mut item_names = Vec::with_capacity(count);
    let mut descriptions = Vec::with_capacity(count);
    let mut hsn_sacs = Vec::with_capacity(count);
    let mut quantities = Vec::with_capacity(count);
    let mut units = Vec::with_capacity(count);
    let mut unit_prices = Vec::with_capacity(count);
    let mut discounts = Vec::with_capacity(count);
    let mut tax_rates = Vec::with_capacity(count);
    let mut taxes = Vec::with_capacity(count);
    let mut cgsts = Vec::with_capacity(count);
    let mut sgsts = Vec::with_capacity(count);
    let mut igsts = Vec::with_capacity(count);
    let mut totals = Vec::with_capacity(count);
    let mut unit_costs = Vec::with_capacity(count);
    let mut sort_orders = Vec::with_capacity(count);

    for (sort_order, line) in lines.iter().enumerate() {
        item_ids.push(line.item_id);
        item_names.push(line.item_name.clone());
        descriptions.push(line.description.clone());
        hsn_sacs.push(line.hsn_sac.clone());
        quantities.push(line.quantity_minor);
        units.push(line.unit.clone());
        unit_prices.push(line.unit_price_minor);
        discounts.push(line.discount_minor);
        tax_rates.push(line.tax_rate_basis_points);
        taxes.push(line.tax_minor);
        cgsts.push(line.cgst_minor);
        sgsts.push(line.sgst_minor);
        igsts.push(line.igst_minor);
        totals.push(line.line_total_minor);
        unit_costs.push(line.unit_cost_minor);
        sort_orders.push(sort_order as i32);
    }

    sqlx::query(
        r#"INSERT INTO transaction_lines (
               transaction_id, item_id, item_name, description, hsn_sac,
               quantity_minor, unit, unit_price_minor, discount_minor,
               tax_rate_basis_points, tax_minor, cgst_minor, sgst_minor,
               igst_minor, line_total_minor, unit_cost_minor, sort_order
           )
           SELECT
               $1, item_id, item_name, description, hsn_sac,
               quantity_minor, unit, unit_price_minor, discount_minor,
               tax_rate_basis_points, tax_minor, cgst_minor, sgst_minor,
               igst_minor, line_total_minor, unit_cost_minor, sort_order
           FROM UNNEST(
               $2::UUID[], $3::TEXT[], $4::TEXT[], $5::TEXT[],
               $6::BIGINT[], $7::TEXT[], $8::BIGINT[], $9::BIGINT[],
               $10::INTEGER[], $11::BIGINT[], $12::BIGINT[], $13::BIGINT[],
               $14::BIGINT[], $15::BIGINT[], $16::BIGINT[], $17::INTEGER[]
           ) AS t(
               item_id, item_name, description, hsn_sac,
               quantity_minor, unit, unit_price_minor, discount_minor,
               tax_rate_basis_points, tax_minor, cgst_minor, sgst_minor,
               igst_minor, line_total_minor, unit_cost_minor, sort_order
           )"#,
    )
    .bind(transaction_id)
    .bind(&item_ids)
    .bind(&item_names)
    .bind(&descriptions)
    .bind(&hsn_sacs)
    .bind(&quantities)
    .bind(&units)
    .bind(&unit_prices)
    .bind(&discounts)
    .bind(&tax_rates)
    .bind(&taxes)
    .bind(&cgsts)
    .bind(&sgsts)
    .bind(&igsts)
    .bind(&totals)
    .bind(&unit_costs)
    .bind(&sort_orders)
    .execute(&mut **tx)
    .await
    .map_err(database_error)?;
    Ok(())
}

pub struct FinalizedInvoiceParams<'a> {
    pub business_id: Uuid,
    pub actor_user_id: Uuid,
    pub party_id: Option<Uuid>,
    pub transaction_date: chrono::NaiveDate,
    pub due_date: Option<chrono::NaiveDate>,
    pub amount_paid_minor: i64,
    pub payment_mode: &'a str,
    pub notes: Option<&'a str>,
    pub source_transaction_id: Option<Uuid>,
    pub resolved: &'a ResolvedDocument,
    pub idempotency_key: &'a str,
}

pub async fn post_finalized_invoice(
    tx: &mut Transaction<'_, Postgres>,
    params: FinalizedInvoiceParams<'_>,
) -> Result<Invoice, ApiError> {
    let FinalizedInvoiceParams {
        business_id,
        actor_user_id,
        party_id,
        transaction_date,
        due_date,
        amount_paid_minor,
        payment_mode,
        notes,
        source_transaction_id,
        resolved,
        idempotency_key,
    } = params;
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

    insert_transaction_lines(tx, invoice_id, &resolved.lines).await?;

    let mut stock_item_ids = Vec::new();
    let mut stock_qtys = Vec::new();
    let mut stock_rates = Vec::new();
    for line in &resolved.lines {
        if let Some(item_id) = line.item_id {
            stock_item_ids.push(item_id);
            stock_qtys.push(-line.quantity_minor);
            stock_rates.push(line.unit_cost_minor);
        }
    }
    if !stock_item_ids.is_empty() {
        sqlx::query(
            r#"INSERT INTO stock_ledger (
                   business_id, item_id, movement_type, quantity_change_minor,
                   rate_minor, transaction_id, created_by
               )
               SELECT $1, item_id, 'sale', quantity_minor, rate_minor, $5, $6
               FROM UNNEST($2::UUID[], $3::BIGINT[], $4::BIGINT[])
                   AS t(item_id, quantity_minor, rate_minor)"#,
        )
        .bind(business_id)
        .bind(&stock_item_ids)
        .bind(&stock_qtys)
        .bind(&stock_rates)
        .bind(invoice_id)
        .bind(actor_user_id)
        .execute(&mut **tx)
        .await
        .map_err(database_error)?;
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
    invoice_style: serde_json::Value,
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
                  bank_ifsc, bank_branch, terms_and_conditions, invoice_style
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
        party_id: header.party_id,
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
        invoice_style: InvoiceStyle::from_json(Some(&biz.invoice_style)),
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
    let member = verified_business_member(db, &state, &headers).await?;
    let detail = load_document_detail(db, member.business_id, document_id).await?;
    Ok(Json(detail))
}

#[derive(Deserialize)]
pub struct PdfQuery {
    pub inline: Option<String>,
}

impl PdfQuery {
    pub fn is_inline(&self) -> bool {
        self.inline.as_deref().is_some_and(|raw| {
            matches!(
                raw.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            )
        })
    }
}

#[utoipa::path(
    get,
    path = "/api/v1/documents/{document_id}/pdf",
    params(
        ("document_id" = Uuid, Path, description = "Invoice or quotation ID"),
        ("inline" = Option<bool>, Query, description = "When true, return inline Content-Disposition for browser viewing")
    ),
    responses((status = 200, description = "Generated A4 PDF document"))
)]
pub async fn get_document_pdf(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(document_id): AxumPath<Uuid>,
    Query(query): Query<PdfQuery>,
) -> Result<Response, ApiError> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let member = verified_business_member(db, &state, &headers).await?;
    let detail = load_document_detail(db, member.business_id, document_id).await?;

    let doc_number = detail
        .document_number
        .clone()
        .unwrap_or_else(|| detail.id.to_string());
    let doc_type = detail.document_type.clone();
    let pdf_doc = PdfDocument {
        document_type: detail.document_type,
        document_number: doc_number.clone(),
        status: detail.status,
        payment_status: Some(detail.payment_status),
        transaction_date: detail.transaction_date.to_string(),
        due_date: detail.due_date.map(|d| d.to_string()),
        place_of_supply: detail.place_of_supply,
        source_quotation_number: detail.source_quotation_number,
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
        style: detail.invoice_style,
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
    let bytes = tokio::task::spawn_blocking(move || render_document_pdf(&pdf_doc))
        .await
        .map_err(|_| internal_error("Failed to generate PDF document"))?;
    state
        .metrics
        .record_pdf_render(render_started.elapsed().as_millis() as u64);
    let safe_name: String = doc_number
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' })
        .collect();
    let filename = format!("{doc_type}-{safe_name}.pdf");

    let mut response = bytes.into_response();
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/pdf"),
    );
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-store"),
    );
    let disp_type = if query.is_inline() {
        "inline"
    } else {
        "attachment"
    };
    if let Ok(disposition) =
        HeaderValue::from_str(&format!("{disp_type}; filename=\"{filename}\""))
    {
        response
            .headers_mut()
            .insert(header::CONTENT_DISPOSITION, disposition);
    }
    Ok(response)
}

#[utoipa::path(
    get,
    path = "/api/v1/transactions",
    params(
        ("q" = Option<String>, Query, description = "Search document number or party name"),
        ("document_type" = Option<String>, Query, description = "Filter by document_type"),
        ("payment_status" = Option<String>, Query, description = "Filter by payment_status"),
        ("limit" = Option<i64>, Query, description = "Page size (default 100, max 500)"),
        ("offset" = Option<i64>, Query, description = "Offset for pagination (default 0)")
    ),
    responses((status = 200, description = "Recent sales, quotation, and purchase transactions", body = [TransactionSummary]))
)]
pub async fn list_transactions(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<TransactionsQuery>,
) -> Result<Json<Vec<TransactionSummary>>, ApiError> {
    let db = state.db.as_ref().ok_or_else(service_unavailable)?;
    let member = verified_business_member(db, &state, &headers).await?;
    let (limit, offset) = normalize_pagination(query.limit, query.offset);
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
           LIMIT $5 OFFSET $6"#,
    )
    .bind(member.business_id)
    .bind(search)
    .bind(doc_type)
    .bind(payment_status)
    .bind(limit)
    .bind(offset)
    .fetch_all(db)
    .await
    .map_err(database_error)?;
    Ok(Json(transactions))
}
