import { useState } from 'react'
import type { FormEvent } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { SetupRequired } from '../components/SetupRequired'
import { LOCAL_TODAY, api, formatMoney, formatQuantity } from '../lib/api'
import type { Invoice, ReturnableLine, Transaction } from '../types'

export function DocumentReturnsPage({
  enabled,
  kind,
}: {
  enabled: boolean
  kind: 'purchase' | 'sales'
}) {
  const queryClient = useQueryClient()
  const [documentId, setDocumentId] = useState('')
  const [quantities, setQuantities] = useState<Record<string, string>>({})
  const [idempotencyKey, setIdempotencyKey] = useState('')
  const [createdReturn, setCreatedReturn] = useState<Invoice | null>(null)
  const isPurchase = kind === 'purchase'
  const documentLabel = isPurchase ? 'Purchase bill' : 'Customer invoice'
  const documentType = isPurchase ? 'purchase' : 'invoice'

  const transactions = useQuery({
    queryKey: ['transactions'],
    queryFn: () => api<Transaction[]>('/transactions'),
    enabled,
  })
  const sourceDocuments = (transactions.data ?? []).filter(
    (transaction) =>
      transaction.document_type === documentType &&
      transaction.status === 'finalized' &&
      (isPurchase || transaction.party_id !== null),
  )
  const returnableLines = useQuery({
    queryKey: ['returnable-lines', kind, documentId],
    queryFn: () =>
      api<ReturnableLine[]>(
        isPurchase
          ? `/purchases/${documentId}/returnable-lines`
          : `/invoices/${documentId}/returnable-lines`,
      ),
    enabled: enabled && Boolean(documentId),
  })

  const requestedLines = (returnableLines.data ?? [])
    .map((line) => {
      const quantity = Number(quantities[line.source_line_id] ?? '')
      const quantityMinor = Math.round(quantity * 1000)
      return {
        source_line_id: line.source_line_id,
        quantity_minor: quantityMinor,
        hasQuantity: Boolean(quantities[line.source_line_id]),
        valid:
          Number.isFinite(quantity) &&
          Number.isSafeInteger(quantityMinor) &&
          quantityMinor > 0 &&
          quantityMinor <= line.remaining_quantity_minor,
      }
    })
    .filter((line) => line.hasQuantity)

  const allLinesValid = requestedLines.length > 0 && requestedLines.every((line) => line.valid)

  const create = useMutation({
    mutationFn: (requestKey: string) =>
      api<Invoice>(isPurchase ? '/purchases/returns' : '/invoices/returns', {
        method: 'POST',
        headers: { 'Idempotency-Key': requestKey },
        body: JSON.stringify({
          [isPurchase ? 'purchase_id' : 'invoice_id']: documentId,
          return_date: LOCAL_TODAY,
          lines: requestedLines.map(({ source_line_id, quantity_minor }) => ({
            source_line_id,
            quantity_minor,
          })),
        }),
      }),
    onSuccess: (result) => {
      setCreatedReturn(result)
      setQuantities({})
      setIdempotencyKey('')
      queryClient.invalidateQueries({ queryKey: ['transactions'] })
      queryClient.invalidateQueries({ queryKey: ['returnable-lines', kind, documentId] })
      queryClient.invalidateQueries({ queryKey: ['inventory'] })
      queryClient.invalidateQueries({ queryKey: ['report-summary'] })
      queryClient.invalidateQueries({ queryKey: ['trial-balance'] })
    },
  })

  const resetKey = () => {
    setIdempotencyKey('')
    setCreatedReturn(null)
  }

  const submit = (event: FormEvent) => {
    event.preventDefault()
    if (!documentId || !allLinesValid) return
    const requestKey = idempotencyKey || crypto.randomUUID()
    setIdempotencyKey(requestKey)
    create.mutate(requestKey)
  }

  if (!enabled) return <SetupRequired />
  return (
    <section className="page">
      <h1>{isPurchase ? 'Record purchase return' : 'Record sales return'}</h1>
      <form className="panel" onSubmit={submit}>
        <label>
          {documentLabel}
          <select
            value={documentId}
            onChange={(event) => {
              setDocumentId(event.target.value)
              setQuantities({})
              resetKey()
            }}
            required
          >
            <option value="">
              Select {isPurchase ? 'a purchase bill' : 'a customer invoice'}
            </option>
            {sourceDocuments.map((document) => (
              <option key={document.id} value={document.id}>
                {document.document_number ?? documentType} · {document.party_name ?? 'Customer'} ·{' '}
                {formatMoney(document.grand_total_minor)}
              </option>
            ))}
          </select>
        </label>
        <p>
          {isPurchase
            ? 'Returned goods reduce stock and the supplier balance; this records supplier credit, not a cash refund.'
            : 'Returned goods increase stock and create a customer credit note, not a cash refund.'}
        </p>
        {transactions.isError && <p className="error">{transactions.error.message}</p>}
        {transactions.isLoading && (
          <p>Loading {isPurchase ? 'purchase bills' : 'customer invoices'}…</p>
        )}
        {returnableLines.isError && <p className="error">{returnableLines.error.message}</p>}
        {returnableLines.isLoading && <p>Loading document lines…</p>}
        {documentId && returnableLines.data?.length === 0 && (
          <p>All quantities on this document have already been returned.</p>
        )}
        {returnableLines.data && returnableLines.data.length > 0 && (
          <div className="document-lines">
            {returnableLines.data.map((line) => (
              <div className="document-line" key={line.source_line_id}>
                <div>
                  <strong>{line.item_name}</strong>
                  <small>
                    {formatQuantity(line.remaining_quantity_minor)} {line.unit} remaining ·{' '}
                    {formatMoney(line.unit_price_minor)} each
                  </small>
                </div>
                <label>
                  Return quantity
                  <input
                    type="number"
                    min="0.001"
                    max={line.remaining_quantity_minor / 1000}
                    step="0.001"
                    value={quantities[line.source_line_id] ?? ''}
                    onChange={(event) => {
                      setQuantities((current) => ({
                        ...current,
                        [line.source_line_id]: event.target.value,
                      }))
                      resetKey()
                    }}
                  />
                </label>
              </div>
            ))}
          </div>
        )}
        {requestedLines.some((line) => !line.valid) && (
          <p className="error">
            Return quantities must be positive and no greater than the remaining quantity.
          </p>
        )}
        <p>Return value is calculated from the original document&apos;s line prices, discounts, and GST.</p>
        {createdReturn && (
          <p role="status">
            {isPurchase ? 'Return' : 'Credit note'} {createdReturn.document_number} recorded for{' '}
            {formatMoney(createdReturn.grand_total_minor)}.
          </p>
        )}
        {create.isError && <p className="error">{create.error.message}</p>}
        {transactions.data && sourceDocuments.length === 0 && (
          <p>
            {isPurchase
              ? 'Record a finalized purchase bill before creating a return.'
              : 'Assign an invoice to a customer to create a credit note.'}
          </p>
        )}
        <button
          className="primary"
          type="submit"
          disabled={create.isPending || !documentId || !allLinesValid}
        >
          {isPurchase ? 'Record return' : 'Issue credit note'}
        </button>
      </form>
    </section>
  )
}
