import { useState } from 'react'
import type { FormEvent } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { SetupRequired } from '../components/SetupRequired'
import { INDIAN_STATES, api, formatMoney } from '../lib/api'
import { useDebouncedValue } from '../lib/useDebouncedValue'
import type { Party, PartyLedgerEntry } from '../types'

export function PartiesPage({ enabled }: { enabled: boolean }) {
  const queryClient = useQueryClient()
  const [search, setSearch] = useState('')
  const debouncedSearch = useDebouncedValue(search, 250)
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
    queryKey: ['parties', debouncedSearch],
    queryFn: () =>
      api<Party[]>(
        debouncedSearch.trim()
          ? `/parties?q=${encodeURIComponent(debouncedSearch.trim())}`
          : '/parties',
      ),
    enabled,
  })

  const resetForm = () => {
    setEditingId(null)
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
    onSuccess: () => {
      resetForm()
      queryClient.invalidateQueries({ queryKey: ['parties'] })
    },
  })

  const startEdit = (party: Party) => {
    setEditingId(party.id)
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
  }

  if (!enabled) return <SetupRequired />
  return (
    <section className="page">
      <h1>Customers &amp; Parties</h1>
      <form
        className="panel"
        onSubmit={(event: FormEvent) => {
          event.preventDefault()
          save.mutate()
        }}
      >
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
        <div className="inline-actions">
          <button className="primary" disabled={save.isPending}>
            {editingId ? 'Save party' : 'Add party'}
          </button>
          {editingId && (
            <button className="text-button" type="button" onClick={resetForm}>
              Cancel
            </button>
          )}
        </div>
      </form>
      {save.isError && <p className="error">{save.error.message}</p>}
      <div className="panel">
        <input
          aria-label="Search parties"
          placeholder="Search by client name, contact name, phone, email, or GSTIN"
          value={search}
          onChange={(event) => setSearch(event.target.value)}
        />
      </div>
      <div className="table-wrap">
        <table>
          <thead>
            <tr>
              <th>Client name</th>
              <th>Contact</th>
              <th>Phone / Email</th>
              <th>Address</th>
              <th>GSTIN</th>
              <th>Type</th>
              <th></th>
            </tr>
          </thead>
          <tbody>
            {parties.data?.map((party) => {
              const addr = party.billing_address
              const addrSummary = addr
                ? [addr.line1, addr.line2, addr.state, addr.pincode].filter(Boolean).join(', ')
                : '-'
              return (
                <tr key={party.id}>
                  <td>{party.name}</td>
                  <td>{party.contact_name ?? '-'}</td>
                  <td>
                    <div>{party.phone ?? '-'}</div>
                    {party.email && <small className="muted">{party.email}</small>}
                  </td>
                  <td className="addr-cell">{addrSummary || '-'}</td>
                  <td>{party.gstin ?? '-'}</td>
                  <td>{party.party_type}</td>
                  <td>
                    <button className="text-button" type="button" onClick={() => startEdit(party)}>
                      Edit
                    </button>
                    <button
                      className="text-button"
                      type="button"
                      onClick={() => setStatementParty(party)}
                    >
                      Statement
                    </button>
                  </td>
                </tr>
              )
            })}
          </tbody>
        </table>
      </div>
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
    <section className="panel">
      <div className="statement-heading">
        <h2>{party.name} statement</h2>
        <button className="text-button" type="button" onClick={onClose}>
          Close
        </button>
      </div>
      {ledger.isError && <p className="error">{ledger.error.message}</p>}
      <div className="table-wrap">
        <table>
          <thead>
            <tr>
              <th>Date</th>
              <th>Type</th>
              <th>Description</th>
              <th>Debit</th>
              <th>Credit</th>
              <th>Balance</th>
            </tr>
          </thead>
          <tbody>
            {ledger.data?.map((entry) => (
              <tr key={entry.id}>
                <td>{entry.entry_date}</td>
                <td>{entry.entry_type}</td>
                <td>{entry.description ?? '-'}</td>
                <td>{formatMoney(entry.debit_minor)}</td>
                <td>{formatMoney(entry.credit_minor)}</td>
                <td>{formatMoney(entry.balance_minor)}</td>
              </tr>
            ))}
            {ledger.data?.length === 0 && (
              <tr>
                <td colSpan={6}>No ledger entries for this party.</td>
              </tr>
            )}
          </tbody>
        </table>
      </div>
    </section>
  )
}
