import { useState } from 'react'
import type { FormEvent } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { IconAlert, IconPlus, IconShoppingBag } from '../components/Icons'
import { SetupRequired } from '../components/SetupRequired'
import { useToast } from '../lib/useToast'
import { LOCAL_TODAY, PAYMENT_MODES, api, formatMoney } from '../lib/api'
import type { Invoice, Item, Party } from '../types'

export function PurchasesPage({ enabled }: { enabled: boolean }) {
  const queryClient = useQueryClient()
  const toast = useToast()
  const [supplierId, setSupplierId] = useState('')
  const [lines, setLines] = useState(() => [
    { key: crypto.randomUUID(), itemId: '', quantity: '1', discount: '0' },
  ])
  const [amountPaid, setAmountPaid] = useState('0')
  const [paymentMode, setPaymentMode] = useState('cash')
  const [idempotencyKey, setIdempotencyKey] = useState('')

  const items = useQuery({
    queryKey: ['items', '', 0, 500],
    queryFn: () => api<Item[]>('/items?limit=500&offset=0'),
    enabled,
  })
  const parties = useQuery({
    queryKey: ['parties', '', 0, 500],
    queryFn: () => api<Party[]>('/parties?limit=500&offset=0'),
    enabled,
  })
  const suppliers = (parties.data ?? []).filter(
    (party) => party.party_type === 'supplier' || party.party_type === 'both',
  )

  const calculatedLines = lines.map((line) => {
    const item = items.data?.find((entry) => entry.id === line.itemId)
    const quantityValue = Number(line.quantity)
    const discountValue = Number(line.discount || '0')
    const validQuantity = Number.isFinite(quantityValue) && quantityValue > 0
    const discountMinor =
      Number.isFinite(discountValue) && discountValue >= 0 ? Math.round(discountValue * 100) : -1
    const grossMinor =
      item && validQuantity
        ? Math.trunc((Math.round(quantityValue * 1000) * item.purchase_price_minor) / 1000)
        : 0
    const validDiscount = discountMinor >= 0 && discountMinor <= grossMinor
    const subtotalMinor = validDiscount ? grossMinor - discountMinor : 0
    const taxMinor =
      item && validDiscount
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
      requestKey: string
      request: {
        party_id: string
        transaction_date: string
        due_date: null
        place_of_supply: null
        amount_paid_minor: number
        payment_mode: string
        lines: { item_id: string; quantity_minor: number; discount_minor: number }[]
      }
    }) =>
      api<Invoice>('/purchases/finalize', {
        method: 'POST',
        headers: { 'Idempotency-Key': variables.requestKey },
        body: JSON.stringify(variables.request),
      }),
    onSuccess: (bill) => {
      setLines([{ key: crypto.randomUUID(), itemId: '', quantity: '1', discount: '0' }])
      setAmountPaid('0')
      setIdempotencyKey('')
      queryClient.invalidateQueries({ queryKey: ['transactions'] })
      queryClient.invalidateQueries({ queryKey: ['payments'] })
      queryClient.invalidateQueries({ queryKey: ['items'] })
      queryClient.invalidateQueries({ queryKey: ['inventory'] })
      queryClient.invalidateQueries({ queryKey: ['report-summary'] })
      queryClient.invalidateQueries({ queryKey: ['trial-balance'] })
      toast.success(`Purchase bill ${bill.document_number} recorded.`)
    },
    onError: (err: Error) => toast.error(err.message),
  })

  const submit = (event: FormEvent) => {
    event.preventDefault()
    if (!supplierId || !allLinesValid) return
    const requestKey = idempotencyKey || crypto.randomUUID()
    setIdempotencyKey(requestKey)
    create.mutate({
      requestKey,
      request: {
        party_id: supplierId,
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
    })
  }

  const resetKey = () => setIdempotencyKey('')
  if (!enabled) return <SetupRequired />
  return (
    <section className="page">
      <div className="page-header">
        <div className="page-header-copy">
          <h1>Record Purchase Bill</h1>
          <p className="page-subtitle">
            Log supplier bills to automatically update inventory, input GST credit, and payables.
          </p>
        </div>
      </div>
      <form className="panel" onSubmit={submit}>
        <div className="form-grid">
          <label>
            Supplier
            <select
              value={supplierId}
              onChange={(event) => {
                setSupplierId(event.target.value)
                resetKey()
              }}
              required
            >
              <option value="">Select supplier</option>
              {suppliers.map((supplier) => (
                <option key={supplier.id} value={supplier.id}>
                  {supplier.name}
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
            <div className="doc-line-card" key={line.key}>
              <div className="document-line sales-line">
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
                        {item.name} · {formatMoney(item.purchase_price_minor)}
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
                  className="danger-text-btn"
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
            </div>
          ))}
          <div>
            <button
              className="secondary-btn"
              type="button"
              onClick={() => {
                setLines((current) => [
                  ...current,
                  { key: crypto.randomUUID(), itemId: '', quantity: '1', discount: '0' },
                ])
                resetKey()
              }}
            >
              <IconPlus size={15} /> Add line
            </button>
          </div>
        </div>
        <div className="totals-list" style={{ maxWidth: 320, marginBottom: 16 }}>
          <div className="totals-row">
            <span>Subtotal</span>
            <strong>{formatMoney(subtotalMinor)}</strong>
          </div>
          <div className="totals-row">
            <span>Input GST</span>
            <strong>{formatMoney(taxMinor)}</strong>
          </div>
          <div className="totals-row grand-total-row">
            <span>Bill total</span>
            <strong>{formatMoney(totalMinor)}</strong>
          </div>
        </div>
        {paidMinor > totalMinor && (
          <div className="error-banner" role="alert">
            <IconAlert size={16} />
            <span>Paid amount cannot exceed the purchase total.</span>
          </div>
        )}
        {suppliers.length === 0 && (
          <p className="muted">Add a supplier in Parties before recording a bill.</p>
        )}
        {(items.data ?? []).length === 0 && (
          <p className="muted">Add a product before recording a bill.</p>
        )}
        {create.isError && (
          <div className="error-banner" role="alert">
            <IconAlert size={16} />
            <span>{create.error.message}</span>
          </div>
        )}
        <button
          className="primary"
          type="submit"
          disabled={
            create.isPending ||
            !supplierId ||
            !allLinesValid ||
            totalMinor <= 0 ||
            !Number.isFinite(paidMinor) ||
            paidMinor > totalMinor
          }
        >
          {create.isPending ? (
            <span className="btn-spinner" aria-hidden="true" />
          ) : (
            <IconShoppingBag size={16} />
          )}
          Record purchase
        </button>
      </form>
    </section>
  )
}
