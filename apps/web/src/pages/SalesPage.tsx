import { useState } from 'react'
import type { FormEvent } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { SetupRequired } from '../components/SetupRequired'
import { LOCAL_TODAY, PAYMENT_MODES, api, formatMoney } from '../lib/api'
import type { Invoice, Item, Party } from '../types'

export function SalesPage({ enabled }: { enabled: boolean }) {
  const queryClient = useQueryClient()
  const [partyId, setPartyId] = useState('')
  const [lines, setLines] = useState(() => [
    { key: crypto.randomUUID(), itemId: '', quantity: '1', discount: '0' },
  ])
  const [amountPaid, setAmountPaid] = useState('0')
  const [paymentMode, setPaymentMode] = useState('cash')
  const [idempotencyKey, setIdempotencyKey] = useState('')
  const [receipt, setReceipt] = useState<{
    document: Invoice
    partyName: string
    amountPaidMinor: number
    paymentMode: string
    lines: {
      key: string
      itemName: string
      quantity: string
      unit: string
      subtotalMinor: number
      taxMinor: number
      totalMinor: number
    }[]
  } | null>(null)

  const items = useQuery({ queryKey: ['items'], queryFn: () => api<Item[]>('/items'), enabled })
  const parties = useQuery({ queryKey: ['parties'], queryFn: () => api<Party[]>('/parties'), enabled })
  const customers = (parties.data ?? []).filter(
    (party) => party.party_type === 'customer' || party.party_type === 'both',
  )
  const selectedParty = customers.find((party) => party.id === partyId)

  const calculatedLines = lines.map((line) => {
    const item = items.data?.find((entry) => entry.id === line.itemId)
    const quantityValue = Number(line.quantity)
    const discountValue = Number(line.discount || '0')
    const validQuantity = Number.isFinite(quantityValue) && quantityValue > 0
    const discountMinor = Number.isFinite(discountValue) && discountValue >= 0
      ? Math.round(discountValue * 100)
      : -1
    const grossMinor =
      item && validQuantity ? Math.trunc((Math.round(quantityValue * 1000) * item.sale_price_minor) / 1000) : 0
    const validDiscount = discountMinor >= 0 && discountMinor <= grossMinor
    const subtotalMinor = validDiscount ? grossMinor - discountMinor : 0
    const taxMinor = item && validDiscount
      ? Math.trunc((subtotalMinor * item.tax_rate_basis_points + 5_000) / 10_000)
      : 0
    return {
      ...line,
      item,
      quantityValue,
      discountMinor,
      validQuantity,
      validDiscount,
      subtotalMinor,
      taxMinor,
      totalMinor: subtotalMinor + taxMinor,
    }
  })

  const subtotalMinor = calculatedLines.reduce((sum, line) => sum + line.subtotalMinor, 0)
  const taxMinor = calculatedLines.reduce((sum, line) => sum + line.taxMinor, 0)
  const totalMinor = subtotalMinor + taxMinor
  const validLines = calculatedLines.filter(
    (line): line is typeof line & { item: Item } =>
      line.item !== undefined && line.validQuantity && line.validDiscount,
  )
  const allLinesValid = validLines.length === lines.length && lines.length > 0
  const paidMinor = Math.round(Number(amountPaid || '0') * 100)

  const create = useMutation({
    mutationFn: (variables: {
      key: string
      request: {
        party_id: string | null
        transaction_date: string
        due_date: string | null
        place_of_supply: string | null
        amount_paid_minor: number
        payment_mode: string
        lines: { item_id: string; quantity_minor: number; discount_minor: number }[]
      }
      partyName: string
      receiptLines: {
        key: string
        itemName: string
        quantity: string
        unit: string
        subtotalMinor: number
        taxMinor: number
        totalMinor: number
      }[]
    }) =>
      api<Invoice>('/invoices/finalize', {
        method: 'POST',
        headers: { 'Idempotency-Key': variables.key },
        body: JSON.stringify(variables.request),
      }),
    onSuccess: (document, variables) => {
      setReceipt({
        document,
        partyName: variables.partyName,
        amountPaidMinor: variables.request.amount_paid_minor,
        paymentMode: variables.request.payment_mode,
        lines: variables.receiptLines,
      })
      queryClient.invalidateQueries({ queryKey: ['transactions'] })
      queryClient.invalidateQueries({ queryKey: ['payments'] })
      queryClient.invalidateQueries({ queryKey: ['items'] })
      queryClient.invalidateQueries({ queryKey: ['inventory'] })
      queryClient.invalidateQueries({ queryKey: ['report-summary'] })
      queryClient.invalidateQueries({ queryKey: ['trial-balance'] })
    },
  })

  const submit = (event: FormEvent) => {
    event.preventDefault()
    if (!allLinesValid) return
    const requestKey = idempotencyKey || crypto.randomUUID()
    setIdempotencyKey(requestKey)
    create.mutate({
      key: requestKey,
      request: {
        party_id: partyId || null,
        transaction_date: LOCAL_TODAY,
        due_date: null,
        place_of_supply: null,
        amount_paid_minor: paidMinor,
        payment_mode: paymentMode,
        lines: validLines.map((line) => ({
          item_id: line.itemId,
          quantity_minor: Math.round(line.quantityValue * 1000),
          discount_minor: line.discountMinor,
        })),
      },
      partyName: selectedParty?.name ?? 'Walk-in customer',
      receiptLines: validLines.map((line) => ({
        key: line.key,
        itemName: line.item.name,
        quantity: line.quantity,
        unit: line.item.unit,
        subtotalMinor: line.subtotalMinor,
        taxMinor: line.taxMinor,
        totalMinor: line.totalMinor,
      })),
    })
  }

  const resetKey = () => {
    setIdempotencyKey('')
    setReceipt(null)
  }

  if (!enabled) return <SetupRequired />
  return (
    <section className="page sales-page">
      <h1>Create sales invoice</h1>
      <form className="panel" onSubmit={submit}>
        <div className="form-grid">
          <label>
            Customer (optional)
            <select
              value={partyId}
              onChange={(event) => {
                setPartyId(event.target.value)
                resetKey()
              }}
            >
              <option value="">Walk-in customer</option>
              {customers.map((customer) => (
                <option key={customer.id} value={customer.id}>
                  {customer.name}
                </option>
              ))}
            </select>
          </label>
          <label>
            Paid now (₹)
            <input
              type="number"
              min="0"
              step="0.01"
              value={amountPaid}
              onChange={(event) => {
                setAmountPaid(event.target.value)
                resetKey()
              }}
              required
            />
          </label>
          <label>
            Payment mode
            <select
              value={paymentMode}
              onChange={(event) => {
                setPaymentMode(event.target.value)
                resetKey()
              }}
            >
              {PAYMENT_MODES.map((mode) => (
                <option key={mode.value} value={mode.value}>
                  {mode.label}
                </option>
              ))}
            </select>
          </label>
        </div>
        <div className="document-lines">
          {calculatedLines.map((line) => (
            <div className="document-line sales-line" key={line.key}>
              <label>
                Item
                <select
                  value={line.itemId}
                  onChange={(event) => {
                    const itemId = event.target.value
                    setLines((current) =>
                      current.map((entry) =>
                        entry.key === line.key ? { ...entry, itemId } : entry,
                      ),
                    )
                    resetKey()
                  }}
                  required
                >
                  <option value="">Select item</option>
                  {(items.data ?? []).map((item) => (
                    <option key={item.id} value={item.id}>
                      {item.name} · {formatMoney(item.sale_price_minor)}
                    </option>
                  ))}
                </select>
              </label>
              <label>
                Quantity
                <input
                  type="number"
                  min="0.001"
                  step="0.001"
                  value={line.quantity}
                  onChange={(event) => {
                    const quantity = event.target.value
                    setLines((current) =>
                      current.map((entry) =>
                        entry.key === line.key ? { ...entry, quantity } : entry,
                      ),
                    )
                    resetKey()
                  }}
                  required
                />
              </label>
              <label>
                Discount (₹)
                <input
                  type="number"
                  min="0"
                  step="0.01"
                  value={line.discount}
                  onChange={(event) => {
                    const discount = event.target.value
                    setLines((current) =>
                      current.map((entry) =>
                        entry.key === line.key ? { ...entry, discount } : entry,
                      ),
                    )
                    resetKey()
                  }}
                />
              </label>
              <span className="document-line-total">{formatMoney(line.totalMinor)}</span>
              <button
                className="text-button"
                type="button"
                disabled={lines.length === 1}
                onClick={() => {
                  setLines((current) => current.filter((entry) => entry.key !== line.key))
                  resetKey()
                }}
              >
                Remove
              </button>
            </div>
          ))}
          <button
            className="text-button"
            type="button"
            onClick={() => {
              setLines((current) => [
                ...current,
                { key: crypto.randomUUID(), itemId: '', quantity: '1', discount: '0' },
              ])
              resetKey()
            }}
          >
            Add line
          </button>
        </div>
        <p>
          Invoice total: <strong>{formatMoney(totalMinor)}</strong>
        </p>
        {paidMinor > totalMinor && (
          <p className="error">Paid amount cannot exceed the invoice total.</p>
        )}
        {(items.data ?? []).length === 0 && <p>Add an item before creating an invoice.</p>}
        {create.isError && <p className="error">{create.error.message}</p>}
        <button
          className="primary"
          type="submit"
          disabled={
            create.isPending ||
            !allLinesValid ||
            totalMinor <= 0 ||
            !Number.isFinite(paidMinor) ||
            paidMinor > totalMinor
          }
        >
          Finalize invoice
        </button>
      </form>
      {receipt && (
        <article className="panel sales-print">
          <h2>BillBook invoice</h2>
          <p>
            <strong>Invoice:</strong> {receipt.document.document_number}
          </p>
          <p>
            <strong>Customer:</strong> {receipt.partyName}
          </p>
          <p>
            <strong>Paid ({receipt.paymentMode}):</strong> {formatMoney(receipt.amountPaidMinor)} ·{' '}
            <strong>Balance:</strong>{' '}
            {formatMoney(receipt.document.grand_total_minor - receipt.amountPaidMinor)}
          </p>
          <table>
            <thead>
              <tr>
                <th>Item</th>
                <th>Quantity</th>
                <th>Subtotal</th>
                <th>Tax</th>
                <th>Total</th>
              </tr>
            </thead>
            <tbody>
              {receipt.lines.map((line) => (
                <tr key={line.key}>
                  <td>{line.itemName}</td>
                  <td>
                    {line.quantity} {line.unit}
                  </td>
                  <td>{formatMoney(line.subtotalMinor)}</td>
                  <td>{formatMoney(line.taxMinor)}</td>
                  <td>{formatMoney(line.totalMinor)}</td>
                </tr>
              ))}
              <tr>
                <th colSpan={2}>Totals</th>
                <th>{formatMoney(receipt.document.subtotal_minor)}</th>
                <th>{formatMoney(receipt.document.tax_minor)}</th>
                <th>{formatMoney(receipt.document.grand_total_minor)}</th>
              </tr>
            </tbody>
          </table>
          <button className="primary" type="button" onClick={() => window.print()}>
            Print invoice
          </button>
        </article>
      )}
    </section>
  )
}
