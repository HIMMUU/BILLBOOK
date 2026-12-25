import { useRef, useState } from 'react'
import type { ChangeEvent, FormEvent } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { INDIAN_STATES, api, fileToNormalizedJpegDataUrl, formatMoney } from '../lib/api'
import type { Address, Business, BusinessMembership, ReportSummary } from '../types'

function emptyAddress(): Address {
  return { line1: '', line2: '', state: '', state_code: '', pincode: '' }
}

export function DashboardPage({
  enabled,
  businesses,
  activeBusinessId,
  onSelectBusiness,
  onBusinessCreated,
}: {
  enabled: boolean
  businesses: BusinessMembership[]
  activeBusinessId: string
  onSelectBusiness: (id: string) => void
  onBusinessCreated: (id: string) => void
}) {
  const queryClient = useQueryClient()
  const summary = useQuery({
    queryKey: ['report-summary', activeBusinessId],
    queryFn: () => api<ReportSummary>('/reports/summary'),
    enabled,
  })
  const [editingId, setEditingId] = useState<string | null>(null)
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

  const resetForm = () => {
    editingIdRef.current = null
    setEditingId(null)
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
      const normalized = await fileToNormalizedJpegDataUrl(
        file,
        kind === 'logo' ? 480 : 480,
        kind === 'logo' ? 240 : 200,
      )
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
      if (wasCreate) onBusinessCreated(business.id)
    },
  })

  const submit = (event: FormEvent) => {
    event.preventDefault()
    save.mutate()
  }

  return (
    <section className="page">
      <h1>Retail dashboard</h1>
      <div className="metric-grid">
        <article>
          <span>Today&apos;s sales</span>
          <strong>{summary.data ? formatMoney(summary.data.sales_today_minor) : '--'}</strong>
        </article>
        <article>
          <span>Receivables</span>
          <strong>{summary.data ? formatMoney(summary.data.receivables_minor) : '--'}</strong>
        </article>
        <article>
          <span>Low stock</span>
          <strong>{summary.data ? summary.data.low_stock_items : '--'}</strong>
        </article>
      </div>
      {summary.isError && <p className="error">{summary.error.message}</p>}
      {businesses.length > 0 && (
        <section className="panel">
          <h2>Your businesses</h2>
          <div className="table-wrap">
            <table>
              <thead>
                <tr>
                  <th>Name</th>
                  <th>GSTIN</th>
                  <th>Bank / IFSC</th>
                  <th>Branding</th>
                  <th>Role</th>
                  <th></th>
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
                    <td>{business.gstin ?? 'Not provided'}</td>
                    <td>
                      {business.bank_name || business.bank_ifsc ? (
                        <div>
                          <div>{business.bank_name ?? '-'}</div>
                          {business.bank_ifsc && (
                            <small className="muted">{business.bank_ifsc}</small>
                          )}
                        </div>
                      ) : (
                        '-'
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
                    <td>{business.role}</td>
                    <td>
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
                            Edit profile
                          </button>
                        )}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </section>
      )}
      <form className="panel" onSubmit={submit}>
        <h2>
          {editingId
            ? 'Company Profile, Branding, Bank & Terms (Printed on Invoices, Quotations & Summary)'
            : 'Create a new business'}
        </h2>

        <h3>Company details</h3>
        <div className="form-grid">
          <label>
            Business name
            <input
              value={name}
              onChange={(event) => setName(event.target.value)}
              required
            />
          </label>
          <label>
            GST number (optional — printed only if provided)
            <input
              value={gstin}
              placeholder="e.g. 27AAPFU0939F1ZV"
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
              onChange={(event) => setAddress((prev) => ({ ...prev, line1: event.target.value }))}
            />
          </label>
          <label>
            Address line 2
            <input
              value={address.line2 ?? ''}
              placeholder="Area / landmark"
              onChange={(event) => setAddress((prev) => ({ ...prev, line2: event.target.value }))}
            />
          </label>
          <label>
            PIN code
            <input
              value={address.pincode}
              placeholder="6-digit PIN"
              maxLength={6}
              onChange={(event) => setAddress((prev) => ({ ...prev, pincode: event.target.value }))}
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
              placeholder="Business email"
              onChange={(event) => setEmail(event.target.value)}
            />
          </label>
        </div>

        <h3>Bank account details (shown on Quotations &amp; Invoices)</h3>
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
              placeholder="e.g. HDFC0001234"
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

        <h3>Logo &amp; Stamp / Signature (used on Invoices, Quotations &amp; Summary PDF)</h3>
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
                <img src={logoDataUrl} alt="Company logo preview" />
                <button
                  className="text-button"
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
                <img src={stampSignatureDataUrl} alt="Stamp and signature preview" />
                <button
                  className="text-button"
                  type="button"
                  onClick={() => setStampSignatureDataUrl(null)}
                >
                  Remove stamp &amp; signature
                </button>
              </div>
            )}
          </div>
        </div>

        <label className="full-width-field">
          Invoice Terms &amp; Conditions (printed on Invoices &amp; Quotations)
          <textarea
            rows={4}
            placeholder="e.g. 1. Payment due within 15 days. 2. Goods once sold will not be taken back. 3. Subject to local jurisdiction."
            value={termsAndConditions}
            onChange={(event) => setTermsAndConditions(event.target.value)}
          />
        </label>

        {brandingLoading && <p className="muted">Loading saved logo and stamp...</p>}
        {imageError && <p className="error">{imageError}</p>}
        {save.isError && <p className="error">{save.error.message}</p>}
        <div className="inline-actions">
          <button
            className="primary"
            type="submit"
            disabled={save.isPending || brandingLoading}
          >
            {editingId ? 'Save business profile' : 'Create business'}
          </button>
          {editingId && (
            <button className="text-button" type="button" onClick={resetForm}>
              Cancel
            </button>
          )}
        </div>
      </form>
    </section>
  )
}
