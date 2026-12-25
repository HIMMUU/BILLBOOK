import { useState } from 'react'
import type { FormEvent } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { IconAlert, IconCheck, IconRotateCcw } from '../components/Icons'
import { SetupRequired } from '../components/SetupRequired'
import { TableSkeleton } from '../components/Skeleton'
import { useToast } from '../lib/useToast'
import { notifyDocumentUpdated } from '../lib/pdfSync'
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
  const toast = useToast()
  const [documentId, setDocumentId] = useState('')
  const [quantities, setQuantities] = useState<Record<string, string>>({})
  const [idempotencyKey, setIdempotencyKey] = useState('')
  const [createdReturn, setCreatedReturn] = useState<Invoice | null>(null)
  const isPurchase = kind === 'purchase'
  const documentLabel = isPurchase ? 'Purchase bill' : 'Customer invoice'
  const documentType = isPurchase ? 'purchase' : 'invoice'

  const transactions = useQuery({
    queryKey: ['transactions', '', 0, 500],
    queryFn: () => api<Transaction[]>('/transactions?limit=500&offset=0'),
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
      notifyDocumentUpdated(documentId)
      setCreatedReturn(result)
      setQuantities({})
      setIdempotencyKey('')
      queryClient.invalidateQueries({ queryKey: ['transactions'] })
      queryClient.invalidateQueries({ queryKey: ['returnable-lines', kind, documentId] })
      queryClient.invalidateQueries({ queryKey: ['inventory'] })
      queryClient.invalidateQueries({ queryKey: ['report-summary'] })
      queryClient.invalidateQueries({ queryKey: ['trial-balance'] })
      toast.success(
        `${isPurchase ? 'Purchase return' : 'Credit note'} ${result.document_number} recorded.`,
      )
    },
    onError: (err: Error) => toast.error(err.message),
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
      <div className="page-header">
        <div className="page-header-copy">
          <h1>{isPurchase ? 'Purchase Returns' : 'Sales Returns (Credit Notes)'}</h1>
          <p className="page-subtitle">
            {isPurchase
              ? 'Return goods to suppliers — updates stock and supplier credit automatically.'
              : 'Issue credit notes against finalized invoices — restores stock and reverses GST.'}
          </p>
        </div>
      </div>

      <form className="panel" onSubmit={submit}>
        <label className="full-width-field">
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

        {transactions.isError && (
          <div className="error-banner" role="alert">
            <IconAlert size={16} />
            <span>{transactions.error.message}</span>
          </div>
        )}
        {returnableLines.isError && (
          <div className="error-banner" role="alert">
            <IconAlert size={16} />
            <span>{returnableLines.error.message}</span>
          </div>
        )}
        {(transactions.isLoading || returnableLines.isLoading) && (
          <div style={{ margin: '12px 0' }}>
            <TableSkeleton rows={3} cols={2} />
          </div>
        )}
        {documentId && !returnableLines.isLoading && returnableLines.data?.length === 0 && (
          <p className="muted">All quantities on this document have already been returned.</p>
        )}
        {returnableLines.data && returnableLines.data.length > 0 && (
          <div className="document-lines">
            {returnableLines.data.map((line) => (
              <div className="doc-line-card" key={line.source_line_id}>
                <div className="document-line">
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
                      placeholder="0"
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
              </div>
            ))}
          </div>
        )}
        {requestedLines.some((line) => !line.valid) && (
          <div className="error-banner" role="alert">
            <IconAlert size={16} />
            <span>
              Return quantities must be positive and no greater than the remaining quantity.
            </span>
          </div>
        )}
        {createdReturn && (
          <div className="panel success-card" role="status">
            <span className="inline-actions" style={{ color: 'var(--brand-800)', fontWeight: 700 }}>
              <IconCheck size={16} />
              {isPurchase ? 'Return' : 'Credit note'} {createdReturn.document_number} recorded for{' '}
              {formatMoney(createdReturn.grand_total_minor)}.
            </span>
          </div>
        )}
        {create.isError && (
          <div className="error-banner" role="alert">
            <IconAlert size={16} />
            <span>{create.error.message}</span>
          </div>
        )}
        {transactions.data && sourceDocuments.length === 0 && (
          <p className="muted">
            {isPurchase
              ? 'Record a finalized purchase bill before creating a return.'
              : 'Assign an invoice to a customer to create a credit note.'}
          </p>
        )}
        <p className="muted">
          Return value is calculated proportionally from the original document&apos;s prices,
          discounts, and GST.
        </p>
        <button
          className="primary"
          type="submit"
          disabled={create.isPending || !documentId || !allLinesValid}
        >
          {create.isPending ? (
            <span className="btn-spinner" aria-hidden="true" />
          ) : (
            <IconRotateCcw size={16} />
          )}
          {isPurchase ? 'Record return' : 'Issue credit note'}
        </button>
      </form>
    </section>
  )
}
