import { useState } from 'react'
import type { FormEvent } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { SetupRequired } from '../components/SetupRequired'
import { LOCAL_TODAY, PAYMENT_MODES, api, formatMoney } from '../lib/api'
import type { Account, Expense } from '../types'

export function ExpensesPage({ enabled }: { enabled: boolean }) {
  const queryClient = useQueryClient()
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
    (account) => account.account_type === 'expense' && account.code !== '5000' && account.code !== '6000',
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
    onSuccess: () => {
      setAmount('')
      setDescription('')
      setIdempotencyKey('')
      queryClient.invalidateQueries({ queryKey: ['expenses'] })
      queryClient.invalidateQueries({ queryKey: ['report-summary'] })
      queryClient.invalidateQueries({ queryKey: ['trial-balance'] })
    },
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
      <h1>Expenses</h1>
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
          <label>
            Description
            <input
              value={description}
              onChange={(event) => {
                setDescription(event.target.value)
                resetKey()
              }}
              maxLength={500}
              required
            />
          </label>
        </div>
        {create.isError && <p className="error">{create.error.message}</p>}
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
          Record expense
        </button>
      </form>
      {expenses.isError && <p className="error">{expenses.error.message}</p>}
      <div className="table-wrap">
        <table>
          <thead>
            <tr>
              <th>Date</th>
              <th>Category</th>
              <th>Description</th>
              <th>Paid via</th>
              <th>Amount</th>
            </tr>
          </thead>
          <tbody>
            {expenses.data?.map((expense) => (
              <tr key={expense.id}>
                <td>{expense.expense_date}</td>
                <td>{expense.account_name}</td>
                <td>{expense.description}</td>
                <td>{expense.payment_mode}</td>
                <td>{formatMoney(expense.amount_minor)}</td>
              </tr>
            ))}
            {expenses.data?.length === 0 && (
              <tr>
                <td colSpan={5}>No expenses recorded.</td>
              </tr>
            )}
          </tbody>
        </table>
      </div>
    </section>
  )
}
