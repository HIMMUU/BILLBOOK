import { useMemo, useState } from 'react'
import type { CSSProperties } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import {
  IconAlert,
  IconCheck,
  IconExternalLink,
  IconInfo,
  IconPalette,
  IconRotateCcw,
} from '../components/Icons'
import { SetupRequired } from '../components/SetupRequired'
import { PageSkeleton } from '../components/Skeleton'
import { api } from '../lib/api'
import {
  COLOR_PRESETS,
  DEFAULT_INVOICE_STYLE,
  FONT_OPTIONS,
  INVOICE_TEMPLATES,
  LOGO_SIZE_OPTIONS,
  fontStackForFamily,
  normalizeHex,
  normalizeInvoiceStyle,
} from '../lib/invoiceTemplates'
import { notifyAllDocumentsUpdated, openPdfPreviewTab } from '../lib/pdfSync'
import { useToast } from '../lib/useToast'
import type {
  Address,
  Business,
  BusinessMembership,
  InvoiceStyle,
  InvoiceTemplateId,
  Transaction,
} from '../types'

function formatAddress(address: Address | null | undefined): string {
  if (!address) return ''
  const lines = [address.line1, address.line2].filter((s): s is string => Boolean(s?.trim()))
  const statePin = [address.state, address.pincode].filter((s): s is string => Boolean(s?.trim())).join(' - ')
  if (statePin) lines.push(statePin)
  return lines.join(', ')
}

const SAMPLE_LINES = [
  {
    name: 'GST Billing & Setup Package',
    desc: 'Includes onboarding, ledger setup, and staff training.',
    hsn: '9983',
    qty: '1 pcs',
    rate: '12,000.00',
    gst: '18%',
    amount: '14,160.00',
  },
  {
    name: 'Thermal Printer Roll (Box of 12)',
    desc: '3-inch BPA-free paper rolls for POS counter printers.',
    hsn: '4811',
    qty: '2 box',
    rate: '850.00',
    gst: '12%',
    amount: '1,904.00',
  },
]

const TOGGLE_ITEMS: { key: keyof Pick<
  InvoiceStyle,
  | 'show_logo'
  | 'show_bank_details'
  | 'show_stamp'
  | 'show_terms'
  | 'show_amount_in_words'
  | 'show_payment_history'
  | 'compact_rows'
>; label: string }[] = [
  { key: 'show_logo', label: 'Show company logo' },
  { key: 'show_bank_details', label: 'Show bank & IFSC' },
  { key: 'show_stamp', label: 'Show stamp & sign' },
  { key: 'show_terms', label: 'Show terms' },
  { key: 'show_amount_in_words', label: 'Amount in words' },
  { key: 'show_payment_history', label: 'Payments received' },
  { key: 'compact_rows', label: 'Compact table rows' },
]

export function InvoiceDesignPage({
  enabled,
  activeBusiness,
}: {
  enabled: boolean
  activeBusiness?: BusinessMembership
}) {
  const detailQuery = useQuery({
    queryKey: ['business-detail', activeBusiness?.id],
    queryFn: () => api<Business>(`/businesses/${activeBusiness!.id}`),
    enabled: enabled && Boolean(activeBusiness?.id),
  })

  const latestDocQuery = useQuery({
    queryKey: ['latest-preview-doc', activeBusiness?.id],
    queryFn: () => api<Transaction[]>('/transactions?limit=1&offset=0'),
    enabled: enabled && Boolean(activeBusiness?.id),
  })

  if (!enabled || !activeBusiness) return <SetupRequired />
  if (detailQuery.isLoading) return <PageSkeleton />

  if (detailQuery.isError) {
    return (
      <section className="page">
        <div className="panel">
          <div className="error-banner" role="alert">
            <IconAlert size={16} />
            <span>{detailQuery.error.message}</span>
          </div>
          <button className="secondary-btn" type="button" onClick={() => detailQuery.refetch()}>
            Retry
          </button>
        </div>
      </section>
    )
  }

  const business = detailQuery.data
  if (!business) return <PageSkeleton />

  const initialStyle = normalizeInvoiceStyle(business.invoice_style)
  const latestDocId = latestDocQuery.data?.[0]?.id ?? null
  const editorKey = `${business.id}-${JSON.stringify(initialStyle)}`

  return (
    <InvoiceDesignEditor
      key={editorKey}
      business={business}
      role={activeBusiness.role}
      initialStyle={initialStyle}
      latestDocId={latestDocId}
    />
  )
}

function InvoiceDesignEditor({
  business,
  role,
  initialStyle,
  latestDocId,
}: {
  business: Business
  role: string
  initialStyle: InvoiceStyle
  latestDocId: string | null
}) {
  const queryClient = useQueryClient()
  const toast = useToast()
  const canEdit = role === 'owner' || role === 'admin'

  const [draft, setDraft] = useState<InvoiceStyle>(initialStyle)
  const [primaryHexText, setPrimaryHexText] = useState(initialStyle.primary_color)
  const [accentHexText, setAccentHexText] = useState(initialStyle.accent_color)

  const isDirty = useMemo(
    () => JSON.stringify(draft) !== JSON.stringify(initialStyle),
    [draft, initialStyle],
  )

  const saveStyle = useMutation({
    mutationFn: () =>
      api<InvoiceStyle>(`/businesses/${business.id}/invoice-style`, {
        method: 'PUT',
        body: JSON.stringify(normalizeInvoiceStyle(draft)),
      }),
    onSuccess: (saved) => {
      queryClient.setQueryData<Business>(['business-detail', business.id], (old) =>
        old ? { ...old, invoice_style: saved } : old,
      )
      queryClient.setQueryData<BusinessMembership[]>(['businesses'], (old) =>
        old
          ? old.map((b) => (b.id === business.id ? { ...b, invoice_style: saved } : b))
          : old,
      )
      notifyAllDocumentsUpdated()
      toast.success('Invoice design saved! Open PDF preview tabs refresh automatically.')
    },
    onError: (error) => {
      toast.error(error.message)
    },
  })

  const applyTemplate = (templateId: InvoiceTemplateId) => {
    const preset = INVOICE_TEMPLATES.find((t) => t.id === templateId)
    if (!preset) return
    setDraft((prev) => ({
      ...prev,
      template_id: preset.id,
      primary_color: preset.defaults.primary_color,
      accent_color: preset.defaults.accent_color,
      font_family: preset.defaults.font_family,
      font_scale: preset.defaults.font_scale,
      logo_size: preset.defaults.logo_size,
      compact_rows: preset.defaults.compact_rows,
    }))
    setPrimaryHexText(preset.defaults.primary_color)
    setAccentHexText(preset.defaults.accent_color)
  }

  const applyColorPreset = (primary: string, accent: string) => {
    setDraft((prev) => ({ ...prev, primary_color: primary, accent_color: accent }))
    setPrimaryHexText(primary)
    setAccentHexText(accent)
  }

  const handleReset = () => {
    setDraft({ ...DEFAULT_INVOICE_STYLE })
    setPrimaryHexText(DEFAULT_INVOICE_STYLE.primary_color)
    setAccentHexText(DEFAULT_INVOICE_STYLE.accent_color)
  }

  const isCompact = draft.compact_rows || draft.template_id === 'compact_gst'
  const logoClass = `inv-logo-size-${draft.logo_size}`
  const sellerAddress = formatAddress(business.address)
  const hasBank = Boolean(
    business.bank_account_name ||
      business.bank_name ||
      business.bank_account_number ||
      business.bank_ifsc ||
      business.bank_branch,
  )

  const sheetStyle = {
    '--inv-primary': draft.primary_color,
    '--inv-accent': draft.accent_color,
    '--inv-font': fontStackForFamily(draft.font_family),
    '--inv-scale': String(draft.font_scale),
  } as CSSProperties

  return (
    <section className="page">
      <div className="page-header">
        <div className="page-header-copy">
          <h1>
            <IconPalette size={22} className="inline-heading-icon" /> Invoice Design Studio
          </h1>
          <p className="page-subtitle">
            Choose from 10 ready-made layouts and customize colors, font, and logo size. Applies to
            invoices, quotations, and summary PDFs.
          </p>
        </div>

        <div className="quick-actions">
          {latestDocId && (
            <button
              className="secondary-btn"
              type="button"
              onClick={() => openPdfPreviewTab(latestDocId)}
            >
              <IconExternalLink size={15} /> Test on real PDF
            </button>
          )}
          <button
            className="secondary-btn"
            type="button"
            disabled={!canEdit || saveStyle.isPending}
            onClick={handleReset}
          >
            <IconRotateCcw size={15} /> Reset defaults
          </button>
          <button
            className="primary"
            type="button"
            disabled={!canEdit || saveStyle.isPending || !isDirty}
            onClick={() => saveStyle.mutate()}
          >
            <IconCheck size={16} />
            {saveStyle.isPending ? 'Saving…' : isDirty ? 'Save design' : 'Saved'}
          </button>
        </div>
      </div>

      {!canEdit && (
        <div className="info-banner" role="status">
          <IconInfo size={16} />
          <span>
            You have <strong>{role}</strong> access. Only Owners and Admins can save changes to
            the invoice design.
          </span>
        </div>
      )}

      {saveStyle.isError && (
        <div className="error-banner" role="alert">
          <IconAlert size={16} />
          <span>{saveStyle.error.message}</span>
        </div>
      )}

      <div className="design-studio-layout">
        {/* Left: Controls */}
        <div className="design-controls">
          <div className="panel">
            <div className="panel-head-row">
              <h2>1. Choose a template (10 styles)</h2>
              <span className="pill-count">
                {INVOICE_TEMPLATES.find((t) => t.id === draft.template_id)?.name}
              </span>
            </div>

            <div className="template-gallery" role="radiogroup" aria-label="Invoice templates">
              {INVOICE_TEMPLATES.map((tpl) => {
                const selected = draft.template_id === tpl.id
                const miniStyle = {
                  '--mini-primary': tpl.defaults.primary_color,
                  '--mini-accent': tpl.defaults.accent_color,
                } as CSSProperties
                return (
                  <button
                    key={tpl.id}
                    type="button"
                    role="radio"
                    aria-checked={selected}
                    className={`template-card ${selected ? 'selected' : ''}`}
                    style={miniStyle}
                    onClick={() => applyTemplate(tpl.id)}
                  >
                    <div className={`template-mini mini-${tpl.id}`} aria-hidden="true">
                      <span className="mini-head" />
                      <span className="mini-meta">
                        <i />
                        <i />
                      </span>
                      <span className="mini-table">
                        <b />
                        <i />
                        <i />
                        <i />
                      </span>
                      <span className="mini-foot">
                        <i />
                        <b />
                      </span>
                    </div>
                    <div className="template-card-meta">
                      <strong>{tpl.name}</strong>
                      <span>{tpl.tagline}</span>
                    </div>
                    {selected && (
                      <span className="template-check" aria-hidden="true">
                        <IconCheck size={12} />
                      </span>
                    )}
                  </button>
                )
              })}
            </div>
          </div>

          <div className="panel">
            <h2>2. Brand colors</h2>
            <div className="color-presets">
              {COLOR_PRESETS.map((preset) => (
                <button
                  key={preset.name}
                  type="button"
                  className={`swatch-chip ${
                    draft.primary_color === preset.primary && draft.accent_color === preset.accent
                      ? 'active'
                      : ''
                  }`}
                  onClick={() => applyColorPreset(preset.primary, preset.accent)}
                >
                  <span
                    className="swatch-dot"
                    style={{ background: preset.primary, boxShadow: `0 0 0 3px ${preset.accent}` }}
                  />
                  <span>{preset.name}</span>
                </button>
              ))}
            </div>

            <div className="color-picker-grid">
              <label className="color-field">
                <span>Primary color</span>
                <div className="color-input-wrap">
                  <input
                    type="color"
                    aria-label="Primary color picker"
                    value={draft.primary_color}
                    onChange={(e) => {
                      setDraft((prev) => ({ ...prev, primary_color: e.target.value }))
                      setPrimaryHexText(e.target.value)
                    }}
                  />
                  <input
                    type="text"
                    className="mono"
                    maxLength={7}
                    value={primaryHexText}
                    onChange={(e) => {
                      const val = e.target.value
                      setPrimaryHexText(val)
                      if (/^#?[0-9a-fA-F]{6}$/.test(val.trim())) {
                        setDraft((prev) => ({
                          ...prev,
                          primary_color: normalizeHex(val, prev.primary_color),
                        }))
                      }
                    }}
                    onBlur={() => setPrimaryHexText(draft.primary_color)}
                  />
                </div>
              </label>

              <label className="color-field">
                <span>Accent tint</span>
                <div className="color-input-wrap">
                  <input
                    type="color"
                    aria-label="Accent tint picker"
                    value={draft.accent_color}
                    onChange={(e) => {
                      setDraft((prev) => ({ ...prev, accent_color: e.target.value }))
                      setAccentHexText(e.target.value)
                    }}
                  />
                  <input
                    type="text"
                    className="mono"
                    maxLength={7}
                    value={accentHexText}
                    onChange={(e) => {
                      const val = e.target.value
                      setAccentHexText(val)
                      if (/^#?[0-9a-fA-F]{6}$/.test(val.trim())) {
                        setDraft((prev) => ({
                          ...prev,
                          accent_color: normalizeHex(val, prev.accent_color),
                        }))
                      }
                    }}
                    onBlur={() => setAccentHexText(draft.accent_color)}
                  />
                </div>
              </label>
            </div>
          </div>

          <div className="panel">
            <h2>3. Typography & logo size</h2>

            <div className="control-block">
              <span className="control-label">Font style</span>
              <div className="segmented-pills" role="radiogroup" aria-label="Font family">
                {FONT_OPTIONS.map((opt) => (
                  <button
                    key={opt.id}
                    type="button"
                    role="radio"
                    aria-checked={draft.font_family === opt.id}
                    className={draft.font_family === opt.id ? 'active' : ''}
                    onClick={() => setDraft((prev) => ({ ...prev, font_family: opt.id }))}
                  >
                    <strong style={{ fontFamily: fontStackForFamily(opt.id) }}>{opt.sample}</strong>
                    <span>{opt.label}</span>
                  </button>
                ))}
              </div>
            </div>

            <div className="control-block">
              <div className="slider-label-row">
                <label htmlFor="font-scale-slider" className="control-label">
                  Font size
                </label>
                <span className="pill-count">{Math.round(draft.font_scale * 100)}%</span>
              </div>
              <input
                id="font-scale-slider"
                type="range"
                min="0.85"
                max="1.20"
                step="0.01"
                value={draft.font_scale}
                onChange={(e) =>
                  setDraft((prev) => ({ ...prev, font_scale: Number(e.target.value) }))
                }
              />
              <div className="slider-ticks">
                <span>Compact (85%)</span>
                <span>Default (100%)</span>
                <span>Large (120%)</span>
              </div>
            </div>

            <div className="control-block">
              <span className="control-label">Logo size</span>
              <div className="segmented-pills" role="radiogroup" aria-label="Logo size">
                {LOGO_SIZE_OPTIONS.map((opt) => (
                  <button
                    key={opt.id}
                    type="button"
                    role="radio"
                    aria-checked={draft.logo_size === opt.id}
                    className={draft.logo_size === opt.id ? 'active' : ''}
                    onClick={() => setDraft((prev) => ({ ...prev, logo_size: opt.id }))}
                  >
                    <span>{opt.label}</span>
                  </button>
                ))}
              </div>
            </div>
          </div>

          <div className="panel">
            <h2>4. Sections & footer note</h2>
            <div className="toggle-grid">
              {TOGGLE_ITEMS.map((item) => (
                <label key={item.key} className="toggle-row">
                  <input
                    type="checkbox"
                    checked={draft[item.key]}
                    onChange={(e) =>
                      setDraft((prev) => ({ ...prev, [item.key]: e.target.checked }))
                    }
                  />
                  <span>{item.label}</span>
                </label>
              ))}
            </div>

            <label className="control-block footer-note-field">
              <div className="slider-label-row">
                <span className="control-label">Custom footer note (optional)</span>
                <span className="muted-caption">{(draft.footer_note ?? '').length}/200</span>
              </div>
              <input
                type="text"
                maxLength={200}
                placeholder="Thank you for your business. Subject to local jurisdiction."
                value={draft.footer_note ?? ''}
                onChange={(e) =>
                  setDraft((prev) => ({
                    ...prev,
                    footer_note: e.target.value ? e.target.value : null,
                  }))
                }
              />
            </label>
          </div>
        </div>

        {/* Right: Live Scaled A4 Preview */}
        <aside className="design-preview-rail" aria-label="Live invoice preview">
          <div className="preview-rail-head">
            <span>Live A4 Preview</span>
            <span className="preview-rail-badge">
              {INVOICE_TEMPLATES.find((t) => t.id === draft.template_id)?.name}
            </span>
          </div>

          <div className="preview-stage">
            <article
              className={`inv-sheet tpl-${draft.template_id} ${isCompact ? 'is-compact' : ''}`}
              style={sheetStyle}
            >
              {/* Header */}
              <header className="inv-header">
                <div className="inv-brand-group">
                  {draft.show_logo &&
                    (business.logo_data_url ? (
                      <img
                        src={business.logo_data_url}
                        alt={`${business.name} logo`}
                        className={`inv-logo ${logoClass}`}
                      />
                    ) : (
                      <div className={`inv-logo-placeholder ${logoClass}`}>LOGO</div>
                    ))}
                  <div>
                    <div className="inv-seller-name">{business.name}</div>
                    {business.gstin && (
                      <div className="inv-seller-gst">GSTIN: {business.gstin}</div>
                    )}
                  </div>
                </div>
                <div className="inv-title-group">
                  <div className="inv-doc-title">TAX INVOICE</div>
                  <div className="inv-doc-no">No: INV/2026-27/0042</div>
                </div>
              </header>

              {/* Parties & Meta */}
              <div className="inv-meta-grid">
                <div>
                  <div className="inv-micro-label">FROM</div>
                  <div className="inv-bold">{business.name}</div>
                  {sellerAddress && <div className="inv-sub">{sellerAddress}</div>}
                  {business.phone && <div className="inv-sub">Phone: {business.phone}</div>}
                  {business.email && <div className="inv-sub">{business.email}</div>}
                  <div className="inv-micro-label inv-gap-top">BILL TO</div>
                  <div className="inv-bold">Sharma Enterprises</div>
                  <div className="inv-sub">12 MG Road, Pune, Maharashtra - 411001</div>
                </div>
                <div className="inv-meta-card">
                  <div>
                    <span>Date:</span> <strong>26 Dec 2026</strong>
                  </div>
                  <div>
                    <span>Due Date:</span> <strong>10 Jan 2027</strong>
                  </div>
                  <div>
                    <span>Place of Supply:</span> <strong>Maharashtra (27)</strong>
                  </div>
                  <div>
                    <span>Status:</span> <span className="inv-status-chip">PARTIAL</span>
                  </div>
                </div>
              </div>

              {/* Line Items Table */}
              <table className="inv-table">
                <thead>
                  <tr>
                    <th>#</th>
                    <th>Item & Description</th>
                    <th>HSN</th>
                    <th className="num">Qty</th>
                    <th className="num">Rate</th>
                    <th className="num">GST</th>
                    <th className="num">Amount</th>
                  </tr>
                </thead>
                <tbody>
                  {SAMPLE_LINES.map((line, idx) => (
                    <tr key={line.name}>
                      <td>{idx + 1}</td>
                      <td>
                        <strong>{line.name}</strong>
                        <small>{line.desc}</small>
                      </td>
                      <td>{line.hsn}</td>
                      <td className="num">{line.qty}</td>
                      <td className="num">{line.rate}</td>
                      <td className="num">{line.gst}</td>
                      <td className="num">{line.amount}</td>
                    </tr>
                  ))}
                </tbody>
              </table>

              {/* Lower split: Words/Bank/Payments & Totals */}
              <div className="inv-lower-grid">
                <div className="inv-lower-left">
                  {draft.show_amount_in_words && (
                    <div className="inv-block">
                      <div className="inv-micro-label">AMOUNT IN WORDS</div>
                      <div className="inv-sub">
                        Rupees Sixteen Thousand Sixty-Four Only
                      </div>
                    </div>
                  )}

                  {draft.show_bank_details && (
                    <div className="inv-bank-box">
                      <div className="inv-micro-label inv-primary-text">BANK DETAILS</div>
                      <div className="inv-sub">
                        <strong>A/c:</strong>{' '}
                        {hasBank ? business.bank_account_name || business.name : business.name}
                      </div>
                      <div className="inv-sub">
                        <strong>Bank:</strong> {business.bank_name || 'HDFC Bank'}
                      </div>
                      <div className="inv-sub">
                        <strong>No:</strong> {business.bank_account_number || '50200012345678'}
                      </div>
                      <div className="inv-sub">
                        <strong>IFSC:</strong> {business.bank_ifsc || 'HDFC0000123'}
                      </div>
                    </div>
                  )}

                  {draft.show_payment_history && (
                    <div className="inv-block">
                      <div className="inv-micro-label inv-primary-text">PAYMENTS RECEIVED</div>
                      <div className="inv-sub">2026-12-26 · UPI (UTR4091): Rs. 10,000.00</div>
                    </div>
                  )}
                </div>

                <div className="inv-totals-col">
                  <div className="inv-total-row">
                    <span>Taxable Subtotal</span>
                    <span>Rs. 13,700.00</span>
                  </div>
                  <div className="inv-total-row">
                    <span>CGST</span>
                    <span>Rs. 1,182.00</span>
                  </div>
                  <div className="inv-total-row">
                    <span>SGST</span>
                    <span>Rs. 1,182.00</span>
                  </div>
                  <div className="inv-grand-box">
                    <span>Grand Total</span>
                    <strong>Rs. 16,064.00</strong>
                  </div>
                  <div className="inv-total-row inv-paid-row">
                    <span>Paid Amount</span>
                    <span>Rs. 10,000.00</span>
                  </div>
                  <div className="inv-total-row inv-balance-row">
                    <span>Balance Due</span>
                    <strong>Rs. 6,064.00</strong>
                  </div>
                </div>
              </div>

              {/* Terms & Signature */}
              <div className="inv-bottom-row">
                <div className="inv-terms">
                  {draft.show_terms && (
                    <>
                      <div className="inv-micro-label">TERMS & CONDITIONS</div>
                      <div className="inv-sub">
                        {business.terms_and_conditions ||
                          'Payment due within 15 days. Goods once sold will not be taken back.'}
                      </div>
                    </>
                  )}
                </div>
                {draft.show_stamp && (
                  <div className="inv-sign-box">
                    <div className="inv-sign-for">For {business.name}</div>
                    {business.stamp_signature_data_url ? (
                      <img
                        src={business.stamp_signature_data_url}
                        alt="Authorized stamp and signature"
                        className="inv-stamp-img"
                      />
                    ) : (
                      <div className="inv-stamp-placeholder">Stamp / Signature</div>
                    )}
                    <div className="inv-sign-line">Authorized Signatory</div>
                  </div>
                )}
              </div>

              {/* Footer */}
              <footer className="inv-footer">
                <span>
                  {draft.footer_note ||
                    'Thank you for your business. This is a computer-generated document.'}
                </span>
                <span>For {business.name}</span>
              </footer>
            </article>
          </div>
          <p className="preview-hint">
            Sample data is shown above. Click <strong>Save design</strong> to update all future PDF
            downloads and auto-refresh open preview tabs.
          </p>
        </aside>
      </div>
    </section>
  )
}
