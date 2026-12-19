import { useState } from 'react'
import type { FormEvent } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { SetupRequired } from '../components/SetupRequired'
import { api, formatMoney } from '../lib/api'
import type { Party, PartyLedgerEntry } from '../types'

export function PartiesPage({ enabled }: { enabled: boolean }) {
  const queryClient = useQueryClient()
  const [search, setSearch] = useState('')
  const [editingId, setEditingId] = useState<string | null>(null)
  const [name, setName] = useState('')
  const [phone, setPhone] = useState('')
  const [gstin, setGstin] = useState('')
  const [partyType, setPartyType] = useState('customer')
  const [statementParty, setStatementParty] = useState<Party | null>(null)

  const parties = useQuery({
    queryKey: ['parties', search],
    queryFn: () =>
      api<Party[]>(search.trim() ? `/parties?q=${encodeURIComponent(search.trim())}` : '/parties'),
    enabled,
  })

  const save = useMutation({
    mutationFn: () => {
      const payload = {
        name,
        phone: phone || null,
        email: null,
        gstin: gstin || null,
        party_type: partyType,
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
      setEditingId(null)
      setName('')
      setPhone('')
      setGstin('')
      setPartyType('customer')
      queryClient.invalidateQueries({ queryKey: ['parties'] })
    },
  })

  const startEdit = (party: Party) => {
    setEditingId(party.id)
    setName(party.name)
    setPhone(party.phone ?? '')
    setGstin(party.gstin ?? '')
    setPartyType(party.party_type)
  }

  const cancelEdit = () => {
    setEditingId(null)
    setName('')
    setPhone('')
    setGstin('')
    setPartyType('customer')
  }

  if (!enabled) return <SetupRequired />
  return (
    <section className="page">
      <h1>Parties</h1>
      <form
        className="panel inline-form party-form"
        onSubmit={(event: FormEvent) => {
          event.preventDefault()
          save.mutate()
        }}
      >
        <input
          aria-label="Party name"
          placeholder="Customer or supplier name"
          value={name}
          onChange={(event) => setName(event.target.value)}
          required
        />
        <input
          aria-label="Phone"
          placeholder="Phone"
          value={phone}
          onChange={(event) => setPhone(event.target.value)}
        />
        <input
          aria-label="GSTIN"
          placeholder="GSTIN (optional)"
          maxLength={15}
          value={gstin}
          onChange={(event) => setGstin(event.target.value.toUpperCase())}
        />
        <select
          aria-label="Party type"
          value={partyType}
          onChange={(event) => setPartyType(event.target.value)}
        >
          <option value="customer">Customer</option>
          <option value="supplier">Supplier</option>
          <option value="both">Both</option>
        </select>
        <button className="primary" disabled={save.isPending}>
          {editingId ? 'Save party' : 'Add party'}
        </button>
        {editingId && (
          <button className="text-button" type="button" onClick={cancelEdit}>
            Cancel
          </button>
        )}
      </form>
      {save.isError && <p className="error">{save.error.message}</p>}
      <div className="panel">
        <input
          aria-label="Search parties"
          placeholder="Search parties by name, phone, or GSTIN"
          value={search}
          onChange={(event) => setSearch(event.target.value)}
        />
      </div>
      <div className="table-wrap">
        <table>
          <thead>
            <tr>
              <th>Name</th>
              <th>Phone</th>
              <th>GSTIN</th>
              <th>Type</th>
              <th></th>
            </tr>
          </thead>
          <tbody>
            {parties.data?.map((party) => (
              <tr key={party.id}>
                <td>{party.name}</td>
                <td>{party.phone ?? '-'}</td>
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
            ))}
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
