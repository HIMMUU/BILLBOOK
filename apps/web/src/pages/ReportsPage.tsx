import { useState } from 'react'
import { useMutation, useQuery } from '@tanstack/react-query'
import {
  IconAlert,
  IconCreditCard,
  IconDownload,
  IconReceipt,
  IconShoppingBag,
  IconTrendingUp,
  IconWallet,
} from '../components/Icons'
import { SetupRequired } from '../components/SetupRequired'
import { MetricGridSkeleton, TableSkeleton } from '../components/Skeleton'
import { useToast } from '../lib/useToast'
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
  const toast = useToast()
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
    onSuccess: (_data, register) => toast.success(`Downloaded GST ${register} register CSV.`),
    onError: (err: Error) => toast.error(err.message),
  })

  const salesSummaryExport = useMutation({
    mutationFn: (format: 'csv' | 'pdf') =>
      downloadFile(
        `/reports/sales-summary.${format}?${summaryQueryString}`,
        `${summaryBaseName}.${format}`,
      ),
    onSuccess: (_data, format) =>
      toast.success(`Downloaded ${summaryPeriod} summary ${format.toUpperCase()}.`),
    onError: (err: Error) => toast.error(err.message),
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
      <div className="page-header">
        <div className="page-header-copy">
          <h1>Reports &amp; GST</h1>
          <p className="page-subtitle">
            Branded monthly/yearly invoice summaries, P&amp;L, balance sheet, trial balance, and
            line-level GST registers.
          </p>
        </div>
      </div>

      {(summary.isError ||
        invoiceSummary.isError ||
        trialBalance.isError ||
        statements.isError) && (
        <div className="error-banner" role="alert">
          <IconAlert size={16} />
          <span>
            {summary.error?.message ||
              invoiceSummary.error?.message ||
              trialBalance.error?.message ||
              statements.error?.message}
          </span>
        </div>
      )}

      <section className="panel">
        <div className="panel-header">
          <div>
            <h2 style={{ marginBottom: 4 }}>Invoice Summary (Monthly / Yearly)</h2>
            <p className="muted" style={{ margin: 0 }}>
              Sequence No, Name, Invoice Date, Number, Amount, CGST, IGST, SGST, Total, Paid,
              Balance &amp; Status. PDF includes logo, GSTIN (if set), bank details, and stamp &amp;
              signature.
            </p>
          </div>
          <div className="inline-actions">
            <button
              className="primary"
              type="button"
              disabled={salesSummaryExport.isPending}
              onClick={() => salesSummaryExport.mutate('pdf')}
            >
              {salesSummaryExport.isPending && salesSummaryExport.variables === 'pdf' ? (
                <span className="btn-spinner" aria-hidden="true" />
              ) : (
                <IconDownload size={15} />
              )}
              Summary PDF
            </button>
            <button
              type="button"
              className="secondary-btn"
              disabled={salesSummaryExport.isPending}
              onClick={() => salesSummaryExport.mutate('csv')}
            >
              <IconDownload size={15} />
              Summary CSV
            </button>
          </div>
        </div>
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

        {invoiceSummary.isLoading ? (
          <TableSkeleton rows={4} cols={8} />
        ) : (
          <div className="table-wrap">
            <table>
              <thead>
                <tr>
                  <th>#</th>
                  <th>Name</th>
                  <th>Inv Date</th>
                  <th>Invoice #</th>
                  <th className="num">Amount</th>
                  <th className="num">CGST</th>
                  <th className="num">IGST</th>
                  <th className="num">SGST</th>
                  <th className="num">Total</th>
                  <th className="num">Paid</th>
                  <th className="num">Balance</th>
                  <th>Status</th>
                </tr>
              </thead>
              <tbody>
                {invoiceSummary.data?.rows.map((row) => (
                  <tr key={row.id}>
                    <td>{row.sequence}</td>
                    <td>{row.customer_name}</td>
                    <td className="mono">{row.invoice_date}</td>
                    <td className="mono">{row.invoice_number}</td>
                    <td className="num">{formatMoney(row.amount_minor)}</td>
                    <td className="num">{formatMoney(row.cgst_minor)}</td>
                    <td className="num">{formatMoney(row.igst_minor)}</td>
                    <td className="num">{formatMoney(row.sgst_minor)}</td>
                    <td className="num">
                      <strong>{formatMoney(row.total_minor)}</strong>
                    </td>
                    <td className="num">{formatMoney(row.paid_minor)}</td>
                    <td className="num">{formatMoney(row.balance_minor)}</td>
                    <td>
                      <span className={`status-pill status-${row.payment_status}`}>
                        {row.payment_status}
                      </span>
                    </td>
                  </tr>
                ))}
                {invoiceSummary.data && invoiceSummary.data.rows.length > 0 && (
                  <tr className="totals-tr">
                    <th colSpan={4}>TOTAL ({invoiceSummary.data.rows.length} invoice(s))</th>
                    <th className="num">{formatMoney(invoiceSummary.data.total_amount_minor)}</th>
                    <th className="num">{formatMoney(invoiceSummary.data.total_cgst_minor)}</th>
                    <th className="num">{formatMoney(invoiceSummary.data.total_igst_minor)}</th>
                    <th className="num">{formatMoney(invoiceSummary.data.total_sgst_minor)}</th>
                    <th className="num">{formatMoney(invoiceSummary.data.total_grand_minor)}</th>
                    <th className="num">{formatMoney(invoiceSummary.data.total_paid_minor)}</th>
                    <th className="num">{formatMoney(invoiceSummary.data.total_balance_minor)}</th>
                    <th></th>
                  </tr>
                )}
                {invoiceSummary.data?.rows.length === 0 && (
                  <tr>
                    <td colSpan={12} className="muted" style={{ textAlign: 'center', padding: 24 }}>
                      No finalized invoices in this period.
                    </td>
                  </tr>
                )}
              </tbody>
            </table>
          </div>
        )}
      </section>

      {summary.isLoading ? (
        <MetricGridSkeleton count={6} />
      ) : (
        summary.data && (
          <div className="metric-grid">
            <article className="metric-card">
              <div className="metric-card-top">
                <span>Sales this month</span>
                <span className="metric-icon">
                  <IconReceipt size={16} />
                </span>
              </div>
              <strong className="metric-value">
                {formatMoney(summary.data.sales_month_minor)}
              </strong>
            </article>
            <article className="metric-card">
              <div className="metric-card-top">
                <span>Purchases this month</span>
                <span className="metric-icon info">
                  <IconShoppingBag size={16} />
                </span>
              </div>
              <strong className="metric-value">
                {formatMoney(summary.data.purchases_month_minor)}
              </strong>
            </article>
            <article className="metric-card">
              <div className="metric-card-top">
                <span>Expenses this month</span>
                <span className="metric-icon warn">
                  <IconCreditCard size={16} />
                </span>
              </div>
              <strong className="metric-value">
                {formatMoney(summary.data.expenses_month_minor)}
              </strong>
            </article>
            <article className="metric-card">
              <div className="metric-card-top">
                <span>Payables</span>
                <span className="metric-icon warn">
                  <IconWallet size={16} />
                </span>
              </div>
              <strong className="metric-value">{formatMoney(summary.data.payables_minor)}</strong>
            </article>
            <article className="metric-card">
              <div className="metric-card-top">
                <span>GST output (month)</span>
                <span className="metric-icon">
                  <IconTrendingUp size={16} />
                </span>
              </div>
              <strong className="metric-value">
                {formatMoney(summary.data.output_tax_month_minor)}
              </strong>
            </article>
            <article className="metric-card">
              <div className="metric-card-top">
                <span>GST input (month)</span>
                <span className="metric-icon info">
                  <IconTrendingUp size={16} />
                </span>
              </div>
              <strong className="metric-value">
                {formatMoney(summary.data.input_tax_month_minor)}
              </strong>
            </article>
          </div>
        )
      )}

      <div className="panel">
        <div className="panel-header">
          <h2>Statement range &amp; GST registers</h2>
          <div className="inline-actions">
            <button
              className="secondary-btn"
              type="button"
              disabled={gstExport.isPending || !from || !to}
              onClick={() => gstExport.mutate('sales')}
            >
              <IconDownload size={15} /> GST Sales CSV
            </button>
            <button
              className="secondary-btn"
              type="button"
              disabled={gstExport.isPending || !from || !to}
              onClick={() => gstExport.mutate('purchases')}
            >
              <IconDownload size={15} /> GST Purchase CSV
            </button>
          </div>
        </div>
        <div className="report-controls">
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
      </div>

      <section className="panel">
        <h2>Profit and loss</h2>
        {statements.data?.uncosted_invoice_count ? (
          <div className="warning" role="status">
            <IconAlert size={16} />
            <span>
              {statements.data.uncosted_invoice_count} invoice(s) in this period have missing or
              zero unit cost, so reported profit may be overstated.
            </span>
          </div>
        ) : null}
        {statements.isLoading ? (
          <TableSkeleton rows={5} cols={3} />
        ) : (
          <div className="table-wrap">
            <table>
              <thead>
                <tr>
                  <th>Account</th>
                  <th>Type</th>
                  <th className="num">Amount</th>
                </tr>
              </thead>
              <tbody>
                {statements.data?.income.map((line) => (
                  <tr key={`income-${line.code}`}>
                    <td>{line.name}</td>
                    <td>Income</td>
                    <td className="num">{formatMoney(line.balance_minor)}</td>
                  </tr>
                ))}
                <tr className="totals-tr">
                  <th colSpan={2}>Total income</th>
                  <th className="num">
                    {statements.data ? formatMoney(statements.data.total_income_minor) : '--'}
                  </th>
                </tr>
                {statements.data?.expenses.map((line) => (
                  <tr key={`expense-${line.code}`}>
                    <td>{line.name}</td>
                    <td>Expense</td>
                    <td className="num">{formatMoney(line.balance_minor)}</td>
                  </tr>
                ))}
                <tr className="totals-tr">
                  <th colSpan={2}>Total expenses</th>
                  <th className="num">
                    {statements.data ? formatMoney(statements.data.total_expenses_minor) : '--'}
                  </th>
                </tr>
                <tr className="totals-tr">
                  <th colSpan={2}>Net profit</th>
                  <th className="num" style={{ color: 'var(--brand-700)', fontSize: 15 }}>
                    {statements.data ? formatMoney(statements.data.net_profit_minor) : '--'}
                  </th>
                </tr>
              </tbody>
            </table>
          </div>
        )}
      </section>

      <section className="panel">
        <h2>Balance sheet as of {asOf}</h2>
        {statements.data?.uncosted_invoice_count_as_of ? (
          <div className="warning" role="status">
            <IconAlert size={16} />
            <span>
              {statements.data.uncosted_invoice_count_as_of} historical invoice(s) have missing or
              zero unit cost. Inventory and retained earnings may be overstated.
            </span>
          </div>
        ) : null}
        {statements.data && statements.data.balance_difference_minor !== 0 && (
          <div className="warning" role="status">
            <IconAlert size={16} />
            <span>
              Assets do not equal liabilities plus equity. Difference:{' '}
              {formatMoney(statements.data.balance_difference_minor)}.
            </span>
          </div>
        )}
        {statements.isLoading ? (
          <TableSkeleton rows={5} cols={3} />
        ) : (
          <div className="table-wrap">
            <table>
              <thead>
                <tr>
                  <th>Section</th>
                  <th>Account</th>
                  <th className="num">Amount</th>
                </tr>
              </thead>
              <tbody>
                {statements.data?.assets.map((line) => (
                  <tr key={`asset-${line.code}`}>
                    <td>Asset</td>
                    <td>{line.name}</td>
                    <td className="num">{formatMoney(line.balance_minor)}</td>
                  </tr>
                ))}
                <tr className="totals-tr">
                  <th colSpan={2}>Total assets</th>
                  <th className="num">
                    {statements.data ? formatMoney(statements.data.total_assets_minor) : '--'}
                  </th>
                </tr>
                {statements.data?.liabilities.map((line) => (
                  <tr key={`liability-${line.code}`}>
                    <td>Liability</td>
                    <td>{line.name}</td>
                    <td className="num">{formatMoney(line.balance_minor)}</td>
                  </tr>
                ))}
                {statements.data?.equity.map((line) => (
                  <tr key={`equity-${line.code}`}>
                    <td>Equity</td>
                    <td>{line.name}</td>
                    <td className="num">{formatMoney(line.balance_minor)}</td>
                  </tr>
                ))}
                <tr>
                  <td>Equity</td>
                  <td>Retained earnings</td>
                  <td className="num">
                    {statements.data
                      ? formatMoney(statements.data.retained_earnings_minor)
                      : '--'}
                  </td>
                </tr>
                <tr className="totals-tr">
                  <th colSpan={2}>Total liabilities and equity</th>
                  <th className="num">
                    {statements.data
                      ? formatMoney(
                          statements.data.total_liabilities_minor +
                            statements.data.total_equity_minor,
                        )
                      : '--'}
                  </th>
                </tr>
                <tr className="totals-tr">
                  <th colSpan={2}>Balance difference</th>
                  <th className="num">
                    {statements.data
                      ? formatMoney(statements.data.balance_difference_minor)
                      : '--'}
                  </th>
                </tr>
              </tbody>
            </table>
          </div>
        )}
      </section>

      <section className="panel">
        <h2>Trial balance</h2>
        {trialBalance.isLoading ? (
          <TableSkeleton rows={6} cols={6} />
        ) : (
          <div className="table-wrap">
            <table>
              <thead>
                <tr>
                  <th>Code</th>
                  <th>Account</th>
                  <th>Type</th>
                  <th className="num">Debits</th>
                  <th className="num">Credits</th>
                  <th className="num">Balance</th>
                </tr>
              </thead>
              <tbody>
                {trialBalance.data?.map((row) => (
                  <tr key={row.account_id}>
                    <td className="mono">{row.code}</td>
                    <td>{row.name}</td>
                    <td style={{ textTransform: 'capitalize' }}>{row.account_type}</td>
                    <td className="num">{formatMoney(row.debit_minor)}</td>
                    <td className="num">{formatMoney(row.credit_minor)}</td>
                    <td className="num">{formatMoney(row.balance_minor)}</td>
                  </tr>
                ))}
                {trialBalance.data && (
                  <tr className="totals-tr">
                    <th colSpan={3}>Totals</th>
                    <th className="num">{formatMoney(totals.debits)}</th>
                    <th className="num">{formatMoney(totals.credits)}</th>
                    <th className="num">{formatMoney(totals.debits - totals.credits)}</th>
                  </tr>
                )}
              </tbody>
            </table>
          </div>
        )}
      </section>
    </section>
  )
}
