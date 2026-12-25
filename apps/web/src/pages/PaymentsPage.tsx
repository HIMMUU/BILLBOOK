import { useState } from 'react'
import type { FormEvent } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { EmptyState } from '../components/EmptyState'
import { IconAlert, IconWallet } from '../components/Icons'
import { SetupRequired } from '../components/SetupRequired'
import { TableSkeleton } from '../components/Skeleton'
import { useToast } from '../lib/useToast'
import { notifyDocumentUpdated } from '../lib/pdfSync'
import { LOCAL_TODAY, PAYMENT_MODES, api, formatMoney, outstandingMinor } from '../lib/api'
import type { Party, PaymentResponse, PaymentSummary, Transaction } from '../types'

export function PaymentsPage({ enabled }: { enabled: boolean }) {
  const queryClient = useQueryClient()
  const toast = useToast()
  const [customerId, setCustomerId] = useState('')
  const [invoiceId, setInvoiceId] = useState('')
  const [purchaseId, setPurchaseId] = useState('')
  const [supplierId, setSupplierId] = useState('')
  const [amount, setAmount] = useState('')
  const [paymentMode, setPaymentMode] = useState('cash')
  const [paymentType, setPaymentType] = useState<'payment_in' | 'payment_out'>('payment_in')
  const [reference, setReference] = useState('')
  const [idempotencyKey, setIdempotencyKey] = useState('')

  const transactions = useQuery({
    queryKey: ['transactions', '', 0, 500],
    queryFn: () => api<Transaction[]>('/transactions?limit=500&offset=0'),
    enabled,
  })
  const parties = useQuery({
    queryKey: ['parties', '', 0, 500],
    queryFn: () => api<Party[]>('/parties?limit=500&offset=0'),
    enabled,
  })
  const payments = useQuery({
    queryKey: ['payments'],
    queryFn: () => api<PaymentSummary[]>('/payments'),
    enabled,
  })

  const customers = (parties.data ?? []).filter(
    (party) => party.party_type === 'customer' || party.party_type === 'both',
  )
  const suppliers = (parties.data ?? []).filter(
    (party) => party.party_type === 'supplier' || party.party_type === 'both',
  )
  const invoices = (transactions.data ?? []).filter(
    (transaction) =>
      transaction.document_type === 'invoice' &&
      transaction.party_id !== null &&
      (!customerId || transaction.party_id === customerId) &&
      transaction.status === 'finalized' &&
      outstandingMinor(transaction) > 0,
  )
  const purchases = (transactions.data ?? []).filter(
    (transaction) =>
      transaction.document_type === 'purchase' &&
      transaction.party_id === supplierId &&
      transaction.status === 'finalized' &&
      outstandingMinor(transaction) > 0,
  )

  const selectedInvoice = invoices.find((invoice) => invoice.id === invoiceId)
  const selectedPurchase = purchases.find((purchase) => purchase.id === purchaseId)
  const selectedCustomer = customers.find((party) => party.id === customerId)
  const selectedSupplier = suppliers.find((party) => party.id === supplierId)
  const amountMinor = Math.round(Number(amount) * 100)
  const selectedDocument = paymentType === 'payment_in' ? selectedInvoice : selectedPurchase
  const exceedsOutstanding =
    selectedDocument !== undefined && amountMinor > outstandingMinor(selectedDocument)

  const create = useMutation({
    mutationFn: (requestKey: string) => {
      const resolvedPartyId =
        paymentType === 'payment_in'
          ? (selectedInvoice?.party_id ?? selectedCustomer?.id)
          : selectedSupplier?.id
      if (!resolvedPartyId) {
        throw new Error(
          paymentType === 'payment_in'
            ? 'Choose a customer or an outstanding invoice'
            : 'Choose a supplier',
        )
      }
      if (paymentType === 'payment_out' && purchaseId && !selectedPurchase) {
        throw new Error('Choose a purchase bill belonging to this supplier')
      }
      return api<PaymentResponse>('/payments', {
        method: 'POST',
        headers: { 'Idempotency-Key': requestKey },
        body: JSON.stringify({
          party_id: resolvedPartyId,
          payment_type: paymentType,
          payment_mode: paymentMode,
          amount_minor: amountMinor,
          payment_date: LOCAL_TODAY,
          reference: reference.trim() || null,
          allocations: selectedDocument
            ? [{ transaction_id: selectedDocument.id, amount_minor: amountMinor }]
            : [],
        }),
      })
    },
    onSuccess: (res) => {
      if (selectedDocument) notifyDocumentUpdated(selectedDocument.id)
      setCustomerId('')
      setInvoiceId('')
      setPurchaseId('')
      setSupplierId('')
      setAmount('')
      setReference('')
      setIdempotencyKey('')
      queryClient.invalidateQueries({ queryKey: ['transactions'] })
      queryClient.invalidateQueries({ queryKey: ['payments'] })
      queryClient.invalidateQueries({ queryKey: ['sales-summary'] })
      queryClient.invalidateQueries({ queryKey: ['report-summary'] })
      queryClient.invalidateQueries({ queryKey: ['trial-balance'] })
      toast.success(
        `Recorded ${res.payment_type === 'payment_in' ? 'receipt' : 'payment'} of ${formatMoney(res.amount_minor)}.`,
      )
    },
    onError: (err: Error) => toast.error(err.message),
  })

  const submit = (event: FormEvent) => {
    event.preventDefault()
    const requestKey = idempotencyKey || crypto.randomUUID()
    setIdempotencyKey(requestKey)
    create.mutate(requestKey)
  }

  const resetKey = () => setIdempotencyKey('')
  if (!enabled) return <SetupRequired />
  return (
    <section className="page">
      <div className="page-header">
        <div className="page-header-copy">
          <h1>Payments</h1>
          <p className="page-subtitle">
            Record full or partial customer receipts, supplier payments, or unallocated advances.
          </p>
        </div>
      </div>

      <form className="panel" onSubmit={submit}>
        <div className="form-grid">
          <label>
            Direction
            <select
              value={paymentType}
              onChange={(event) => {
                setPaymentType(
                  event.target.value === 'payment_out' ? 'payment_out' : 'payment_in',
                )
                setCustomerId('')
                setInvoiceId('')
                setPurchaseId('')
                setSupplierId('')
                setAmount('')
                resetKey()
              }}
            >
              <option value="payment_in">Receive from customer</option>
              <option value="payment_out">Pay supplier</option>
            </select>
          </label>
          {paymentType === 'payment_in' ? (
            <>
              <label>
                Customer
                <select
                  value={customerId}
                  onChange={(event) => {
                    setCustomerId(event.target.value)
                    setInvoiceId('')
                    resetKey()
                  }}
                >
                  <option value="">All customers / pick invoice</option>
                  {customers.map((customer) => (
                    <option key={customer.id} value={customer.id}>
                      {customer.name}
                    </option>
                  ))}
                </select>
              </label>
              <label>
                Invoice (optional if advance)
                <select
                  value={invoiceId}
                  onChange={(event) => {
                    const nextInvoiceId = event.target.value
                    setInvoiceId(nextInvoiceId)
                    const invoice = invoices.find((entry) => entry.id === nextInvoiceId)
                    if (invoice) {
                      if (invoice.party_id) setCustomerId(invoice.party_id)
                      setAmount((outstandingMinor(invoice) / 100).toFixed(2))
                    }
                    resetKey()
                  }}
                >
                  <option value="">Record as customer advance</option>
                  {invoices.map((invoice) => (
                    <option key={invoice.id} value={invoice.id}>
                      {invoice.document_number ?? 'Invoice'} · {invoice.party_name ?? 'Walk-in'} ·{' '}
                      {formatMoney(outstandingMinor(invoice))} due
                    </option>
                  ))}
                </select>
              </label>
            </>
          ) : (
            <>
              <label>
                Supplier
                <select
                  value={supplierId}
                  onChange={(event) => {
                    setSupplierId(event.target.value)
                    setPurchaseId('')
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
                Purchase bill (optional)
                <select
                  value={purchaseId}
                  onChange={(event) => {
                    const nextPurchaseId = event.target.value
                    setPurchaseId(nextPurchaseId)
                    const purchase = purchases.find((entry) => entry.id === nextPurchaseId)
                    if (purchase) setAmount((outstandingMinor(purchase) / 100).toFixed(2))
                    resetKey()
                  }}
                >
                  <option value="">Record as supplier advance</option>
                  {purchases.map((purchase) => (
                    <option key={purchase.id} value={purchase.id}>
                      {purchase.document_number ?? 'Purchase'} ·{' '}
                      {formatMoney(outstandingMinor(purchase))} due
                    </option>
                  ))}
                </select>
              </label>
            </>
          )}
          <label>
            Amount (₹)
            <input
              type="number"
              min="0.01"
              step="0.01"
              value={amount}
              onChange={(event) => {
                setAmount(event.target.value)
                resetKey()
              }}
              required
            />
          </label>
          <label>
            Mode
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
          <label>
            Reference
            <input
              placeholder="UTR / cheque # (optional)"
              value={reference}
              onChange={(event) => {
                setReference(event.target.value)
                resetKey()
              }}
            />
          </label>
        </div>
        {exceedsOutstanding && (
          <div className="error-banner" role="alert">
            <IconAlert size={16} />
            <span>Payment cannot exceed the selected document balance.</span>
          </div>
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
            (paymentType === 'payment_in'
              ? !selectedInvoice && !selectedCustomer
              : !selectedSupplier) ||
            !Number.isFinite(amountMinor) ||
            amountMinor <= 0 ||
            exceedsOutstanding
          }
        >
          {create.isPending ? (
            <span className="btn-spinner" aria-hidden="true" />
          ) : (
            <IconWallet size={16} />
          )}
          {paymentType === 'payment_in'
            ? selectedInvoice
              ? 'Record receipt'
              : 'Record customer advance'
            : selectedPurchase
              ? 'Record supplier payment'
              : 'Record supplier advance'}
        </button>
      </form>

      <h2>Recent payments</h2>
      {payments.isError && (
        <div className="error-banner" role="alert">
          <IconAlert size={16} />
          <span>{payments.error.message}</span>
        </div>
      )}
      {payments.isLoading ? (
        <TableSkeleton rows={5} cols={7} />
      ) : (
        <div className="table-card">
          {(payments.data ?? []).length === 0 ? (
            <EmptyState
              icon={<IconWallet size={22} />}
              title="No payments recorded yet"
              description="Record a customer receipt or supplier payment above to see it here."
            />
          ) : (
            <div className="table-wrap">
              <table>
                <thead>
                  <tr>
                    <th>Date</th>
                    <th>Type</th>
                    <th>Party</th>
                    <th>Mode</th>
                    <th className="num">Amount</th>
                    <th className="num">Allocated</th>
                    <th className="num">Unallocated</th>
                    <th>Reference</th>
                  </tr>
                </thead>
                <tbody>
                  {payments.data?.map((payment) => (
                    <tr key={payment.id}>
                      <td className="mono">{payment.payment_date}</td>
                      <td>
                        <span
                          className={`status-pill ${payment.payment_type === 'payment_in' ? 'status-paid' : 'status-partial'}`}
                        >
                          {payment.payment_type === 'payment_in' ? 'Receipt' : 'Payment out'}
                        </span>
                      </td>
                      <td>{payment.party_name ?? 'Walk-in'}</td>
                      <td style={{ textTransform: 'uppercase' }}>{payment.payment_mode}</td>
                      <td className="num">
                        <strong>{formatMoney(payment.amount_minor)}</strong>
                      </td>
                      <td className="num">{formatMoney(payment.allocated_minor)}</td>
                      <td className="num">{formatMoney(payment.unallocated_minor)}</td>
                      <td className="mono">{payment.reference ?? <span className="muted">—</span>}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </div>
      )}
    </section>
  )
}
