use crate::helpers::{amount_in_words_inr, format_minor_decimal, format_qty_decimal, indian_state_name};

#[derive(Debug, Clone)]
pub struct PdfParty {
    pub name: String,
    pub contact_name: Option<String>,
    pub address_lines: Vec<String>,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub gstin: Option<String>,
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
    pub transaction_date: String,
    pub due_date: Option<String>,
    pub place_of_supply: Option<String>,
    pub source_quotation_number: Option<String>,
    pub seller: PdfParty,
    pub buyer: Option<PdfParty>,
    pub lines: Vec<PdfLine>,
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
}

const PAGE_W: f32 = 595.28;
const PAGE_H: f32 = 841.89;
const MARGIN: f32 = 36.0;
const CONTENT_W: f32 = PAGE_W - MARGIN * 2.0; // 523.28

// Column X boundaries (sum of widths = 523.28)
// # (22) | Item & Details (203.28) | HSN (52) | Qty/Unit (56) | Rate (62) | GST (60) | Amount (68)
const COL_NUM_X: f32 = MARGIN;
const COL_DESC_X: f32 = MARGIN + 22.0;
const COL_HSN_X: f32 = MARGIN + 225.28;
const COL_RATE_X: f32 = MARGIN + 333.28;
const COL_GST_X: f32 = MARGIN + 395.28;
const COL_AMT_X: f32 = MARGIN + 455.28;
const TABLE_RIGHT: f32 = MARGIN + CONTENT_W;

fn draw_table_header(page: &mut PageBuilder, y: f32) -> f32 {
    let h = 22.0;
    page.set_fill_rgb(0.086, 0.396, 0.204); // #166534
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

    let mut pages: Vec<PageBuilder> = Vec::new();
    let mut page = PageBuilder::new();
    let mut y = PAGE_H - MARGIN;

    // Header band
    page.set_fill_rgb(0.086, 0.396, 0.204);
    page.rect_fill(MARGIN, y - 52.0, CONTENT_W, 52.0);
    page.set_fill_rgb(1.0, 1.0, 1.0);
    page.text("F2", 18.0, MARGIN + 14.0, y - 28.0, &doc.seller.name);
    page.text_right("F2", 15.0, TABLE_RIGHT - 14.0, y - 25.0, title);
    page.text_right(
        "F1",
        9.0,
        TABLE_RIGHT - 14.0,
        y - 40.0,
        &format!("No: {}", doc.document_number),
    );
    if let Some(ref gstin) = doc.seller.gstin {
        page.text("F1", 8.5, MARGIN + 14.0, y - 42.0, &format!("GSTIN: {gstin}"));
    }
    y -= 66.0;

    // Two-column party & meta block
    let col_mid = MARGIN + 275.0;
    let start_y = y;

    // Left: Seller details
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
    let seller_end_y = y;

    // Right: Document Metadata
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
        page.text("F1", 8.5, col_mid, my, &format!("Due Date: {due}"));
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
    page.text("F1", 8.5, col_mid, my, &format!("Status: {}", doc.status.to_uppercase()));
    my -= 11.0;

    y = seller_end_y.min(my) - 8.0;

    // Divider
    page.set_stroke_rgb(0.85, 0.87, 0.90);
    page.set_line_width(0.6);
    page.line(MARGIN, y, TABLE_RIGHT, y);
    y -= 14.0;

    // Bill To box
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
            for wrapped in wrap_text(line, 70) {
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
        if let Some(ref gstin) = buyer.gstin {
            page.text("F2", 8.5, MARGIN, y, &format!("GSTIN: {gstin}"));
            y -= 11.0;
        }
    } else {
        page.text("F2", 10.0, MARGIN, y, "Walk-in Customer");
        y -= 12.0;
    }

    y -= 8.0;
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
                7.0,
                TABLE_RIGHT - 5.0,
                top_text_y - 9.5,
                &format!(
                    "Taxable: {} (Disc: {})",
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

    // Ensure space for totals block
    if y < MARGIN + 150.0 {
        pages.push(page);
        page = PageBuilder::new();
        y = PAGE_H - MARGIN;
    }

    y -= 16.0;

    // Totals box on the right, Amount in words on the left
    let box_x = MARGIN + 305.0;
    let box_w = TABLE_RIGHT - box_x;
    let mut ty = y;

    let words_lines = wrap_text(&amount_in_words_inr(doc.grand_total_minor), 46);
    page.set_fill_rgb(0.22, 0.25, 0.30);
    page.text("F2", 8.0, MARGIN, ty, "AMOUNT IN WORDS");
    let mut wy = ty - 12.0;
    page.set_fill_rgb(0.07, 0.09, 0.15);
    for wl in &words_lines {
        page.text("F1", 8.5, MARGIN, wy, wl);
        wy -= 11.0;
    }
    if let Some(ref notes) = doc.notes {
        wy -= 8.0;
        page.set_fill_rgb(0.22, 0.25, 0.30);
        page.text("F2", 8.0, MARGIN, wy, "NOTES / TERMS");
        wy -= 11.0;
        page.set_fill_rgb(0.22, 0.25, 0.30);
        for nl in wrap_text(notes, 48).iter().take(5) {
            page.text("F1", 8.0, MARGIN, wy, nl);
            wy -= 10.5;
        }
    }

    let mut summary_rows: Vec<(&str, String)> = vec![
        ("Taxable Subtotal", format!("Rs. {}", format_minor_decimal(doc.subtotal_minor))),
    ];
    if doc.discount_minor > 0 {
        summary_rows.push(("Total Discount", format!("Rs. {}", format_minor_decimal(doc.discount_minor))));
    }
    if doc.cgst_minor > 0 || doc.sgst_minor > 0 {
        summary_rows.push(("CGST", format!("Rs. {}", format_minor_decimal(doc.cgst_minor))));
        summary_rows.push(("SGST", format!("Rs. {}", format_minor_decimal(doc.sgst_minor))));
    }
    if doc.igst_minor > 0 {
        summary_rows.push(("IGST", format!("Rs. {}", format_minor_decimal(doc.igst_minor))));
    }
    summary_rows.push(("Total GST", format!("Rs. {}", format_minor_decimal(doc.tax_minor))));

    for (label, value) in &summary_rows {
        page.set_fill_rgb(0.22, 0.25, 0.30);
        page.text("F1", 8.8, box_x + 8.0, ty, label);
        page.set_fill_rgb(0.07, 0.09, 0.15);
        page.text_right("F1", 8.8, TABLE_RIGHT - 8.0, ty, value);
        ty -= 14.0;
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

    if !is_quotation && doc.amount_paid_minor > 0 {
        page.set_fill_rgb(0.22, 0.25, 0.30);
        page.text("F1", 8.5, box_x + 8.0, ty, "Paid Amount");
        page.text_right(
            "F1",
            8.5,
            TABLE_RIGHT - 8.0,
            ty,
            &format!("Rs. {}", format_minor_decimal(doc.amount_paid_minor)),
        );
        ty -= 13.0;
        let balance = (doc.grand_total_minor - doc.amount_paid_minor).max(0);
        page.set_fill_rgb(0.07, 0.09, 0.15);
        page.text("F2", 8.8, box_x + 8.0, ty, "Balance Due");
        page.text_right(
            "F2",
            8.8,
            TABLE_RIGHT - 8.0,
            ty,
            &format!("Rs. {}", format_minor_decimal(balance)),
        );
    }

    // Footer
    page.set_fill_rgb(0.45, 0.48, 0.54);
    page.text(
        "F1",
        7.8,
        MARGIN,
        MARGIN + 8.0,
        "Thank you for your business. This is a computer-generated document.",
    );
    page.text_right(
        "F1",
        7.8,
        TABLE_RIGHT,
        MARGIN + 8.0,
        &format!("For {}", doc.seller.name),
    );

    pages.push(page);

    assemble_pdf(&pages)
}

fn assemble_pdf(pages: &[PageBuilder]) -> Vec<u8> {
    // Object numbering:
    // 1: Catalog
    // 2: Pages
    // 3: Font F1 (Helvetica)
    // 4: Font F2 (Helvetica-Bold)
    // For each page i: page_obj = 5 + 2*i, content_obj = 6 + 2*i
    let mut objects: Vec<Vec<u8>> = Vec::new();
    let kids: Vec<String> = (0..pages.len()).map(|i| format!("{} 0 R", 5 + 2 * i)).collect();

    objects.push(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n".to_vec());
    objects.push(
        format!(
            "2 0 obj\n<< /Type /Pages /Kids [{}] /Count {} >>\nendobj\n",
            kids.join(" "),
            pages.len()
        )
        .into_bytes(),
    );
    objects.push(
        b"3 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>\nendobj\n"
            .to_vec(),
    );
    objects.push(
        b"4 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>\nendobj\n"
            .to_vec(),
    );

    for (i, page) in pages.iter().enumerate() {
        let page_num = 5 + 2 * i;
        let content_num = 6 + 2 * i;
        objects.push(
            format!(
                "{page_num} 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {PAGE_W:.2} {PAGE_H:.2}] /Resources << /Font << /F1 3 0 R /F2 4 0 R >> >> /Contents {content_num} 0 R >>\nendobj\n"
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
