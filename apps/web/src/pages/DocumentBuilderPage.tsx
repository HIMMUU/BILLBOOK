import { useState } from 'react'
import type { FormEvent } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { EmptyState } from '../components/EmptyState'
import {
  IconAlert,
  IconCheck,
  IconDownload,
  IconFileText,
  IconPlus,
  IconReceipt,
  IconX,
} from '../components/Icons'
import { SetupRequired } from '../components/SetupRequired'
import { TableSkeleton } from '../components/Skeleton'
import { useToast } from '../lib/useToast'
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
  const toast = useToast()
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
  const [downloadingId, setDownloadingId] = useState<string | null>(null)
  const [actionMessage, setActionMessage] = useState('')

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
  const balanceMinor = Math.max(totalMinor - (Number.isFinite(paidMinor) ? paidMinor : 0), 0)

  const resetKey = () => {
    setIdempotencyKey('')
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
      const msg = isQuotation
        ? `Quotation ${doc.document_number} created.`
        : `Invoice ${doc.document_number} finalized.`
      setActionMessage(msg)
      toast.success(msg)
      queryClient.invalidateQueries({ queryKey: ['transactions'] })
      queryClient.invalidateQueries({ queryKey: ['quotations'] })
      queryClient.invalidateQueries({ queryKey: ['payments'] })
      queryClient.invalidateQueries({ queryKey: ['inventory'] })
      queryClient.invalidateQueries({ queryKey: ['report-summary'] })
      queryClient.invalidateQueries({ queryKey: ['trial-balance'] })
    },
    onError: (err: Error) => toast.error(err.message),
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
      const msg = `Converted quotation to Invoice ${invoice.document_number}.`
      setActionMessage(msg)
      toast.success(msg)
      queryClient.invalidateQueries({ queryKey: ['quotations'] })
      queryClient.invalidateQueries({ queryKey: ['transactions'] })
      queryClient.invalidateQueries({ queryKey: ['inventory'] })
      queryClient.invalidateQueries({ queryKey: ['report-summary'] })
      queryClient.invalidateQueries({ queryKey: ['trial-balance'] })
    },
    onError: (err: Error) => toast.error(err.message),
  })

  const handleDownloadPdf = async (docId: string, docNumber: string | null, docType: string) => {
    setDownloadingId(docId)
    try {
      const safe = (docNumber ?? docId).replace(/[^A-Za-z0-9-]/g, '_')
      await downloadFile(`/documents/${docId}/pdf`, `${docType}-${safe}.pdf`)
      toast.success(`Downloaded PDF for ${docNumber ?? docType}.`)
    } catch (error) {
      toast.error(error instanceof Error ? error.message : 'Failed to download PDF')
    } finally {
      setDownloadingId(null)
    }
  }

  const submit = (event: FormEvent) => {
    event.preventDefault()
    if (!allLinesValid) return
    const key = idempotencyKey || crypto.randomUUID()
    setIdempotencyKey(key)
    create.mutate(key)
  }

  const submitDisabled =
    create.isPending ||
    !allLinesValid ||
    totalMinor <= 0 ||
    (!isQuotation && (!Number.isFinite(paidMinor) || paidMinor > totalMinor))

  if (!enabled) return <SetupRequired />

  return (
    <section className="page">
      <div className="page-header">
        <div className="page-header-copy">
          <h1>{isQuotation ? 'Quotations' : 'Create Tax Invoice'}</h1>
          <p className="page-subtitle">
            {isQuotation
              ? 'Draft quotations with catalog or custom items, export branded PDFs, and convert to invoices in one click.'
              : 'Issue GST-compliant invoices with live tax splits, partial payment capture, and instant A4 PDF export.'}
          </p>
        </div>
        <span className={`gst-mode-badge ${isInterState ? '' : 'intra'}`}>
          {isInterState ? 'Inter-state · IGST' : 'Intra-state · CGST + SGST'}
        </span>
      </div>

      {createdDoc && (
        <article className="panel success-card" role="status">
          <div className="panel-header" style={{ marginBottom: 8 }}>
            <h2 className="inline-actions" style={{ margin: 0, color: 'var(--brand-800)' }}>
              <IconCheck size={18} />
              <span>{actionMessage || `Saved ${createdDoc.document_number}`}</span>
            </h2>
            <button
              className="ghost-btn"
              type="button"
              onClick={() => setCreatedDoc(null)}
              aria-label="Dismiss confirmation"
            >
              <IconX size={16} />
            </button>
          </div>
          <p className="muted" style={{ marginBottom: 14 }}>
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
              disabled={downloadingId === createdDoc.id}
              onClick={() =>
                handleDownloadPdf(
                  createdDoc.id,
                  createdDoc.document_number,
                  isQuotation && createdDoc.status !== 'finalized' ? 'quotation' : 'invoice',
                )
              }
            >
              {downloadingId === createdDoc.id ? (
                <span className="btn-spinner" aria-hidden="true" />
              ) : (
                <IconDownload size={15} />
              )}
              Download PDF
            </button>
            {isQuotation && createdDoc.status !== 'finalized' && createdDoc.status !== 'converted' && (
              <button
                className="secondary-btn"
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

      <form className="builder-layout" onSubmit={submit}>
        <div>
          <div className="panel">
            <h2>Customer &amp; Document Details</h2>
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
                {selectedParty.contact_name && (
                  <span> · Attn: {selectedParty.contact_name}</span>
                )}
                {selectedParty.phone && <span> · {selectedParty.phone}</span>}
                {selectedParty.email && <span> · {selectedParty.email}</span>}
                {selectedParty.gstin && (
                  <span className="mono"> · GSTIN: {selectedParty.gstin}</span>
                )}
                {selectedParty.billing_address && (
                  <div className="muted" style={{ marginTop: 4 }}>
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
          </div>

          <div className="panel">
            <div className="panel-header">
              <h2>Line Items ({calculatedLines.length})</h2>
              <div className="inline-actions">
                <button
                  className="secondary-btn"
                  type="button"
                  onClick={() => {
                    setLines((current) => [...current, createCatalogLine()])
                    resetKey()
                  }}
                >
                  <IconPlus size={15} /> Catalog item
                </button>
                <button
                  className="secondary-btn"
                  type="button"
                  onClick={() => {
                    setLines((current) => [...current, createCustomLine()])
                    resetKey()
                  }}
                >
                  <IconPlus size={15} /> Custom item
                </button>
              </div>
            </div>

            <div className="document-lines">
              {calculatedLines.map((line, index) => (
                <div className="doc-line-card" key={line.key}>
                  <div className="doc-line-header">
                    <strong>
                      #{index + 1} · {line.isCustom ? 'Custom item' : 'Catalog product'}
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
                        {line.isCustom ? 'Switch to catalog' : 'Switch to custom'}
                      </button>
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
                  <div className="form-grid">
                    {line.isCustom ? (
                      <label>
                        Product name
                        <input
                          placeholder="Custom product / service name"
                          value={line.itemName}
                          onChange={(event) =>
                            updateLine(line.key, { itemName: event.target.value })
                          }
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
                      HSN / SAC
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
                      Rate (₹)
                      <input
                        type="number"
                        min="0"
                        step="0.01"
                        value={line.unitPrice}
                        onChange={(event) =>
                          updateLine(line.key, { unitPrice: event.target.value })
                        }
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
                        value={
                          GST_RATE_OPTIONS.some((o) => o.value === line.gstRate)
                            ? line.gstRate
                            : 'custom'
                        }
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
                      <strong style={{ fontSize: 16 }}>{formatMoney(line.totalMinor)}</strong>
                    </div>
                  </div>
                  <label className="full-width-field" style={{ marginBottom: 0 }}>
                    Product detail (4–5 line summary printed on PDF)
                    <textarea
                      rows={3}
                      placeholder="Short product summary shown under the product name on the PDF…"
                      value={line.description}
                      onChange={(event) =>
                        updateLine(line.key, { description: event.target.value })
                      }
                    />
                  </label>
                </div>
              ))}
            </div>

            <label className="full-width-field" style={{ marginBottom: 0 }}>
              Notes / Extra remarks (optional)
              <textarea
                rows={2}
                placeholder="Delivery timeline, validity note, or customer PO reference…"
                value={notes}
                onChange={(event) => {
                  setNotes(event.target.value)
                  resetKey()
                }}
              />
            </label>
          </div>
        </div>

        <aside className="builder-summary-rail" aria-label="Document summary">
          <h2 style={{ margin: 0, fontSize: 16 }}>
            {isQuotation ? 'Quotation summary' : 'Invoice summary'}
          </h2>
          <span className={`gst-mode-badge ${isInterState ? '' : 'intra'}`}>
            {isInterState ? 'IGST (Inter-state)' : 'CGST + SGST (Intra-state)'}
          </span>
          <div className="totals-list">
            <div className="totals-row">
              <span>Taxable subtotal</span>
              <strong>{formatMoney(subtotalMinor)}</strong>
            </div>
            {isInterState ? (
              <div className="totals-row">
                <span>IGST</span>
                <strong>{formatMoney(igstMinor)}</strong>
              </div>
            ) : (
              <>
                <div className="totals-row">
                  <span>CGST</span>
                  <strong>{formatMoney(cgstMinor)}</strong>
                </div>
                <div className="totals-row">
                  <span>SGST</span>
                  <strong>{formatMoney(sgstMinor)}</strong>
                </div>
              </>
            )}
            <div className="totals-row grand-total-row">
              <span>Grand total</span>
              <strong>{formatMoney(totalMinor)}</strong>
            </div>
            {!isQuotation && (
              <>
                <div className="totals-row">
                  <span>Paid now</span>
                  <strong>
                    {Number.isFinite(paidMinor) ? formatMoney(paidMinor) : formatMoney(0)}
                  </strong>
                </div>
                <div className="totals-row">
                  <span>Balance due</span>
                  <strong>{formatMoney(balanceMinor)}</strong>
                </div>
              </>
            )}
          </div>

          {!isQuotation && totalMinor > 0 && (
            <button
              className="secondary-btn"
              type="button"
              onClick={() => {
                setAmountPaid((totalMinor / 100).toFixed(2))
                resetKey()
              }}
            >
              Mark fully paid
            </button>
          )}

          {!isQuotation && paidMinor > totalMinor && (
            <div className="error-banner" role="alert" style={{ marginBottom: 0 }}>
              <IconAlert size={15} />
              <span>Paid amount exceeds total.</span>
            </div>
          )}

          {create.isError && (
            <div className="error-banner" role="alert" style={{ marginBottom: 0 }}>
              <IconAlert size={15} />
              <span>{create.error.message}</span>
            </div>
          )}

          <button className="primary" type="submit" disabled={submitDisabled}>
            {create.isPending ? (
              <span className="btn-spinner" aria-hidden="true" />
            ) : isQuotation ? (
              <IconFileText size={16} />
            ) : (
              <IconReceipt size={16} />
            )}
            {isQuotation ? 'Create quotation' : 'Finalize invoice'}
          </button>
        </aside>
      </form>

      {isQuotation && (
        <section style={{ marginTop: 28 }}>
          <h2>Saved quotations</h2>
          {quotations.isError && (
            <div className="error-banner" role="alert">
              <IconAlert size={16} />
              <span>{quotations.error.message}</span>
            </div>
          )}
          {quotations.isLoading ? (
            <TableSkeleton rows={4} cols={7} />
          ) : (
            <div className="table-card">
              {(quotations.data ?? []).length === 0 ? (
                <EmptyState
                  icon={<IconFileText size={22} />}
                  title="No quotations saved yet"
                  description="Create your first quotation above to send a PDF or convert it into an invoice later."
                />
              ) : (
                <div className="table-wrap">
                  <table>
                    <thead>
                      <tr>
                        <th>Quotation #</th>
                        <th>Date</th>
                        <th>Customer</th>
                        <th className="num">Taxable</th>
                        <th className="num">GST</th>
                        <th className="num">Total</th>
                        <th>Status</th>
                        <th style={{ textAlign: 'right' }}>Actions</th>
                      </tr>
                    </thead>
                    <tbody>
                      {quotations.data?.map((q) => (
                        <tr key={q.id}>
                          <td className="mono">
                            <strong>{q.document_number ?? 'Quotation'}</strong>
                          </td>
                          <td className="mono">{q.transaction_date}</td>
                          <td>{q.party_name ?? 'Walk-in'}</td>
                          <td className="num">{formatMoney(q.subtotal_minor)}</td>
                          <td className="num">{formatMoney(q.tax_minor)}</td>
                          <td className="num">
                            <strong>{formatMoney(q.grand_total_minor)}</strong>
                          </td>
                          <td>
                            <span
                              className={`status-pill ${q.status === 'converted' ? 'status-paid' : 'status-draft'}`}
                            >
                              {q.status}
                            </span>
                          </td>
                          <td style={{ textAlign: 'right' }}>
                            <div className="table-actions">
                              <button
                                className="text-button"
                                type="button"
                                disabled={downloadingId === q.id}
                                onClick={() =>
                                  handleDownloadPdf(q.id, q.document_number, 'quotation')
                                }
                              >
                                <IconDownload size={14} /> PDF
                              </button>
                              {q.status !== 'converted' && (
                                <button
                                  className="text-button"
                                  type="button"
                                  disabled={convert.isPending}
                                  onClick={() => convert.mutate(q.id)}
                                >
                                  Convert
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
            </div>
          )}
        </section>
      )}
    </section>
  )
}
