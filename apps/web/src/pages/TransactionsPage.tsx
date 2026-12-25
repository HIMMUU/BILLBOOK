import { useState } from 'react'
import type { FormEvent } from 'react'
import { keepPreviousData, useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { EmptyState } from '../components/EmptyState'
import {
  IconAlert,
  IconDownload,
  IconEdit,
  IconFileText,
  IconList,
  IconSearch,
  IconWallet,
  IconX,
} from '../components/Icons'
import { Pagination } from '../components/Pagination'
import { SetupRequired } from '../components/SetupRequired'
import { TableSkeleton } from '../components/Skeleton'
import { useToast } from '../lib/useToast'
import { notifyDocumentUpdated, openPdfPreviewTab } from '../lib/pdfSync'
import {
  LOCAL_TODAY,
  PAYMENT_MODES,
  api,
  downloadFile,
  formatMoney,
  outstandingMinor,
} from '../lib/api'
import { useDebouncedValue } from '../lib/useDebouncedValue'
import type { Invoice, PaymentResponse, Transaction } from '../types'

function buildTxPath(queryString: string, page: number, pageSize: number) {
  const params = new URLSearchParams(queryString)
  params.set('limit', String(pageSize))
  params.set('offset', String(page * pageSize))
  return `/transactions?${params.toString()}`
}

export function TransactionsPage({
  enabled,
  onEditDocument,
}: {
  enabled: boolean
  onEditDocument?: (id: string, mode: 'invoice' | 'quotation') => void
}) {
  const queryClient = useQueryClient()
  const toast = useToast()
  const [search, setSearch] = useState('')
  const debouncedSearch = useDebouncedValue(search, 250)
  const [documentType, setDocumentType] = useState('')
  const [paymentStatus, setPaymentStatus] = useState('')
  const [page, setPage] = useState(0)
  const [pageSize, setPageSize] = useState(20)
  const [downloadingId, setDownloadingId] = useState<string | null>(null)
  const [payingTx, setPayingTx] = useState<Transaction | null>(null)
  const [payAmount, setPayAmount] = useState('')
  const [payMode, setPayMode] = useState('upi')
  const [payDate, setPayDate] = useState(LOCAL_TODAY)
  const [payRef, setPayRef] = useState('')

  const params = new URLSearchParams()
  if (debouncedSearch.trim()) params.set('q', debouncedSearch.trim())
  if (documentType) params.set('document_type', documentType)
  if (paymentStatus) params.set('payment_status', paymentStatus)
  const queryString = params.toString()
  const hasFilters = Boolean(search.trim() || documentType || paymentStatus)

  const transactions = useQuery({
    queryKey: ['transactions', queryString, page, pageSize],
    queryFn: () => api<Transaction[]>(buildTxPath(queryString, page, pageSize)),
    placeholderData: keepPreviousData,
    enabled,
  })

  const prefetchNext = () => {
    queryClient.prefetchQuery({
      queryKey: ['transactions', queryString, page + 1, pageSize],
      queryFn: () => api<Transaction[]>(buildTxPath(queryString, page + 1, pageSize)),
    })
  }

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
      queryClient.invalidateQueries({ queryKey: ['transactions'] })
      queryClient.invalidateQueries({ queryKey: ['quotations'] })
      queryClient.invalidateQueries({ queryKey: ['inventory'] })
      queryClient.invalidateQueries({ queryKey: ['report-summary'] })
      queryClient.invalidateQueries({ queryKey: ['trial-balance'] })
      toast.success(`Converted to Invoice ${invoice.document_number}.`)
    },
    onError: (err: Error) => toast.error(err.message),
  })

  const recordPayment = useMutation({
    mutationFn: () => {
      if (!payingTx || !payingTx.party_id) {
        throw new Error('Only party-linked documents can record allocated payments here.')
      }
      const amountMinor = Math.round(Number(payAmount) * 100)
      return api<PaymentResponse>('/payments', {
        method: 'POST',
        headers: { 'Idempotency-Key': crypto.randomUUID() },
        body: JSON.stringify({
          party_id: payingTx.party_id,
          payment_type: payingTx.document_type === 'purchase' ? 'payment_out' : 'payment_in',
          payment_mode: payMode,
          amount_minor: amountMinor,
          payment_date: payDate,
          reference: payRef.trim() || null,
          allocations: [{ transaction_id: payingTx.id, amount_minor: amountMinor }],
        }),
      })
    },
    onSuccess: (res) => {
      const docNum = payingTx?.document_number ?? 'document'
      const paidDocId = payingTx?.id
      setPayingTx(null)
      setPayAmount('')
      setPayRef('')
      if (paidDocId) notifyDocumentUpdated(paidDocId)
      queryClient.invalidateQueries({ queryKey: ['transactions'] })
      queryClient.invalidateQueries({ queryKey: ['payments'] })
      queryClient.invalidateQueries({ queryKey: ['sales-summary'] })
      queryClient.invalidateQueries({ queryKey: ['report-summary'] })
      queryClient.invalidateQueries({ queryKey: ['trial-balance'] })
      toast.success(`Recorded ${formatMoney(res.amount_minor)} against ${docNum}.`)
    },
    onError: (err: Error) => toast.error(err.message),
  })

  const openPaymentPanel = (tx: Transaction) => {
    setPayingTx(tx)
    setPayAmount((outstandingMinor(tx) / 100).toFixed(2))
    setPayMode('upi')
    setPayDate(LOCAL_TODAY)
    setPayRef('')
  }

  const handleDownloadPdf = async (tx: Transaction) => {
    setDownloadingId(tx.id)
    try {
      const safe = (tx.document_number ?? tx.id).replace(/[^A-Za-z0-9-]/g, '_')
      await downloadFile(`/documents/${tx.id}/pdf`, `${tx.document_type}-${safe}.pdf`)
      toast.success(`Downloaded PDF for ${tx.document_number ?? tx.document_type}.`)
    } catch (error) {
      toast.error(error instanceof Error ? error.message : 'Failed to download PDF')
    } finally {
      setDownloadingId(null)
    }
  }

  if (!enabled) return <SetupRequired />
  const rows = transactions.data ?? []

  return (
    <section className="page">
      <div className="page-header">
        <div className="page-header-copy">
          <h1>Transactions</h1>
          <p className="page-subtitle">
            Browse invoices, quotations, purchases, and returns — download PDFs or record partial
            payments inline.
          </p>
        </div>
      </div>

      <div className="panel" style={{ padding: 16 }}>
        <div className="panel-toolbar" style={{ marginBottom: 0 }}>
          <div className="search-field">
            <IconSearch size={16} />
            <input
              aria-label="Search transactions"
              placeholder="Search document number or party…"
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
          <select
            aria-label="Filter by document type"
            style={{ width: 'auto', minWidth: 160 }}
            value={documentType}
            onChange={(event) => {
              setDocumentType(event.target.value)
              setPage(0)
            }}
          >
            <option value="">All types</option>
            <option value="invoice">Sales invoice</option>
            <option value="quotation">Quotation</option>
            <option value="purchase">Purchase bill</option>
            <option value="sales_return">Sales credit note</option>
            <option value="purchase_return">Purchase return</option>
          </select>
          <select
            aria-label="Filter by status"
            style={{ width: 'auto', minWidth: 160 }}
            value={paymentStatus}
            onChange={(event) => {
              setPaymentStatus(event.target.value)
              setPage(0)
            }}
          >
            <option value="">All statuses</option>
            <option value="unpaid">Unpaid</option>
            <option value="partial">Partial</option>
            <option value="paid">Paid</option>
            <option value="overdue">Overdue</option>
            <option value="settled">Settled</option>
            <option value="returned">Returned</option>
            <option value="draft">Draft</option>
            <option value="converted">Converted</option>
          </select>
          {hasFilters && (
            <button
              className="ghost-btn"
              type="button"
              onClick={() => {
                setSearch('')
                setDocumentType('')
                setPaymentStatus('')
                setPage(0)
              }}
            >
              Clear
            </button>
          )}
        </div>
      </div>

      {payingTx && (
        <form
          className="panel success-card"
          onSubmit={(event: FormEvent) => {
            event.preventDefault()
            recordPayment.mutate()
          }}
        >
          <div className="panel-header">
            <h2 className="inline-actions" style={{ margin: 0 }}>
              <IconWallet size={17} />
              <span>Record payment — {payingTx.document_number}</span>
            </h2>
            <button className="ghost-btn" type="button" onClick={() => setPayingTx(null)}>
              <IconX size={16} /> Close
            </button>
          </div>
          <p className="muted" style={{ marginBottom: 14 }}>
            Party: <strong>{payingTx.party_name ?? 'Walk-in'}</strong> · Total:{' '}
            {formatMoney(payingTx.grand_total_minor)} · Paid:{' '}
            {formatMoney(payingTx.amount_paid_minor)} · Balance due:{' '}
            <strong>{formatMoney(outstandingMinor(payingTx))}</strong>
          </p>
          <div className="form-grid">
            <label>
              Amount received / paid (₹)
              <input
                type="number"
                min="0.01"
                max={(outstandingMinor(payingTx) / 100).toFixed(2)}
                step="0.01"
                value={payAmount}
                onChange={(event) => setPayAmount(event.target.value)}
                required
              />
            </label>
            <label>
              Payment mode
              <select value={payMode} onChange={(event) => setPayMode(event.target.value)}>
                {PAYMENT_MODES.map((m) => (
                  <option key={m.value} value={m.value}>
                    {m.label}
                  </option>
                ))}
              </select>
            </label>
            <label>
              Payment date
              <input
                type="date"
                value={payDate}
                onChange={(event) => setPayDate(event.target.value)}
                required
              />
            </label>
            <label>
              Reference / UTR / Cheque # (optional)
              <input
                value={payRef}
                placeholder="Transaction reference"
                onChange={(event) => setPayRef(event.target.value)}
              />
            </label>
          </div>
          <div className="inline-actions" style={{ marginBottom: 12 }}>
            <button
              className="secondary-btn"
              type="button"
              onClick={() => setPayAmount((outstandingMinor(payingTx) / 100).toFixed(2))}
            >
              Full balance
            </button>
            <button
              className="secondary-btn"
              type="button"
              onClick={() => setPayAmount((outstandingMinor(payingTx) / 200).toFixed(2))}
            >
              50% partial
            </button>
          </div>
          {recordPayment.isError && <p className="error">{recordPayment.error.message}</p>}
          <div className="inline-actions">
            <button className="primary" type="submit" disabled={recordPayment.isPending}>
              {recordPayment.isPending && <span className="btn-spinner" aria-hidden="true" />}
              Save payment
            </button>
            <button className="secondary-btn" type="button" onClick={() => setPayingTx(null)}>
              Cancel
            </button>
          </div>
        </form>
      )}

      {transactions.isError && (
        <div className="error-banner" role="alert">
          <IconAlert size={16} />
          <span>{transactions.error.message}</span>
        </div>
      )}

      {transactions.isLoading ? (
        <TableSkeleton rows={7} cols={8} />
      ) : (
        <div className={`table-card ${transactions.isPlaceholderData ? 'is-refetching' : ''}`}>
          {rows.length === 0 ? (
            <EmptyState
              icon={<IconList size={22} />}
              title={hasFilters ? 'No matching transactions' : 'No transactions yet'}
              description={
                hasFilters
                  ? 'Try adjusting your search or filter selections.'
                  : 'Create an invoice, quotation, or purchase bill to see it tracked here.'
              }
            />
          ) : (
            <div className="table-wrap">
              <table>
                <thead>
                  <tr>
                    <th>Document</th>
                    <th>Date</th>
                    <th>Party</th>
                    <th className="num">Taxable</th>
                    <th className="num">GST</th>
                    <th className="num">Total</th>
                    <th className="num">Balance</th>
                    <th>Status</th>
                    <th style={{ textAlign: 'right' }}>Actions</th>
                  </tr>
                </thead>
                <tbody>
                  {rows.map((transaction) => {
                    const due = outstandingMinor(transaction)
                    const canRecordPayment =
                      (transaction.document_type === 'invoice' ||
                        transaction.document_type === 'purchase') &&
                      transaction.status === 'finalized' &&
                      transaction.party_id !== null &&
                      due > 0
                    const canEdit =
                      Boolean(onEditDocument) &&
                      ((transaction.document_type === 'quotation' &&
                        transaction.status === 'draft') ||
                        (transaction.document_type === 'invoice' &&
                          transaction.status === 'finalized' &&
                          transaction.amount_returned_minor === 0))
                    return (
                      <tr key={transaction.id}>
                        <td>
                          <strong className="mono">
                            {transaction.document_number ?? transaction.document_type}
                          </strong>
                          <div className="muted" style={{ textTransform: 'capitalize' }}>
                            {transaction.document_type.replace('_', ' ')}
                          </div>
                        </td>
                        <td className="mono">{transaction.transaction_date}</td>
                        <td>{transaction.party_name ?? 'Walk-in'}</td>
                        <td className="num">{formatMoney(transaction.subtotal_minor)}</td>
                        <td className="num">{formatMoney(transaction.tax_minor)}</td>
                        <td className="num">
                          <strong>{formatMoney(transaction.grand_total_minor)}</strong>
                        </td>
                        <td className="num">{formatMoney(due)}</td>
                        <td>
                          <span className={`status-pill status-${transaction.payment_status}`}>
                            {transaction.payment_status}
                          </span>
                        </td>
                        <td style={{ textAlign: 'right' }}>
                          <div className="table-actions">
                            <button
                              className="text-button"
                              type="button"
                              onClick={() => openPdfPreviewTab(transaction.id)}
                            >
                              <IconFileText size={14} /> View
                            </button>
                            <button
                              className="text-button"
                              type="button"
                              disabled={downloadingId === transaction.id}
                              onClick={() => handleDownloadPdf(transaction)}
                            >
                              {downloadingId === transaction.id ? (
                                <span className="btn-spinner" aria-hidden="true" />
                              ) : (
                                <IconDownload size={14} />
                              )}
                              PDF
                            </button>
                            {canEdit && onEditDocument && (
                              <button
                                className="text-button"
                                type="button"
                                onClick={() =>
                                  onEditDocument(
                                    transaction.id,
                                    transaction.document_type === 'quotation'
                                      ? 'quotation'
                                      : 'invoice',
                                  )
                                }
                              >
                                <IconEdit size={14} /> Edit
                              </button>
                            )}
                            {canRecordPayment && (
                              <button
                                className="text-button"
                                type="button"
                                onClick={() => openPaymentPanel(transaction)}
                              >
                                Pay
                              </button>
                            )}
                            {transaction.document_type === 'quotation' &&
                              transaction.status !== 'converted' && (
                                <button
                                  className="text-button"
                                  type="button"
                                  disabled={convert.isPending}
                                  onClick={() => convert.mutate(transaction.id)}
                                >
                                  Convert
                                </button>
                              )}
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
            isFetching={transactions.isFetching}
            onPageChange={setPage}
            onPageSizeChange={(next) => {
              setPageSize(next)
              setPage(0)
            }}
            onPrefetchNext={prefetchNext}
          />
        </div>
      )}
    </section>
  )
}
