import { useRef, useState } from 'react'
import type { ChangeEvent, FormEvent } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { EmptyState } from '../components/EmptyState'
import {
  IconAlert,
  IconBarChart,
  IconBuilding,
  IconCreditCard,
  IconEdit,
  IconFileText,
  IconPalette,
  IconPlus,
  IconReceipt,
  IconTrendingUp,
  IconUsers,
  IconWallet,
  IconWarehouse,
} from '../components/Icons'
import { MetricGridSkeleton, TableSkeleton } from '../components/Skeleton'
import { useToast } from '../lib/useToast'
import { notifyAllDocumentsUpdated } from '../lib/pdfSync'
import { INDIAN_STATES, api, fileToNormalizedJpegDataUrl, formatMoney } from '../lib/api'
import type { Address, AppTab, Business, BusinessMembership, ReportSummary } from '../types'

function emptyAddress(): Address {
  return { line1: '', line2: '', state: '', state_code: '', pincode: '' }
}

export function DashboardPage({
  enabled,
  businesses,
  businessesLoading,
  activeBusinessId,
  onSelectBusiness,
  onBusinessCreated,
  onNavigate,
}: {
  enabled: boolean
  businesses: BusinessMembership[]
  businessesLoading?: boolean
  activeBusinessId: string
  onSelectBusiness: (id: string) => void
  onBusinessCreated: (id: string) => void
  onNavigate?: (tab: AppTab) => void
}) {
  const queryClient = useQueryClient()
  const toast = useToast()
  const formRef = useRef<HTMLFormElement>(null)
  const summary = useQuery({
    queryKey: ['report-summary', activeBusinessId],
    queryFn: () => api<ReportSummary>('/reports/summary'),
    enabled,
  })

  const [editingId, setEditingId] = useState<string | null>(null)
  const [formOpen, setFormOpen] = useState(false)
  const editingIdRef = useRef<string | null>(null)
  const [brandingLoading, setBrandingLoading] = useState(false)
  const [name, setName] = useState('')
  const [gstin, setGstin] = useState('')
  const [phone, setPhone] = useState('')
  const [email, setEmail] = useState('')
  const [stateCode, setStateCode] = useState('')
  const [address, setAddress] = useState<Address>(emptyAddress)
  const [logoDataUrl, setLogoDataUrl] = useState<string | null>(null)
  const [stampSignatureDataUrl, setStampSignatureDataUrl] = useState<string | null>(null)
  const [bankAccountName, setBankAccountName] = useState('')
  const [bankName, setBankName] = useState('')
  const [bankAccountNumber, setBankAccountNumber] = useState('')
  const [bankIfsc, setBankIfsc] = useState('')
  const [bankBranch, setBankBranch] = useState('')
  const [termsAndConditions, setTermsAndConditions] = useState('')
  const [imageError, setImageError] = useState('')

  const showForm = formOpen || businesses.length === 0

  const resetForm = () => {
    editingIdRef.current = null
    setEditingId(null)
    setFormOpen(false)
    setBrandingLoading(false)
    setName('')
    setGstin('')
    setPhone('')
    setEmail('')
    setStateCode('')
    setAddress(emptyAddress())
    setLogoDataUrl(null)
    setStampSignatureDataUrl(null)
    setBankAccountName('')
    setBankName('')
    setBankAccountNumber('')
    setBankIfsc('')
    setBankBranch('')
    setTermsAndConditions('')
    setImageError('')
  }

  const startEdit = async (business: BusinessMembership) => {
    editingIdRef.current = business.id
    setEditingId(business.id)
    setFormOpen(true)
    setName(business.name)
    setGstin(business.gstin ?? '')
    setPhone(business.phone ?? '')
    setEmail(business.email ?? '')
    setStateCode(business.state_code ?? '')
    setAddress({
      line1: business.address?.line1 ?? '',
      line2: business.address?.line2 ?? '',
      state: business.address?.state ?? '',
      state_code: business.address?.state_code ?? business.state_code ?? '',
      pincode: business.address?.pincode ?? '',
    })
    setLogoDataUrl(null)
    setStampSignatureDataUrl(null)
    setBankAccountName(business.bank_account_name ?? '')
    setBankName(business.bank_name ?? '')
    setBankAccountNumber(business.bank_account_number ?? '')
    setBankIfsc(business.bank_ifsc ?? '')
    setBankBranch(business.bank_branch ?? '')
    setTermsAndConditions(business.terms_and_conditions ?? '')
    setImageError('')
    window.setTimeout(() => {
      formRef.current?.scrollIntoView({ behavior: 'smooth', block: 'start' })
    }, 60)

    if (business.has_logo || business.has_stamp_signature) {
      setBrandingLoading(true)
      try {
        const full = await queryClient.fetchQuery({
          queryKey: ['business-detail', business.id],
          queryFn: () => api<Business>(`/businesses/${business.id}`),
        })
        if (editingIdRef.current === business.id) {
          setLogoDataUrl(full.logo_data_url ?? null)
          setStampSignatureDataUrl(full.stamp_signature_data_url ?? null)
        }
      } catch (error) {
        if (editingIdRef.current === business.id) {
          setImageError(
            error instanceof Error
              ? `Could not load existing branding images: ${error.message}`
              : 'Could not load existing branding images',
          )
        }
      } finally {
        if (editingIdRef.current === business.id) {
          setBrandingLoading(false)
        }
      }
    } else {
      setBrandingLoading(false)
    }
  }

  const handleImagePick = async (
    event: ChangeEvent<HTMLInputElement>,
    kind: 'logo' | 'stamp',
  ) => {
    setImageError('')
    const file = event.target.files?.[0]
    event.target.value = ''
    if (!file) return
    try {
      const normalized = await fileToNormalizedJpegDataUrl(file, 480, kind === 'logo' ? 240 : 200)
      if (kind === 'logo') {
        setLogoDataUrl(normalized)
      } else {
        setStampSignatureDataUrl(normalized)
      }
    } catch (error) {
      setImageError(error instanceof Error ? error.message : 'Failed to load image')
    }
  }

  const save = useMutation({
    mutationFn: () => {
      const stateObj = INDIAN_STATES.find((s) => s.code === (address.state_code || stateCode))
      const payload = {
        name,
        gstin: gstin || null,
        pan: null,
        state_code: stateCode || address.state_code || null,
        phone: phone || null,
        email: email || null,
        address:
          address.line1 || address.line2 || address.pincode || stateObj
            ? {
                line1: address.line1,
                line2: address.line2 || null,
                state: stateObj?.name ?? address.state,
                state_code: stateObj?.code ?? (address.state_code || stateCode || null),
                pincode: address.pincode,
              }
            : null,
        logo_data_url: logoDataUrl,
        stamp_signature_data_url: stampSignatureDataUrl,
        bank_account_name: bankAccountName || null,
        bank_name: bankName || null,
        bank_account_number: bankAccountNumber || null,
        bank_ifsc: bankIfsc || null,
        bank_branch: bankBranch || null,
        terms_and_conditions: termsAndConditions || null,
      }
      return editingId
        ? api<Business>(`/businesses/${editingId}`, {
            method: 'PUT',
            body: JSON.stringify(payload),
          })
        : api<Business>('/businesses', {
            method: 'POST',
            body: JSON.stringify(payload),
          })
    },
    onSuccess: (business) => {
      const wasCreate = !editingId
      resetForm()
      queryClient.invalidateQueries({ queryKey: ['businesses'] })
      queryClient.invalidateQueries({ queryKey: ['business-detail', business.id] })
      if (!wasCreate) {
        notifyAllDocumentsUpdated()
      }
      toast.success(
        wasCreate ? `Created "${business.name}".` : `Updated profile for "${business.name}".`,
      )
      if (wasCreate) onBusinessCreated(business.id)
    },
    onError: (err: Error) => toast.error(err.message),
  })

  const submit = (event: FormEvent) => {
    event.preventDefault()
    save.mutate()
  }

  const activeBusiness = businesses.find((b) => b.id === activeBusinessId)

  return (
    <section className="page">
      <div className="page-header">
        <div className="page-header-copy">
          <h1>{activeBusiness ? activeBusiness.name : 'Dashboard'}</h1>
          <p className="page-subtitle">
            {activeBusiness
              ? `Live financial snapshot${activeBusiness.gstin ? ` · GSTIN ${activeBusiness.gstin}` : ''}`
              : 'Create your first business to start issuing GST invoices and tracking stock.'}
          </p>
        </div>
        {enabled && onNavigate && (
          <div className="quick-actions">
            <button className="primary" type="button" onClick={() => onNavigate('sales')}>
              <IconReceipt size={16} /> New invoice
            </button>
            <button
              className="secondary-btn"
              type="button"
              onClick={() => onNavigate('quotations')}
            >
              <IconFileText size={16} /> Quotation
            </button>
            <button
              className="secondary-btn"
              type="button"
              onClick={() => onNavigate('parties')}
            >
              <IconUsers size={16} /> Add party
            </button>
            <button
              className="secondary-btn"
              type="button"
              onClick={() => onNavigate('reports')}
            >
              <IconBarChart size={16} /> Reports
            </button>
            <button
              className="secondary-btn"
              type="button"
              onClick={() => onNavigate('design')}
            >
              <IconPalette size={16} /> Invoice design
            </button>
          </div>
        )}
      </div>

      {summary.isError && (
        <div className="error-banner" role="alert">
          <IconAlert size={16} />
          <span>{summary.error.message}</span>
        </div>
      )}

      {enabled && summary.isLoading ? (
        <MetricGridSkeleton count={6} />
      ) : (
        enabled &&
        summary.data && (
          <div className="metric-grid">
            <article className="metric-card">
              <div className="metric-card-top">
                <span>Today&apos;s sales</span>
                <span className="metric-icon">
                  <IconTrendingUp size={16} />
                </span>
              </div>
              <strong className="metric-value">
                {formatMoney(summary.data.sales_today_minor)}
              </strong>
              <span className="metric-hint">Net of sales returns</span>
            </article>

            <article className="metric-card">
              <div className="metric-card-top">
                <span>Sales this month</span>
                <span className="metric-icon">
                  <IconReceipt size={16} />
                </span>
              </div>
              <strong className="metric-value">
                {formatMoney(summary.data.sales_month_minor)}
              </strong>
              <span className="metric-hint">
                Output GST: {formatMoney(summary.data.output_tax_month_minor)}
              </span>
            </article>

            <article className="metric-card">
              <div className="metric-card-top">
                <span>Receivables</span>
                <span className="metric-icon info">
                  <IconWallet size={16} />
                </span>
              </div>
              <strong className="metric-value">
                {formatMoney(summary.data.receivables_minor)}
              </strong>
              <span className="metric-hint">Unpaid customer invoices</span>
            </article>

            <article className="metric-card">
              <div className="metric-card-top">
                <span>Payables</span>
                <span className="metric-icon warn">
                  <IconCreditCard size={16} />
                </span>
              </div>
              <strong className="metric-value">
                {formatMoney(summary.data.payables_minor)}
              </strong>
              <span className="metric-hint">Outstanding supplier bills</span>
            </article>

            <article className="metric-card">
              <div className="metric-card-top">
                <span>Expenses this month</span>
                <span className="metric-icon">
                  <IconCreditCard size={16} />
                </span>
              </div>
              <strong className="metric-value">
                {formatMoney(summary.data.expenses_month_minor)}
              </strong>
              <span className="metric-hint">
                Purchases: {formatMoney(summary.data.purchases_month_minor)}
              </span>
            </article>

            <article className="metric-card">
              <div className="metric-card-top">
                <span>Low-stock alerts</span>
                <span
                  className={`metric-icon ${summary.data.low_stock_items > 0 ? 'danger' : ''}`}
                >
                  <IconWarehouse size={16} />
                </span>
              </div>
              <strong className="metric-value">{summary.data.low_stock_items}</strong>
              <span className="metric-hint">
                {summary.data.low_stock_items > 0
                  ? 'Items at or below reorder threshold'
                  : 'All inventory healthy'}
              </span>
            </article>
          </div>
        )
      )}

      <section className="table-card" style={{ marginBottom: 20 }}>
        <div className="panel-header" style={{ padding: '18px 20px 0' }}>
          <h2>Your businesses</h2>
          {businesses.length > 0 && !showForm && (
            <button
              className="secondary-btn"
              type="button"
              onClick={() => {
                resetForm()
                setFormOpen(true)
              }}
            >
              <IconPlus size={16} /> Add business
            </button>
          )}
        </div>
        {businessesLoading ? (
          <TableSkeleton rows={2} cols={5} />
        ) : businesses.length === 0 ? (
          <EmptyState
            icon={<IconBuilding size={22} />}
            title="No businesses yet"
            description="Fill in your company details below to create your first firm."
          />
        ) : (
          <div className="table-wrap" style={{ marginTop: 14 }}>
            <table>
              <thead>
                <tr>
                  <th>Business</th>
                  <th>GSTIN</th>
                  <th>Bank / IFSC</th>
                  <th>Branding</th>
                  <th>Role</th>
                  <th style={{ textAlign: 'right' }}>Actions</th>
                </tr>
              </thead>
              <tbody>
                {businesses.map((business) => (
                  <tr key={business.id}>
                    <td>
                      <strong>{business.name}</strong>
                      {business.address?.pincode && (
                        <div className="muted">PIN: {business.address.pincode}</div>
                      )}
                    </td>
                    <td className="mono">{business.gstin ?? 'Not provided'}</td>
                    <td>
                      {business.bank_name || business.bank_ifsc ? (
                        <div>
                          <div>{business.bank_name ?? '-'}</div>
                          {business.bank_ifsc && (
                            <small className="muted mono">{business.bank_ifsc}</small>
                          )}
                        </div>
                      ) : (
                        <span className="muted">—</span>
                      )}
                    </td>
                    <td>
                      <small className="muted">
                        {[
                          business.has_logo ? 'Logo' : null,
                          business.has_stamp_signature ? 'Stamp & Sign' : null,
                        ]
                          .filter(Boolean)
                          .join(', ') || 'None'}
                      </small>
                    </td>
                    <td style={{ textTransform: 'capitalize' }}>{business.role}</td>
                    <td style={{ textAlign: 'right' }}>
                      <div className="table-actions">
                        {business.id === activeBusinessId ? (
                          <span className="status-pill status-paid">Active</span>
                        ) : (
                          <button
                            className="text-button"
                            type="button"
                            onClick={() => onSelectBusiness(business.id)}
                          >
                            Switch
                          </button>
                        )}
                        {business.id === activeBusinessId &&
                          (business.role === 'owner' || business.role === 'admin') && (
                            <button
                              className="text-button"
                              type="button"
                              onClick={() => startEdit(business)}
                            >
                              <IconEdit size={14} /> Edit profile
                            </button>
                          )}
                      </div>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </section>

      {showForm && (
        <form ref={formRef} className="panel" onSubmit={submit}>
          <div className="panel-header">
            <h2>
              {editingId
                ? 'Company Profile, Branding, Bank & Terms'
                : 'Create a new business'}
            </h2>
            {businesses.length > 0 && (
              <button className="ghost-btn" type="button" onClick={resetForm}>
                Cancel
              </button>
            )}
          </div>

          <h3>Company details</h3>
          <div className="form-grid">
            <label>
              Business name
              <input
                placeholder="e.g. Apex Traders Pvt Ltd"
                value={name}
                onChange={(event) => setName(event.target.value)}
                required
              />
            </label>
            <label>
              GSTIN (optional — printed only if provided)
              <input
                value={gstin}
                placeholder="27AAPFU0939F1ZV"
                maxLength={15}
                onChange={(event) => setGstin(event.target.value.toUpperCase())}
              />
            </label>
            <label>
              State
              <select
                value={stateCode}
                onChange={(event) => {
                  const code = event.target.value
                  setStateCode(code)
                  const found = INDIAN_STATES.find((s) => s.code === code)
                  setAddress((prev) => ({
                    ...prev,
                    state_code: code,
                    state: found?.name ?? '',
                  }))
                }}
              >
                <option value="">Select state (auto from GSTIN)</option>
                {INDIAN_STATES.map((s) => (
                  <option key={s.code} value={s.code}>
                    {s.name} ({s.code})
                  </option>
                ))}
              </select>
            </label>
            <label>
              Address line 1
              <input
                value={address.line1}
                placeholder="Building / street"
                onChange={(event) =>
                  setAddress((prev) => ({ ...prev, line1: event.target.value }))
                }
              />
            </label>
            <label>
              Address line 2
              <input
                value={address.line2 ?? ''}
                placeholder="Area / landmark"
                onChange={(event) =>
                  setAddress((prev) => ({ ...prev, line2: event.target.value }))
                }
              />
            </label>
            <label>
              PIN code
              <input
                value={address.pincode}
                placeholder="6-digit PIN"
                maxLength={6}
                onChange={(event) =>
                  setAddress((prev) => ({ ...prev, pincode: event.target.value }))
                }
              />
            </label>
            <label>
              Phone
              <input
                value={phone}
                placeholder="Business phone"
                onChange={(event) => setPhone(event.target.value)}
              />
            </label>
            <label>
              Email
              <input
                type="email"
                value={email}
                placeholder="billing@company.in"
                onChange={(event) => setEmail(event.target.value)}
              />
            </label>
          </div>

          <h3>Bank details (shown on Quotations &amp; Invoices)</h3>
          <div className="form-grid">
            <label>
              Account holder name
              <input
                value={bankAccountName}
                placeholder="Company / account name"
                onChange={(event) => setBankAccountName(event.target.value)}
              />
            </label>
            <label>
              Bank name
              <input
                value={bankName}
                placeholder="e.g. HDFC Bank"
                onChange={(event) => setBankName(event.target.value)}
              />
            </label>
            <label>
              Account number
              <input
                value={bankAccountNumber}
                placeholder="Account number"
                onChange={(event) => setBankAccountNumber(event.target.value)}
              />
            </label>
            <label>
              IFSC code
              <input
                value={bankIfsc}
                placeholder="HDFC0001234"
                maxLength={11}
                onChange={(event) => setBankIfsc(event.target.value.toUpperCase())}
              />
            </label>
            <label>
              Branch (optional)
              <input
                value={bankBranch}
                placeholder="Branch location"
                onChange={(event) => setBankBranch(event.target.value)}
              />
            </label>
          </div>

          <h3>Logo &amp; Stamp / Signature</h3>
          <div className="branding-grid">
            <div className="branding-card">
              <label>
                Company Logo (PNG/JPG/WebP)
                <input
                  type="file"
                  accept="image/*"
                  onChange={(event) => handleImagePick(event, 'logo')}
                />
              </label>
              {logoDataUrl && (
                <div className="branding-preview">
                  <img
                    src={logoDataUrl}
                    alt="Company logo preview"
                    loading="lazy"
                    decoding="async"
                  />
                  <button
                    className="danger-text-btn"
                    type="button"
                    onClick={() => setLogoDataUrl(null)}
                  >
                    Remove logo
                  </button>
                </div>
              )}
            </div>
            <div className="branding-card">
              <label>
                Stamp &amp; Authorized Signature (PNG/JPG/WebP)
                <input
                  type="file"
                  accept="image/*"
                  onChange={(event) => handleImagePick(event, 'stamp')}
                />
              </label>
              {stampSignatureDataUrl && (
                <div className="branding-preview">
                  <img
                    src={stampSignatureDataUrl}
                    alt="Stamp and signature preview"
                    loading="lazy"
                    decoding="async"
                  />
                  <button
                    className="danger-text-btn"
                    type="button"
                    onClick={() => setStampSignatureDataUrl(null)}
                  >
                    Remove stamp
                  </button>
                </div>
              )}
            </div>
          </div>

          <label className="full-width-field">
            Invoice Terms &amp; Conditions (printed on Invoices &amp; Quotations)
            <textarea
              rows={4}
              placeholder="e.g. 1. Payment due within 15 days. 2. Goods once sold will not be taken back."
              value={termsAndConditions}
              onChange={(event) => setTermsAndConditions(event.target.value)}
            />
          </label>

          {brandingLoading && (
            <p className="muted" role="status">
              Loading saved logo and stamp…
            </p>
          )}
          {imageError && <p className="error">{imageError}</p>}
          {save.isError && <p className="error">{save.error.message}</p>}
          <div className="inline-actions">
            <button
              className="primary"
              type="submit"
              disabled={save.isPending || brandingLoading}
            >
              {save.isPending && <span className="btn-spinner" aria-hidden="true" />}
              {editingId ? 'Save business profile' : 'Create business'}
            </button>
            {editingId && (
              <button className="secondary-btn" type="button" onClick={resetForm}>
                Cancel
              </button>
            )}
          </div>
        </form>
      )}
    </section>
  )
}
