import { useRef, useState } from 'react'
import type { FormEvent } from 'react'
import { keepPreviousData, useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { EmptyState } from '../components/EmptyState'
import { IconAlert, IconEdit, IconPlus, IconSearch, IconUsers, IconX } from '../components/Icons'
import { Pagination } from '../components/Pagination'
import { SetupRequired } from '../components/SetupRequired'
import { TableSkeleton } from '../components/Skeleton'
import { useToast } from '../lib/useToast'
import { INDIAN_STATES, api, formatMoney } from '../lib/api'
import { useDebouncedValue } from '../lib/useDebouncedValue'
import type { Party, PartyLedgerEntry } from '../types'

function buildPartiesPath(q: string, page: number, pageSize: number) {
  const params = new URLSearchParams()
  if (q.trim()) params.set('q', q.trim())
  params.set('limit', String(pageSize))
  params.set('offset', String(page * pageSize))
  return `/parties?${params.toString()}`
}

export function PartiesPage({
  enabled,
  onGoDashboard,
}: {
  enabled: boolean
  onGoDashboard?: () => void
}) {
  const queryClient = useQueryClient()
  const toast = useToast()
  const formRef = useRef<HTMLFormElement>(null)
  const [search, setSearch] = useState('')
  const debouncedSearch = useDebouncedValue(search, 250)
  const [page, setPage] = useState(0)
  const [pageSize, setPageSize] = useState(20)
  const [formOpen, setFormOpen] = useState(false)
  const [editingId, setEditingId] = useState<string | null>(null)
  const [name, setName] = useState('')
  const [contactName, setContactName] = useState('')
  const [phone, setPhone] = useState('')
  const [email, setEmail] = useState('')
  const [gstin, setGstin] = useState('')
  const [partyType, setPartyType] = useState('customer')
  const [line1, setLine1] = useState('')
  const [line2, setLine2] = useState('')
  const [stateCode, setStateCode] = useState('')
  const [pincode, setPincode] = useState('')
  const [statementParty, setStatementParty] = useState<Party | null>(null)

  const parties = useQuery({
    queryKey: ['parties', debouncedSearch, page, pageSize],
    queryFn: () => api<Party[]>(buildPartiesPath(debouncedSearch, page, pageSize)),
    placeholderData: keepPreviousData,
    enabled,
  })

  const prefetchNext = () => {
    queryClient.prefetchQuery({
      queryKey: ['parties', debouncedSearch, page + 1, pageSize],
      queryFn: () => api<Party[]>(buildPartiesPath(debouncedSearch, page + 1, pageSize)),
    })
  }

  const resetForm = () => {
    setEditingId(null)
    setFormOpen(false)
    setName('')
    setContactName('')
    setPhone('')
    setEmail('')
    setGstin('')
    setPartyType('customer')
    setLine1('')
    setLine2('')
    setStateCode('')
    setPincode('')
  }

  const save = useMutation({
    mutationFn: () => {
      const selectedState = INDIAN_STATES.find((s) => s.code === stateCode)
      const hasAddress = Boolean(line1.trim() || line2.trim() || stateCode || pincode.trim())
      const payload = {
        name,
        contact_name: contactName || null,
        phone: phone || null,
        email: email || null,
        gstin: gstin || null,
        party_type: partyType,
        billing_address: hasAddress
          ? {
              line1: line1.trim(),
              line2: line2.trim() || null,
              state: selectedState?.name ?? '',
              state_code: selectedState?.code ?? null,
              pincode: pincode.trim(),
            }
          : null,
      }
      return editingId
        ? api<Party>(`/parties/${editingId}`, {
            method: 'PUT',
            body: JSON.stringify(payload),
          })
        : api<Party>('/parties', {
            method: 'POST',
            body: JSON.stringify(payload),
          })
    },
    onSuccess: (party) => {
      const wasEdit = Boolean(editingId)
      resetForm()
      queryClient.invalidateQueries({ queryKey: ['parties'] })
      toast.success(wasEdit ? `Updated "${party.name}".` : `Added "${party.name}".`)
    },
    onError: (err: Error) => toast.error(err.message),
  })

  const startEdit = (party: Party) => {
    setEditingId(party.id)
    setFormOpen(true)
    setName(party.name)
    setContactName(party.contact_name ?? '')
    setPhone(party.phone ?? '')
    setEmail(party.email ?? '')
    setGstin(party.gstin ?? '')
    setPartyType(party.party_type)
    setLine1(party.billing_address?.line1 ?? '')
    setLine2(party.billing_address?.line2 ?? '')
    setStateCode(party.billing_address?.state_code ?? '')
    setPincode(party.billing_address?.pincode ?? '')
    window.setTimeout(() => {
      formRef.current?.scrollIntoView({ behavior: 'smooth', block: 'start' })
    }, 60)
  }

  if (!enabled) return <SetupRequired onGoDashboard={onGoDashboard} />
  const rows = parties.data ?? []

  return (
    <section className="page">
      <div className="page-header">
        <div className="page-header-copy">
          <h1>Customers &amp; Parties</h1>
          <p className="page-subtitle">
            Manage clients and suppliers with structured GST addresses and live ledger statements.
          </p>
        </div>
        <button
          className={formOpen ? 'secondary-btn' : 'primary'}
          type="button"
          onClick={() => (formOpen ? resetForm() : setFormOpen(true))}
        >
          {formOpen ? (
            <>
              <IconX size={16} /> Close form
            </>
          ) : (
            <>
              <IconPlus size={16} /> Add party
            </>
          )}
        </button>
      </div>

      {formOpen && (
        <form
          ref={formRef}
          className="panel"
          onSubmit={(event: FormEvent) => {
            event.preventDefault()
            save.mutate()
          }}
        >
          <h2>{editingId ? 'Edit party' : 'New customer or supplier'}</h2>
          <div className="form-grid">
            <label>
              Client name
              <input
                placeholder="Company or customer name"
                value={name}
                onChange={(event) => setName(event.target.value)}
                required
              />
            </label>
            <label>
              Contact name
              <input
                placeholder="Contact person name"
                value={contactName}
                onChange={(event) => setContactName(event.target.value)}
              />
            </label>
            <label>
              Phone number
              <input
                placeholder="Phone number"
                value={phone}
                onChange={(event) => setPhone(event.target.value)}
              />
            </label>
            <label>
              Email
              <input
                type="email"
                placeholder="Email address"
                value={email}
                onChange={(event) => setEmail(event.target.value)}
              />
            </label>
            <label>
              GST number (optional)
              <input
                placeholder="15-char GSTIN"
                maxLength={15}
                value={gstin}
                onChange={(event) => setGstin(event.target.value.toUpperCase())}
              />
            </label>
            <label>
              Party type
              <select value={partyType} onChange={(event) => setPartyType(event.target.value)}>
                <option value="customer">Customer</option>
                <option value="supplier">Supplier</option>
                <option value="both">Both</option>
              </select>
            </label>
            <label>
              Address line 1
              <input
                placeholder="Building / street address"
                value={line1}
                onChange={(event) => setLine1(event.target.value)}
              />
            </label>
            <label>
              Address line 2
              <input
                placeholder="Area / landmark (optional)"
                value={line2}
                onChange={(event) => setLine2(event.target.value)}
              />
            </label>
            <label>
              State
              <select value={stateCode} onChange={(event) => setStateCode(event.target.value)}>
                <option value="">Select state</option>
                {INDIAN_STATES.map((state) => (
                  <option key={state.code} value={state.code}>
                    {state.name} ({state.code})
                  </option>
                ))}
              </select>
            </label>
            <label>
              PIN code
              <input
                placeholder="6-digit PIN code"
                maxLength={6}
                value={pincode}
                onChange={(event) => setPincode(event.target.value)}
              />
            </label>
          </div>
          {save.isError && (
            <div className="error-banner" role="alert">
              <IconAlert size={16} />
              <span>{save.error.message}</span>
            </div>
          )}
          <div className="inline-actions">
            <button className="primary" type="submit" disabled={save.isPending}>
              {save.isPending && <span className="btn-spinner" aria-hidden="true" />}
              {editingId ? 'Save changes' : 'Create party'}
            </button>
            <button className="secondary-btn" type="button" onClick={resetForm}>
              Cancel
            </button>
          </div>
        </form>
      )}

      <div className="panel-toolbar">
        <div className="search-field">
          <IconSearch size={16} />
          <input
            aria-label="Search parties"
            placeholder="Search by client name, contact, phone, email, or GSTIN…"
            value={search}
            onChange={(event) => {
              setSearch(event.target.value)
              setPage(0)
            }}
          />
          {search && (
            <button
              type="button"
              className="search-clear"
              aria-label="Clear search"
              onClick={() => {
                setSearch('')
                setPage(0)
              }}
            >
              <IconX size={14} />
            </button>
          )}
        </div>
      </div>

      {parties.isError && (
        <div className="error-banner" role="alert">
          <IconAlert size={16} />
          <span>{parties.error.message}</span>
        </div>
      )}

      {parties.isLoading ? (
        <TableSkeleton rows={6} cols={6} />
      ) : (
        <div className={`table-card ${parties.isPlaceholderData ? 'is-refetching' : ''}`}>
          {rows.length === 0 ? (
            <EmptyState
              icon={<IconUsers size={22} />}
              title={debouncedSearch.trim() ? 'No matching parties' : 'No parties added yet'}
              description={
                debouncedSearch.trim()
                  ? `No customers or suppliers match "${debouncedSearch.trim()}".`
                  : 'Add your first customer or supplier to start creating invoices and tracking balances.'
              }
              action={
                !debouncedSearch.trim() && (
                  <button className="primary" type="button" onClick={() => setFormOpen(true)}>
                    <IconPlus size={16} /> Add your first party
                  </button>
                )
              }
            />
          ) : (
            <div className="table-wrap">
              <table>
                <thead>
                  <tr>
                    <th>Client</th>
                    <th>Contact</th>
                    <th>Phone / Email</th>
                    <th>Address</th>
                    <th>GSTIN</th>
                    <th>Type</th>
                    <th style={{ textAlign: 'right' }}>Actions</th>
                  </tr>
                </thead>
                <tbody>
                  {rows.map((party) => {
                    const addr = party.billing_address
                    const addrSummary = addr
                      ? [addr.line1, addr.line2, addr.state, addr.pincode]
                          .filter(Boolean)
                          .join(', ')
                      : ''
                    return (
                      <tr key={party.id}>
                        <td>
                          <strong>{party.name}</strong>
                        </td>
                        <td>{party.contact_name ?? <span className="muted">—</span>}</td>
                        <td>
                          <div>{party.phone ?? <span className="muted">—</span>}</div>
                          {party.email && <small className="muted">{party.email}</small>}
                        </td>
                        <td className="addr-cell">
                          {addrSummary || <span className="muted">—</span>}
                        </td>
                        <td className="mono">{party.gstin ?? <span className="muted">—</span>}</td>
                        <td>
                          <span className="status-pill status-settled">{party.party_type}</span>
                        </td>
                        <td style={{ textAlign: 'right' }}>
                          <div className="table-actions">
                            <button
                              className="text-button"
                              type="button"
                              onClick={() => startEdit(party)}
                            >
                              <IconEdit size={14} /> Edit
                            </button>
                            <button
                              className="text-button"
                              type="button"
                              onClick={() => setStatementParty(party)}
                            >
                              Statement
                            </button>
                          </div>
                        </td>
                      </tr>
                    )
                  })}
                </tbody>
              </table>
            </div>
          )}
          <Pagination
            page={page}
            pageSize={pageSize}
            itemCount={rows.length}
            isFetching={parties.isFetching}
            onPageChange={setPage}
            onPageSizeChange={(next) => {
              setPageSize(next)
              setPage(0)
            }}
            onPrefetchNext={prefetchNext}
          />
        </div>
      )}

      {statementParty && (
        <PartyStatement party={statementParty} onClose={() => setStatementParty(null)} />
      )}
    </section>
  )
}

function PartyStatement({ party, onClose }: { party: Party; onClose: () => void }) {
  const ledger = useQuery({
    queryKey: ['party-ledger', party.id],
    queryFn: () => api<PartyLedgerEntry[]>(`/parties/${party.id}/ledger`),
  })
  return (
    <section className="panel" style={{ marginTop: 20 }}>
      <div className="statement-heading">
        <h2>{party.name} — Ledger statement</h2>
        <button className="ghost-btn" type="button" onClick={onClose}>
          <IconX size={16} /> Close
        </button>
      </div>
      {ledger.isError && (
        <div className="error-banner" role="alert">
          <IconAlert size={16} />
          <span>{ledger.error.message}</span>
        </div>
      )}
      {ledger.isLoading ? (
        <TableSkeleton rows={4} cols={6} />
      ) : (
        <div className="table-wrap">
          <table>
            <thead>
              <tr>
                <th>Date</th>
                <th>Type</th>
                <th>Description</th>
                <th className="num">Debit</th>
                <th className="num">Credit</th>
                <th className="num">Balance</th>
              </tr>
            </thead>
            <tbody>
              {ledger.data?.map((entry) => (
                <tr key={entry.id}>
                  <td className="mono">{entry.entry_date}</td>
                  <td style={{ textTransform: 'capitalize' }}>
                    {entry.entry_type.replace('_', ' ')}
                  </td>
                  <td>{entry.description ?? '—'}</td>
                  <td className="num">{formatMoney(entry.debit_minor)}</td>
                  <td className="num">{formatMoney(entry.credit_minor)}</td>
                  <td className="num">
                    <strong>{formatMoney(entry.balance_minor)}</strong>
                  </td>
                </tr>
              ))}
              {ledger.data?.length === 0 && (
                <tr>
                  <td colSpan={6} className="muted" style={{ textAlign: 'center', padding: 24 }}>
                    No ledger entries for this party yet.
                  </td>
                </tr>
              )}
            </tbody>
          </table>
        </div>
      )}
    </section>
  )
}
