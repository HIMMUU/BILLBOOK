import type { InvoiceStyle, InvoiceTemplateId } from '../types'

export const DEFAULT_INVOICE_STYLE: InvoiceStyle = {
  template_id: 'classic_emerald',
  primary_color: '#166534',
  accent_color: '#ecfdf5',
  font_family: 'helvetica',
  font_scale: 1.0,
  logo_size: 'md',
  show_logo: true,
  show_bank_details: true,
  show_stamp: true,
  show_terms: true,
  show_amount_in_words: true,
  show_payment_history: true,
  compact_rows: false,
  footer_note: null,
}

export type InvoiceTemplatePreset = {
  id: InvoiceTemplateId
  name: string
  tagline: string
  defaults: Pick<
    InvoiceStyle,
    'primary_color' | 'accent_color' | 'font_family' | 'font_scale' | 'logo_size' | 'compact_rows'
  >
}

export const INVOICE_TEMPLATES: InvoiceTemplatePreset[] = [
  {
    id: 'classic_emerald',
    name: 'Classic Emerald',
    tagline: 'Trusted full-width GST banner',
    defaults: {
      primary_color: '#166534',
      accent_color: '#ecfdf5',
      font_family: 'helvetica',
      font_scale: 1.0,
      logo_size: 'md',
      compact_rows: false,
    },
  },
  {
    id: 'modern_minimal',
    name: 'Modern Minimal',
    tagline: 'Clean top rule & airy whitespace',
    defaults: {
      primary_color: '#0f172a',
      accent_color: '#f1f5f9',
      font_family: 'helvetica',
      font_scale: 1.0,
      logo_size: 'md',
      compact_rows: false,
    },
  },
  {
    id: 'executive_navy',
    name: 'Executive Navy',
    tagline: 'Bold corporate bar & totals box',
    defaults: {
      primary_color: '#1e3a8a',
      accent_color: '#dbeafe',
      font_family: 'helvetica',
      font_scale: 1.0,
      logo_size: 'md',
      compact_rows: false,
    },
  },
  {
    id: 'bold_banner',
    name: 'Bold Split Banner',
    tagline: 'Asymmetric brand & title block',
    defaults: {
      primary_color: '#0f766e',
      accent_color: '#f0fdfa',
      font_family: 'helvetica',
      font_scale: 1.0,
      logo_size: 'md',
      compact_rows: false,
    },
  },
  {
    id: 'royal_bordered',
    name: 'Royal Bordered',
    tagline: 'Double-framed centered letterhead',
    defaults: {
      primary_color: '#7c2d12',
      accent_color: '#fff7ed',
      font_family: 'times',
      font_scale: 1.02,
      logo_size: 'md',
      compact_rows: false,
    },
  },
  {
    id: 'accent_sidebar',
    name: 'Accent Sidebar',
    tagline: 'Signature left color stripe',
    defaults: {
      primary_color: '#4338ca',
      accent_color: '#eef2ff',
      font_family: 'helvetica',
      font_scale: 0.98,
      logo_size: 'md',
      compact_rows: false,
    },
  },
  {
    id: 'warm_editorial',
    name: 'Warm Editorial',
    tagline: 'Soft tinted card & serif elegance',
    defaults: {
      primary_color: '#9a3412',
      accent_color: '#ffedd5',
      font_family: 'times',
      font_scale: 1.0,
      logo_size: 'md',
      compact_rows: false,
    },
  },
  {
    id: 'tech_mono',
    name: 'Tech Ledger',
    tagline: 'Crisp boxed grid & monospace type',
    defaults: {
      primary_color: '#111827',
      accent_color: '#e5e7eb',
      font_family: 'courier',
      font_scale: 0.96,
      logo_size: 'sm',
      compact_rows: false,
    },
  },
  {
    id: 'compact_gst',
    name: 'Compact GST',
    tagline: 'Dense rows for multi-item bills',
    defaults: {
      primary_color: '#1d4ed8',
      accent_color: '#eff6ff',
      font_family: 'helvetica',
      font_scale: 0.92,
      logo_size: 'sm',
      compact_rows: true,
    },
  },
  {
    id: 'gradient_card',
    name: 'Gradient Card',
    tagline: 'Soft header band & meta panel',
    defaults: {
      primary_color: '#881337',
      accent_color: '#fff1f2',
      font_family: 'helvetica',
      font_scale: 1.0,
      logo_size: 'md',
      compact_rows: false,
    },
  },
]

export const COLOR_PRESETS: { name: string; primary: string; accent: string }[] = [
  { name: 'Emerald', primary: '#166534', accent: '#ecfdf5' },
  { name: 'Royal Navy', primary: '#1e3a8a', accent: '#eff6ff' },
  { name: 'Slate Noir', primary: '#0f172a', accent: '#f1f5f9' },
  { name: 'Saffron Amber', primary: '#b45309', accent: '#fffbeb' },
  { name: 'Burgundy Wine', primary: '#881337', accent: '#fff1f2' },
  { name: 'Ocean Teal', primary: '#0f766e', accent: '#f0fdfa' },
]

export const FONT_OPTIONS: { id: InvoiceStyle['font_family']; label: string; sample: string }[] = [
  { id: 'helvetica', label: 'Modern Sans', sample: 'Aa' },
  { id: 'times', label: 'Classic Serif', sample: 'Aa' },
  { id: 'courier', label: 'Ledger Mono', sample: 'Aa' },
]

export const LOGO_SIZE_OPTIONS: { id: InvoiceStyle['logo_size']; label: string }[] = [
  { id: 'sm', label: 'Small' },
  { id: 'md', label: 'Medium' },
  { id: 'lg', label: 'Large' },
]

export function normalizeHex(raw: string, fallback: string): string {
  const cleaned = raw.trim().replace(/^#/, '')
  return /^[0-9a-fA-F]{6}$/.test(cleaned) ? `#${cleaned.toLowerCase()}` : fallback
}

export function fontStackForFamily(family: InvoiceStyle['font_family']): string {
  switch (family) {
    case 'times':
      return 'Georgia, "Times New Roman", Times, serif'
    case 'courier':
      return 'ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace'
    default:
      return '"Inter", system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif'
  }
}

export function normalizeInvoiceStyle(style?: Partial<InvoiceStyle> | null): InvoiceStyle {
  if (!style) return { ...DEFAULT_INVOICE_STYLE }
  const validTemplate = INVOICE_TEMPLATES.some((t) => t.id === style.template_id)
    ? (style.template_id as InvoiceTemplateId)
    : DEFAULT_INVOICE_STYLE.template_id
  const scale =
    typeof style.font_scale === 'number' && Number.isFinite(style.font_scale)
      ? Math.min(1.2, Math.max(0.85, style.font_scale))
      : 1.0
  const logoSize =
    style.logo_size === 'sm' || style.logo_size === 'md' || style.logo_size === 'lg'
      ? style.logo_size
      : 'md'
  const fontFamily =
    style.font_family === 'times' || style.font_family === 'courier' || style.font_family === 'helvetica'
      ? style.font_family
      : 'helvetica'

  return {
    template_id: validTemplate,
    primary_color: normalizeHex(style.primary_color ?? '', DEFAULT_INVOICE_STYLE.primary_color),
    accent_color: normalizeHex(style.accent_color ?? '', DEFAULT_INVOICE_STYLE.accent_color),
    font_family: fontFamily,
    font_scale: Number(scale.toFixed(2)),
    logo_size: logoSize,
    show_logo: style.show_logo ?? true,
    show_bank_details: style.show_bank_details ?? true,
    show_stamp: style.show_stamp ?? true,
    show_terms: style.show_terms ?? true,
    show_amount_in_words: style.show_amount_in_words ?? true,
    show_payment_history: style.show_payment_history ?? true,
    compact_rows: style.compact_rows ?? false,
    footer_note: style.footer_note?.trim() ? style.footer_note.trim().slice(0, 200) : null,
  }
}
