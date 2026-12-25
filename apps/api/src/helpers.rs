use std::collections::{HashMap, HashSet};

use axum::http::HeaderMap;
use chrono::{Datelike, NaiveDate};
use serde::{Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use sqlx::{Executor, Postgres, Transaction};
use uuid::Uuid;

use crate::error::{ApiError, bad_request, conflict, database_error, internal_error};

pub enum IdempotencyOutcome<T> {
    Reserved,
    Replay(T),
}

pub fn extract_idempotency_key(headers: &HeaderMap) -> Result<&str, ApiError> {
    headers
        .get("idempotency-key")
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty() && value.len() <= 200)
        .ok_or_else(|| bad_request("A valid Idempotency-Key header is required"))
}

pub fn hash_request_payload<T: Serialize>(input: &T, context: &str) -> Result<String, ApiError> {
    let serialized = serde_json::to_vec(input).map_err(|error| {
        tracing::error!(error = %error, context, "failed to serialize request payload");
        internal_error(format!("Could not process {context}"))
    })?;
    Ok(format!("{:x}", Sha256::digest(serialized)))
}

pub async fn reserve_idempotency<T: DeserializeOwned>(
    tx: &mut Transaction<'_, Postgres>,
    business_id: Uuid,
    actor_user_id: Uuid,
    idempotency_key: &str,
    request_hash: &str,
    context: &str,
) -> Result<IdempotencyOutcome<T>, ApiError> {
    let reservation = sqlx::query(
        r#"INSERT INTO idempotency_records (business_id, actor_user_id, key, request_hash)
           VALUES ($1, $2, $3, $4)
           ON CONFLICT (business_id, key) DO NOTHING"#,
    )
    .bind(business_id)
    .bind(actor_user_id)
    .bind(idempotency_key)
    .bind(request_hash)
    .execute(&mut **tx)
    .await
    .map_err(database_error)?;

    if reservation.rows_affected() > 0 {
        return Ok(IdempotencyOutcome::Reserved);
    }

    let prior = sqlx::query_as::<_, (String, Option<serde_json::Value>)>(
        r#"SELECT request_hash, response_body
           FROM idempotency_records
           WHERE business_id = $1 AND key = $2
           FOR UPDATE"#,
    )
    .bind(business_id)
    .bind(idempotency_key)
    .fetch_one(&mut **tx)
    .await
    .map_err(database_error)?;

    if prior.0 != request_hash {
        return Err(conflict("Idempotency-Key was already used with a different request"));
    }

    let Some(response_body) = prior.1 else {
        return Err(conflict(format!("Matching {context} is still in progress")));
    };

    let stored: T = serde_json::from_value(response_body).map_err(|error| {
        tracing::error!(error = %error, context, "stored idempotency response is invalid");
        internal_error(format!("Stored {context} response is invalid"))
    })?;
    Ok(IdempotencyOutcome::Replay(stored))
}

pub async fn complete_idempotency<T: Serialize>(
    tx: &mut Transaction<'_, Postgres>,
    business_id: Uuid,
    idempotency_key: &str,
    status_code: i16,
    response: &T,
    context: &str,
) -> Result<(), ApiError> {
    let response_body = serde_json::to_value(response).map_err(|error| {
        tracing::error!(error = %error, context, "failed to serialize response");
        internal_error(format!("Could not save {context} response"))
    })?;
    sqlx::query(
        r#"UPDATE idempotency_records
           SET response_status = $3, response_body = $4
           WHERE business_id = $1 AND key = $2"#,
    )
    .bind(business_id)
    .bind(idempotency_key)
    .bind(status_code)
    .bind(response_body)
    .execute(&mut **tx)
    .await
    .map_err(database_error)?;
    Ok(())
}

pub fn indian_financial_year(date: NaiveDate) -> String {
    let calendar_year = date.year();
    let (year, next_year) = if date.month() >= 4 {
        (calendar_year, calendar_year + 1)
    } else {
        (calendar_year - 1, calendar_year)
    };
    format!("{}/{}", year, next_year % 100)
}

pub async fn next_document_number(
    tx: &mut Transaction<'_, Postgres>,
    business_id: Uuid,
    document_type: &str,
    default_prefix: &str,
    date: NaiveDate,
) -> Result<String, ApiError> {
    let financial_year = indian_financial_year(date);
    let series = sqlx::query_as::<_, (i64, String, i32)>(
        r#"INSERT INTO number_series (
               business_id, document_type, prefix, financial_year, next_number, padding
           )
           VALUES ($1, $2, $3, $4, 2, 4)
           ON CONFLICT (business_id, document_type, financial_year)
           DO UPDATE SET next_number = number_series.next_number + 1
           RETURNING next_number - 1, prefix, padding"#,
    )
    .bind(business_id)
    .bind(document_type)
    .bind(default_prefix)
    .bind(&financial_year)
    .fetch_one(&mut **tx)
    .await
    .map_err(database_error)?;

    Ok(format!(
        "{}/{}/{:0width$}",
        series.1,
        financial_year,
        series.0,
        width = series.2.max(1) as usize
    ))
}

pub fn normalize_pagination(limit: Option<i64>, offset: Option<i64>) -> (i64, i64) {
    let limit = limit.unwrap_or(100).clamp(1, 500);
    let offset = offset.unwrap_or(0).max(0);
    (limit, offset)
}

pub async fn post_journal_entry(
    tx: &mut Transaction<'_, Postgres>,
    business_id: Uuid,
    transaction_id: Option<Uuid>,
    entry_date: NaiveDate,
    description: &str,
    created_by: Option<Uuid>,
    lines: &[(&str, i64, i64)],
) -> Result<Uuid, ApiError> {
    let journal_entry_id = sqlx::query_scalar::<_, Uuid>(
        r#"INSERT INTO journal_entries (
               business_id, transaction_id, entry_date, description, created_by
           )
           VALUES ($1, $2, $3, $4, $5)
           RETURNING id"#,
    )
    .bind(business_id)
    .bind(transaction_id)
    .bind(entry_date)
    .bind(description)
    .bind(created_by)
    .fetch_one(&mut **tx)
    .await
    .map_err(database_error)?;

    let active_lines: Vec<(&str, i64, i64)> = lines
        .iter()
        .copied()
        .filter(|&(_, debit, credit)| debit != 0 || credit != 0)
        .collect();

    if active_lines.is_empty() {
        return Ok(journal_entry_id);
    }

    let mut unique_codes: Vec<String> = Vec::new();
    let mut seen_codes = HashSet::new();
    for &(code, _, _) in &active_lines {
        if seen_codes.insert(code) {
            unique_codes.push(code.to_owned());
        }
    }

    let accounts = sqlx::query_as::<_, (String, Uuid)>(
        r#"SELECT code, id FROM accounts
           WHERE business_id = $1 AND code = ANY($2) AND active = TRUE"#,
    )
    .bind(business_id)
    .bind(&unique_codes)
    .fetch_all(&mut **tx)
    .await
    .map_err(database_error)?;

    let account_map: HashMap<String, Uuid> = accounts.into_iter().collect();
    let mut account_ids = Vec::with_capacity(active_lines.len());
    let mut debits = Vec::with_capacity(active_lines.len());
    let mut credits = Vec::with_capacity(active_lines.len());

    for (code, debit_minor, credit_minor) in active_lines {
        let Some(&account_id) = account_map.get(code) else {
            return Err(internal_error("Required accounting account is missing"));
        };
        account_ids.push(account_id);
        debits.push(debit_minor);
        credits.push(credit_minor);
    }

    sqlx::query(
        r#"INSERT INTO journal_lines (
               journal_entry_id, account_id, debit_minor, credit_minor
           )
           SELECT $1, account_id, debit_minor, credit_minor
           FROM UNNEST($2::UUID[], $3::BIGINT[], $4::BIGINT[])
               AS t(account_id, debit_minor, credit_minor)"#,
    )
    .bind(journal_entry_id)
    .bind(&account_ids)
    .bind(&debits)
    .bind(&credits)
    .execute(&mut **tx)
    .await
    .map_err(database_error)?;

    Ok(journal_entry_id)
}

pub struct AuditLogEntry<'a> {
    pub business_id: Uuid,
    pub actor_user_id: Uuid,
    pub action: &'a str,
    pub entity_type: &'a str,
    pub entity_id: Option<Uuid>,
    pub before_data: Option<serde_json::Value>,
    pub after_data: Option<serde_json::Value>,
    pub idempotency_key: Option<&'a str>,
}

pub async fn write_audit_log<'e, 'a, E>(
    executor: E,
    entry: AuditLogEntry<'a>,
) -> Result<(), ApiError>
where
    E: Executor<'e, Database = Postgres>,
{
    sqlx::query(
        r#"INSERT INTO audit_log (
               business_id, actor_user_id, action, entity_type, entity_id,
               before_data, after_data, idempotency_key
           )
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8)"#,
    )
    .bind(entry.business_id)
    .bind(entry.actor_user_id)
    .bind(entry.action)
    .bind(entry.entity_type)
    .bind(entry.entity_id)
    .bind(entry.before_data)
    .bind(entry.after_data)
    .bind(entry.idempotency_key)
    .execute(executor)
    .await
    .map_err(database_error)?;
    Ok(())
}

pub fn validate_payment_mode(mode: &str) -> Result<(), ApiError> {
    if matches!(mode, "cash" | "upi" | "card" | "bank" | "cheque") {
        Ok(())
    } else {
        Err(bad_request("Unsupported payment mode"))
    }
}

pub fn payment_account_code(payment_mode: &str) -> &'static str {
    if payment_mode == "cash" {
        "1000"
    } else {
        "1010"
    }
}

pub fn calculate_invoice_line(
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

pub fn proportional_return_amount(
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

pub fn validate_gstin(raw: &str) -> Result<(String, String), &'static str> {
    let gstin = raw.trim().to_uppercase();
    let bytes = gstin.as_bytes();
    if bytes.len() != 15 {
        return Err("GSTIN must be 15 characters");
    }

    let is_valid_structure = bytes[0].is_ascii_digit()
        && bytes[1].is_ascii_digit()
        && bytes[2..7].iter().all(u8::is_ascii_uppercase)
        && bytes[7..11].iter().all(u8::is_ascii_digit)
        && bytes[11].is_ascii_uppercase()
        && (bytes[12].is_ascii_digit() && bytes[12] != b'0' || bytes[12].is_ascii_uppercase())
        && bytes[13] == b'Z'
        && (bytes[14].is_ascii_digit() || bytes[14].is_ascii_uppercase());

    if !is_valid_structure {
        return Err("GSTIN format is invalid");
    }

    let state_code = &gstin[0..2];
    let state_num: u8 = state_code.parse().map_err(|_| "Invalid GSTIN state code")?;
    if !((1..=38).contains(&state_num) || state_num == 97 || state_num == 99) {
        return Err("GSTIN state code is out of range");
    }

    let char_value = |byte: u8| -> Option<u32> {
        match byte {
            b'0'..=b'9' => Some(u32::from(byte - b'0')),
            b'A'..=b'Z' => Some(u32::from(byte - b'A') + 10),
            _ => None,
        }
    };
    let mut sum = 0_u32;
    for (idx, &byte) in bytes[0..14].iter().enumerate() {
        let value = char_value(byte).ok_or("GSTIN contains invalid characters")?;
        let factor = if idx % 2 == 0 { 1 } else { 2 };
        let product = value * factor;
        sum += (product / 36) + (product % 36);
    }
    let expected = (36 - (sum % 36)) % 36;
    let actual = char_value(bytes[14]).ok_or("GSTIN check digit is invalid")?;
    if actual != expected {
        return Err("GSTIN check digit is invalid");
    }

    Ok((gstin.clone(), state_code.to_owned()))
}

pub fn validate_pan(raw: &str) -> Result<String, &'static str> {
    let pan = raw.trim().to_uppercase();
    let bytes = pan.as_bytes();
    let valid = bytes.len() == 10
        && bytes[0..5].iter().all(u8::is_ascii_uppercase)
        && bytes[5..9].iter().all(u8::is_ascii_digit)
        && bytes[9].is_ascii_uppercase();
    if !valid {
        return Err("PAN must be 10 characters in AAAAA9999A format");
    }
    Ok(pan)
}

pub fn validate_state_code(raw: &str) -> Result<String, &'static str> {
    let code = raw.trim().to_owned();
    let bytes = code.as_bytes();
    if bytes.len() != 2 || !bytes.iter().all(u8::is_ascii_digit) {
        return Err("State code must be a 2-digit GST state code");
    }
    let num: u8 = code.parse().map_err(|_| "State code is invalid")?;
    if !((1..=38).contains(&num) || num == 97 || num == 99) {
        return Err("State code is out of range");
    }
    Ok(code)
}

pub fn csv_escape(value: &str) -> String {
    format!("\"{}\"", value.replace('"', "\"\""))
}

pub fn format_minor_decimal(minor: i64) -> String {
    let negative = minor < 0;
    let abs = minor.unsigned_abs();
    let rupees = abs / 100;
    let paise = abs % 100;
    if negative {
        format!("-{rupees}.{paise:02}")
    } else {
        format!("{rupees}.{paise:02}")
    }
}

pub fn format_qty_decimal(minor: i64) -> String {
    let negative = minor < 0;
    let abs = minor.unsigned_abs();
    let whole = abs / 1000;
    let frac = abs % 1000;
    let text = if frac == 0 {
        format!("{whole}")
    } else {
        let mut s = format!("{whole}.{frac:03}");
        while s.ends_with('0') {
            s.pop();
        }
        s
    };
    if negative { format!("-{text}") } else { text }
}

pub fn validate_pincode(raw: &str) -> Result<String, &'static str> {
    let pin = raw.trim().to_owned();
    if pin.len() != 6 || !pin.bytes().all(|b| b.is_ascii_digit()) {
        return Err("PIN code must be a 6-digit number");
    }
    if pin.starts_with('0') {
        return Err("PIN code cannot start with 0");
    }
    Ok(pin)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GstSplit {
    pub cgst_minor: i64,
    pub sgst_minor: i64,
    pub igst_minor: i64,
    pub is_inter_state: bool,
}

/// Splits aggregate GST (`tax_minor`) into CGST+SGST (intra-state) or IGST (inter-state).
/// Guarantees `cgst_minor + sgst_minor + igst_minor == tax_minor`.
pub fn split_gst(
    tax_minor: i64,
    business_state_code: Option<&str>,
    place_of_supply: Option<&str>,
) -> GstSplit {
    let is_inter_state = match (
        business_state_code.map(str::trim).filter(|s| !s.is_empty()),
        place_of_supply.map(str::trim).filter(|s| !s.is_empty()),
    ) {
        (Some(biz), Some(pos)) => biz != pos,
        _ => false,
    };

    if tax_minor == 0 {
        return GstSplit {
            cgst_minor: 0,
            sgst_minor: 0,
            igst_minor: 0,
            is_inter_state,
        };
    }

    if is_inter_state {
        GstSplit {
            cgst_minor: 0,
            sgst_minor: 0,
            igst_minor: tax_minor,
            is_inter_state: true,
        }
    } else {
        let cgst_minor = tax_minor / 2;
        let sgst_minor = tax_minor - cgst_minor;
        GstSplit {
            cgst_minor,
            sgst_minor,
            igst_minor: 0,
            is_inter_state: false,
        }
    }
}

pub fn indian_state_name(code: &str) -> Option<&'static str> {
    match code.trim() {
        "01" => Some("Jammu and Kashmir"),
        "02" => Some("Himachal Pradesh"),
        "03" => Some("Punjab"),
        "04" => Some("Chandigarh"),
        "05" => Some("Uttarakhand"),
        "06" => Some("Haryana"),
        "07" => Some("Delhi"),
        "08" => Some("Rajasthan"),
        "09" => Some("Uttar Pradesh"),
        "10" => Some("Bihar"),
        "11" => Some("Sikkim"),
        "12" => Some("Arunachal Pradesh"),
        "13" => Some("Nagaland"),
        "14" => Some("Manipur"),
        "15" => Some("Mizoram"),
        "16" => Some("Tripura"),
        "17" => Some("Meghalaya"),
        "18" => Some("Assam"),
        "19" => Some("West Bengal"),
        "20" => Some("Jharkhand"),
        "21" => Some("Odisha"),
        "22" => Some("Chhattisgarh"),
        "23" => Some("Madhya Pradesh"),
        "24" => Some("Gujarat"),
        "26" => Some("Dadra and Nagar Haveli and Daman and Diu"),
        "27" => Some("Maharashtra"),
        "29" => Some("Karnataka"),
        "30" => Some("Goa"),
        "31" => Some("Lakshadweep"),
        "32" => Some("Kerala"),
        "33" => Some("Tamil Nadu"),
        "34" => Some("Puducherry"),
        "35" => Some("Andaman and Nicobar Islands"),
        "36" => Some("Telangana"),
        "37" => Some("Andhra Pradesh"),
        "38" => Some("Ladakh"),
        "97" => Some("Other Territory"),
        _ => None,
    }
}

pub fn state_code_from_name(name: &str) -> Option<&'static str> {
    match name.trim().to_lowercase().as_str() {
        "jammu and kashmir" | "jammu & kashmir" => Some("01"),
        "himachal pradesh" => Some("02"),
        "punjab" => Some("03"),
        "chandigarh" => Some("04"),
        "uttarakhand" => Some("05"),
        "haryana" => Some("06"),
        "delhi" | "nct of delhi" => Some("07"),
        "rajasthan" => Some("08"),
        "uttar pradesh" => Some("09"),
        "bihar" => Some("10"),
        "sikkim" => Some("11"),
        "arunachal pradesh" => Some("12"),
        "nagaland" => Some("13"),
        "manipur" => Some("14"),
        "mizoram" => Some("15"),
        "tripura" => Some("16"),
        "meghalaya" => Some("17"),
        "assam" => Some("18"),
        "west bengal" => Some("19"),
        "jharkhand" => Some("20"),
        "odisha" | "orissa" => Some("21"),
        "chhattisgarh" => Some("22"),
        "madhya pradesh" => Some("23"),
        "gujarat" => Some("24"),
        "dadra and nagar haveli and daman and diu" | "daman and diu" => Some("26"),
        "maharashtra" => Some("27"),
        "karnataka" => Some("29"),
        "goa" => Some("30"),
        "lakshadweep" => Some("31"),
        "kerala" => Some("32"),
        "tamil nadu" => Some("33"),
        "puducherry" | "pondicherry" => Some("34"),
        "andaman and nicobar islands" => Some("35"),
        "telangana" => Some("36"),
        "andhra pradesh" => Some("37"),
        "ladakh" => Some("38"),
        "other territory" => Some("97"),
        _ => None,
    }
}

pub fn amount_in_words_inr(minor: i64) -> String {
    if minor == 0 {
        return "Rupees Zero Only".to_owned();
    }
    let abs = minor.unsigned_abs();
    let rupees = abs / 100;
    let paise = abs % 100;

    fn words_below_100(n: u64) -> String {
        const ONES: [&str; 20] = [
            "", "One", "Two", "Three", "Four", "Five", "Six", "Seven", "Eight", "Nine", "Ten",
            "Eleven", "Twelve", "Thirteen", "Fourteen", "Fifteen", "Sixteen", "Seventeen",
            "Eighteen", "Nineteen",
        ];
        const TENS: [&str; 10] = [
            "", "", "Twenty", "Thirty", "Forty", "Fifty", "Sixty", "Seventy", "Eighty", "Ninety",
        ];
        if n < 20 {
            ONES[n as usize].to_owned()
        } else {
            let ten = TENS[(n / 10) as usize];
            let one = ONES[(n % 10) as usize];
            if one.is_empty() {
                ten.to_owned()
            } else {
                format!("{ten} {one}")
            }
        }
    }

    fn words_below_1000(n: u64) -> String {
        if n < 100 {
            words_below_100(n)
        } else {
            let h = n / 100;
            let rem = n % 100;
            if rem == 0 {
                format!("{} Hundred", words_below_100(h))
            } else {
                format!("{} Hundred {}", words_below_100(h), words_below_100(rem))
            }
        }
    }

    fn indian_words(mut n: u64) -> String {
        if n == 0 {
            return "Zero".to_owned();
        }
        let mut parts = Vec::new();
        let crore = n / 10_000_000;
        if crore > 0 {
            parts.push(format!("{} Crore", indian_words(crore)));
            n %= 10_000_000;
        }
        let lakh = n / 100_000;
        if lakh > 0 {
            parts.push(format!("{} Lakh", words_below_100(lakh)));
            n %= 100_000;
        }
        let thousand = n / 1_000;
        if thousand > 0 {
            parts.push(format!("{} Thousand", words_below_100(thousand)));
            n %= 1_000;
        }
        if n > 0 {
            parts.push(words_below_1000(n));
        }
        parts.join(" ")
    }

    let prefix = if minor < 0 { "Minus " } else { "" };
    if paise == 0 {
        format!("{prefix}Rupees {} Only", indian_words(rupees))
    } else if rupees == 0 {
        format!("{prefix}Paise {} Only", words_below_100(paise))
    } else {
        format!(
            "{prefix}Rupees {} and {} Paise Only",
            indian_words(rupees),
            words_below_100(paise)
        )
    }
}

pub fn validate_ifsc(raw: &str) -> Result<String, &'static str> {
    let code = raw.trim().to_uppercase();
    let bytes = code.as_bytes();
    let valid = bytes.len() == 11
        && bytes[0..4].iter().all(u8::is_ascii_uppercase)
        && bytes[4] == b'0'
        && bytes[5..11].iter().all(u8::is_ascii_alphanumeric);
    if !valid {
        return Err("IFSC code must be 11 characters in AAAA0XXXXXX format");
    }
    Ok(code)
}

pub fn decode_base64(input: &str) -> Option<Vec<u8>> {
    fn val(b: u8) -> Option<u32> {
        match b {
            b'A'..=b'Z' => Some(u32::from(b - b'A')),
            b'a'..=b'z' => Some(u32::from(b - b'a') + 26),
            b'0'..=b'9' => Some(u32::from(b - b'0') + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }

    let cleaned: Vec<u8> = input
        .bytes()
        .filter(|b| !matches!(b, b' ' | b'\n' | b'\r' | b'\t'))
        .collect();
    if cleaned.is_empty() || !cleaned.len().is_multiple_of(4) {
        return None;
    }

    let mut out = Vec::with_capacity((cleaned.len() / 4) * 3);
    for chunk in cleaned.as_chunks::<4>().0 {
        let a = val(chunk[0])?;
        let b = val(chunk[1])?;
        let pad_c = chunk[2] == b'=';
        let pad_d = chunk[3] == b'=';
        let c = if pad_c { 0 } else { val(chunk[2])? };
        let d = if pad_d { 0 } else { val(chunk[3])? };
        let n = (a << 18) | (b << 12) | (c << 6) | d;
        out.push(((n >> 16) & 0xff) as u8);
        if !pad_c {
            out.push(((n >> 8) & 0xff) as u8);
        }
        if !pad_d {
            out.push((n & 0xff) as u8);
        }
    }
    Some(out)
}

pub const MAX_BRANDING_IMAGE_BYTES: usize = 512 * 1024;

pub fn validate_image_data_url(raw: &str, label: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    let (prefix, b64) = if let Some(rest) = trimmed.strip_prefix("data:image/jpeg;base64,") {
        ("data:image/jpeg;base64,", rest)
    } else if let Some(rest) = trimmed.strip_prefix("data:image/png;base64,") {
        ("data:image/png;base64,", rest)
    } else {
        return Err(format!("{label} must be a PNG or JPEG data URL"));
    };

    let bytes = decode_base64(b64).ok_or_else(|| format!("{label} has invalid base64 image data"))?;
    if bytes.is_empty() {
        return Err(format!("{label} image is empty"));
    }
    if bytes.len() > MAX_BRANDING_IMAGE_BYTES {
        return Err(format!("{label} image must be 512 KB or smaller"));
    }
    if prefix.contains("jpeg") && (bytes.len() < 3 || bytes[0] != 0xFF || bytes[1] != 0xD8) {
        return Err(format!("{label} is not a valid JPEG image"));
    }
    if prefix.contains("png")
        && (bytes.len() < 8 || &bytes[0..8] != b"\x89PNG\r\n\x1a\n")
    {
        return Err(format!("{label} is not a valid PNG image"));
    }
    Ok(trimmed.to_owned())
}

pub fn decode_jpeg_data_url(data_url: &str) -> Option<Vec<u8>> {
    let b64 = data_url
        .trim()
        .strip_prefix("data:image/jpeg;base64,")
        .or_else(|| data_url.trim().strip_prefix("data:image/jpg;base64,"))?;
    let bytes = decode_base64(b64)?;
    if bytes.len() > 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 {
        Some(bytes)
    } else {
        None
    }
}
