import { useState } from 'react'
import type { FormEvent } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { SetupRequired } from '../components/SetupRequired'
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

export function TransactionsPage({ enabled }: { enabled: boolean }) {
  const queryClient = useQueryClient()
  const [search, setSearch] = useState('')
  const debouncedSearch = useDebouncedValue(search, 250)
  const [documentType, setDocumentType] = useState('')
  const [paymentStatus, setPaymentStatus] = useState('')
  const [pdfError, setPdfError] = useState('')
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

  const transactions = useQuery({
    queryKey: ['transactions', queryString],
    queryFn: () =>
      api<Transaction[]>(queryString ? `/transactions?${queryString}` : '/transactions'),
    enabled,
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
    onSuccess: () => {
      queryClient.invalidateQueries({ queryKey: ['transactions'] })
      queryClient.invalidateQueries({ queryKey: ['quotations'] })
      queryClient.invalidateQueries({ queryKey: ['inventory'] })
      queryClient.invalidateQueries({ queryKey: ['report-summary'] })
      queryClient.invalidateQueries({ queryKey: ['trial-balance'] })
    },
  })

  const recordPayment = useMutation({
    mutationFn: () => {
      if (!payingTx || !payingTx.party_id) {
        throw new Error('Only customer-linked invoices can record allocated payments here.')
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
    onSuccess: () => {
      setPayingTx(null)
      setPayAmount('')
      setPayRef('')
      queryClient.invalidateQueries({ queryKey: ['transactions'] })
      queryClient.invalidateQueries({ queryKey: ['payments'] })
      queryClient.invalidateQueries({ queryKey: ['sales-summary'] })
      queryClient.invalidateQueries({ queryKey: ['report-summary'] })
      queryClient.invalidateQueries({ queryKey: ['trial-balance'] })
    },
  })

  const openPaymentPanel = (tx: Transaction) => {
    setPayingTx(tx)
    setPayAmount((outstandingMinor(tx) / 100).toFixed(2))
    setPayMode('upi')
    setPayDate(LOCAL_TODAY)
    setPayRef('')
  }

  const handleDownloadPdf = async (tx: Transaction) => {
    setPdfError('')
    try {
      const safe = (tx.document_number ?? tx.id).replace(/[^A-Za-z0-9-]/g, '_')
      await downloadFile(`/documents/${tx.id}/pdf`, `${tx.document_type}-${safe}.pdf`)
    } catch (error) {
      setPdfError(error instanceof Error ? error.message : 'Failed to download PDF')
    }
  }

  if (!enabled) return <SetupRequired />
  return (
    <section className="page">
      <h1>Transactions</h1>
      <div className="panel form-grid">
        <label>
          Search
          <input
            placeholder="Document number or party"
            value={search}
            onChange={(event) => setSearch(event.target.value)}
          />
        </label>
        <label>
          Document type
          <select value={documentType} onChange={(event) => setDocumentType(event.target.value)}>
            <option value="">All types</option>
            <option value="invoice">Sales invoice</option>
            <option value="quotation">Quotation</option>
            <option value="purchase">Purchase bill</option>
            <option value="sales_return">Sales credit note</option>
            <option value="purchase_return">Purchase return</option>
          </select>
        </label>
        <label>
          Status
          <select
            value={paymentStatus}
            onChange={(event) => setPaymentStatus(event.target.value)}
          >
            <option value="">All statuses</option>
            <option value="unpaid">Unpaid</option>
            <option value="partial">Partial</option>
            <option value="paid">Paid</option>
            <option value="overdue">Overdue</option>
            <option value="settled">Settled</option>
            <option value="returned">Returned</option>
            <option value="draft">Draft (quotation)</option>
            <option value="converted">Converted (quotation)</option>
          </select>
        </label>
      </div>

      {payingTx && (
        <form
          className="panel success-card"
          onSubmit={(event: FormEvent) => {
            event.preventDefault()
            recordPayment.mutate()
          }}
        >
          <h2>Record payment (full or partial) — {payingTx.document_number}</h2>
          <p className="muted">
            Party: {payingTx.party_name ?? 'Walk-in'} · Total:{' '}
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
          {recordPayment.isError && <p className="error">{recordPayment.error.message}</p>}
          <div className="inline-actions">
            <button className="primary" type="submit" disabled={recordPayment.isPending}>
              Save payment
            </button>
            <button className="text-button" type="button" onClick={() => setPayingTx(null)}>
              Cancel
            </button>
          </div>
        </form>
      )}

      {transactions.isError && <p className="error">{transactions.error.message}</p>}
      {convert.isError && <p className="error">{convert.error.message}</p>}
      {pdfError && <p className="error">{pdfError}</p>}
      <div className="table-wrap">
        <table>
          <thead>
            <tr>
              <th>Document</th>
              <th>Date</th>
              <th>Party</th>
              <th>Amount</th>
              <th>CGST</th>
              <th>SGST</th>
              <th>IGST</th>
              <th>Total</th>
              <th>Paid</th>
              <th>Balance</th>
              <th>Status</th>
              <th>Actions</th>
            </tr>
          </thead>
          <tbody>
            {transactions.data?.map((transaction) => {
              const due = outstandingMinor(transaction)
              const canRecordPayment =
                (transaction.document_type === 'invoice' ||
                  transaction.document_type === 'purchase') &&
                transaction.status === 'finalized' &&
                transaction.party_id !== null &&
                due > 0
              return (
                <tr key={transaction.id}>
                  <td>{transaction.document_number ?? transaction.document_type}</td>
                  <td>{transaction.transaction_date}</td>
                  <td>{transaction.party_name ?? 'Walk-in'}</td>
                  <td>{formatMoney(transaction.subtotal_minor)}</td>
                  <td>{formatMoney(transaction.cgst_minor)}</td>
                  <td>{formatMoney(transaction.sgst_minor)}</td>
                  <td>{formatMoney(transaction.igst_minor)}</td>
                  <td>{formatMoney(transaction.grand_total_minor)}</td>
                  <td>{formatMoney(transaction.amount_paid_minor)}</td>
                  <td>{formatMoney(due)}</td>
                  <td>
                    <span className={`status-pill status-${transaction.payment_status}`}>
                      {transaction.payment_status}
                    </span>
                  </td>
                  <td>
                    <button
                      className="text-button"
                      type="button"
                      onClick={() => handleDownloadPdf(transaction)}
                    >
                      PDF
                    </button>
                    {canRecordPayment && (
                      <button
                        className="text-button"
                        type="button"
                        onClick={() => openPaymentPanel(transaction)}
                      >
                        Record payment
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
                  </td>
                </tr>
              )
            })}
            {transactions.data?.length === 0 && (
              <tr>
                <td colSpan={12}>No transactions match these filters.</td>
              </tr>
            )}
          </tbody>
        </table>
      </div>
    </section>
  )
}
