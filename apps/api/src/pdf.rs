use crate::helpers::{
    amount_in_words_inr, decode_jpeg_data_url, format_minor_decimal, format_qty_decimal,
    indian_state_name,
};

#[derive(Debug, Clone)]
pub struct PdfParty {
    pub name: String,
    pub contact_name: Option<String>,
    pub address_lines: Vec<String>,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub gstin: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct PdfBankDetails {
    pub account_name: Option<String>,
    pub bank_name: Option<String>,
    pub account_number: Option<String>,
    pub ifsc: Option<String>,
    pub branch: Option<String>,
}

impl PdfBankDetails {
    pub fn has_any(&self) -> bool {
        self.account_name.is_some()
            || self.bank_name.is_some()
            || self.account_number.is_some()
            || self.ifsc.is_some()
            || self.branch.is_some()
    }
}

#[derive(Debug, Clone)]
pub struct PdfPaymentRecord {
    pub payment_date: String,
    pub payment_mode: String,
    pub reference: Option<String>,
    pub amount_minor: i64,
}

#[derive(Debug, Clone)]
pub struct PdfLine {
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
    pub line_total_minor: i64,
}

#[derive(Debug, Clone)]
pub struct PdfDocument {
    pub document_type: String,
    pub document_number: String,
    pub status: String,
    pub payment_status: Option<String>,
    pub transaction_date: String,
    pub due_date: Option<String>,
    pub place_of_supply: Option<String>,
    pub source_quotation_number: Option<String>,
    pub seller: PdfParty,
    pub buyer: Option<PdfParty>,
    pub bank_details: PdfBankDetails,
    pub logo_data_url: Option<String>,
    pub stamp_signature_data_url: Option<String>,
    pub terms_and_conditions: Option<String>,
    pub lines: Vec<PdfLine>,
    pub payments: Vec<PdfPaymentRecord>,
    pub subtotal_minor: i64,
    pub discount_minor: i64,
    pub cgst_minor: i64,
    pub sgst_minor: i64,
    pub igst_minor: i64,
    pub tax_minor: i64,
    pub grand_total_minor: i64,
    pub amount_paid_minor: i64,
    pub notes: Option<String>,
}

#[derive(Debug, Clone)]
pub struct PdfSummaryRow {
    pub sequence: usize,
    pub customer_name: String,
    pub invoice_date: String,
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

#[derive(Debug, Clone)]
pub struct PdfSummary {
    pub title: String,
    pub period_label: String,
    pub seller: PdfParty,
    pub bank_details: PdfBankDetails,
    pub logo_data_url: Option<String>,
    pub stamp_signature_data_url: Option<String>,
    pub rows: Vec<PdfSummaryRow>,
}

#[derive(Debug, Clone)]
struct PdfImage {
    bytes: Vec<u8>,
    width: u32,
    height: u32,
    color_space: &'static str,
}

/// Safely truncates text by Unicode scalar count (never slices mid-UTF-8 char).
fn truncate_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    let keep = max_chars.saturating_sub(3);
    let prefix: String = text.chars().take(keep).collect();
    format!("{prefix}...")
}

/// Parses a baseline/sequential/progressive 8-bit JPEG SOF marker for PDF `/DCTDecode`.
/// Stops at SOS (`0xDA`) so compressed scan bytes cannot spoof a header, and rejects
/// lossless (`0xC3`) or truncated JPEGs that break browser PDF viewers.
fn parse_jpeg(bytes: &[u8]) -> Option<PdfImage> {
    if bytes.len() < 16 || bytes.len() > 512 * 1024 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return None;
    }
    // Require an EOI marker near the tail so truncated uploads never corrupt the PDF.
    let tail_start = bytes.len().saturating_sub(16);
    if !bytes[tail_start..].windows(2).any(|w| w == [0xFF, 0xD9]) {
        return None;
    }

    let mut i = 2;
    while i + 3 < bytes.len() {
        if bytes[i] != 0xFF {
            i += 1;
            continue;
        }
        while i < bytes.len() && bytes[i] == 0xFF {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let marker = bytes[i];
        i += 1;
        if marker == 0xD8 || marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
            continue;
        }
        // Stop before Start of Scan (entropy data) or End of Image.
        if marker == 0xDA || marker == 0xD9 {
            break;
        }
        if i + 2 > bytes.len() {
            break;
        }
        let seg_len = u16::from_be_bytes([bytes[i], bytes[i + 1]]) as usize;
        if seg_len < 2 || i + seg_len > bytes.len() {
            break;
        }
        // SOF0 (Baseline), SOF1 (Extended Sequential), SOF2 (Progressive)
        if matches!(marker, 0xC0..=0xC2) && seg_len >= 8 && i + 8 <= bytes.len() {
            let precision = bytes[i + 2];
            if precision != 8 {
                return None;
            }
            let height = u16::from_be_bytes([bytes[i + 3], bytes[i + 4]]) as u32;
            let width = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as u32;
            let components = bytes[i + 7];
            let color_space = match components {
                1 => "/DeviceGray",
                3 => "/DeviceRGB",
                4 => "/DeviceCMYK",
                _ => return None,
            };
            if (1..=4096).contains(&width) && (1..=4096).contains(&height) {
                return Some(PdfImage {
                    bytes: bytes.to_vec(),
                    width,
                    height,
                    color_space,
                });
            }
            return None;
        }
        i += seg_len;
    }
    None
}

fn image_from_data_url(data_url: Option<&str>, label: &str) -> Option<PdfImage> {
    let url = data_url?.trim();
    if url.is_empty() {
        return None;
    }
    let Some(raw) = decode_jpeg_data_url(url) else {
        tracing::warn!(image = label, "skipping non-JPEG or invalid branding image in PDF");
        return None;
    };
    let parsed = parse_jpeg(&raw);
    if parsed.is_none() {
        tracing::warn!(image = label, bytes = raw.len(), "skipping unsupported/corrupt JPEG in PDF");
    }
    parsed
}

fn fit_image(img: &PdfImage, max_w: f32, max_h: f32) -> (f32, f32) {
    let w = (img.width as f32).max(1.0);
    let h = (img.height as f32).max(1.0);
    let scale = (max_w / w).min(max_h / h);
    let safe_scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    (w * safe_scale, h * safe_scale)
}

pub fn format_address_json(addr: Option<&serde_json::Value>) -> Vec<String> {
    let Some(obj) = addr.and_then(|v| v.as_object()) else {
        return Vec::new();
    };
    let get = |key: &str| {
        obj.get(key)
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
    };
    let mut lines = Vec::new();
    if let Some(l1) = get("line1") {
        lines.push(l1.to_owned());
    }
    if let Some(l2) = get("line2") {
        lines.push(l2.to_owned());
    }
    let state_part = get("state").or_else(|| get("state_code").and_then(indian_state_name));
    let pin_part = get("pincode");
    match (state_part, pin_part) {
        (Some(s), Some(p)) => lines.push(format!("{s} - {p}")),
        (Some(s), None) => lines.push(s.to_owned()),
        (None, Some(p)) => lines.push(format!("PIN: {p}")),
        (None, None) => {}
    }
    lines
}

fn pdf_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '(' => out.push_str("\\("),
            ')' => out.push_str("\\)"),
            '₹' => out.push_str("Rs. "),
            '–' | '—' => out.push('-'),
            '’' | '‘' => out.push('\''),
            '“' | '”' => out.push('"'),
            '·' | '•' => out.push('-'),
            c if c.is_ascii() && !c.is_ascii_control() => out.push(c),
            '\t' => out.push(' '),
            _ => out.push('?'),
        }
    }
    out
}

fn wrap_text(text: &str, max_chars: usize) -> Vec<String> {
    let mut result = Vec::new();
    for raw_line in text.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut current = String::new();
        for word in trimmed.split_whitespace() {
            if current.is_empty() {
                if word.len() > max_chars {
                    let mut start = 0;
                    let chars: Vec<char> = word.chars().collect();
                    while start < chars.len() {
                        let end = (start + max_chars).min(chars.len());
                        result.push(chars[start..end].iter().collect());
                        start = end;
                    }
                } else {
                    current.push_str(word);
                }
            } else if current.len() + 1 + word.len() <= max_chars {
                current.push(' ');
                current.push_str(word);
            } else {
                result.push(std::mem::take(&mut current));
                current.push_str(word);
            }
        }
        if !current.is_empty() {
            result.push(current);
        }
    }
    result
}

fn estimate_text_width(text: &str, font_size: f32) -> f32 {
    let mut units = 0.0_f32;
    for ch in text.chars() {
        units += match ch {
            'i' | 'l' | 'I' | '!' | '.' | ',' | ':' | ';' | '|' | '\'' => 0.28,
            'f' | 'j' | 'r' | 't' | '-' | '(' | ')' => 0.36,
            'm' | 'w' | 'M' | 'W' => 0.82,
            'A'..='Z' => 0.66,
            '0'..='9' => 0.56,
            ' ' => 0.28,
            _ => 0.52,
        };
    }
    units * font_size
}

struct PageBuilder {
    ops: String,
}

impl PageBuilder {
    fn new() -> Self {
        Self { ops: String::new() }
    }

    fn set_fill_rgb(&mut self, r: f32, g: f32, b: f32) {
        self.ops.push_str(&format!("{r:.3} {g:.3} {b:.3} rg\n"));
    }

    fn set_stroke_rgb(&mut self, r: f32, g: f32, b: f32) {
        self.ops.push_str(&format!("{r:.3} {g:.3} {b:.3} RG\n"));
    }

    fn set_line_width(&mut self, width: f32) {
        self.ops.push_str(&format!("{width:.2} w\n"));
    }

    fn rect_fill(&mut self, x: f32, y: f32, w: f32, h: f32) {
        self.ops.push_str(&format!("{x:.2} {y:.2} {w:.2} {h:.2} re f\n"));
    }

    fn rect_stroke(&mut self, x: f32, y: f32, w: f32, h: f32) {
        self.ops.push_str(&format!("{x:.2} {y:.2} {w:.2} {h:.2} re S\n"));
    }

    fn line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32) {
        self.ops
            .push_str(&format!("{x1:.2} {y1:.2} m {x2:.2} {y2:.2} l S\n"));
    }

    fn text(&mut self, font: &str, size: f32, x: f32, y: f32, text: &str) {
        let escaped = pdf_escape(text);
        self.ops.push_str(&format!(
            "BT /{font} {size:.2} Tf {x:.2} {y:.2} Td ({escaped}) Tj ET\n"
        ));
    }

    fn text_right(&mut self, font: &str, size: f32, right_x: f32, y: f32, text: &str) {
        let width = estimate_text_width(text, size);
        let x = right_x - width;
        self.text(font, size, x, y, text);
    }

    fn draw_image(&mut self, name: &str, x: f32, y: f32, w: f32, h: f32) {
        self.ops.push_str(&format!(
            "q {w:.2} 0 0 {h:.2} {x:.2} {y:.2} cm /{name} Do Q\n"
        ));
    }
}

const PAGE_W: f32 = 595.28;
const PAGE_H: f32 = 841.89;
const MARGIN: f32 = 34.0;
const CONTENT_W: f32 = PAGE_W - MARGIN * 2.0; // 527.28
const TABLE_RIGHT: f32 = MARGIN + CONTENT_W;

const COL_NUM_X: f32 = MARGIN;
const COL_DESC_X: f32 = MARGIN + 22.0;
const COL_HSN_X: f32 = MARGIN + 227.28;
const COL_RATE_X: f32 = MARGIN + 337.28;
const COL_GST_X: f32 = MARGIN + 399.28;
const COL_AMT_X: f32 = MARGIN + 459.28;

fn draw_header_band(
    page: &mut PageBuilder,
    seller: &PdfParty,
    title: &str,
    subtitle: &str,
    logo: Option<&PdfImage>,
    top_y: f32,
) -> f32 {
    let band_h = 58.0;
    page.set_fill_rgb(0.086, 0.396, 0.204); // #166534
    page.rect_fill(MARGIN, top_y - band_h, CONTENT_W, band_h);

    let mut name_x = MARGIN + 14.0;
    if let Some(img) = logo {
        let (lw, lh) = fit_image(img, 86.0, 42.0);
        let box_x = MARGIN + 8.0;
        let box_y = top_y - band_h + 7.0;
        page.set_fill_rgb(1.0, 1.0, 1.0);
        page.rect_fill(box_x, box_y, 92.0, 44.0);
        page.draw_image(
            "ImLogo",
            box_x + (92.0 - lw) / 2.0,
            box_y + (44.0 - lh) / 2.0,
            lw,
            lh,
        );
        name_x = box_x + 102.0;
    }

    page.set_fill_rgb(1.0, 1.0, 1.0);
    page.text("F2", 16.5, name_x, top_y - 26.0, &seller.name);
    if let Some(ref gstin) = seller.gstin
        && !gstin.trim().is_empty()
    {
        page.text("F1", 8.5, name_x, top_y - 42.0, &format!("GSTIN: {gstin}"));
    }

    page.text_right("F2", 14.5, TABLE_RIGHT - 14.0, top_y - 25.0, title);
    page.text_right("F1", 8.8, TABLE_RIGHT - 14.0, top_y - 41.0, subtitle);

    top_y - band_h - 14.0
}

fn draw_bank_box(page: &mut PageBuilder, bank: &PdfBankDetails, x: f32, top_y: f32, w: f32) -> f32 {
    if !bank.has_any() {
        return top_y;
    }
    let mut rows: Vec<(&str, &str)> = Vec::new();
    if let Some(ref v) = bank.account_name {
        rows.push(("A/c Name:", v));
    }
    if let Some(ref v) = bank.bank_name {
        rows.push(("Bank:", v));
    }
    if let Some(ref v) = bank.account_number {
        rows.push(("A/c No:", v));
    }
    if let Some(ref v) = bank.ifsc {
        rows.push(("IFSC:", v));
    }
    if let Some(ref v) = bank.branch {
        rows.push(("Branch:", v));
    }
    let h = 20.0 + rows.len() as f32 * 11.0;
    page.set_fill_rgb(0.97, 0.98, 0.99);
    page.rect_fill(x, top_y - h, w, h);
    page.set_stroke_rgb(0.84, 0.87, 0.90);
    page.set_line_width(0.6);
    page.rect_stroke(x, top_y - h, w, h);

    let mut cy = top_y - 12.0;
    page.set_fill_rgb(0.086, 0.396, 0.204);
    page.text("F2", 8.0, x + 8.0, cy, "BANK DETAILS");
    cy -= 12.0;
    for (label, value) in rows {
        page.set_fill_rgb(0.32, 0.36, 0.42);
        page.text("F2", 7.8, x + 8.0, cy, label);
        page.set_fill_rgb(0.07, 0.09, 0.15);
        page.text("F1", 7.8, x + 56.0, cy, value);
        cy -= 11.0;
    }
    top_y - h
}

fn draw_stamp_signature_box(
    page: &mut PageBuilder,
    seller_name: &str,
    stamp: Option<&PdfImage>,
    right_x: f32,
    top_y: f32,
) -> f32 {
    let box_w = 180.0;
    let box_h = 84.0;
    let x = right_x - box_w;

    page.set_stroke_rgb(0.84, 0.87, 0.90);
    page.set_line_width(0.6);
    page.rect_stroke(x, top_y - box_h, box_w, box_h);

    page.set_fill_rgb(0.07, 0.09, 0.15);
    let label = format!("For {seller_name}");
    let short_label = truncate_chars(&label, 30);
    page.text_right("F2", 8.2, right_x - 8.0, top_y - 13.0, &short_label);

    if let Some(img) = stamp {
        let (sw, sh) = fit_image(img, 140.0, 48.0);
        page.draw_image(
            "ImStamp",
            x + (box_w - sw) / 2.0,
            top_y - 66.0 + (48.0 - sh) / 2.0,
            sw,
            sh,
        );
    }

    page.set_stroke_rgb(0.65, 0.68, 0.72);
    page.set_line_width(0.5);
    page.line(x + 14.0, top_y - 70.0, right_x - 14.0, top_y - 70.0);
    page.set_fill_rgb(0.32, 0.36, 0.42);
    page.text_right("F1", 7.8, right_x - 14.0, top_y - 80.0, "Authorized Signatory");

    top_y - box_h
}

fn draw_table_header(page: &mut PageBuilder, y: f32) -> f32 {
    let h = 22.0;
    page.set_fill_rgb(0.086, 0.396, 0.204);
    page.rect_fill(MARGIN, y - h, CONTENT_W, h);
    page.set_fill_rgb(1.0, 1.0, 1.0);
    let ty = y - 14.5;
    page.text("F2", 8.5, COL_NUM_X + 5.0, ty, "#");
    page.text("F2", 8.5, COL_DESC_X + 5.0, ty, "Item & Description");
    page.text("F2", 8.5, COL_HSN_X + 5.0, ty, "HSN/SAC");
    page.text_right("F2", 8.5, COL_RATE_X - 5.0, ty, "Qty");
    page.text_right("F2", 8.5, COL_GST_X - 5.0, ty, "Rate (Rs.)");
    page.text_right("F2", 8.5, COL_AMT_X - 5.0, ty, "GST");
    page.text_right("F2", 8.5, TABLE_RIGHT - 5.0, ty, "Amount (Rs.)");
    y - h
}

pub fn render_document_pdf(doc: &PdfDocument) -> Vec<u8> {
    let is_quotation = doc.document_type == "quotation";
    let title = if is_quotation {
        "QUOTATION"
    } else if doc.document_type == "sales_return" {
        "CREDIT NOTE"
    } else if doc.document_type == "purchase_return" {
        "DEBIT NOTE"
    } else if doc.document_type == "purchase" {
        "PURCHASE BILL"
    } else {
        "TAX INVOICE"
    };

    let logo = image_from_data_url(doc.logo_data_url.as_deref(), "logo");
    let stamp = image_from_data_url(doc.stamp_signature_data_url.as_deref(), "stamp_signature");

    let mut pages: Vec<PageBuilder> = Vec::new();
    let mut page = PageBuilder::new();
    let mut y = draw_header_band(
        &mut page,
        &doc.seller,
        title,
        &format!("No: {}", doc.document_number),
        logo.as_ref(),
        PAGE_H - MARGIN,
    );

    // Two-column seller & document metadata
    let col_mid = MARGIN + 280.0;
    let start_y = y;

    page.set_fill_rgb(0.22, 0.25, 0.30);
    page.text("F2", 8.0, MARGIN, y, "FROM");
    y -= 12.0;
    page.set_fill_rgb(0.07, 0.09, 0.15);
    page.text("F2", 10.0, MARGIN, y, &doc.seller.name);
    y -= 12.0;
    for line in &doc.seller.address_lines {
        for wrapped in wrap_text(line, 44) {
            page.text("F1", 8.5, MARGIN, y, &wrapped);
            y -= 11.0;
        }
    }
    if let Some(ref phone) = doc.seller.phone {
        page.text("F1", 8.5, MARGIN, y, &format!("Phone: {phone}"));
        y -= 11.0;
    }
    if let Some(ref email) = doc.seller.email {
        page.text("F1", 8.5, MARGIN, y, &format!("Email: {email}"));
        y -= 11.0;
    }
    if let Some(ref gstin) = doc.seller.gstin
        && !gstin.trim().is_empty()
    {
        page.text("F2", 8.5, MARGIN, y, &format!("GSTIN: {gstin}"));
        y -= 11.0;
    }
    let seller_end_y = y;

    let mut my = start_y;
    page.set_fill_rgb(0.22, 0.25, 0.30);
    page.text("F2", 8.0, col_mid, my, "DOCUMENT DETAILS");
    my -= 12.0;
    page.set_fill_rgb(0.07, 0.09, 0.15);
    page.text(
        "F1",
        8.5,
        col_mid,
        my,
        &format!(
            "{} Number: {}",
            if is_quotation { "Quotation" } else { "Invoice" },
            doc.document_number
        ),
    );
    my -= 11.0;
    page.text("F1", 8.5, col_mid, my, &format!("Date: {}", doc.transaction_date));
    my -= 11.0;
    if let Some(ref due) = doc.due_date {
        page.text(
            "F1",
            8.5,
            col_mid,
            my,
            &format!("{}: {due}", if is_quotation { "Valid Until" } else { "Due Date" }),
        );
        my -= 11.0;
    }
    if let Some(ref pos) = doc.place_of_supply {
        let label = indian_state_name(pos)
            .map(|n| format!("{n} ({pos})"))
            .unwrap_or_else(|| pos.clone());
        page.text("F1", 8.5, col_mid, my, &format!("Place of Supply: {label}"));
        my -= 11.0;
    }
    if let Some(ref src) = doc.source_quotation_number {
        page.text("F1", 8.5, col_mid, my, &format!("Ref Quotation: {src}"));
        my -= 11.0;
    }
    let display_status = doc
        .payment_status
        .as_deref()
        .unwrap_or(&doc.status)
        .to_uppercase();
    page.text("F2", 8.5, col_mid, my, &format!("Status: {display_status}"));
    my -= 11.0;

    y = seller_end_y.min(my) - 8.0;
    page.set_stroke_rgb(0.85, 0.87, 0.90);
    page.set_line_width(0.6);
    page.line(MARGIN, y, TABLE_RIGHT, y);
    y -= 13.0;

    // Bill To section
    page.set_fill_rgb(0.22, 0.25, 0.30);
    page.text(
        "F2",
        8.0,
        MARGIN,
        y,
        if is_quotation { "QUOTATION FOR" } else { "BILL TO" },
    );
    y -= 12.0;
    page.set_fill_rgb(0.07, 0.09, 0.15);
    if let Some(ref buyer) = doc.buyer {
        page.text("F2", 10.5, MARGIN, y, &buyer.name);
        y -= 12.0;
        if let Some(ref contact) = buyer.contact_name {
            page.text("F1", 8.5, MARGIN, y, &format!("Attn: {contact}"));
            y -= 11.0;
        }
        for line in &buyer.address_lines {
            for wrapped in wrap_text(line, 74) {
                page.text("F1", 8.5, MARGIN, y, &wrapped);
                y -= 11.0;
            }
        }
        let mut contact_parts = Vec::new();
        if let Some(ref phone) = buyer.phone {
            contact_parts.push(format!("Phone: {phone}"));
        }
        if let Some(ref email) = buyer.email {
            contact_parts.push(format!("Email: {email}"));
        }
        if !contact_parts.is_empty() {
            page.text("F1", 8.5, MARGIN, y, &contact_parts.join("  |  "));
            y -= 11.0;
        }
        if let Some(ref gstin) = buyer.gstin
            && !gstin.trim().is_empty()
        {
            page.text("F2", 8.5, MARGIN, y, &format!("GSTIN: {gstin}"));
            y -= 11.0;
        }
    } else {
        page.text("F2", 10.0, MARGIN, y, "Walk-in Customer");
        y -= 12.0;
    }

    y -= 6.0;
    y = draw_table_header(&mut page, y);

    // Table Rows
    for (idx, line) in doc.lines.iter().enumerate() {
        let name_lines = wrap_text(&line.item_name, 38);
        let desc_lines = line
            .description
            .as_deref()
            .map(|d| wrap_text(d, 44))
            .unwrap_or_default();
        let line_count = name_lines.len().max(1) + desc_lines.len();
        let row_h = (line_count as f32 * 10.5 + 12.0).max(26.0);

        if y - row_h < MARGIN + 90.0 {
            pages.push(page);
            page = PageBuilder::new();
            y = PAGE_H - MARGIN;
            y = draw_table_header(&mut page, y);
        }

        if idx % 2 == 1 {
            page.set_fill_rgb(0.97, 0.98, 0.99);
            page.rect_fill(MARGIN, y - row_h, CONTENT_W, row_h);
        }

        let top_text_y = y - 13.0;
        page.set_fill_rgb(0.07, 0.09, 0.15);
        page.text("F1", 8.5, COL_NUM_X + 5.0, top_text_y, &(idx + 1).to_string());

        let mut dy = top_text_y;
        for nl in &name_lines {
            page.text("F2", 8.8, COL_DESC_X + 5.0, dy, nl);
            dy -= 10.5;
        }
        page.set_fill_rgb(0.32, 0.36, 0.42);
        for dl in &desc_lines {
            page.text("F1", 7.8, COL_DESC_X + 5.0, dy, dl);
            dy -= 10.0;
        }

        page.set_fill_rgb(0.07, 0.09, 0.15);
        page.text(
            "F1",
            8.2,
            COL_HSN_X + 5.0,
            top_text_y,
            line.hsn_sac.as_deref().unwrap_or("-"),
        );
        page.text_right(
            "F1",
            8.2,
            COL_RATE_X - 5.0,
            top_text_y,
            &format!("{} {}", format_qty_decimal(line.quantity_minor), line.unit),
        );
        page.text_right(
            "F1",
            8.2,
            COL_GST_X - 5.0,
            top_text_y,
            &format_minor_decimal(line.unit_price_minor),
        );
        let gst_pct = if line.tax_rate_basis_points == 0 {
            "No GST".to_owned()
        } else {
            let pct = f64::from(line.tax_rate_basis_points) / 100.0;
            if (pct - pct.trunc()).abs() < 0.001 {
                format!("{}%", pct as i32)
            } else {
                format!("{pct:.2}%")
            }
        };
        page.text_right("F1", 8.0, COL_AMT_X - 5.0, top_text_y, &gst_pct);
        if line.cgst_minor + line.sgst_minor + line.igst_minor > 0 {
            page.set_fill_rgb(0.32, 0.36, 0.42);
            page.text_right(
                "F1",
                7.2,
                COL_AMT_X - 5.0,
                top_text_y - 9.5,
                &format_minor_decimal(line.cgst_minor + line.sgst_minor + line.igst_minor),
            );
            page.set_fill_rgb(0.07, 0.09, 0.15);
        }
        page.text_right(
            "F2",
            8.5,
            TABLE_RIGHT - 5.0,
            top_text_y,
            &format_minor_decimal(line.line_total_minor),
        );
        if line.discount_minor > 0 {
            page.set_fill_rgb(0.45, 0.45, 0.45);
            page.text_right(
                "F1",
                6.8,
                TABLE_RIGHT - 5.0,
                top_text_y - 9.5,
                &format!(
                    "Taxable: {} (D:{})",
                    format_minor_decimal(line.taxable_minor),
                    format_minor_decimal(line.discount_minor)
                ),
            );
            page.set_fill_rgb(0.07, 0.09, 0.15);
        }

        page.set_stroke_rgb(0.88, 0.90, 0.93);
        page.set_line_width(0.4);
        page.line(MARGIN, y - row_h, TABLE_RIGHT, y - row_h);
        y -= row_h;
    }

    // Reserve space for totals + bank + terms + signature block
    if y < MARGIN + 230.0 {
        pages.push(page);
        page = PageBuilder::new();
        y = PAGE_H - MARGIN;
    }

    y -= 14.0;
    let totals_start_y = y;

    // Left: Amount in Words + Bank Details + Payment History
    let left_w = 290.0;
    let mut ly = totals_start_y;
    page.set_fill_rgb(0.22, 0.25, 0.30);
    page.text("F2", 8.0, MARGIN, ly, "AMOUNT IN WORDS");
    ly -= 12.0;
    page.set_fill_rgb(0.07, 0.09, 0.15);
    for wl in wrap_text(&amount_in_words_inr(doc.grand_total_minor), 50) {
        page.text("F1", 8.3, MARGIN, ly, &wl);
        ly -= 10.5;
    }
    ly -= 8.0;

    if doc.bank_details.has_any() {
        ly = draw_bank_box(&mut page, &doc.bank_details, MARGIN, ly, left_w) - 10.0;
    }

    if !is_quotation && !doc.payments.is_empty() {
        page.set_fill_rgb(0.086, 0.396, 0.204);
        page.text("F2", 8.0, MARGIN, ly, "PAYMENTS RECEIVED");
        ly -= 11.0;
        for pmt in &doc.payments {
            let ref_part = pmt
                .reference
                .as_deref()
                .filter(|s| !s.is_empty())
                .map(|r| format!(" ({r})"))
                .unwrap_or_default();
            page.set_fill_rgb(0.22, 0.25, 0.30);
            page.text(
                "F1",
                7.6,
                MARGIN,
                ly,
                &format!(
                    "{} - {}{ref_part}: Rs. {}",
                    pmt.payment_date,
                    pmt.payment_mode.to_uppercase(),
                    format_minor_decimal(pmt.amount_minor)
                ),
            );
            ly -= 10.0;
        }
        ly -= 6.0;
    }

    // Right: Totals & Payment Summary
    let box_x = MARGIN + 307.0;
    let box_w = TABLE_RIGHT - box_x;
    let mut ty = totals_start_y;
    let mut summary_rows: Vec<(&str, String)> = vec![(
        "Taxable Subtotal",
        format!("Rs. {}", format_minor_decimal(doc.subtotal_minor)),
    )];
    if doc.discount_minor > 0 {
        summary_rows.push((
            "Total Discount",
            format!("Rs. {}", format_minor_decimal(doc.discount_minor)),
        ));
    }
    if doc.cgst_minor > 0 || doc.sgst_minor > 0 {
        summary_rows.push((
            "CGST",
            format!("Rs. {}", format_minor_decimal(doc.cgst_minor)),
        ));
        summary_rows.push((
            "SGST",
            format!("Rs. {}", format_minor_decimal(doc.sgst_minor)),
        ));
    }
    if doc.igst_minor > 0 {
        summary_rows.push((
            "IGST",
            format!("Rs. {}", format_minor_decimal(doc.igst_minor)),
        ));
    }
    summary_rows.push((
        "Total GST",
        format!("Rs. {}", format_minor_decimal(doc.tax_minor)),
    ));

    for (label, value) in &summary_rows {
        page.set_fill_rgb(0.22, 0.25, 0.30);
        page.text("F1", 8.5, box_x + 8.0, ty, label);
        page.set_fill_rgb(0.07, 0.09, 0.15);
        page.text_right("F1", 8.5, TABLE_RIGHT - 8.0, ty, value);
        ty -= 13.0;
    }

    page.set_fill_rgb(0.92, 0.97, 0.94);
    page.rect_fill(box_x, ty - 16.0, box_w, 22.0);
    page.set_stroke_rgb(0.086, 0.396, 0.204);
    page.set_line_width(0.8);
    page.rect_stroke(box_x, ty - 16.0, box_w, 22.0);
    page.set_fill_rgb(0.086, 0.396, 0.204);
    page.text("F2", 10.0, box_x + 8.0, ty - 9.0, "Grand Total");
    page.text_right(
        "F2",
        10.0,
        TABLE_RIGHT - 8.0,
        ty - 9.0,
        &format!("Rs. {}", format_minor_decimal(doc.grand_total_minor)),
    );
    ty -= 28.0;

    if !is_quotation {
        page.set_fill_rgb(0.22, 0.25, 0.30);
        page.text("F1", 8.5, box_x + 8.0, ty, "Paid Amount");
        page.text_right(
            "F1",
            8.5,
            TABLE_RIGHT - 8.0,
            ty,
            &format!("Rs. {}", format_minor_decimal(doc.amount_paid_minor)),
        );
        ty -= 12.5;
        let balance = (doc.grand_total_minor - doc.amount_paid_minor).max(0);
        page.set_fill_rgb(if balance == 0 { 0.086 } else { 0.72 }, if balance == 0 { 0.396 } else { 0.11 }, if balance == 0 { 0.204 } else { 0.11 });
        page.text("F2", 8.8, box_x + 8.0, ty, "Balance Due");
        page.text_right(
            "F2",
            8.8,
            TABLE_RIGHT - 8.0,
            ty,
            &format!("Rs. {}", format_minor_decimal(balance)),
        );
        ty -= 16.0;
    }

    // Bottom row: Terms & Conditions (left) + Stamp & Signature (right)
    let bottom_start_y = ly.min(ty) - 8.0;
    let terms_top = if bottom_start_y < MARGIN + 100.0 {
        pages.push(page);
        page = PageBuilder::new();
        PAGE_H - MARGIN - 16.0
    } else {
        bottom_start_y
    };

    let mut terms_y = terms_top;
    if let Some(ref terms) = doc.terms_and_conditions
        && !terms.trim().is_empty()
    {
        page.set_fill_rgb(0.22, 0.25, 0.30);
        page.text("F2", 8.0, MARGIN, terms_y, "TERMS & CONDITIONS");
        terms_y -= 11.0;
        page.set_fill_rgb(0.25, 0.28, 0.33);
        for tl in wrap_text(terms, 58).iter().take(8) {
            page.text("F1", 7.6, MARGIN, terms_y, tl);
            terms_y -= 9.8;
        }
        terms_y -= 6.0;
    }
    if let Some(ref notes) = doc.notes
        && !notes.trim().is_empty()
    {
        page.set_fill_rgb(0.22, 0.25, 0.30);
        page.text("F2", 8.0, MARGIN, terms_y, "NOTES");
        terms_y -= 11.0;
        page.set_fill_rgb(0.25, 0.28, 0.33);
        for nl in wrap_text(notes, 58).iter().take(5) {
            page.text("F1", 7.6, MARGIN, terms_y, nl);
            terms_y -= 9.8;
        }
    }

    draw_stamp_signature_box(&mut page, &doc.seller.name, stamp.as_ref(), TABLE_RIGHT, terms_top);

    // Footer
    page.set_fill_rgb(0.45, 0.48, 0.54);
    page.text(
        "F1",
        7.6,
        MARGIN,
        MARGIN + 6.0,
        "Thank you for your business. This is a computer-generated document.",
    );
    page.text_right(
        "F1",
        7.6,
        TABLE_RIGHT,
        MARGIN + 6.0,
        &format!("For {}", doc.seller.name),
    );

    pages.push(page);
    assemble_pdf(&pages, logo.as_ref(), stamp.as_ref())
}

// Summary table column positions (total width = 527.28)
// # (20) | Name (96) | Date (54) | Inv# (68) | Amt (48) | CGST (40) | IGST (40) | SGST (40) | Total (48) | Paid (40) | Status (33.28)
const S_SEQ_X: f32 = MARGIN;
const S_NAME_X: f32 = MARGIN + 20.0;
const S_DATE_X: f32 = MARGIN + 114.0;
const S_INV_X: f32 = MARGIN + 166.0;
const S_AMT_R: f32 = MARGIN + 286.0;
const S_CGST_R: f32 = MARGIN + 328.0;
const S_IGST_R: f32 = MARGIN + 368.0;
const S_SGST_R: f32 = MARGIN + 408.0;
const S_TOT_R: f32 = MARGIN + 458.0;
const S_PAID_R: f32 = MARGIN + 498.0;

fn draw_summary_header(page: &mut PageBuilder, y: f32) -> f32 {
    let h = 20.0;
    page.set_fill_rgb(0.086, 0.396, 0.204);
    page.rect_fill(MARGIN, y - h, CONTENT_W, h);
    page.set_fill_rgb(1.0, 1.0, 1.0);
    let ty = y - 13.0;
    page.text("F2", 7.2, S_SEQ_X + 3.0, ty, "#");
    page.text("F2", 7.2, S_NAME_X, ty, "Name");
    page.text("F2", 7.2, S_DATE_X, ty, "Inv Date");
    page.text("F2", 7.2, S_INV_X, ty, "Invoice #");
    page.text_right("F2", 7.2, S_AMT_R, ty, "Amount");
    page.text_right("F2", 7.2, S_CGST_R, ty, "CGST");
    page.text_right("F2", 7.2, S_IGST_R, ty, "IGST");
    page.text_right("F2", 7.2, S_SGST_R, ty, "SGST");
    page.text_right("F2", 7.2, S_TOT_R, ty, "Total");
    page.text_right("F2", 7.2, S_PAID_R, ty, "Paid");
    page.text_right("F2", 7.2, TABLE_RIGHT - 2.0, ty, "Status");
    y - h
}

pub fn render_summary_pdf(summary: &PdfSummary) -> Vec<u8> {
    let logo = image_from_data_url(summary.logo_data_url.as_deref(), "logo");
    let stamp = image_from_data_url(summary.stamp_signature_data_url.as_deref(), "stamp_signature");

    let mut pages: Vec<PageBuilder> = Vec::new();
    let mut page = PageBuilder::new();
    let mut y = draw_header_band(
        &mut page,
        &summary.seller,
        &summary.title,
        &summary.period_label,
        logo.as_ref(),
        PAGE_H - MARGIN,
    );

    // Seller address strip
    page.set_fill_rgb(0.22, 0.25, 0.30);
    if !summary.seller.address_lines.is_empty() {
        page.text("F1", 8.2, MARGIN, y, &summary.seller.address_lines.join(", "));
        y -= 11.0;
    }
    let mut contact = Vec::new();
    if let Some(ref p) = summary.seller.phone {
        contact.push(format!("Phone: {p}"));
    }
    if let Some(ref e) = summary.seller.email {
        contact.push(format!("Email: {e}"));
    }
    if !contact.is_empty() {
        page.text("F1", 8.0, MARGIN, y, &contact.join("  |  "));
        y -= 11.0;
    }
    y -= 6.0;

    y = draw_summary_header(&mut page, y);

    let mut sum_amt = 0_i64;
    let mut sum_cgst = 0_i64;
    let mut sum_igst = 0_i64;
    let mut sum_sgst = 0_i64;
    let mut sum_total = 0_i64;
    let mut sum_paid = 0_i64;
    let mut sum_balance = 0_i64;

    if summary.rows.is_empty() {
        page.set_fill_rgb(0.35, 0.38, 0.42);
        page.text("F1", 9.0, MARGIN + 8.0, y - 16.0, "No finalized invoices in this period.");
        y -= 28.0;
    }

    for (idx, row) in summary.rows.iter().enumerate() {
        let row_h = 18.0;
        if y - row_h < MARGIN + 100.0 {
            pages.push(page);
            page = PageBuilder::new();
            y = PAGE_H - MARGIN;
            y = draw_summary_header(&mut page, y);
        }
        if idx % 2 == 1 {
            page.set_fill_rgb(0.97, 0.98, 0.99);
            page.rect_fill(MARGIN, y - row_h, CONTENT_W, row_h);
        }
        let ty = y - 12.0;
        let short_name = truncate_chars(&row.customer_name, 20);
        page.set_fill_rgb(0.07, 0.09, 0.15);
        page.text("F1", 7.0, S_SEQ_X + 3.0, ty, &row.sequence.to_string());
        page.text("F1", 7.0, S_NAME_X, ty, &short_name);
        page.text("F1", 6.8, S_DATE_X, ty, &row.invoice_date);
        page.text("F1", 6.6, S_INV_X, ty, &row.invoice_number);
        page.text_right("F1", 6.8, S_AMT_R, ty, &format_minor_decimal(row.amount_minor));
        page.text_right("F1", 6.8, S_CGST_R, ty, &format_minor_decimal(row.cgst_minor));
        page.text_right("F1", 6.8, S_IGST_R, ty, &format_minor_decimal(row.igst_minor));
        page.text_right("F1", 6.8, S_SGST_R, ty, &format_minor_decimal(row.sgst_minor));
        page.text_right("F2", 6.8, S_TOT_R, ty, &format_minor_decimal(row.total_minor));
        page.text_right("F1", 6.8, S_PAID_R, ty, &format_minor_decimal(row.paid_minor));
        page.text_right("F1", 6.5, TABLE_RIGHT - 2.0, ty, &row.payment_status);

        page.set_stroke_rgb(0.88, 0.90, 0.93);
        page.set_line_width(0.35);
        page.line(MARGIN, y - row_h, TABLE_RIGHT, y - row_h);
        y -= row_h;

        sum_amt += row.amount_minor;
        sum_cgst += row.cgst_minor;
        sum_igst += row.igst_minor;
        sum_sgst += row.sgst_minor;
        sum_total += row.total_minor;
        sum_paid += row.paid_minor;
        sum_balance += row.balance_minor;
    }

    // Totals row
    if !summary.rows.is_empty() {
        let th = 20.0;
        page.set_fill_rgb(0.92, 0.97, 0.94);
        page.rect_fill(MARGIN, y - th, CONTENT_W, th);
        page.set_stroke_rgb(0.086, 0.396, 0.204);
        page.set_line_width(0.7);
        page.rect_stroke(MARGIN, y - th, CONTENT_W, th);
        let ty = y - 13.0;
        page.set_fill_rgb(0.086, 0.396, 0.204);
        page.text("F2", 7.4, S_NAME_X, ty, &format!("TOTAL ({} inv)", summary.rows.len()));
        page.text_right("F2", 6.9, S_AMT_R, ty, &format_minor_decimal(sum_amt));
        page.text_right("F2", 6.9, S_CGST_R, ty, &format_minor_decimal(sum_cgst));
        page.text_right("F2", 6.9, S_IGST_R, ty, &format_minor_decimal(sum_igst));
        page.text_right("F2", 6.9, S_SGST_R, ty, &format_minor_decimal(sum_sgst));
        page.text_right("F2", 6.9, S_TOT_R, ty, &format_minor_decimal(sum_total));
        page.text_right("F2", 6.9, S_PAID_R, ty, &format_minor_decimal(sum_paid));
        page.text_right(
            "F2",
            6.3,
            TABLE_RIGHT - 2.0,
            ty,
            &format!("Due:{}", format_minor_decimal(sum_balance)),
        );
        y -= th + 14.0;
    }

    if y < MARGIN + 100.0 {
        pages.push(page);
        page = PageBuilder::new();
        y = PAGE_H - MARGIN - 10.0;
    }

    if summary.bank_details.has_any() {
        draw_bank_box(&mut page, &summary.bank_details, MARGIN, y, 270.0);
    }
    draw_stamp_signature_box(&mut page, &summary.seller.name, stamp.as_ref(), TABLE_RIGHT, y);

    page.set_fill_rgb(0.45, 0.48, 0.54);
    page.text(
        "F1",
        7.6,
        MARGIN,
        MARGIN + 6.0,
        &format!("Outstanding Balance: Rs. {}", format_minor_decimal(sum_balance)),
    );
    page.text_right(
        "F1",
        7.6,
        TABLE_RIGHT,
        MARGIN + 6.0,
        &format!("For {}", summary.seller.name),
    );

    pages.push(page);
    assemble_pdf(&pages, logo.as_ref(), stamp.as_ref())
}

fn assemble_pdf(
    pages: &[PageBuilder],
    logo: Option<&PdfImage>,
    stamp: Option<&PdfImage>,
) -> Vec<u8> {
    // 1: Catalog, 2: Pages, 3: F1, 4: F2, optional ImLogo, optional ImStamp, then (page, content) pairs
    let mut objects: Vec<Vec<u8>> = vec![
        // Placeholder slots for 1 (Catalog) and 2 (Pages)
        Vec::new(),
        Vec::new(),
        b"3 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>\nendobj\n"
            .to_vec(),
        b"4 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>\nendobj\n"
            .to_vec(),
    ];

    let mut xobj_entries = Vec::new();
    let mut push_image = |name: &str, img: &PdfImage| {
        let obj_num = objects.len() + 1;
        let mut obj = format!(
            "{obj_num} 0 obj\n<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace {} /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n",
            img.width,
            img.height,
            img.color_space,
            img.bytes.len()
        )
        .into_bytes();
        obj.extend_from_slice(&img.bytes);
        obj.extend_from_slice(b"\nendstream\nendobj\n");
        objects.push(obj);
        xobj_entries.push(format!("/{name} {obj_num} 0 R"));
    };

    if let Some(img) = logo {
        push_image("ImLogo", img);
    }
    if let Some(img) = stamp {
        push_image("ImStamp", img);
    }

    let xobj_dict = if xobj_entries.is_empty() {
        String::new()
    } else {
        format!(" /XObject << {} >>", xobj_entries.join(" "))
    };

    let mut kids = Vec::new();
    for page in pages {
        let page_num = objects.len() + 1;
        let content_num = page_num + 1;
        kids.push(format!("{page_num} 0 R"));
        objects.push(
            format!(
                "{page_num} 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {PAGE_W:.2} {PAGE_H:.2}] /Resources << /Font << /F1 3 0 R /F2 4 0 R >>{xobj_dict} >> /Contents {content_num} 0 R >>\nendobj\n"
            )
            .into_bytes(),
        );
        let stream = page.ops.as_bytes();
        let mut obj = format!(
            "{content_num} 0 obj\n<< /Length {} >>\nstream\n",
            stream.len()
        )
        .into_bytes();
        obj.extend_from_slice(stream);
        obj.extend_from_slice(b"endstream\nendobj\n");
        objects.push(obj);
    }

    objects[0] = b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n".to_vec();
    objects[1] = format!(
        "2 0 obj\n<< /Type /Pages /Kids [{}] /Count {} >>\nendobj\n",
        kids.join(" "),
        pages.len()
    )
    .into_bytes();

    let mut pdf = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets = vec![0_usize];
    for obj in &objects {
        offsets.push(pdf.len());
        pdf.extend_from_slice(obj);
    }
    let xref_offset = pdf.len();
    pdf.extend_from_slice(format!("xref\n0 {}\n", offsets.len()).as_bytes());
    pdf.extend_from_slice(b"0000000000 65535 f \n");
    for offset in offsets.iter().skip(1) {
        pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n",
            offsets.len()
        )
        .as_bytes(),
    );
    pdf
}
