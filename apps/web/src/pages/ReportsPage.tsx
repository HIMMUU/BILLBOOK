import { useState } from 'react'
import { useMutation, useQuery } from '@tanstack/react-query'
import { SetupRequired } from '../components/SetupRequired'
import { LOCAL_TODAY, api, downloadFile, formatMoney } from '../lib/api'
import type {
  FinancialStatements,
  ReportSummary,
  SalesSummaryReport,
  TrialBalanceRow,
} from '../types'

const MONTHS = [
  { value: 1, label: 'January' },
  { value: 2, label: 'February' },
  { value: 3, label: 'March' },
  { value: 4, label: 'April' },
  { value: 5, label: 'May' },
  { value: 6, label: 'June' },
  { value: 7, label: 'July' },
  { value: 8, label: 'August' },
  { value: 9, label: 'September' },
  { value: 10, label: 'October' },
  { value: 11, label: 'November' },
  { value: 12, label: 'December' },
] as const

export function ReportsPage({ enabled }: { enabled: boolean }) {
  const [from, setFrom] = useState(`${LOCAL_TODAY.slice(0, 7)}-01`)
  const [to, setTo] = useState(LOCAL_TODAY)
  const [asOf, setAsOf] = useState(LOCAL_TODAY)
  const [summaryPeriod, setSummaryPeriod] = useState<'monthly' | 'yearly'>('monthly')
  const [summaryYear, setSummaryYear] = useState(Number(LOCAL_TODAY.slice(0, 4)))
  const [summaryMonth, setSummaryMonth] = useState(Number(LOCAL_TODAY.slice(5, 7)))

  const monthParam = summaryPeriod === 'monthly' ? `&month=${summaryMonth}` : ''
  const summaryQueryString = `period=${summaryPeriod}&year=${summaryYear}${monthParam}`
  const summaryBaseName =
    summaryPeriod === 'monthly'
      ? `invoice-summary-${summaryYear}-${String(summaryMonth).padStart(2, '0')}`
      : `invoice-summary-${summaryYear}`

  const summary = useQuery({
    queryKey: ['report-summary'],
    queryFn: () => api<ReportSummary>('/reports/summary'),
    enabled,
  })
  const invoiceSummary = useQuery({
    queryKey: ['sales-summary', summaryPeriod, summaryYear, summaryMonth],
    queryFn: () => api<SalesSummaryReport>(`/reports/sales-summary?${summaryQueryString}`),
    enabled: enabled && summaryYear >= 2000 && summaryYear <= 2100,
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
    mutationFn: (register: 'sales' | 'purchases') =>
      downloadFile(
        `/reports/gst-register.csv?register=${register}&from=${encodeURIComponent(from)}&to=${encodeURIComponent(to)}`,
        `gst-${register}-register.csv`,
      ),
  })

  const salesSummaryExport = useMutation({
    mutationFn: (format: 'csv' | 'pdf') =>
      downloadFile(
        `/reports/sales-summary.${format}?${summaryQueryString}`,
        `${summaryBaseName}.${format}`,
      ),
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
      {invoiceSummary.isError && <p className="error">{invoiceSummary.error.message}</p>}
      {trialBalance.isError && <p className="error">{trialBalance.error.message}</p>}
      {statements.isError && <p className="error">{statements.error.message}</p>}
      {gstExport.isError && <p className="error">{gstExport.error.message}</p>}
      {salesSummaryExport.isError && <p className="error">{salesSummaryExport.error.message}</p>}

      <section className="panel">
        <h2>Invoice Summary (Monthly / Yearly — PDF with Stamp &amp; Signature + CSV)</h2>
        <p className="muted">
          Includes Sequence No, Name, Invoice Date, Invoice Number, Amount, CGST, IGST, SGST,
          Total Amount, Paid, Balance, and Status. PDF includes your logo, GSTIN (if provided),
          bank details, and stamp &amp; signature.
        </p>
        <div className="form-grid">
          <label>
            Period
            <select
              value={summaryPeriod}
              onChange={(event) =>
                setSummaryPeriod(event.target.value === 'yearly' ? 'yearly' : 'monthly')
              }
            >
              <option value="monthly">Monthly summary</option>
              <option value="yearly">Yearly summary</option>
            </select>
          </label>
          <label>
            Year
            <input
              type="number"
              min="2000"
              max="2100"
              value={summaryYear}
              onChange={(event) => setSummaryYear(Number(event.target.value))}
            />
          </label>
          {summaryPeriod === 'monthly' && (
            <label>
              Month
              <select
                value={summaryMonth}
                onChange={(event) => setSummaryMonth(Number(event.target.value))}
              >
                {MONTHS.map((m) => (
                  <option key={m.value} value={m.value}>
                    {m.label}
                  </option>
                ))}
              </select>
            </label>
          )}
        </div>
        <div className="inline-actions" style={{ marginBottom: 16 }}>
          <button
            className="primary"
            type="button"
            disabled={salesSummaryExport.isPending}
            onClick={() => salesSummaryExport.mutate('pdf')}
          >
            Download {summaryPeriod} summary PDF
          </button>
          <button
            type="button"
            className="secondary-btn"
            disabled={salesSummaryExport.isPending}
            onClick={() => salesSummaryExport.mutate('csv')}
          >
            Download {summaryPeriod} summary CSV
          </button>
        </div>

        <div className="table-wrap">
          <table>
            <thead>
              <tr>
                <th>#</th>
                <th>Name</th>
                <th>Inv Date</th>
                <th>Invoice #</th>
                <th>Amount</th>
                <th>CGST</th>
                <th>IGST</th>
                <th>SGST</th>
                <th>Total</th>
                <th>Paid</th>
                <th>Balance</th>
                <th>Status</th>
              </tr>
            </thead>
            <tbody>
              {invoiceSummary.data?.rows.map((row) => (
                <tr key={row.id}>
                  <td>{row.sequence}</td>
                  <td>{row.customer_name}</td>
                  <td>{row.invoice_date}</td>
                  <td>{row.invoice_number}</td>
                  <td>{formatMoney(row.amount_minor)}</td>
                  <td>{formatMoney(row.cgst_minor)}</td>
                  <td>{formatMoney(row.igst_minor)}</td>
                  <td>{formatMoney(row.sgst_minor)}</td>
                  <td>{formatMoney(row.total_minor)}</td>
                  <td>{formatMoney(row.paid_minor)}</td>
                  <td>{formatMoney(row.balance_minor)}</td>
                  <td>
                    <span className={`status-pill status-${row.payment_status}`}>
                      {row.payment_status}
                    </span>
                  </td>
                </tr>
              ))}
              {invoiceSummary.data && invoiceSummary.data.rows.length > 0 && (
                <tr>
                  <th colSpan={4}>TOTAL ({invoiceSummary.data.rows.length} invoice(s))</th>
                  <th>{formatMoney(invoiceSummary.data.total_amount_minor)}</th>
                  <th>{formatMoney(invoiceSummary.data.total_cgst_minor)}</th>
                  <th>{formatMoney(invoiceSummary.data.total_igst_minor)}</th>
                  <th>{formatMoney(invoiceSummary.data.total_sgst_minor)}</th>
                  <th>{formatMoney(invoiceSummary.data.total_grand_minor)}</th>
                  <th>{formatMoney(invoiceSummary.data.total_paid_minor)}</th>
                  <th>{formatMoney(invoiceSummary.data.total_balance_minor)}</th>
                  <th></th>
                </tr>
              )}
              {invoiceSummary.data?.rows.length === 0 && (
                <tr>
                  <td colSpan={12}>No finalized invoices in this period.</td>
                </tr>
              )}
            </tbody>
          </table>
        </div>
      </section>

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
      <h2>GST registers (line-level)</h2>
      <p>Exports item-level sales and purchase registers with CGST, SGST, and IGST splits.</p>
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
