import { useState } from 'react'
import type { FormEvent } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { INDIAN_STATES, api, formatMoney } from '../lib/api'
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
  const [name, setName] = useState('')
  const [gstin, setGstin] = useState('')
  const [phone, setPhone] = useState('')
  const [email, setEmail] = useState('')
  const [stateCode, setStateCode] = useState('')
  const [address, setAddress] = useState<Address>(emptyAddress)

  const resetForm = () => {
    setEditingId(null)
    setName('')
    setGstin('')
    setPhone('')
    setEmail('')
    setStateCode('')
    setAddress(emptyAddress())
  }

  const startEdit = (business: BusinessMembership) => {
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
                  <th>State</th>
                  <th>Role</th>
                  <th></th>
                </tr>
              </thead>
              <tbody>
                {businesses.map((business) => (
                  <tr key={business.id}>
                    <td>{business.name}</td>
                    <td>{business.gstin ?? '-'}</td>
                    <td>{business.state_code ?? '-'}</td>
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
                            Edit details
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
        <h2>{editingId ? 'Update business details (shown on PDFs)' : 'Create a new business'}</h2>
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
            GSTIN (optional)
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
        </div>
        {save.isError && <p className="error">{save.error.message}</p>}
        <div className="inline-actions">
          <button className="primary" type="submit" disabled={save.isPending}>
            {editingId ? 'Save business details' : 'Create business'}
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
