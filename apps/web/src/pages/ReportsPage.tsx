import { useState } from 'react'
import { useMutation, useQuery } from '@tanstack/react-query'
import { SetupRequired } from '../components/SetupRequired'
import { LOCAL_TODAY, api, formatMoney } from '../lib/api'
import type { FinancialStatements, ReportSummary, TrialBalanceRow } from '../types'

export function ReportsPage({ enabled }: { enabled: boolean }) {
  const [from, setFrom] = useState(`${LOCAL_TODAY.slice(0, 7)}-01`)
  const [to, setTo] = useState(LOCAL_TODAY)
  const [asOf, setAsOf] = useState(LOCAL_TODAY)

  const summary = useQuery({
    queryKey: ['report-summary'],
    queryFn: () => api<ReportSummary>('/reports/summary'),
    enabled,
  })
  const trialBalance = useQuery({
    queryKey: ['trial-balance'],
    queryFn: () => api<TrialBalanceRow[]>('/reports/trial-balance'),
    enabled,
  })
  const statements = useQuery({
    queryKey: ['financial-statements', from, to, asOf],
    queryFn: () =>
      api<FinancialStatements>(
        `/reports/financial-statements?from=${encodeURIComponent(from)}&to=${encodeURIComponent(to)}&as_of=${encodeURIComponent(asOf)}`,
      ),
    enabled: enabled && Boolean(from && to && asOf),
  })
  const gstExport = useMutation({
    mutationFn: async (register: 'sales' | 'purchases') => {
      const csv = await api<Blob>(
        `/reports/gst-register.csv?register=${register}&from=${encodeURIComponent(from)}&to=${encodeURIComponent(to)}`,
      )
      const url = URL.createObjectURL(csv)
      const link = document.createElement('a')
      link.href = url
      link.download = `gst-${register}-register.csv`
      document.body.appendChild(link)
      link.click()
      link.remove()
      window.setTimeout(() => URL.revokeObjectURL(url), 0)
    },
  })

  if (!enabled) return <SetupRequired />
  const totals = (trialBalance.data ?? []).reduce(
    (result, row) => ({
      debits: result.debits + row.debit_minor,
      credits: result.credits + row.credit_minor,
    }),
    { debits: 0, credits: 0 },
  )

  return (
    <section className="page">
      <h1>Financial reports</h1>
      {summary.isError && <p className="error">{summary.error.message}</p>}
      {trialBalance.isError && <p className="error">{trialBalance.error.message}</p>}
      {statements.isError && <p className="error">{statements.error.message}</p>}
      {gstExport.isError && <p className="error">{gstExport.error.message}</p>}
      <div className="panel report-controls">
        <label>
          From
          <input type="date" value={from} onChange={(event) => setFrom(event.target.value)} />
        </label>
        <label>
          To
          <input type="date" value={to} onChange={(event) => setTo(event.target.value)} />
        </label>
        <label>
          Balance sheet as of
          <input type="date" value={asOf} onChange={(event) => setAsOf(event.target.value)} />
        </label>
      </div>
      <div className="metric-grid">
        <article>
          <span>Sales this month</span>
          <strong>{summary.data ? formatMoney(summary.data.sales_month_minor) : '--'}</strong>
        </article>
        <article>
          <span>Purchases this month</span>
          <strong>{summary.data ? formatMoney(summary.data.purchases_month_minor) : '--'}</strong>
        </article>
        <article>
          <span>Expenses this month</span>
          <strong>{summary.data ? formatMoney(summary.data.expenses_month_minor) : '--'}</strong>
        </article>
        <article>
          <span>Payables</span>
          <strong>{summary.data ? formatMoney(summary.data.payables_minor) : '--'}</strong>
        </article>
        <article>
          <span>GST output this month</span>
          <strong>
            {summary.data ? formatMoney(summary.data.output_tax_month_minor) : '--'}
          </strong>
        </article>
        <article>
          <span>GST input this month</span>
          <strong>{summary.data ? formatMoney(summary.data.input_tax_month_minor) : '--'}</strong>
        </article>
      </div>
      <h2>Profit and loss</h2>
      {statements.data?.uncosted_invoice_count ? (
        <p className="warning" role="status">
          {statements.data.uncosted_invoice_count} invoice(s) in this period have missing or zero
          unit cost. Their cost of goods sold is zero or unknown, so reported profit may be
          overstated.
        </p>
      ) : null}
      <div className="table-wrap">
        <table>
          <thead>
            <tr>
              <th>Account</th>
              <th>Type</th>
              <th>Amount</th>
            </tr>
          </thead>
          <tbody>
            {statements.data?.income.map((line) => (
              <tr key={`income-${line.code}`}>
                <td>{line.name}</td>
                <td>Income</td>
                <td>{formatMoney(line.balance_minor)}</td>
              </tr>
            ))}
            <tr>
              <th>Total income</th>
              <th></th>
              <th>{statements.data ? formatMoney(statements.data.total_income_minor) : '--'}</th>
            </tr>
            {statements.data?.expenses.map((line) => (
              <tr key={`expense-${line.code}`}>
                <td>{line.name}</td>
                <td>Expense</td>
                <td>{formatMoney(line.balance_minor)}</td>
              </tr>
            ))}
            <tr>
              <th>Total expenses</th>
              <th></th>
              <th>
                {statements.data ? formatMoney(statements.data.total_expenses_minor) : '--'}
              </th>
            </tr>
            <tr>
              <th>Net profit</th>
              <th></th>
              <th>{statements.data ? formatMoney(statements.data.net_profit_minor) : '--'}</th>
            </tr>
          </tbody>
        </table>
      </div>
      <h2>Balance sheet as of {asOf}</h2>
      {statements.data?.uncosted_invoice_count_as_of ? (
        <p className="warning" role="status">
          {statements.data.uncosted_invoice_count_as_of} historical invoice(s) on or before this
          date have missing or zero unit cost. Inventory and retained earnings may be overstated.
        </p>
      ) : null}
      {statements.data && statements.data.balance_difference_minor !== 0 && (
        <p className="warning" role="status">
          Assets do not equal liabilities plus equity. Difference:{' '}
          {formatMoney(statements.data.balance_difference_minor)}.
        </p>
      )}
      <div className="table-wrap">
        <table>
          <thead>
            <tr>
              <th>Section</th>
              <th>Account</th>
              <th>Amount</th>
            </tr>
          </thead>
          <tbody>
            {statements.data?.assets.map((line) => (
              <tr key={`asset-${line.code}`}>
                <td>Asset</td>
                <td>{line.name}</td>
                <td>{formatMoney(line.balance_minor)}</td>
              </tr>
            ))}
            <tr>
              <th colSpan={2}>Total assets</th>
              <th>{statements.data ? formatMoney(statements.data.total_assets_minor) : '--'}</th>
            </tr>
            {statements.data?.liabilities.map((line) => (
              <tr key={`liability-${line.code}`}>
                <td>Liability</td>
                <td>{line.name}</td>
                <td>{formatMoney(line.balance_minor)}</td>
              </tr>
            ))}
            {statements.data?.equity.map((line) => (
              <tr key={`equity-${line.code}`}>
                <td>Equity</td>
                <td>{line.name}</td>
                <td>{formatMoney(line.balance_minor)}</td>
              </tr>
            ))}
            <tr>
              <td>Equity</td>
              <td>Retained earnings</td>
              <td>
                {statements.data ? formatMoney(statements.data.retained_earnings_minor) : '--'}
              </td>
            </tr>
            <tr>
              <th colSpan={2}>Total liabilities and equity</th>
              <th>
                {statements.data
                  ? formatMoney(
                      statements.data.total_liabilities_minor +
                        statements.data.total_equity_minor,
                    )
                  : '--'}
              </th>
            </tr>
            <tr>
              <th colSpan={2}>Balance difference</th>
              <th>
                {statements.data ? formatMoney(statements.data.balance_difference_minor) : '--'}
              </th>
            </tr>
          </tbody>
        </table>
      </div>
      <h2>GST registers</h2>
      <p>
        These internal CSV registers show aggregate tax only; they do not split CGST, SGST, IGST,
        or cess and are not filing-ready returns.
      </p>
      <div className="inline-form">
        <button
          disabled={gstExport.isPending || !from || !to}
          onClick={() => gstExport.mutate('sales')}
        >
          Download sales register CSV
        </button>
        <button
          disabled={gstExport.isPending || !from || !to}
          onClick={() => gstExport.mutate('purchases')}
        >
          Download purchase register CSV
        </button>
      </div>
      <h2>Trial balance</h2>
      <div className="table-wrap">
        <table>
          <thead>
            <tr>
              <th>Code</th>
              <th>Account</th>
              <th>Type</th>
              <th>Debits</th>
              <th>Credits</th>
              <th>Balance</th>
            </tr>
          </thead>
          <tbody>
            {trialBalance.data?.map((row) => (
              <tr key={row.account_id}>
                <td>{row.code}</td>
                <td>{row.name}</td>
                <td>{row.account_type}</td>
                <td>{formatMoney(row.debit_minor)}</td>
                <td>{formatMoney(row.credit_minor)}</td>
                <td>{formatMoney(row.balance_minor)}</td>
              </tr>
            ))}
            {trialBalance.data && (
              <tr>
                <th colSpan={3}>Totals</th>
                <th>{formatMoney(totals.debits)}</th>
                <th>{formatMoney(totals.credits)}</th>
                <th>{formatMoney(totals.debits - totals.credits)}</th>
              </tr>
            )}
          </tbody>
        </table>
      </div>
    </section>
  )
}
