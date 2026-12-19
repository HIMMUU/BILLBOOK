import { useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { SetupRequired } from '../components/SetupRequired'
import { api, formatMoney } from '../lib/api'
import type { Transaction } from '../types'

export function TransactionsPage({ enabled }: { enabled: boolean }) {
  const [search, setSearch] = useState('')
  const [documentType, setDocumentType] = useState('')
  const [paymentStatus, setPaymentStatus] = useState('')

  const params = new URLSearchParams()
  if (search.trim()) params.set('q', search.trim())
  if (documentType) params.set('document_type', documentType)
  if (paymentStatus) params.set('payment_status', paymentStatus)
  const queryString = params.toString()

  const transactions = useQuery({
    queryKey: ['transactions', queryString],
    queryFn: () =>
      api<Transaction[]>(queryString ? `/transactions?${queryString}` : '/transactions'),
    enabled,
  })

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
            <option value="purchase">Purchase bill</option>
            <option value="sales_return">Sales credit note</option>
            <option value="purchase_return">Purchase return</option>
          </select>
        </label>
        <label>
          Payment status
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
          </select>
        </label>
      </div>
      {transactions.isError && <p className="error">{transactions.error.message}</p>}
      <div className="table-wrap">
        <table>
          <thead>
            <tr>
              <th>Document</th>
              <th>Date</th>
              <th>Party</th>
              <th>Total</th>
              <th>Paid</th>
              <th>Returned</th>
              <th>Payment status</th>
            </tr>
          </thead>
          <tbody>
            {transactions.data?.map((transaction) => (
              <tr key={transaction.id}>
                <td>{transaction.document_number ?? transaction.document_type}</td>
                <td>{transaction.transaction_date}</td>
                <td>{transaction.party_name ?? 'Walk-in'}</td>
                <td>{formatMoney(transaction.grand_total_minor)}</td>
                <td>{formatMoney(transaction.amount_paid_minor)}</td>
                <td>{formatMoney(transaction.amount_returned_minor)}</td>
                <td>
                  <span className={`status-pill status-${transaction.payment_status}`}>
                    {transaction.payment_status}
                  </span>
                </td>
              </tr>
            ))}
            {transactions.data?.length === 0 && (
              <tr>
                <td colSpan={7}>No transactions match these filters.</td>
              </tr>
            )}
          </tbody>
        </table>
      </div>
    </section>
  )
}
