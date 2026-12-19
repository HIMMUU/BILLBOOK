import { useState } from 'react'
import type { FormEvent } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { api, formatMoney } from '../lib/api'
import type { Business, BusinessMembership, ReportSummary } from '../types'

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
  const [name, setName] = useState('')
  const [gstin, setGstin] = useState('')
  const [stateCode, setStateCode] = useState('')
  const create = useMutation({
    mutationFn: () =>
      api<Business>('/businesses', {
        method: 'POST',
        body: JSON.stringify({
          name,
          gstin: gstin || null,
          pan: null,
          state_code: stateCode || null,
        }),
      }),
    onSuccess: (business) => {
      setName('')
      setGstin('')
      setStateCode('')
      queryClient.invalidateQueries({ queryKey: ['businesses'] })
      onBusinessCreated(business.id)
    },
  })
  const submit = (event: FormEvent) => {
    event.preventDefault()
    create.mutate()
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
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </section>
      )}
      <form className="panel" onSubmit={submit}>
        <h2>Create a new business</h2>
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
            GSTIN
            <input
              value={gstin}
              placeholder="e.g. 27AAPFU0939F1ZV"
              maxLength={15}
              onChange={(event) => setGstin(event.target.value.toUpperCase())}
            />
          </label>
          <label>
            State code
            <input
              value={stateCode}
              placeholder="Auto from GSTIN"
              onChange={(event) => setStateCode(event.target.value)}
              maxLength={2}
            />
          </label>
        </div>
        {create.isError && <p className="error">{create.error.message}</p>}
        <button className="primary" type="submit" disabled={create.isPending}>
          Create business
        </button>
      </form>
    </section>
  )
}
