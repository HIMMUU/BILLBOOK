import { useState } from 'react'
import type { FormEvent } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { EmptyState } from '../components/EmptyState'
import { IconAlert, IconCreditCard } from '../components/Icons'
import { SetupRequired } from '../components/SetupRequired'
import { TableSkeleton } from '../components/Skeleton'
import { useToast } from '../lib/useToast'
import { LOCAL_TODAY, PAYMENT_MODES, api, formatMoney } from '../lib/api'
import type { Account, Expense } from '../types'

export function ExpensesPage({ enabled }: { enabled: boolean }) {
  const queryClient = useQueryClient()
  const toast = useToast()
  const [accountId, setAccountId] = useState('')
  const [amount, setAmount] = useState('')
  const [description, setDescription] = useState('')
  const [paymentMode, setPaymentMode] = useState('cash')
  const [idempotencyKey, setIdempotencyKey] = useState('')

  const accounts = useQuery({
    queryKey: ['accounts'],
    queryFn: () => api<Account[]>('/accounts'),
    enabled,
  })
  const expenses = useQuery({
    queryKey: ['expenses'],
    queryFn: () => api<Expense[]>('/expenses'),
    enabled,
  })
  const categories = (accounts.data ?? []).filter(
    (account) =>
      account.account_type === 'expense' && account.code !== '5000' && account.code !== '6000',
  )
  const amountMinor = Math.round(Number(amount) * 100)

  const create = useMutation({
    mutationFn: (requestKey: string) =>
      api<Expense>('/expenses', {
        method: 'POST',
        headers: { 'Idempotency-Key': requestKey },
        body: JSON.stringify({
          account_id: accountId,
          amount_minor: amountMinor,
          expense_date: LOCAL_TODAY,
          payment_mode: paymentMode,
          description,
          reference: null,
        }),
      }),
    onSuccess: (exp) => {
      setAmount('')
      setDescription('')
      setIdempotencyKey('')
      queryClient.invalidateQueries({ queryKey: ['expenses'] })
      queryClient.invalidateQueries({ queryKey: ['report-summary'] })
      queryClient.invalidateQueries({ queryKey: ['trial-balance'] })
      toast.success(`Recorded expense: ${formatMoney(exp.amount_minor)}.`)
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
          <h1>Expenses</h1>
          <p className="page-subtitle">
            Track rent, salaries, utilities, and operating expenses straight into your ledger.
          </p>
        </div>
      </div>

      <form className="panel" onSubmit={submit}>
        <div className="form-grid">
          <label>
            Category
            <select
              value={accountId}
              onChange={(event) => {
                setAccountId(event.target.value)
                resetKey()
              }}
              required
            >
              <option value="">Select category</option>
              {categories.map((account) => (
                <option key={account.id} value={account.id}>
                  {account.name}
                </option>
              ))}
            </select>
          </label>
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
            Paid via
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
        <label className="full-width-field">
          Description
          <input
            placeholder="e.g. Office rent for December"
            value={description}
            onChange={(event) => {
              setDescription(event.target.value)
              resetKey()
            }}
            maxLength={500}
            required
          />
        </label>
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
            !accountId ||
            !Number.isFinite(amountMinor) ||
            amountMinor <= 0 ||
            !description.trim()
          }
        >
          {create.isPending ? (
            <span className="btn-spinner" aria-hidden="true" />
          ) : (
            <IconCreditCard size={16} />
          )}
          Record expense
        </button>
      </form>

      {expenses.isError && (
        <div className="error-banner" role="alert">
          <IconAlert size={16} />
          <span>{expenses.error.message}</span>
        </div>
      )}

      {expenses.isLoading ? (
        <TableSkeleton rows={5} cols={5} />
      ) : (
        <div className="table-card">
          {(expenses.data ?? []).length === 0 ? (
            <EmptyState
              icon={<IconCreditCard size={22} />}
              title="No expenses recorded"
              description="Log your first business expense above so your Profit & Loss stays accurate."
            />
          ) : (
            <div className="table-wrap">
              <table>
                <thead>
                  <tr>
                    <th>Date</th>
                    <th>Category</th>
                    <th>Description</th>
                    <th>Paid via</th>
                    <th className="num">Amount</th>
                  </tr>
                </thead>
                <tbody>
                  {expenses.data?.map((expense) => (
                    <tr key={expense.id}>
                      <td className="mono">{expense.expense_date}</td>
                      <td>
                        <span className="status-pill status-partial">{expense.account_name}</span>
                      </td>
                      <td>{expense.description}</td>
                      <td style={{ textTransform: 'uppercase' }}>{expense.payment_mode}</td>
                      <td className="num">
                        <strong>{formatMoney(expense.amount_minor)}</strong>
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
  )
}
