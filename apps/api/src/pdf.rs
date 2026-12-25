use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::helpers::{
    amount_in_words_inr, decode_jpeg_data_url, format_minor_decimal, format_qty_decimal,
    indian_state_name,
};

pub const VALID_TEMPLATE_IDS: [&str; 10] = [
    "classic_emerald",
    "modern_minimal",
    "executive_navy",
    "bold_banner",
    "royal_bordered",
    "accent_sidebar",
    "warm_editorial",
    "tech_mono",
    "compact_gst",
    "gradient_card",
];

fn default_true() -> bool {
    true
}
fn default_template_id() -> String {
    "classic_emerald".to_owned()
}
fn default_primary_color() -> String {
    "#166534".to_owned()
}
fn default_accent_color() -> String {
    "#ecfdf5".to_owned()
}
fn default_font_family() -> String {
    "helvetica".to_owned()
}
fn default_font_scale() -> f32 {
    1.0
}
fn default_logo_size() -> String {
    "md".to_owned()
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct InvoiceStyle {
    #[serde(default = "default_template_id")]
    pub template_id: String,
    #[serde(default = "default_primary_color")]
    pub primary_color: String,
    #[serde(default = "default_accent_color")]
    pub accent_color: String,
    /// "helvetica" | "times" | "courier"
    #[serde(default = "default_font_family")]
    pub font_family: String,
    /// 0.85 to 1.20
    #[serde(default = "default_font_scale")]
    pub font_scale: f32,
    /// "sm" | "md" | "lg"
    #[serde(default = "default_logo_size")]
    pub logo_size: String,
    #[serde(default = "default_true")]
    pub show_logo: bool,
    #[serde(default = "default_true")]
    pub show_bank_details: bool,
    #[serde(default = "default_true")]
    pub show_stamp: bool,
    #[serde(default = "default_true")]
    pub show_terms: bool,
    #[serde(default = "default_true")]
    pub show_amount_in_words: bool,
    #[serde(default = "default_true")]
    pub show_payment_history: bool,
    #[serde(default)]
    pub compact_rows: bool,
    #[serde(default)]
    pub footer_note: Option<String>,
}

impl Default for InvoiceStyle {
    fn default() -> Self {
        Self {
            template_id: default_template_id(),
            primary_color: default_primary_color(),
            accent_color: default_accent_color(),
            font_family: default_font_family(),
            font_scale: default_font_scale(),
            logo_size: default_logo_size(),
            show_logo: true,
            show_bank_details: true,
            show_stamp: true,
            show_terms: true,
            show_amount_in_words: true,
            show_payment_history: true,
            compact_rows: false,
            footer_note: None,
        }
    }
}

impl InvoiceStyle {
    pub fn from_json(value: Option<&serde_json::Value>) -> Self {
        let Some(v) = value else {
            return Self::default();
        };
        serde_json::from_value::<Self>(v.clone())
            .unwrap_or_default()
            .sanitized()
    }

    pub fn sanitized(mut self) -> Self {
        if !VALID_TEMPLATE_IDS.contains(&self.template_id.as_str()) {
            self.template_id = default_template_id();
        }
        self.primary_color =
            normalize_hex_color(&self.primary_color).unwrap_or_else(default_primary_color);
        self.accent_color =
            normalize_hex_color(&self.accent_color).unwrap_or_else(default_accent_color);
        self.font_family = match self.font_family.as_str() {
            "times" | "courier" | "helvetica" => self.font_family,
            _ => default_font_family(),
        };
        if !self.font_scale.is_finite() {
            self.font_scale = 1.0;
        }
        self.font_scale = self.font_scale.clamp(0.85, 1.20);
        self.logo_size = match self.logo_size.as_str() {
            "sm" | "md" | "lg" => self.logo_size,
            _ => default_logo_size(),
        };
        self.footer_note = self
            .footer_note
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| truncate_chars(s, 200));
        self
    }

    pub fn validate(&self) -> Result<Self, &'static str> {
        if !VALID_TEMPLATE_IDS.contains(&self.template_id.as_str()) {
            return Err("Invalid invoice template selected");
        }
        if normalize_hex_color(&self.primary_color).is_none() {
            return Err("Primary color must be a 6-digit hex code like #166534");
        }
        if normalize_hex_color(&self.accent_color).is_none() {
            return Err("Accent color must be a 6-digit hex code like #ecfdf5");
        }
        if !matches!(self.font_family.as_str(), "helvetica" | "times" | "courier") {
            return Err("Font family must be helvetica, times, or courier");
        }
        if !self.font_scale.is_finite() || !(0.85..=1.20).contains(&self.font_scale) {
            return Err("Font size scale must be between 0.85 and 1.20");
        }
        if !matches!(self.logo_size.as_str(), "sm" | "md" | "lg") {
            return Err("Logo size must be sm, md, or lg");
        }
        Ok(self.clone().sanitized())
    }

    fn pdf_fonts(&self) -> (&'static str, &'static str) {
        match self.font_family.as_str() {
            "times" => ("Times-Roman", "Times-Bold"),
            "courier" => ("Courier", "Courier-Bold"),
            _ => ("Helvetica", "Helvetica-Bold"),
        }
    }

    fn logo_bounds(&self) -> (f32, f32) {
        match self.logo_size.as_str() {
            "sm" => (56.0, 28.0),
            "lg" => (116.0, 50.0),
            _ => (86.0, 40.0),
        }
    }

    fn is_compact(&self) -> bool {
        self.compact_rows || self.template_id == "compact_gst"
    }
}

pub fn normalize_hex_color(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let hex = trimmed.strip_prefix('#').unwrap_or(trimmed);
    if hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(format!("#{}", hex.to_ascii_lowercase()))
    } else {
        None
    }
}

fn hex_to_rgb(hex: &str, fallback: (f32, f32, f32)) -> (f32, f32, f32) {
    let cleaned = hex.trim().strip_prefix('#').unwrap_or(hex.trim());
    if cleaned.len() != 6 {
        return fallback;
    }
    let Ok(r) = u8::from_str_radix(&cleaned[0..2], 16) else {
        return fallback;
    };
    let Ok(g) = u8::from_str_radix(&cleaned[2..4], 16) else {
        return fallback;
    };
    let Ok(b) = u8::from_str_radix(&cleaned[4..6], 16) else {
        return fallback;
    };
    (f32::from(r) / 255.0, f32::from(g) / 255.0, f32::from(b) / 255.0)
}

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
    pub style: InvoiceStyle,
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
    pub style: InvoiceStyle,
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
        if matches!(marker, 0xC0..=0xC2) && seg_len >= 8 && i + 8 <= bytes.len() {
            if bytes[i + 2] != 8 {
                return None;
            }
            let height = u16::from_be_bytes([bytes[i + 3], bytes[i + 4]]) as u32;
            let width = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as u32;
            let color_space = match bytes[i + 7] {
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
        tracing::warn!(
            image = label,
            bytes = raw.len(),
            "skipping unsupported/corrupt JPEG in PDF"
        );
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
    let max_chars = max_chars.max(8);
    for raw_line in text.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut current = String::new();
        for word in trimmed.split_whitespace() {
            if current.is_empty() {
                if word.chars().count() > max_chars {
                    let chars: Vec<char> = word.chars().collect();
                    let mut start = 0;
                    while start < chars.len() {
                        let end = (start + max_chars).min(chars.len());
                        result.push(chars[start..end].iter().collect());
                        start = end;
                    }
                } else {
                    current.push_str(word);
                }
            } else if current.chars().count() + 1 + word.chars().count() <= max_chars {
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

    fn set_fill(&mut self, rgb: (f32, f32, f32)) {
        self.ops
            .push_str(&format!("{:.3} {:.3} {:.3} rg\n", rgb.0, rgb.1, rgb.2));
    }

    fn set_stroke(&mut self, rgb: (f32, f32, f32)) {
        self.ops
            .push_str(&format!("{:.3} {:.3} {:.3} RG\n", rgb.0, rgb.1, rgb.2));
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
        self.text(font, size, right_x - width, y, text);
    }

    fn text_center(&mut self, font: &str, size: f32, center_x: f32, y: f32, text: &str) {
        let width = estimate_text_width(text, size);
        self.text(font, size, center_x - width / 2.0, y, text);
    }

    fn draw_image(&mut self, name: &str, x: f32, y: f32, w: f32, h: f32) {
        self.ops.push_str(&format!(
            "q {w:.2} 0 0 {h:.2} {x:.2} {y:.2} cm /{name} Do Q\n"
        ));
    }
}

const PAGE_W: f32 = 595.28;
const PAGE_H: f32 = 841.89;
const BASE_MARGIN: f32 = 34.0;
const WHITE: (f32, f32, f32) = (1.0, 1.0, 1.0);
const INK: (f32, f32, f32) = (0.07, 0.09, 0.15);
const SUBTLE_INK: (f32, f32, f32) = (0.30, 0.34, 0.40);
const MUTED_INK: (f32, f32, f32) = (0.45, 0.49, 0.55);
const BORDER: (f32, f32, f32) = (0.83, 0.86, 0.90);
const ROW_TINT: (f32, f32, f32) = (0.97, 0.98, 0.99);

struct Theme {
    primary: (f32, f32, f32),
    accent: (f32, f32, f32),
    scale: f32,
    margin_left: f32,
    margin_right: f32,
    compact: bool,
    template: String,
    logo_max_w: f32,
    logo_max_h: f32,
}

impl Theme {
    fn from_style(style: &InvoiceStyle) -> Self {
        let margin_left = if style.template_id == "accent_sidebar" {
            BASE_MARGIN + 14.0
        } else {
            BASE_MARGIN
        };
        let (logo_max_w, logo_max_h) = style.logo_bounds();
        Self {
            primary: hex_to_rgb(&style.primary_color, (0.086, 0.396, 0.204)),
            accent: hex_to_rgb(&style.accent_color, (0.925, 0.992, 0.961)),
            scale: style.font_scale,
            margin_left,
            margin_right: PAGE_W - BASE_MARGIN,
            compact: style.is_compact(),
            template: style.template_id.clone(),
            logo_max_w,
            logo_max_h,
        }
    }

    fn content_w(&self) -> f32 {
        self.margin_right - self.margin_left
    }

    fn fs(&self, base: f32) -> f32 {
        (base * self.scale).clamp(5.8, 22.0)
    }

    fn decorate_page(&self, page: &mut PageBuilder) {
        match self.template.as_str() {
            "royal_bordered" => {
                page.set_stroke(self.primary);
                page.set_line_width(1.6);
                page.rect_stroke(18.0, 18.0, PAGE_W - 36.0, PAGE_H - 36.0);
                page.set_line_width(0.6);
                page.rect_stroke(22.5, 22.5, PAGE_W - 45.0, PAGE_H - 45.0);
            }
            "accent_sidebar" => {
                page.set_fill(self.primary);
                page.rect_fill(0.0, 0.0, 16.0, PAGE_H);
                page.set_fill(self.accent);
                page.rect_fill(16.0, 0.0, 4.0, PAGE_H);
            }
            "modern_minimal" => {
                page.set_fill(self.primary);
                page.rect_fill(0.0, PAGE_H - 6.0, PAGE_W, 6.0);
            }
            _ => {}
        }
    }
}

fn draw_header(
    page: &mut PageBuilder,
    theme: &Theme,
    seller: &PdfParty,
    title: &str,
    subtitle: &str,
    logo: Option<&PdfImage>,
    top_y: f32,
) -> f32 {
    let ml = theme.margin_left;
    let mr = theme.margin_right;
    let cw = theme.content_w();
    let logo_h_pad = if logo.is_some() {
        (theme.logo_max_h + 18.0).max(58.0)
    } else {
        56.0
    };

    match theme.template.as_str() {
        // Minimal white letterhead, bold hairline below
        "modern_minimal" | "accent_sidebar" => {
            let mut nx = ml;
            if let Some(img) = logo {
                let (lw, lh) = fit_image(img, theme.logo_max_w, theme.logo_max_h);
                page.draw_image("ImLogo", ml, top_y - lh - 2.0, lw, lh);
                nx = ml + lw + 12.0;
            }
            let h = logo_h_pad.max(48.0);
            page.set_fill(INK);
            page.text("F2", theme.fs(17.0), nx, top_y - 20.0, &seller.name);
            if let Some(ref gstin) = seller.gstin
                && !gstin.trim().is_empty()
            {
                page.set_fill(SUBTLE_INK);
                page.text("F1", theme.fs(8.2), nx, top_y - 34.0, &format!("GSTIN: {gstin}"));
            }
            page.set_fill(theme.primary);
            page.text_right("F2", theme.fs(15.0), mr, top_y - 20.0, title);
            page.set_fill(MUTED_INK);
            page.text_right("F1", theme.fs(8.5), mr, top_y - 34.0, subtitle);

            let rule_y = top_y - h + 4.0;
            page.set_stroke(theme.primary);
            page.set_line_width(1.6);
            page.line(ml, rule_y, mr, rule_y);
            rule_y - 12.0
        }

        // Centered formal letterhead for Royal Bordered
        "royal_bordered" => {
            let cx = (ml + mr) / 2.0;
            let mut cy = top_y - 6.0;
            if let Some(img) = logo {
                let (lw, lh) = fit_image(img, theme.logo_max_w, theme.logo_max_h);
                page.draw_image("ImLogo", cx - lw / 2.0, cy - lh, lw, lh);
                cy -= lh + 8.0;
            }
            page.set_fill(theme.primary);
            page.text_center("F2", theme.fs(17.5), cx, cy - 10.0, &seller.name);
            cy -= 24.0;
            if let Some(ref gstin) = seller.gstin
                && !gstin.trim().is_empty()
            {
                page.set_fill(SUBTLE_INK);
                page.text_center("F1", theme.fs(8.2), cx, cy, &format!("GSTIN: {gstin}"));
                cy -= 12.0;
            }
            page.set_stroke(theme.primary);
            page.set_line_width(0.8);
            page.line(ml + 16.0, cy, mr - 16.0, cy);
            cy -= 14.0;
            page.set_fill(INK);
            page.text_center(
                "F2",
                theme.fs(11.5),
                cx,
                cy,
                &format!("{title}  |  {subtitle}"),
            );
            cy - 12.0
        }

        // Asymmetric Bold Split Banner
        "bold_banner" => {
            let h = logo_h_pad.max(60.0);
            page.set_fill(theme.accent);
            page.rect_fill(ml, top_y - h, cw, h);
            page.set_fill(theme.primary);
            page.rect_fill(ml, top_y - h, 8.0, h);

            let badge_w = 190.0;
            page.rect_fill(mr - badge_w, top_y - h, badge_w, h);

            let mut nx = ml + 18.0;
            if let Some(img) = logo {
                let (lw, lh) = fit_image(img, theme.logo_max_w, theme.logo_max_h);
                page.set_fill(WHITE);
                let box_w = lw + 8.0;
                let box_h = lh + 8.0;
                let box_y = top_y - h + (h - box_h) / 2.0;
                page.rect_fill(nx, box_y, box_w, box_h);
                page.draw_image("ImLogo", nx + 4.0, box_y + 4.0, lw, lh);
                nx += box_w + 10.0;
            }

            page.set_fill(INK);
            page.text("F2", theme.fs(15.5), nx, top_y - h / 2.0 + 4.0, &seller.name);
            if let Some(ref gstin) = seller.gstin
                && !gstin.trim().is_empty()
            {
                page.set_fill(SUBTLE_INK);
                page.text(
                    "F1",
                    theme.fs(8.0),
                    nx,
                    top_y - h / 2.0 - 11.0,
                    &format!("GSTIN: {gstin}"),
                );
            }

            page.set_fill(WHITE);
            page.text_right("F2", theme.fs(14.0), mr - 14.0, top_y - h / 2.0 + 4.0, title);
            page.text_right("F1", theme.fs(8.4), mr - 14.0, top_y - h / 2.0 - 11.0, subtitle);

            top_y - h - 14.0
        }

        // Tinted soft card header (Warm Editorial & Gradient Card)
        "warm_editorial" | "gradient_card" => {
            let h = logo_h_pad.max(60.0);
            page.set_fill(theme.accent);
            page.rect_fill(ml, top_y - h, cw, h);
            page.set_stroke(BORDER);
            page.set_line_width(0.7);
            page.rect_stroke(ml, top_y - h, cw, h);
            if theme.template == "gradient_card" {
                page.set_fill(theme.primary);
                page.rect_fill(ml, top_y - 4.0, cw, 4.0);
            }

            let mut nx = ml + 14.0;
            if let Some(img) = logo {
                let (lw, lh) = fit_image(img, theme.logo_max_w, theme.logo_max_h);
                page.draw_image("ImLogo", nx, top_y - h + (h - lh) / 2.0, lw, lh);
                nx += lw + 12.0;
            }
            page.set_fill(theme.primary);
            page.text("F2", theme.fs(16.0), nx, top_y - h / 2.0 + 4.0, &seller.name);
            if let Some(ref gstin) = seller.gstin
                && !gstin.trim().is_empty()
            {
                page.set_fill(SUBTLE_INK);
                page.text(
                    "F1",
                    theme.fs(8.0),
                    nx,
                    top_y - h / 2.0 - 11.0,
                    &format!("GSTIN: {gstin}"),
                );
            }
            page.set_fill(INK);
            page.text_right("F2", theme.fs(14.5), mr - 14.0, top_y - h / 2.0 + 4.0, title);
            page.set_fill(SUBTLE_INK);
            page.text_right("F1", theme.fs(8.4), mr - 14.0, top_y - h / 2.0 - 11.0, subtitle);

            top_y - h - 14.0
        }

        // Crisp boxed ledger header (Tech Mono)
        "tech_mono" => {
            let h = logo_h_pad.max(54.0);
            page.set_stroke(INK);
            page.set_line_width(1.2);
            page.rect_stroke(ml, top_y - h, cw, h);
            page.line(mr - 185.0, top_y, mr - 185.0, top_y - h);

            let mut nx = ml + 12.0;
            if let Some(img) = logo {
                let (lw, lh) = fit_image(img, theme.logo_max_w, theme.logo_max_h);
                page.draw_image("ImLogo", nx, top_y - h + (h - lh) / 2.0, lw, lh);
                nx += lw + 10.0;
            }
            page.set_fill(INK);
            page.text("F2", theme.fs(13.5), nx, top_y - h / 2.0 + 4.0, &seller.name);
            if let Some(ref gstin) = seller.gstin
                && !gstin.trim().is_empty()
            {
                page.set_fill(SUBTLE_INK);
                page.text(
                    "F1",
                    theme.fs(7.8),
                    nx,
                    top_y - h / 2.0 - 10.0,
                    &format!("GSTIN: {gstin}"),
                );
            }
            page.set_fill(theme.primary);
            page.text_right("F2", theme.fs(12.5), mr - 12.0, top_y - h / 2.0 + 4.0, title);
            page.set_fill(INK);
            page.text_right("F1", theme.fs(7.8), mr - 12.0, top_y - h / 2.0 - 10.0, subtitle);

            top_y - h - 12.0
        }

        // Solid full-width colored banner (Classic Emerald, Executive Navy, Compact GST)
        _ => {
            let h = if theme.compact {
                logo_h_pad.clamp(46.0, 54.0)
            } else {
                logo_h_pad.max(58.0)
            };
            page.set_fill(theme.primary);
            page.rect_fill(ml, top_y - h, cw, h);

            let mut name_x = ml + 14.0;
            if let Some(img) = logo {
                let (lw, lh) = fit_image(img, theme.logo_max_w, theme.logo_max_h);
                let box_w = lw + 10.0;
                let box_h = lh + 8.0;
                let box_x = ml + 9.0;
                let box_y = top_y - h + (h - box_h) / 2.0;
                page.set_fill(WHITE);
                page.rect_fill(box_x, box_y, box_w, box_h);
                page.draw_image("ImLogo", box_x + 5.0, box_y + 4.0, lw, lh);
                name_x = box_x + box_w + 11.0;
            }

            page.set_fill(WHITE);
            page.text("F2", theme.fs(16.0), name_x, top_y - h / 2.0 + 4.0, &seller.name);
            if let Some(ref gstin) = seller.gstin
                && !gstin.trim().is_empty()
            {
                page.text(
                    "F1",
                    theme.fs(8.3),
                    name_x,
                    top_y - h / 2.0 - 11.0,
                    &format!("GSTIN: {gstin}"),
                );
            }

            page.text_right("F2", theme.fs(14.0), mr - 14.0, top_y - h / 2.0 + 4.0, title);
            page.text_right("F1", theme.fs(8.5), mr - 14.0, top_y - h / 2.0 - 11.0, subtitle);

            if theme.template == "executive_navy" {
                page.set_fill(theme.accent);
                page.rect_fill(ml, top_y - h - 4.0, cw, 4.0);
                top_y - h - 16.0
            } else {
                top_y - h - (if theme.compact { 9.0 } else { 14.0 })
            }
        }
    }
}

fn draw_bank_box(
    page: &mut PageBuilder,
    theme: &Theme,
    bank: &PdfBankDetails,
    x: f32,
    top_y: f32,
    w: f32,
) -> f32 {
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
    let step = if theme.compact { 9.8 } else { 11.0 };
    let h = 19.0 + rows.len() as f32 * step;
    page.set_fill(ROW_TINT);
    page.rect_fill(x, top_y - h, w, h);
    page.set_stroke(BORDER);
    page.set_line_width(0.6);
    page.rect_stroke(x, top_y - h, w, h);
    if theme.template == "bold_banner" || theme.template == "executive_navy" {
        page.set_fill(theme.primary);
        page.rect_fill(x, top_y - h, 3.0, h);
    }

    let mut cy = top_y - 11.5;
    page.set_fill(theme.primary);
    page.text("F2", theme.fs(7.8), x + 8.0, cy, "BANK DETAILS");
    cy -= step + 1.0;
    for (label, value) in rows {
        page.set_fill(SUBTLE_INK);
        page.text("F2", theme.fs(7.6), x + 8.0, cy, label);
        page.set_fill(INK);
        page.text("F1", theme.fs(7.6), x + 56.0, cy, value);
        cy -= step;
    }
    top_y - h
}

fn draw_stamp_signature_box(
    page: &mut PageBuilder,
    theme: &Theme,
    seller_name: &str,
    stamp: Option<&PdfImage>,
    right_x: f32,
    top_y: f32,
) -> f32 {
    let box_w = 180.0;
    let box_h = 82.0;
    let x = right_x - box_w;

    if theme.template != "modern_minimal" && theme.template != "warm_editorial" {
        page.set_stroke(BORDER);
        page.set_line_width(0.6);
        page.rect_stroke(x, top_y - box_h, box_w, box_h);
    }

    page.set_fill(INK);
    let label = format!("For {seller_name}");
    let short_label = truncate_chars(&label, 30);
    page.text_right("F2", theme.fs(8.0), right_x - 8.0, top_y - 12.0, &short_label);

    if let Some(img) = stamp {
        let (sw, sh) = fit_image(img, 140.0, 46.0);
        page.draw_image(
            "ImStamp",
            x + (box_w - sw) / 2.0,
            top_y - 64.0 + (46.0 - sh) / 2.0,
            sw,
            sh,
        );
    }

    page.set_stroke(MUTED_INK);
    page.set_line_width(0.5);
    page.line(x + 14.0, top_y - 68.0, right_x - 14.0, top_y - 68.0);
    page.set_fill(SUBTLE_INK);
    page.text_right(
        "F1",
        theme.fs(7.6),
        right_x - 14.0,
        top_y - 78.0,
        "Authorized Signatory",
    );

    top_y - box_h
}

fn draw_table_header(page: &mut PageBuilder, theme: &Theme, y: f32) -> f32 {
    let ml = theme.margin_left;
    let mr = theme.margin_right;
    let cw = theme.content_w();
    let h = if theme.compact { 18.0 } else { 22.0 };

    let outline_only = matches!(
        theme.template.as_str(),
        "modern_minimal" | "warm_editorial" | "tech_mono"
    );

    if outline_only {
        if theme.template == "warm_editorial" {
            page.set_fill(theme.accent);
            page.rect_fill(ml, y - h, cw, h);
        }
        page.set_stroke(theme.primary);
        page.set_line_width(if theme.template == "tech_mono" { 1.0 } else { 0.8 });
        if theme.template == "tech_mono" {
            page.rect_stroke(ml, y - h, cw, h);
        } else {
            page.line(ml, y - h, mr, y - h);
        }
        page.set_fill(theme.primary);
    } else {
        page.set_fill(theme.primary);
        page.rect_fill(ml, y - h, cw, h);
        page.set_fill(WHITE);
    }

    let ty = y - h + (if theme.compact { 6.0 } else { 7.5 });
    let col_desc = ml + 22.0;
    let col_hsn = ml + cw * 0.43;
    let col_qty_r = ml + cw * 0.63;
    let col_rate_r = ml + cw * 0.75;
    let col_gst_r = ml + cw * 0.87;

    let fs = theme.fs(8.2);
    page.text("F2", fs, ml + 5.0, ty, "#");
    page.text("F2", fs, col_desc + 3.0, ty, "Item & Description");
    page.text("F2", fs, col_hsn + 3.0, ty, "HSN/SAC");
    page.text_right("F2", fs, col_qty_r - 4.0, ty, "Qty");
    page.text_right("F2", fs, col_rate_r - 4.0, ty, "Rate");
    page.text_right("F2", fs, col_gst_r - 4.0, ty, "GST");
    page.text_right("F2", fs, mr - 5.0, ty, "Amount (Rs.)");
    y - h
}

pub fn render_document_pdf(doc: &PdfDocument) -> Vec<u8> {
    let style = doc.style.clone().sanitized();
    let theme = Theme::from_style(&style);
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

    let logo = if style.show_logo {
        image_from_data_url(doc.logo_data_url.as_deref(), "logo")
    } else {
        None
    };
    let stamp = if style.show_stamp {
        image_from_data_url(doc.stamp_signature_data_url.as_deref(), "stamp_signature")
    } else {
        None
    };

    let ml = theme.margin_left;
    let mr = theme.margin_right;
    let cw = theme.content_w();
    let col_desc = ml + 22.0;
    let col_hsn = ml + cw * 0.43;
    let col_qty_r = ml + cw * 0.63;
    let col_rate_r = ml + cw * 0.75;
    let col_gst_r = ml + cw * 0.87;
    let line_step = if theme.compact { 9.2 } else { 10.8 };

    let mut pages: Vec<PageBuilder> = Vec::new();
    let mut page = PageBuilder::new();
    theme.decorate_page(&mut page);

    let mut y = draw_header(
        &mut page,
        &theme,
        &doc.seller,
        title,
        &format!("No: {}", doc.document_number),
        logo.as_ref(),
        PAGE_H - BASE_MARGIN,
    );

    // Two-column seller & document metadata
    let col_mid = ml + cw * 0.53;
    let start_y = y;

    if theme.template == "gradient_card" || theme.template == "executive_navy" {
        page.set_fill(ROW_TINT);
        page.rect_fill(col_mid - 8.0, y - 66.0, mr - col_mid + 8.0, 74.0);
        page.set_stroke(BORDER);
        page.set_line_width(0.5);
        page.rect_stroke(col_mid - 8.0, y - 66.0, mr - col_mid + 8.0, 74.0);
        if theme.template == "executive_navy" {
            page.set_fill(theme.primary);
            page.rect_fill(col_mid - 8.0, y - 66.0, 3.0, 74.0);
        }
    }

    page.set_fill(SUBTLE_INK);
    page.text("F2", theme.fs(7.8), ml, y, "FROM");
    y -= line_step + 1.0;
    page.set_fill(INK);
    page.text("F2", theme.fs(9.8), ml, y, &doc.seller.name);
    y -= line_step + 1.0;
    for line in &doc.seller.address_lines {
        for wrapped in wrap_text(line, 42) {
            page.text("F1", theme.fs(8.3), ml, y, &wrapped);
            y -= line_step;
        }
    }
    if let Some(ref phone) = doc.seller.phone {
        page.text("F1", theme.fs(8.3), ml, y, &format!("Phone: {phone}"));
        y -= line_step;
    }
    if let Some(ref email) = doc.seller.email {
        page.text("F1", theme.fs(8.3), ml, y, &format!("Email: {email}"));
        y -= line_step;
    }
    if let Some(ref gstin) = doc.seller.gstin
        && !gstin.trim().is_empty()
    {
        page.text("F2", theme.fs(8.3), ml, y, &format!("GSTIN: {gstin}"));
        y -= line_step;
    }
    let seller_end_y = y;

    let mut my = start_y;
    page.set_fill(SUBTLE_INK);
    page.text("F2", theme.fs(7.8), col_mid, my, "DOCUMENT DETAILS");
    my -= line_step + 1.0;
    page.set_fill(INK);
    page.text(
        "F1",
        theme.fs(8.3),
        col_mid,
        my,
        &format!(
            "{} No: {}",
            if is_quotation { "Quotation" } else { "Invoice" },
            doc.document_number
        ),
    );
    my -= line_step;
    page.text(
        "F1",
        theme.fs(8.3),
        col_mid,
        my,
        &format!("Date: {}", doc.transaction_date),
    );
    my -= line_step;
    if let Some(ref due) = doc.due_date {
        page.text(
            "F1",
            theme.fs(8.3),
            col_mid,
            my,
            &format!("{}: {due}", if is_quotation { "Valid Until" } else { "Due Date" }),
        );
        my -= line_step;
    }
    if let Some(ref pos) = doc.place_of_supply {
        let label = indian_state_name(pos)
            .map(|n| format!("{n} ({pos})"))
            .unwrap_or_else(|| pos.clone());
        page.text(
            "F1",
            theme.fs(8.3),
            col_mid,
            my,
            &format!("Place of Supply: {label}"),
        );
        my -= line_step;
    }
    if let Some(ref src) = doc.source_quotation_number {
        page.text(
            "F1",
            theme.fs(8.3),
            col_mid,
            my,
            &format!("Ref Quotation: {src}"),
        );
        my -= line_step;
    }
    let display_status = doc
        .payment_status
        .as_deref()
        .unwrap_or(&doc.status)
        .to_uppercase();
    page.set_fill(theme.primary);
    page.text("F2", theme.fs(8.3), col_mid, my, &format!("Status: {display_status}"));
    my -= line_step;

    y = seller_end_y.min(my) - 7.0;
    page.set_stroke(BORDER);
    page.set_line_width(0.6);
    page.line(ml, y, mr, y);
    y -= if theme.compact { 10.0 } else { 13.0 };

    // Bill To section
    let bill_top_y = y;
    let mut bill_x = ml;
    if theme.template == "bold_banner" {
        bill_x = ml + 10.0;
    }
    page.set_fill(SUBTLE_INK);
    page.text(
        "F2",
        theme.fs(7.8),
        bill_x,
        y,
        if is_quotation { "QUOTATION FOR" } else { "BILL TO" },
    );
    y -= line_step + 1.0;
    page.set_fill(INK);
    if let Some(ref buyer) = doc.buyer {
        page.text("F2", theme.fs(10.0), bill_x, y, &buyer.name);
        y -= line_step + 1.0;
        if let Some(ref contact) = buyer.contact_name {
            page.text("F1", theme.fs(8.3), bill_x, y, &format!("Attn: {contact}"));
            y -= line_step;
        }
        for line in &buyer.address_lines {
            for wrapped in wrap_text(line, 74) {
                page.text("F1", theme.fs(8.3), bill_x, y, &wrapped);
                y -= line_step;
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
            page.text("F1", theme.fs(8.2), bill_x, y, &contact_parts.join("  |  "));
            y -= line_step;
        }
        if let Some(ref gstin) = buyer.gstin
            && !gstin.trim().is_empty()
        {
            page.text("F2", theme.fs(8.2), bill_x, y, &format!("GSTIN: {gstin}"));
            y -= line_step;
        }
    } else {
        page.text("F2", theme.fs(9.6), bill_x, y, "Walk-in Customer");
        y -= line_step + 1.0;
    }

    if theme.template == "bold_banner" {
        page.set_fill(theme.primary);
        page.rect_fill(ml, y + 4.0, 3.0, bill_top_y - y + 6.0);
    }

    y -= if theme.compact { 4.0 } else { 7.0 };
    y = draw_table_header(&mut page, &theme, y);

    // Table Rows
    for (idx, line) in doc.lines.iter().enumerate() {
        let name_lines = wrap_text(&line.item_name, 36);
        let desc_lines = line
            .description
            .as_deref()
            .map(|d| wrap_text(d, 42))
            .unwrap_or_default();
        let line_count = name_lines.len().max(1) + desc_lines.len();
        let pad = if theme.compact { 7.0 } else { 11.5 };
        let row_h = (line_count as f32 * (line_step - 0.6) + pad).max(if theme.compact { 20.0 } else { 26.0 });

        if y - row_h < BASE_MARGIN + 84.0 {
            pages.push(page);
            page = PageBuilder::new();
            theme.decorate_page(&mut page);
            y = PAGE_H - BASE_MARGIN;
            y = draw_table_header(&mut page, &theme, y);
        }

        if idx % 2 == 1 && theme.template != "modern_minimal" && theme.template != "tech_mono" {
            page.set_fill(if theme.template == "gradient_card" {
                theme.accent
            } else {
                ROW_TINT
            });
            page.rect_fill(ml, y - row_h, cw, row_h);
        }

        let top_text_y = y - (if theme.compact { 10.5 } else { 12.8 });
        page.set_fill(INK);
        page.text("F1", theme.fs(8.2), ml + 5.0, top_text_y, &(idx + 1).to_string());

        let mut dy = top_text_y;
        for nl in &name_lines {
            page.text("F2", theme.fs(8.6), col_desc + 3.0, dy, nl);
            dy -= line_step - 0.4;
        }
        page.set_fill(SUBTLE_INK);
        for dl in &desc_lines {
            page.text("F1", theme.fs(7.6), col_desc + 3.0, dy, dl);
            dy -= line_step - 0.9;
        }

        page.set_fill(INK);
        page.text(
            "F1",
            theme.fs(8.0),
            col_hsn + 3.0,
            top_text_y,
            line.hsn_sac.as_deref().unwrap_or("-"),
        );
        page.text_right(
            "F1",
            theme.fs(8.0),
            col_qty_r - 4.0,
            top_text_y,
            &format!("{} {}", format_qty_decimal(line.quantity_minor), line.unit),
        );
        page.text_right(
            "F1",
            theme.fs(8.0),
            col_rate_r - 4.0,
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
        page.text_right("F1", theme.fs(7.8), col_gst_r - 4.0, top_text_y, &gst_pct);
        if line.cgst_minor + line.sgst_minor + line.igst_minor > 0 {
            page.set_fill(SUBTLE_INK);
            page.text_right(
                "F1",
                theme.fs(7.0),
                col_gst_r - 4.0,
                top_text_y - 9.2,
                &format_minor_decimal(line.cgst_minor + line.sgst_minor + line.igst_minor),
            );
            page.set_fill(INK);
        }
        page.text_right(
            "F2",
            theme.fs(8.3),
            mr - 5.0,
            top_text_y,
            &format_minor_decimal(line.line_total_minor),
        );
        if line.discount_minor > 0 {
            page.set_fill(MUTED_INK);
            page.text_right(
                "F1",
                theme.fs(6.6),
                mr - 5.0,
                top_text_y - 9.2,
                &format!(
                    "Taxable: {} (D:{})",
                    format_minor_decimal(line.taxable_minor),
                    format_minor_decimal(line.discount_minor)
                ),
            );
            page.set_fill(INK);
        }

        page.set_stroke(BORDER);
        page.set_line_width(if theme.template == "tech_mono" { 0.55 } else { 0.35 });
        page.line(ml, y - row_h, mr, y - row_h);
        if theme.template == "tech_mono" {
            for vx in [ml, col_desc, col_hsn, col_qty_r, col_rate_r, col_gst_r, mr] {
                page.line(vx, y, vx, y - row_h);
            }
        }
        y -= row_h;
    }

    // Reserve space for totals + bank + terms + signature
    if y < BASE_MARGIN + 220.0 {
        pages.push(page);
        page = PageBuilder::new();
        theme.decorate_page(&mut page);
        y = PAGE_H - BASE_MARGIN;
    }

    y -= if theme.compact { 10.0 } else { 14.0 };
    let totals_start_y = y;

    // Left column: Amount in Words + Bank Details + Payment History
    let left_w = cw * 0.54;
    let mut ly = totals_start_y;
    if style.show_amount_in_words {
        page.set_fill(SUBTLE_INK);
        page.text("F2", theme.fs(7.8), ml, ly, "AMOUNT IN WORDS");
        ly -= line_step + 1.0;
        page.set_fill(INK);
        for wl in wrap_text(&amount_in_words_inr(doc.grand_total_minor), 48) {
            page.text("F1", theme.fs(8.1), ml, ly, &wl);
            ly -= line_step;
        }
        ly -= 6.0;
    }

    if style.show_bank_details && doc.bank_details.has_any() {
        ly = draw_bank_box(&mut page, &theme, &doc.bank_details, ml, ly, left_w) - 10.0;
    }

    if style.show_payment_history && !is_quotation && !doc.payments.is_empty() {
        page.set_fill(theme.primary);
        page.text("F2", theme.fs(7.8), ml, ly, "PAYMENTS RECEIVED");
        ly -= line_step;
        for pmt in &doc.payments {
            let ref_part = pmt
                .reference
                .as_deref()
                .filter(|s| !s.is_empty())
                .map(|r| format!(" ({r})"))
                .unwrap_or_default();
            page.set_fill(SUBTLE_INK);
            page.text(
                "F1",
                theme.fs(7.5),
                ml,
                ly,
                &format!(
                    "{} - {}{ref_part}: Rs. {}",
                    pmt.payment_date,
                    pmt.payment_mode.to_uppercase(),
                    format_minor_decimal(pmt.amount_minor)
                ),
            );
            ly -= line_step - 0.8;
        }
        ly -= 5.0;
    }

    // Right column: Totals Box
    let box_x = ml + left_w + 16.0;
    let box_w = mr - box_x;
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
        summary_rows.push(("CGST", format!("Rs. {}", format_minor_decimal(doc.cgst_minor))));
        summary_rows.push(("SGST", format!("Rs. {}", format_minor_decimal(doc.sgst_minor))));
    }
    if doc.igst_minor > 0 {
        summary_rows.push(("IGST", format!("Rs. {}", format_minor_decimal(doc.igst_minor))));
    }
    summary_rows.push(("Total GST", format!("Rs. {}", format_minor_decimal(doc.tax_minor))));

    for (label, value) in &summary_rows {
        page.set_fill(SUBTLE_INK);
        page.text("F1", theme.fs(8.3), box_x + 8.0, ty, label);
        page.set_fill(INK);
        page.text_right("F1", theme.fs(8.3), mr - 8.0, ty, value);
        ty -= line_step + 2.0;
    }

    let dark_total_box = matches!(theme.template.as_str(), "executive_navy" | "tech_mono" | "bold_banner");
    if dark_total_box {
        page.set_fill(theme.primary);
        page.rect_fill(box_x, ty - 16.0, box_w, 22.0);
        page.set_fill(WHITE);
    } else {
        page.set_fill(theme.accent);
        page.rect_fill(box_x, ty - 16.0, box_w, 22.0);
        page.set_stroke(theme.primary);
        page.set_line_width(0.8);
        page.rect_stroke(box_x, ty - 16.0, box_w, 22.0);
        page.set_fill(theme.primary);
    }
    page.text("F2", theme.fs(9.6), box_x + 8.0, ty - 9.0, "Grand Total");
    page.text_right(
        "F2",
        theme.fs(9.6),
        mr - 8.0,
        ty - 9.0,
        &format!("Rs. {}", format_minor_decimal(doc.grand_total_minor)),
    );
    ty -= 28.0;

    if !is_quotation {
        page.set_fill(SUBTLE_INK);
        page.text("F1", theme.fs(8.3), box_x + 8.0, ty, "Paid Amount");
        page.text_right(
            "F1",
            theme.fs(8.3),
            mr - 8.0,
            ty,
            &format!("Rs. {}", format_minor_decimal(doc.amount_paid_minor)),
        );
        ty -= line_step + 1.5;
        let balance = (doc.grand_total_minor - doc.amount_paid_minor).max(0);
        page.set_fill(if balance == 0 { theme.primary } else { (0.72, 0.11, 0.11) });
        page.text("F2", theme.fs(8.6), box_x + 8.0, ty, "Balance Due");
        page.text_right(
            "F2",
            theme.fs(8.6),
            mr - 8.0,
            ty,
            &format!("Rs. {}", format_minor_decimal(balance)),
        );
        ty -= 14.0;
    }

    // Bottom row: Terms + Notes (left) and Stamp/Signature (right)
    let bottom_start_y = ly.min(ty) - 8.0;
    let terms_top = if bottom_start_y < BASE_MARGIN + 96.0 {
        pages.push(page);
        page = PageBuilder::new();
        theme.decorate_page(&mut page);
        PAGE_H - BASE_MARGIN - 14.0
    } else {
        bottom_start_y
    };

    let mut terms_y = terms_top;
    if style.show_terms
        && let Some(ref terms) = doc.terms_and_conditions
        && !terms.trim().is_empty()
    {
        page.set_fill(SUBTLE_INK);
        page.text("F2", theme.fs(7.8), ml, terms_y, "TERMS & CONDITIONS");
        terms_y -= line_step;
        page.set_fill(MUTED_INK);
        for tl in wrap_text(terms, 56).iter().take(8) {
            page.text("F1", theme.fs(7.4), ml, terms_y, tl);
            terms_y -= line_step - 1.0;
        }
        terms_y -= 5.0;
    }
    if let Some(ref notes) = doc.notes
        && !notes.trim().is_empty()
    {
        page.set_fill(SUBTLE_INK);
        page.text("F2", theme.fs(7.8), ml, terms_y, "NOTES");
        terms_y -= line_step;
        page.set_fill(MUTED_INK);
        for nl in wrap_text(notes, 56).iter().take(5) {
            page.text("F1", theme.fs(7.4), ml, terms_y, nl);
            terms_y -= line_step - 1.0;
        }
    }

    if style.show_stamp || stamp.is_some() {
        draw_stamp_signature_box(&mut page, &theme, &doc.seller.name, stamp.as_ref(), mr, terms_top);
    }

    let footer_text = style
        .footer_note
        .as_deref()
        .unwrap_or("Thank you for your business. This is a computer-generated document.");
    page.set_fill(MUTED_INK);
    page.text("F1", theme.fs(7.4), ml, BASE_MARGIN + 6.0, footer_text);
    page.text_right(
        "F1",
        theme.fs(7.4),
        mr,
        BASE_MARGIN + 6.0,
        &format!("For {}", doc.seller.name),
    );

    pages.push(page);
    assemble_pdf(&pages, logo.as_ref(), stamp.as_ref(), &style)
}

fn draw_summary_header(page: &mut PageBuilder, theme: &Theme, y: f32) -> f32 {
    let ml = theme.margin_left;
    let mr = theme.margin_right;
    let cw = theme.content_w();
    let h = 20.0;
    page.set_fill(theme.primary);
    page.rect_fill(ml, y - h, cw, h);
    page.set_fill(WHITE);
    let ty = y - 13.0;
    let fs = theme.fs(7.0);
    page.text("F2", fs, ml + 3.0, ty, "#");
    page.text("F2", fs, ml + cw * 0.04, ty, "Name");
    page.text("F2", fs, ml + cw * 0.22, ty, "Inv Date");
    page.text("F2", fs, ml + cw * 0.32, ty, "Invoice #");
    page.text_right("F2", fs, ml + cw * 0.54, ty, "Amount");
    page.text_right("F2", fs, ml + cw * 0.62, ty, "CGST");
    page.text_right("F2", fs, ml + cw * 0.70, ty, "IGST");
    page.text_right("F2", fs, ml + cw * 0.78, ty, "SGST");
    page.text_right("F2", fs, ml + cw * 0.87, ty, "Total");
    page.text_right("F2", fs, ml + cw * 0.94, ty, "Paid");
    page.text_right("F2", fs, mr - 2.0, ty, "Status");
    y - h
}

pub fn render_summary_pdf(summary: &PdfSummary) -> Vec<u8> {
    let style = summary.style.clone().sanitized();
    let theme = Theme::from_style(&style);
    let logo = if style.show_logo {
        image_from_data_url(summary.logo_data_url.as_deref(), "logo")
    } else {
        None
    };
    let stamp = if style.show_stamp {
        image_from_data_url(summary.stamp_signature_data_url.as_deref(), "stamp_signature")
    } else {
        None
    };

    let ml = theme.margin_left;
    let mr = theme.margin_right;
    let cw = theme.content_w();

    let mut pages: Vec<PageBuilder> = Vec::new();
    let mut page = PageBuilder::new();
    theme.decorate_page(&mut page);

    let mut y = draw_header(
        &mut page,
        &theme,
        &summary.seller,
        &summary.title,
        &summary.period_label,
        logo.as_ref(),
        PAGE_H - BASE_MARGIN,
    );

    page.set_fill(SUBTLE_INK);
    if !summary.seller.address_lines.is_empty() {
        page.text(
            "F1",
            theme.fs(8.0),
            ml,
            y,
            &summary.seller.address_lines.join(", "),
        );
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
        page.text("F1", theme.fs(7.9), ml, y, &contact.join("  |  "));
        y -= 11.0;
    }
    y -= 6.0;

    y = draw_summary_header(&mut page, &theme, y);

    let mut sum_amt = 0_i64;
    let mut sum_cgst = 0_i64;
    let mut sum_igst = 0_i64;
    let mut sum_sgst = 0_i64;
    let mut sum_total = 0_i64;
    let mut sum_paid = 0_i64;
    let mut sum_balance = 0_i64;

    if summary.rows.is_empty() {
        page.set_fill(MUTED_INK);
        page.text(
            "F1",
            theme.fs(9.0),
            ml + 8.0,
            y - 16.0,
            "No finalized invoices in this period.",
        );
        y -= 28.0;
    }

    for (idx, row) in summary.rows.iter().enumerate() {
        let row_h = if theme.compact { 15.5 } else { 18.0 };
        if y - row_h < BASE_MARGIN + 100.0 {
            pages.push(page);
            page = PageBuilder::new();
            theme.decorate_page(&mut page);
            y = PAGE_H - BASE_MARGIN;
            y = draw_summary_header(&mut page, &theme, y);
        }
        if idx % 2 == 1 {
            page.set_fill(ROW_TINT);
            page.rect_fill(ml, y - row_h, cw, row_h);
        }
        let ty = y - (if theme.compact { 10.5 } else { 12.0 });
        let short_name = truncate_chars(&row.customer_name, 20);
        page.set_fill(INK);
        page.text("F1", theme.fs(6.8), ml + 3.0, ty, &row.sequence.to_string());
        page.text("F1", theme.fs(6.8), ml + cw * 0.04, ty, &short_name);
        page.text("F1", theme.fs(6.6), ml + cw * 0.22, ty, &row.invoice_date);
        page.text("F1", theme.fs(6.5), ml + cw * 0.32, ty, &row.invoice_number);
        page.text_right("F1", theme.fs(6.6), ml + cw * 0.54, ty, &format_minor_decimal(row.amount_minor));
        page.text_right("F1", theme.fs(6.6), ml + cw * 0.62, ty, &format_minor_decimal(row.cgst_minor));
        page.text_right("F1", theme.fs(6.6), ml + cw * 0.70, ty, &format_minor_decimal(row.igst_minor));
        page.text_right("F1", theme.fs(6.6), ml + cw * 0.78, ty, &format_minor_decimal(row.sgst_minor));
        page.text_right("F2", theme.fs(6.6), ml + cw * 0.87, ty, &format_minor_decimal(row.total_minor));
        page.text_right("F1", theme.fs(6.6), ml + cw * 0.94, ty, &format_minor_decimal(row.paid_minor));
        page.text_right("F1", theme.fs(6.3), mr - 2.0, ty, &row.payment_status);

        page.set_stroke(BORDER);
        page.set_line_width(0.35);
        page.line(ml, y - row_h, mr, y - row_h);
        y -= row_h;

        sum_amt += row.amount_minor;
        sum_cgst += row.cgst_minor;
        sum_igst += row.igst_minor;
        sum_sgst += row.sgst_minor;
        sum_total += row.total_minor;
        sum_paid += row.paid_minor;
        sum_balance += row.balance_minor;
    }

    if !summary.rows.is_empty() {
        let th = 20.0;
        page.set_fill(theme.accent);
        page.rect_fill(ml, y - th, cw, th);
        page.set_stroke(theme.primary);
        page.set_line_width(0.7);
        page.rect_stroke(ml, y - th, cw, th);
        let ty = y - 13.0;
        page.set_fill(theme.primary);
        page.text("F2", theme.fs(7.2), ml + cw * 0.04, ty, &format!("TOTAL ({} inv)", summary.rows.len()));
        page.text_right("F2", theme.fs(6.7), ml + cw * 0.54, ty, &format_minor_decimal(sum_amt));
        page.text_right("F2", theme.fs(6.7), ml + cw * 0.62, ty, &format_minor_decimal(sum_cgst));
        page.text_right("F2", theme.fs(6.7), ml + cw * 0.70, ty, &format_minor_decimal(sum_igst));
        page.text_right("F2", theme.fs(6.7), ml + cw * 0.78, ty, &format_minor_decimal(sum_sgst));
        page.text_right("F2", theme.fs(6.7), ml + cw * 0.87, ty, &format_minor_decimal(sum_total));
        page.text_right("F2", theme.fs(6.7), ml + cw * 0.94, ty, &format_minor_decimal(sum_paid));
        page.text_right("F2", theme.fs(6.1), mr - 2.0, ty, &format!("Due:{}", format_minor_decimal(sum_balance)));
        y -= th + 14.0;
    }

    if y < BASE_MARGIN + 98.0 {
        pages.push(page);
        page = PageBuilder::new();
        theme.decorate_page(&mut page);
        y = PAGE_H - BASE_MARGIN - 10.0;
    }

    if style.show_bank_details && summary.bank_details.has_any() {
        draw_bank_box(&mut page, &theme, &summary.bank_details, ml, y, 270.0);
    }
    if style.show_stamp || stamp.is_some() {
        draw_stamp_signature_box(&mut page, &theme, &summary.seller.name, stamp.as_ref(), mr, y);
    }

    page.set_fill(MUTED_INK);
    page.text(
        "F1",
        theme.fs(7.4),
        ml,
        BASE_MARGIN + 6.0,
        &format!("Outstanding Balance: Rs. {}", format_minor_decimal(sum_balance)),
    );
    page.text_right("F1", theme.fs(7.4), mr, BASE_MARGIN + 6.0, &format!("For {}", summary.seller.name));

    pages.push(page);
    assemble_pdf(&pages, logo.as_ref(), stamp.as_ref(), &style)
}

fn assemble_pdf(
    pages: &[PageBuilder],
    logo: Option<&PdfImage>,
    stamp: Option<&PdfImage>,
    style: &InvoiceStyle,
) -> Vec<u8> {
    let (regular_font, bold_font) = style.pdf_fonts();
    let mut objects: Vec<Vec<u8>> = vec![
        Vec::new(),
        Vec::new(),
        format!(
            "3 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /{regular_font} /Encoding /WinAnsiEncoding >>\nendobj\n"
        )
        .into_bytes(),
        format!(
            "4 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /{bold_font} /Encoding /WinAnsiEncoding >>\nendobj\n"
        )
        .into_bytes(),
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
