import { useState } from 'react'
import type { FormEvent } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { SetupRequired } from '../components/SetupRequired'
import {
  GST_RATE_OPTIONS,
  INDIAN_STATES,
  LOCAL_TODAY,
  PAYMENT_MODES,
  api,
  downloadFile,
  formatMoney,
} from '../lib/api'
import type { BusinessMembership, Invoice, Item, Party, Transaction } from '../types'

type LineDraft = {
  key: string
  isCustom: boolean
  itemId: string
  itemName: string
  description: string
  hsnSac: string
  unit: string
  unitPrice: string
  quantity: string
  discount: string
  gstRate: string
}

function createCatalogLine(): LineDraft {
  return {
    key: crypto.randomUUID(),
    isCustom: false,
    itemId: '',
    itemName: '',
    description: '',
    hsnSac: '',
    unit: 'pcs',
    unitPrice: '0',
    quantity: '1',
    discount: '0',
    gstRate: '0',
  }
}

function createCustomLine(): LineDraft {
  return {
    key: crypto.randomUUID(),
    isCustom: true,
    itemId: '',
    itemName: '',
    description: '',
    hsnSac: '',
    unit: 'pcs',
    unitPrice: '0',
    quantity: '1',
    discount: '0',
    gstRate: '18',
  }
}

export function DocumentBuilderPage({
  enabled,
  mode,
  business,
}: {
  enabled: boolean
  mode: 'invoice' | 'quotation'
  business?: BusinessMembership
}) {
  const isQuotation = mode === 'quotation'
  const queryClient = useQueryClient()
  const [partyId, setPartyId] = useState('')
  const [transactionDate, setTransactionDate] = useState(LOCAL_TODAY)
  const [dueDate, setDueDate] = useState('')
  const [placeOfSupply, setPlaceOfSupply] = useState('')
  const [notes, setNotes] = useState('')
  const [amountPaid, setAmountPaid] = useState('0')
  const [paymentMode, setPaymentMode] = useState('cash')
  const [lines, setLines] = useState<LineDraft[]>(() => [createCatalogLine()])
  const [idempotencyKey, setIdempotencyKey] = useState('')
  const [createdDoc, setCreatedDoc] = useState<Invoice | null>(null)
  const [pdfError, setPdfError] = useState('')
  const [actionMessage, setActionMessage] = useState('')

  const items = useQuery({ queryKey: ['items'], queryFn: () => api<Item[]>('/items'), enabled })
  const parties = useQuery({ queryKey: ['parties'], queryFn: () => api<Party[]>('/parties'), enabled })
  const quotations = useQuery({
    queryKey: ['quotations'],
    queryFn: () => api<Transaction[]>('/quotations'),
    enabled: enabled && isQuotation,
  })

  const customers = (parties.data ?? []).filter(
    (party) => party.party_type === 'customer' || party.party_type === 'both',
  )
  const selectedParty = customers.find((party) => party.id === partyId)

  const bizState = business?.state_code || (business?.gstin ? business.gstin.slice(0, 2) : '')
  const derivedPartyState =
    selectedParty?.gstin?.slice(0, 2) || selectedParty?.billing_address?.state_code || ''
  const effectivePos = placeOfSupply || derivedPartyState || bizState
  const isInterState = Boolean(bizState && effectivePos && bizState !== effectivePos)

  const calculatedLines = lines.map((line) => {
    const qtyNum = Number(line.quantity)
    const priceNum = Number(line.unitPrice)
    const discountNum = Number(line.discount || '0')
    const gstNum = Number(line.gstRate || '0')
    const validQty = Number.isFinite(qtyNum) && qtyNum > 0
    const validPrice = Number.isFinite(priceNum) && priceNum >= 0
    const validGst = Number.isFinite(gstNum) && gstNum >= 0 && gstNum <= 100
    const validName = line.isCustom ? line.itemName.trim().length > 0 : Boolean(line.itemId)

    const qtyMinor = validQty ? Math.round(qtyNum * 1000) : 0
    const unitPriceMinor = validPrice ? Math.round(priceNum * 100) : 0
    const discountMinor =
      Number.isFinite(discountNum) && discountNum >= 0 ? Math.round(discountNum * 100) : -1
    const grossMinor = Math.trunc((qtyMinor * unitPriceMinor) / 1000)
    const validDiscount = discountMinor >= 0 && discountMinor <= grossMinor
    const taxableMinor = validDiscount ? grossMinor - discountMinor : 0
    const taxBps = validGst ? Math.round(gstNum * 100) : 0
    const taxMinor = Math.trunc((taxableMinor * taxBps + 5_000) / 10_000)
    const cgstMinor = isInterState ? 0 : Math.trunc(taxMinor / 2)
    const sgstMinor = isInterState ? 0 : taxMinor - cgstMinor
    const igstMinor = isInterState ? taxMinor : 0
    return {
      ...line,
      qtyMinor,
      unitPriceMinor,
      discountMinor,
      taxBps,
      taxableMinor,
      taxMinor,
      cgstMinor,
      sgstMinor,
      igstMinor,
      totalMinor: taxableMinor + taxMinor,
      valid: validName && validQty && validPrice && validDiscount && validGst,
    }
  })

  const subtotalMinor = calculatedLines.reduce((sum, l) => sum + l.taxableMinor, 0)
  const cgstMinor = calculatedLines.reduce((sum, l) => sum + l.cgstMinor, 0)
  const sgstMinor = calculatedLines.reduce((sum, l) => sum + l.sgstMinor, 0)
  const igstMinor = calculatedLines.reduce((sum, l) => sum + l.igstMinor, 0)
  const taxMinor = cgstMinor + sgstMinor + igstMinor
  const totalMinor = subtotalMinor + taxMinor
  const allLinesValid = calculatedLines.length > 0 && calculatedLines.every((l) => l.valid)
  const paidMinor = Math.round(Number(amountPaid || '0') * 100)

  const resetKey = () => {
    setIdempotencyKey('')
    setPdfError('')
    setActionMessage('')
  }

  const updateLine = (key: string, patch: Partial<LineDraft>) => {
    setLines((current) =>
      current.map((entry) => (entry.key === key ? { ...entry, ...patch } : entry)),
    )
    resetKey()
  }

  const handleSelectCatalogItem = (key: string, itemId: string) => {
    const found = items.data?.find((item) => item.id === itemId)
    if (!found) {
      updateLine(key, { itemId: '' })
      return
    }
    updateLine(key, {
      itemId: found.id,
      itemName: found.name,
      description: found.description ?? '',
      hsnSac: found.hsn_sac ?? '',
      unit: found.unit,
      unitPrice: (found.sale_price_minor / 100).toFixed(2),
      gstRate: (found.tax_rate_basis_points / 100).toString(),
    })
  }

  const create = useMutation({
    mutationFn: (requestKey: string) =>
      api<Invoice>(isQuotation ? '/quotations' : '/invoices/finalize', {
        method: 'POST',
        headers: { 'Idempotency-Key': requestKey },
        body: JSON.stringify({
          party_id: partyId || null,
          transaction_date: transactionDate,
          due_date: dueDate || null,
          place_of_supply: placeOfSupply || derivedPartyState || null,
          amount_paid_minor: isQuotation ? 0 : paidMinor,
          payment_mode: isQuotation ? 'cash' : paymentMode,
          notes: notes.trim() || null,
          lines: calculatedLines.map((line) => ({
            item_id: line.isCustom ? null : line.itemId,
            item_name: line.itemName.trim() || null,
            description: line.description.trim() || null,
            hsn_sac: line.hsnSac.trim() || null,
            unit: line.unit.trim() || 'pcs',
            unit_price_minor: line.unitPriceMinor,
            tax_rate_basis_points: line.taxBps,
            quantity_minor: line.qtyMinor,
            discount_minor: line.discountMinor,
          })),
        }),
      }),
    onSuccess: (doc) => {
      setCreatedDoc(doc)
      setIdempotencyKey('')
      setActionMessage(
        isQuotation
          ? `Quotation ${doc.document_number} created.`
          : `Invoice ${doc.document_number} finalized.`,
      )
      queryClient.invalidateQueries({ queryKey: ['transactions'] })
      queryClient.invalidateQueries({ queryKey: ['quotations'] })
      queryClient.invalidateQueries({ queryKey: ['payments'] })
      queryClient.invalidateQueries({ queryKey: ['inventory'] })
      queryClient.invalidateQueries({ queryKey: ['report-summary'] })
      queryClient.invalidateQueries({ queryKey: ['trial-balance'] })
    },
  })

  const convert = useMutation({
    mutationFn: (quotationId: string) =>
      api<Invoice>(`/quotations/${quotationId}/convert`, {
        method: 'POST',
        headers: { 'Idempotency-Key': crypto.randomUUID() },
        body: JSON.stringify({
          transaction_date: LOCAL_TODAY,
          amount_paid_minor: 0,
          payment_mode: 'cash',
        }),
      }),
    onSuccess: (invoice) => {
      setCreatedDoc(invoice)
      setActionMessage(`Converted quotation to Invoice ${invoice.document_number}.`)
      queryClient.invalidateQueries({ queryKey: ['quotations'] })
      queryClient.invalidateQueries({ queryKey: ['transactions'] })
      queryClient.invalidateQueries({ queryKey: ['inventory'] })
      queryClient.invalidateQueries({ queryKey: ['report-summary'] })
      queryClient.invalidateQueries({ queryKey: ['trial-balance'] })
    },
  })

  const handleDownloadPdf = async (docId: string, docNumber: string | null, docType: string) => {
    setPdfError('')
    try {
      const safe = (docNumber ?? docId).replace(/[^A-Za-z0-9-]/g, '_')
      await downloadFile(`/documents/${docId}/pdf`, `${docType}-${safe}.pdf`)
    } catch (error) {
      setPdfError(error instanceof Error ? error.message : 'Failed to download PDF')
    }
  }

  const submit = (event: FormEvent) => {
    event.preventDefault()
    if (!allLinesValid) return
    const key = idempotencyKey || crypto.randomUUID()
    setIdempotencyKey(key)
    create.mutate(key)
  }

  if (!enabled) return <SetupRequired />
  return (
    <section className="page">
      <h1>{isQuotation ? 'Quotations' : 'Create Tax Invoice'}</h1>
      <form className="panel" onSubmit={submit}>
        <div className="form-grid">
          <label>
            Customer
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
                  {customer.contact_name ? ` (${customer.contact_name})` : ''}
                </option>
              ))}
            </select>
          </label>
          <label>
            {isQuotation ? 'Quotation date' : 'Invoice date'}
            <input
              type="date"
              value={transactionDate}
              onChange={(event) => {
                setTransactionDate(event.target.value)
                resetKey()
              }}
              required
            />
          </label>
          <label>
            {isQuotation ? 'Valid until (optional)' : 'Due date (optional)'}
            <input
              type="date"
              value={dueDate}
              onChange={(event) => {
                setDueDate(event.target.value)
                resetKey()
              }}
            />
          </label>
          <label>
            Place of supply (GST state)
            <select
              value={placeOfSupply || derivedPartyState}
              onChange={(event) => {
                setPlaceOfSupply(event.target.value)
                resetKey()
              }}
            >
              <option value="">Same as business state</option>
              {INDIAN_STATES.map((state) => (
                <option key={state.code} value={state.code}>
                  {state.name} ({state.code})
                </option>
              ))}
            </select>
          </label>
          {!isQuotation && (
            <>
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
                  {PAYMENT_MODES.map((m) => (
                    <option key={m.value} value={m.value}>
                      {m.label}
                    </option>
                  ))}
                </select>
              </label>
            </>
          )}
        </div>

        {selectedParty && (
          <div className="selected-party-card">
            <strong>{selectedParty.name}</strong>
            {selectedParty.contact_name && <span> · Attn: {selectedParty.contact_name}</span>}
            {selectedParty.phone && <span> · {selectedParty.phone}</span>}
            {selectedParty.email && <span> · {selectedParty.email}</span>}
            {selectedParty.gstin && <span> · GSTIN: {selectedParty.gstin}</span>}
            {selectedParty.billing_address && (
              <div className="muted">
                {[
                  selectedParty.billing_address.line1,
                  selectedParty.billing_address.line2,
                  selectedParty.billing_address.state,
                  selectedParty.billing_address.pincode,
                ]
                  .filter(Boolean)
                  .join(', ')}
              </div>
            )}
          </div>
        )}

        <div className="document-lines">
          {calculatedLines.map((line, index) => (
            <div className="doc-line-card" key={line.key}>
              <div className="doc-line-header">
                <strong>
                  #{index + 1} {line.isCustom ? 'Custom Product' : 'Catalog Product'}
                </strong>
                <div className="inline-actions">
                  <button
                    className="text-button"
                    type="button"
                    onClick={() =>
                      updateLine(line.key, {
                        isCustom: !line.isCustom,
                        itemId: '',
                      })
                    }
                  >
                    {line.isCustom ? 'Pick from catalog' : 'Switch to custom'}
                  </button>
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
              </div>
              <div className="form-grid">
                {line.isCustom ? (
                  <label>
                    Product name
                    <input
                      placeholder="Custom product / service name"
                      value={line.itemName}
                      onChange={(event) => updateLine(line.key, { itemName: event.target.value })}
                      required
                    />
                  </label>
                ) : (
                  <label>
                    Select product
                    <select
                      value={line.itemId}
                      onChange={(event) => handleSelectCatalogItem(line.key, event.target.value)}
                      required
                    >
                      <option value="">Choose a product</option>
                      {(items.data ?? []).map((item) => (
                        <option key={item.id} value={item.id}>
                          {item.name} · {formatMoney(item.sale_price_minor)}
                        </option>
                      ))}
                    </select>
                  </label>
                )}
                <label>
                  HSN / SAC code
                  <input
                    placeholder="e.g. 8471"
                    value={line.hsnSac}
                    onChange={(event) => updateLine(line.key, { hsnSac: event.target.value })}
                  />
                </label>
                <label>
                  Unit
                  <input
                    placeholder="pcs, kg, box"
                    value={line.unit}
                    onChange={(event) => updateLine(line.key, { unit: event.target.value })}
                    required
                  />
                </label>
                <label>
                  Rate / Price (₹)
                  <input
                    type="number"
                    min="0"
                    step="0.01"
                    value={line.unitPrice}
                    onChange={(event) => updateLine(line.key, { unitPrice: event.target.value })}
                    required
                  />
                </label>
                <label>
                  Quantity
                  <input
                    type="number"
                    min="0.001"
                    step="0.001"
                    value={line.quantity}
                    onChange={(event) => updateLine(line.key, { quantity: event.target.value })}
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
                    onChange={(event) => updateLine(line.key, { discount: event.target.value })}
                  />
                </label>
                <label>
                  GST %
                  <select
                    value={GST_RATE_OPTIONS.some((o) => o.value === line.gstRate) ? line.gstRate : 'custom'}
                    onChange={(event) => {
                      if (event.target.value !== 'custom') {
                        updateLine(line.key, { gstRate: event.target.value })
                      }
                    }}
                  >
                    {GST_RATE_OPTIONS.map((option) => (
                      <option key={option.value} value={option.value}>
                        {option.label}
                      </option>
                    ))}
                    {!GST_RATE_OPTIONS.some((o) => o.value === line.gstRate) && (
                      <option value="custom">Custom ({line.gstRate}%)</option>
                    )}
                  </select>
                </label>
                <label>
                  Custom GST (%)
                  <input
                    type="number"
                    min="0"
                    max="100"
                    step="0.01"
                    value={line.gstRate}
                    onChange={(event) => updateLine(line.key, { gstRate: event.target.value })}
                  />
                </label>
                <div className="line-total-box">
                  <small className="muted">Line total (incl. GST)</small>
                  <strong>{formatMoney(line.totalMinor)}</strong>
                </div>
              </div>
              <label className="full-width-field">
                Product detail (4–5 line short summary printed on PDF)
                <textarea
                  rows={3}
                  placeholder="Short product summary shown under the product name on the PDF..."
                  value={line.description}
                  onChange={(event) => updateLine(line.key, { description: event.target.value })}
                />
              </label>
            </div>
          ))}
          <div className="inline-actions">
            <button
              className="text-button"
              type="button"
              onClick={() => {
                setLines((current) => [...current, createCatalogLine()])
                resetKey()
              }}
            >
              + Add catalog product
            </button>
            <button
              className="text-button"
              type="button"
              onClick={() => {
                setLines((current) => [...current, createCustomLine()])
                resetKey()
              }}
            >
              + Add custom item
            </button>
          </div>
        </div>

        <label className="full-width-field">
          Notes / Terms (optional)
          <textarea
            rows={2}
            placeholder="Payment terms, delivery timeline, or validity note..."
            value={notes}
            onChange={(event) => {
              setNotes(event.target.value)
              resetKey()
            }}
          />
        </label>

        <div className="totals-summary">
          <div>
            <span>Taxable subtotal:</span> <strong>{formatMoney(subtotalMinor)}</strong>
          </div>
          {isInterState ? (
            <div>
              <span>IGST (inter-state):</span> <strong>{formatMoney(igstMinor)}</strong>
            </div>
          ) : (
            <>
              <div>
                <span>CGST:</span> <strong>{formatMoney(cgstMinor)}</strong>
              </div>
              <div>
                <span>SGST:</span> <strong>{formatMoney(sgstMinor)}</strong>
              </div>
            </>
          )}
          <div className="grand-total-row">
            <span>Grand total:</span> <strong>{formatMoney(totalMinor)}</strong>
          </div>
        </div>

        {!isQuotation && paidMinor > totalMinor && (
          <p className="error">Paid amount cannot exceed the invoice total.</p>
        )}
        {create.isError && <p className="error">{create.error.message}</p>}
        {convert.isError && <p className="error">{convert.error.message}</p>}
        {pdfError && <p className="error">{pdfError}</p>}

        <button
          className="primary"
          type="submit"
          disabled={
            create.isPending ||
            !allLinesValid ||
            totalMinor <= 0 ||
            (!isQuotation && (!Number.isFinite(paidMinor) || paidMinor > totalMinor))
          }
        >
          {isQuotation ? 'Create quotation' : 'Finalize invoice'}
        </button>
      </form>

      {createdDoc && (
        <article className="panel success-card">
          <p role="status">
            <strong>{actionMessage || `Saved ${createdDoc.document_number}`}</strong>
          </p>
          <p>
            Taxable: {formatMoney(createdDoc.subtotal_minor)} ·{' '}
            {createdDoc.igst_minor > 0
              ? `IGST: ${formatMoney(createdDoc.igst_minor)}`
              : `CGST: ${formatMoney(createdDoc.cgst_minor)} · SGST: ${formatMoney(createdDoc.sgst_minor)}`}{' '}
            · <strong>Total: {formatMoney(createdDoc.grand_total_minor)}</strong>
          </p>
          <div className="inline-actions">
            <button
              className="primary"
              type="button"
              onClick={() =>
                handleDownloadPdf(
                  createdDoc.id,
                  createdDoc.document_number,
                  isQuotation && createdDoc.status !== 'finalized' ? 'quotation' : 'invoice',
                )
              }
            >
              Download PDF
            </button>
            {isQuotation && createdDoc.status !== 'finalized' && createdDoc.status !== 'converted' && (
              <button
                className="text-button"
                type="button"
                disabled={convert.isPending}
                onClick={() => convert.mutate(createdDoc.id)}
              >
                Convert to invoice
              </button>
            )}
          </div>
        </article>
      )}

      {isQuotation && (
        <section>
          <h2>Saved quotations</h2>
          {quotations.isError && <p className="error">{quotations.error.message}</p>}
          <div className="table-wrap">
            <table>
              <thead>
                <tr>
                  <th>Quotation #</th>
                  <th>Date</th>
                  <th>Customer</th>
                  <th>Amount</th>
                  <th>CGST</th>
                  <th>SGST</th>
                  <th>IGST</th>
                  <th>Total</th>
                  <th>Status</th>
                  <th>Actions</th>
                </tr>
              </thead>
              <tbody>
                {quotations.data?.map((q) => (
                  <tr key={q.id}>
                    <td>{q.document_number ?? 'Quotation'}</td>
                    <td>{q.transaction_date}</td>
                    <td>{q.party_name ?? 'Walk-in'}</td>
                    <td>{formatMoney(q.subtotal_minor)}</td>
                    <td>{formatMoney(q.cgst_minor)}</td>
                    <td>{formatMoney(q.sgst_minor)}</td>
                    <td>{formatMoney(q.igst_minor)}</td>
                    <td>{formatMoney(q.grand_total_minor)}</td>
                    <td>
                      <span
                        className={`status-pill ${q.status === 'converted' ? 'status-paid' : 'status-partial'}`}
                      >
                        {q.status}
                      </span>
                    </td>
                    <td>
                      <button
                        className="text-button"
                        type="button"
                        onClick={() => handleDownloadPdf(q.id, q.document_number, 'quotation')}
                      >
                        PDF
                      </button>
                      {q.status !== 'converted' && (
                        <button
                          className="text-button"
                          type="button"
                          disabled={convert.isPending}
                          onClick={() => convert.mutate(q.id)}
                        >
                          Convert to invoice
                        </button>
                      )}
                    </td>
                  </tr>
                ))}
                {quotations.data?.length === 0 && (
                  <tr>
                    <td colSpan={10}>No quotations created yet.</td>
                  </tr>
                )}
              </tbody>
            </table>
          </div>
        </section>
      )}
    </section>
  )
}
