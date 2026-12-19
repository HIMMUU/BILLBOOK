import { useEffect, useState } from 'react'
import type { FormEvent } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import './App.css'

const API_URL = import.meta.env.VITE_API_URL ?? 'http://localhost:3000/api/v1'
const LOCAL_TODAY = new Date(Date.now() - new Date().getTimezoneOffset() * 60_000).toISOString().slice(0, 10)

type Business = { id: string; name: string; gstin: string | null; pan: string | null; state_code: string | null }
type Party = { id: string; name: string; phone: string | null; email: string | null; gstin: string | null; party_type: string }
type PartyLedgerEntry = { id: string; entry_date: string; entry_type: string; description: string | null; debit_minor: number; credit_minor: number; balance_minor: number }
type Item = { id: string; name: string; item_code: string | null; barcode: string | null; hsn_sac: string | null; unit: string; sale_price_minor: number; purchase_price_minor: number; tax_rate_basis_points: number }
type Account = { id: string; code: string; name: string; account_type: string }
type StockSummary = { item_id: string; name: string; item_code: string | null; unit: string; on_hand_quantity_minor: number; low_stock_quantity_minor: number; is_low_stock: boolean }
type AuthResponse = { access_token: string; refresh_token: string; expires_in: number }
type Transaction = { id: string; party_id: string | null; document_type: string; document_number: string | null; transaction_date: string; party_name: string | null; grand_total_minor: number; amount_paid_minor: number; amount_returned_minor: number; status: string; payment_status: string }
type PaymentResponse = { id: string; amount_minor: number; payment_type: string; payment_mode: string; allocated_minor: number; unallocated_minor: number }
type Invoice = { id: string; document_number: string | null; status: string; subtotal_minor: number; tax_minor: number; grand_total_minor: number }
type PurchaseReturnableLine = { source_line_id: string; item_id: string; item_name: string; source_quantity_minor: number; returned_quantity_minor: number; remaining_quantity_minor: number; unit: string; unit_price_minor: number; tax_rate_basis_points: number; source_discount_minor: number; returned_discount_minor: number; source_subtotal_minor: number; returned_subtotal_minor: number; source_tax_minor: number; returned_tax_minor: number; source_total_minor: number; returned_total_minor: number }
type Expense = { id: string; account_id: string; account_name: string; amount_minor: number; expense_date: string; payment_mode: string; description: string }
type ReportSummary = { sales_today_minor: number; sales_month_minor: number; purchases_month_minor: number; expenses_month_minor: number; receivables_minor: number; payables_minor: number; output_tax_month_minor: number; input_tax_month_minor: number; low_stock_items: number }
type TrialBalanceRow = { account_id: string; code: string; name: string; account_type: string; debit_minor: number; credit_minor: number; balance_minor: number }
type StatementLine = { code: string; name: string; balance_minor: number }
type FinancialStatements = {
  from: string; to: string; as_of: string
  income: StatementLine[]; expenses: StatementLine[]
  total_income_minor: number; total_expenses_minor: number; net_profit_minor: number
  assets: StatementLine[]; liabilities: StatementLine[]; equity: StatementLine[]
  retained_earnings_minor: number; total_assets_minor: number
  total_liabilities_minor: number; total_equity_minor: number
  balance_difference_minor: number; uncosted_invoice_count: number
  uncosted_invoice_count_as_of: number
}

class SessionExpiredError extends Error {}

let refreshInFlight: Promise<string> | null = null

async function refreshAccessToken(): Promise<string> {
  if (!refreshInFlight) {
    refreshInFlight = (async () => {
      const refreshToken = localStorage.getItem('billbook-refresh-token')
      if (!refreshToken) throw new SessionExpiredError('Session expired. Please sign in again.')
      const response = await fetch(`${API_URL}/auth/refresh`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ refresh_token: refreshToken }),
      })
      if (response.status === 401) {
        throw new SessionExpiredError('Session expired. Please sign in again.')
      }
      if (!response.ok) throw new Error('Could not refresh the session. Please retry.')
      const auth = await response.json() as AuthResponse
      localStorage.setItem('billbook-access-token', auth.access_token)
      localStorage.setItem('billbook-refresh-token', auth.refresh_token)
      return auth.access_token
    })()
  }
  try {
    return await refreshInFlight
  } finally {
    refreshInFlight = null
  }
}

async function api<T>(path: string, init?: RequestInit): Promise<T> {
  if (!navigator.onLine) {
    throw new Error('You are offline. This change has not been saved.')
  }
  const url = `${API_URL}${path}`
  const request = (accessToken: string | null) => {
    const headers = new Headers(init?.headers)
    headers.set('Content-Type', 'application/json')
    const businessId = localStorage.getItem('billbook-business-id')
    if (businessId) headers.set('X-Business-ID', businessId)
    if (accessToken) headers.set('Authorization', `Bearer ${accessToken}`)
    return fetch(url, { ...init, headers })
  }
  let response = await request(localStorage.getItem('billbook-access-token'))
  if (response.status === 401 && !path.startsWith('/auth/')) {
    try {
      response = await request(await refreshAccessToken())
    } catch (error) {
      if (error instanceof SessionExpiredError) {
        localStorage.removeItem('billbook-access-token')
        localStorage.removeItem('billbook-refresh-token')
        window.dispatchEvent(new Event('billbook:auth-expired'))
      }
      throw error
    }
    if (response.status === 401) {
      localStorage.removeItem('billbook-access-token')
      localStorage.removeItem('billbook-refresh-token')
      window.dispatchEvent(new Event('billbook:auth-expired'))
      throw new SessionExpiredError('Session expired. Please sign in again.')
    }
  }
  if (!response.ok) {
    const body = await response.json().catch(() => ({ error: 'Request failed' }))
    throw new Error(body.error ?? 'Request failed')
  }
  if (response.headers.get('content-type')?.includes('text/csv')) {
    return await response.blob() as T
  }
  return response.json()
}

function App() {
  const queryClient = useQueryClient()
  const [tab, setTab] = useState<'dashboard' | 'parties' | 'items' | 'inventory' | 'sales' | 'purchases' | 'returns' | 'sales-returns' | 'expenses' | 'reports' | 'transactions' | 'payments'>('dashboard')
  const [businessId, setBusinessId] = useState(localStorage.getItem('billbook-business-id') ?? '')
  const [accessToken, setAccessToken] = useState(localStorage.getItem('billbook-access-token') ?? '')
  const [sessionExpired, setSessionExpired] = useState(false)
  const [isOnline, setIsOnline] = useState(navigator.onLine)

  useEffect(() => {
    const handleExpiredSession = () => {
      queryClient.clear()
      setSessionExpired(true)
      setAccessToken('')
    }
    window.addEventListener('billbook:auth-expired', handleExpiredSession)
    return () => window.removeEventListener('billbook:auth-expired', handleExpiredSession)
  }, [queryClient])

  useEffect(() => {
    const updateOnlineStatus = () => setIsOnline(navigator.onLine)
    window.addEventListener('online', updateOnlineStatus)
    window.addEventListener('offline', updateOnlineStatus)
    return () => {
      window.removeEventListener('online', updateOnlineStatus)
      window.removeEventListener('offline', updateOnlineStatus)
    }
  }, [])

  const health = useQuery({
    queryKey: ['health'],
    queryFn: () => api<{ status: string; service: string }>('/health'),
  })

  if (!accessToken) {
    return (
      <AuthScreen
        sessionExpired={sessionExpired}
        onAuthenticated={(auth) => {
          localStorage.setItem('billbook-access-token', auth.access_token)
          localStorage.setItem('billbook-refresh-token', auth.refresh_token)
          setSessionExpired(false)
          setAccessToken(auth.access_token)
        }}
      />
    )
  }

  return (
    <div className="app-shell">
      <aside>
        <div className="brand">BillBook</div>
        <nav aria-label="Primary navigation">
          <button className={tab === 'dashboard' ? 'active' : ''} onClick={() => setTab('dashboard')}>Dashboard</button>
          <button className={tab === 'parties' ? 'active' : ''} onClick={() => setTab('parties')}>Parties</button>
          <button className={tab === 'items' ? 'active' : ''} onClick={() => setTab('items')}>Items</button>
          <button className={tab === 'inventory' ? 'active' : ''} onClick={() => setTab('inventory')}>Inventory</button>
          <button className={tab === 'sales' ? 'active' : ''} onClick={() => setTab('sales')}>Sales</button>
          <button className={tab === 'purchases' ? 'active' : ''} onClick={() => setTab('purchases')}>Purchases</button>
          <button className={tab === 'returns' ? 'active' : ''} onClick={() => setTab('returns')}>Purchase returns</button>
          <button className={tab === 'sales-returns' ? 'active' : ''} onClick={() => setTab('sales-returns')}>Sales returns</button>
          <button className={tab === 'expenses' ? 'active' : ''} onClick={() => setTab('expenses')}>Expenses</button>
          <button className={tab === 'reports' ? 'active' : ''} onClick={() => setTab('reports')}>Reports</button>
          <button className={tab === 'transactions' ? 'active' : ''} onClick={() => setTab('transactions')}>Transactions</button>
          <button className={tab === 'payments' ? 'active' : ''} onClick={() => setTab('payments')}>Payments</button>
        </nav>
      </aside>
      <main>
        {!isOnline && (
          <p className="offline-banner" role="status">
            You are offline. BillBook does not queue financial changes; unsent changes are not saved.
          </p>
        )}
        <header className="topbar">
          <span>{health.data ? `${health.data.service}: ${health.data.status}` : 'Connecting...'}</span>
          {businessId && <span className="business-id">Business connected</span>}
        </header>
        {tab === 'dashboard' && <Dashboard enabled={Boolean(businessId)} onBusinessCreated={(id) => { localStorage.setItem('billbook-business-id', id); setBusinessId(id) }} />}
        {tab === 'parties' && <Parties enabled={Boolean(businessId)} />}
        {tab === 'items' && <Items enabled={Boolean(businessId)} />}
        {tab === 'inventory' && <Inventory enabled={Boolean(businessId)} />}
        {tab === 'sales' && <Sales enabled={Boolean(businessId)} />}
        {tab === 'purchases' && <Purchases enabled={Boolean(businessId)} />}
        {tab === 'returns' && <DocumentReturns enabled={Boolean(businessId)} kind="purchase" />}
        {tab === 'sales-returns' && <DocumentReturns enabled={Boolean(businessId)} kind="sales" />}
        {tab === 'expenses' && <Expenses enabled={Boolean(businessId)} />}
        {tab === 'reports' && <Reports enabled={Boolean(businessId)} />}
        {tab === 'transactions' && <Transactions enabled={Boolean(businessId)} />}
        {tab === 'payments' && <Payments enabled={Boolean(businessId)} />}
      </main>
    </div>
  )
}

function Dashboard({ enabled, onBusinessCreated }: { enabled: boolean; onBusinessCreated: (id: string) => void }) {
  const summary = useQuery({
    queryKey: ['report-summary'],
    queryFn: () => api<ReportSummary>('/reports/summary'),
    enabled,
  })
  const [name, setName] = useState('')
  const [gstin, setGstin] = useState('')
  const [stateCode, setStateCode] = useState('')
  const create = useMutation({
    mutationFn: () => api<Business>('/businesses', {
      method: 'POST',
      body: JSON.stringify({ name, gstin: gstin || null, pan: null, state_code: stateCode || null }),
    }),
    onSuccess: (business) => onBusinessCreated(business.id),
  })
  const submit = (event: FormEvent) => {
    event.preventDefault()
    create.mutate()
  }
  return (
    <section className="page">
      <h1>Retail dashboard</h1>
      <div className="metric-grid">
        <article><span>Today's sales</span><strong>{summary.data ? formatMoney(summary.data.sales_today_minor) : '--'}</strong></article>
        <article><span>Receivables</span><strong>{summary.data ? formatMoney(summary.data.receivables_minor) : '--'}</strong></article>
        <article><span>Low stock</span><strong>{summary.data ? summary.data.low_stock_items : '--'}</strong></article>
      </div>
      {summary.isError && <p className="error">{summary.error.message}</p>}
      <form className="panel" onSubmit={submit}>
        <h2>Create or connect a business</h2>
        <div className="form-grid">
          <label>Business name<input value={name} onChange={(event) => setName(event.target.value)} required /></label>
          <label>GSTIN<input value={gstin} onChange={(event) => setGstin(event.target.value)} /></label>
          <label>State code<input value={stateCode} onChange={(event) => setStateCode(event.target.value)} maxLength={2} /></label>
        </div>
        {create.isError && <p className="error">{create.error.message}</p>}
        <button className="primary" type="submit" disabled={create.isPending}>Create business</button>
      </form>
    </section>
  )
}

function Parties({ enabled }: { enabled: boolean }) {
  const queryClient = useQueryClient()
  const [name, setName] = useState('')
  const [phone, setPhone] = useState('')
  const [partyType, setPartyType] = useState('customer')
  const [statementParty, setStatementParty] = useState<Party | null>(null)
  const parties = useQuery({
    queryKey: ['parties'],
    queryFn: () => api<Party[]>('/parties'),
    enabled,
  })
  const create = useMutation({
    mutationFn: () => api<Party>('/parties', {
      method: 'POST',
      body: JSON.stringify({ name, phone: phone || null, email: null, gstin: null, party_type: partyType }),
    }),
    onSuccess: () => {
      setName('')
      setPhone('')
      setPartyType('customer')
      queryClient.invalidateQueries({ queryKey: ['parties'] })
    },
  })
  if (!enabled) return <SetupRequired />
  return (
    <section className="page">
      <h1>Parties</h1>
      <form className="panel inline-form" onSubmit={(event) => { event.preventDefault(); create.mutate() }}>
        <input aria-label="Party name" placeholder="Customer or supplier name" value={name} onChange={(event) => setName(event.target.value)} required />
        <input aria-label="Phone" placeholder="Phone" value={phone} onChange={(event) => setPhone(event.target.value)} />
        <select aria-label="Party type" value={partyType} onChange={(event) => setPartyType(event.target.value)}>
          <option value="customer">Customer</option><option value="supplier">Supplier</option><option value="both">Both</option>
        </select>
        <button className="primary" disabled={create.isPending}>Add party</button>
      </form>
      {create.isError && <p className="error">{create.error.message}</p>}
      <div className="table-wrap">
        <table><thead><tr><th>Name</th><th>Phone</th><th>Type</th><th></th></tr></thead>
          <tbody>{parties.data?.map((party) => <tr key={party.id}><td>{party.name}</td><td>{party.phone ?? '-'}</td><td>{party.party_type}</td><td><button className="text-button" type="button" onClick={() => setStatementParty(party)}>Statement</button></td></tr>)}</tbody>
        </table>
      </div>
      {statementParty && <PartyStatement party={statementParty} onClose={() => setStatementParty(null)} />}
    </section>
  )
}

function PartyStatement({ party, onClose }: { party: Party; onClose: () => void }) {
  const ledger = useQuery({
    queryKey: ['party-ledger', party.id],
    queryFn: () => api<PartyLedgerEntry[]>(`/parties/${party.id}/ledger`),
  })
  return (
    <section className="panel">
      <div className="statement-heading">
        <h2>{party.name} statement</h2>
        <button className="text-button" type="button" onClick={onClose}>Close</button>
      </div>
      {ledger.isError && <p className="error">{ledger.error.message}</p>}
      <div className="table-wrap">
        <table>
          <thead><tr><th>Date</th><th>Type</th><th>Description</th><th>Debit</th><th>Credit</th><th>Balance</th></tr></thead>
          <tbody>
            {ledger.data?.map((entry) => (
              <tr key={entry.id}>
                <td>{entry.entry_date}</td><td>{entry.entry_type}</td><td>{entry.description ?? '-'}</td>
                <td>{formatMoney(entry.debit_minor)}</td><td>{formatMoney(entry.credit_minor)}</td><td>{formatMoney(entry.balance_minor)}</td>
              </tr>
            ))}
            {ledger.data?.length === 0 && <tr><td colSpan={6}>No ledger entries for this party.</td></tr>}
          </tbody>
        </table>
      </div>
    </section>
  )
}

function Items({ enabled }: { enabled: boolean }) {
  const queryClient = useQueryClient()
  const [name, setName] = useState('')
  const [price, setPrice] = useState('')
  const [purchasePrice, setPurchasePrice] = useState('')
  const [taxRate, setTaxRate] = useState('0')
  const [lowStock, setLowStock] = useState('0')
  const items = useQuery({
    queryKey: ['items'],
    queryFn: () => api<Item[]>('/items'),
    enabled,
  })
  const create = useMutation({
    mutationFn: () => api<Item>('/items', {
      method: 'POST',
      body: JSON.stringify({
        name,
        item_code: null,
        barcode: null,
        hsn_sac: null,
        unit: 'pcs',
        sale_price_minor: Math.round(Number(price) * 100),
        purchase_price_minor: Math.round(Number(purchasePrice || '0') * 100),
        tax_rate_basis_points: Math.round(Number(taxRate) * 100),
        low_stock_quantity_minor: Math.round(Number(lowStock) * 1000),
      }),
    }),
    onSuccess: () => {
      setName('')
      setPrice('')
      setPurchasePrice('')
      setTaxRate('0')
      setLowStock('0')
      queryClient.invalidateQueries({ queryKey: ['items'] })
      queryClient.invalidateQueries({ queryKey: ['inventory'] })
    },
  })
  if (!enabled) return <SetupRequired />
  return (
    <section className="page">
      <h1>Items</h1>
      <form className="panel inline-form item-form" onSubmit={(event) => { event.preventDefault(); create.mutate() }}>
        <input aria-label="Item name" placeholder="Item name" value={name} onChange={(event) => setName(event.target.value)} required />
        <input aria-label="Sale price" placeholder="Sale price" type="number" min="0" step="0.01" value={price} onChange={(event) => setPrice(event.target.value)} required />
        <input aria-label="Purchase price" placeholder="Purchase price" type="number" min="0" step="0.01" value={purchasePrice} onChange={(event) => setPurchasePrice(event.target.value)} />
        <input aria-label="GST rate (%)" placeholder="GST rate %" type="number" min="0" max="100" step="0.01" value={taxRate} onChange={(event) => setTaxRate(event.target.value)} required />
        <input aria-label="Low-stock level" placeholder="Low-stock level" type="number" min="0" step="0.001" value={lowStock} onChange={(event) => setLowStock(event.target.value)} required />
        <button className="primary" disabled={create.isPending}>Add item</button>
      </form>
      {create.isError && <p className="error">{create.error.message}</p>}
      <div className="table-wrap">
        <table><thead><tr><th>Name</th><th>Unit</th><th>Sale price</th><th>GST</th></tr></thead>
          <tbody>{items.data?.map((item) => <tr key={item.id}><td>{item.name}</td><td>{item.unit}</td><td>{formatMoney(item.sale_price_minor)}</td><td>{(item.tax_rate_basis_points / 100).toFixed(2)}%</td></tr>)}</tbody>
        </table>
      </div>
    </section>
  )
}

function Inventory({ enabled }: { enabled: boolean }) {
  const inventory = useQuery({
    queryKey: ['inventory'],
    queryFn: () => api<StockSummary[]>('/inventory'),
    enabled,
  })
  if (!enabled) return <SetupRequired />
  return (
    <section className="page">
      <h1>Inventory</h1>
      {inventory.isError && <p className="error">{inventory.error.message}</p>}
      <div className="table-wrap">
        <table>
          <thead><tr><th>Item</th><th>On hand</th><th>Low-stock level</th><th>Status</th></tr></thead>
          <tbody>
            {inventory.data?.map((item) => (
              <tr key={item.item_id}>
                <td>{item.name}{item.item_code ? ` · ${item.item_code}` : ''}</td>
                <td>{(item.on_hand_quantity_minor / 1000).toFixed(3)} {item.unit}</td>
                <td>{(item.low_stock_quantity_minor / 1000).toFixed(3)} {item.unit}</td>
                <td><span className={`status-pill ${item.is_low_stock ? 'status-overdue' : 'status-paid'}`}>{item.is_low_stock ? 'Low stock' : 'In stock'}</span></td>
              </tr>
            ))}
            {inventory.data?.length === 0 && <tr><td colSpan={4}>No inventory items yet.</td></tr>}
          </tbody>
        </table>
      </div>
    </section>
  )
}

function Sales({ enabled }: { enabled: boolean }) {
  const queryClient = useQueryClient()
  const [partyId, setPartyId] = useState('')
  const [lines, setLines] = useState(() => [{ key: crypto.randomUUID(), itemId: '', quantity: '1' }])
  const [amountPaid, setAmountPaid] = useState('0')
  const [idempotencyKey, setIdempotencyKey] = useState('')
  const [receipt, setReceipt] = useState<{
    document: Invoice
    partyName: string
    amountPaidMinor: number
    lines: { key: string; itemName: string; quantity: string; unit: string; subtotalMinor: number; taxMinor: number; totalMinor: number }[]
  } | null>(null)
  const items = useQuery({ queryKey: ['items'], queryFn: () => api<Item[]>('/items'), enabled })
  const parties = useQuery({ queryKey: ['parties'], queryFn: () => api<Party[]>('/parties'), enabled })
  const customers = (parties.data ?? []).filter((party) => party.party_type === 'customer' || party.party_type === 'both')
  const selectedParty = customers.find((party) => party.id === partyId)
  const calculatedLines = lines.map((line) => {
    const item = items.data?.find((entry) => entry.id === line.itemId)
    const quantityValue = Number(line.quantity)
    const validQuantity = Number.isFinite(quantityValue) && quantityValue > 0
    const subtotalMinor = item && validQuantity ? Math.trunc(quantityValue * item.sale_price_minor) : 0
    const taxMinor = item ? Math.round(subtotalMinor * item.tax_rate_basis_points / 10_000) : 0
    return { ...line, item, quantityValue, validQuantity, subtotalMinor, taxMinor, totalMinor: subtotalMinor + taxMinor }
  })
  const subtotalMinor = calculatedLines.reduce((sum, line) => sum + line.subtotalMinor, 0)
  const taxMinor = calculatedLines.reduce((sum, line) => sum + line.taxMinor, 0)
  const totalMinor = subtotalMinor + taxMinor
  const validLines = calculatedLines.filter(
    (line): line is typeof line & { item: Item } => line.item !== undefined && line.validQuantity,
  )
  const allLinesValid = validLines.length === lines.length && lines.length > 0
  const paidMinor = Math.round(Number(amountPaid || '0') * 100)
  const create = useMutation({
    mutationFn: (variables: {
      key: string
      request: {
        party_id: string | null
        transaction_date: string
        due_date: string | null
        place_of_supply: string | null
        amount_paid_minor: number
        lines: { item_id: string; quantity_minor: number; discount_minor: number }[]
      }
      partyName: string
      receiptLines: { key: string; itemName: string; quantity: string; unit: string; subtotalMinor: number; taxMinor: number; totalMinor: number }[]
    }) => api<Invoice>('/invoices/finalize', {
      method: 'POST',
      headers: { 'Idempotency-Key': variables.key },
      body: JSON.stringify(variables.request),
    }),
    onSuccess: (document, variables) => {
      setReceipt({
        document,
        partyName: variables.partyName,
        amountPaidMinor: variables.request.amount_paid_minor,
        lines: variables.receiptLines,
      })
      queryClient.invalidateQueries({ queryKey: ['transactions'] })
      queryClient.invalidateQueries({ queryKey: ['items'] })
      queryClient.invalidateQueries({ queryKey: ['inventory'] })
      queryClient.invalidateQueries({ queryKey: ['report-summary'] })
      queryClient.invalidateQueries({ queryKey: ['trial-balance'] })
    },
  })
  const submit = (event: FormEvent) => {
    event.preventDefault()
    if (!allLinesValid) return
    const requestKey = idempotencyKey || crypto.randomUUID()
    setIdempotencyKey(requestKey)
    create.mutate({
      key: requestKey,
      request: {
        party_id: partyId || null,
        transaction_date: new Date(Date.now() - new Date().getTimezoneOffset() * 60_000).toISOString().slice(0, 10),
        due_date: null,
        place_of_supply: null,
        amount_paid_minor: paidMinor,
        lines: validLines.map((line) => ({
          item_id: line.itemId,
          quantity_minor: Math.round(line.quantityValue * 1000),
          discount_minor: 0,
        })),
      },
      partyName: selectedParty?.name ?? 'Walk-in customer',
      receiptLines: validLines.map((line) => ({
        key: line.key,
        itemName: line.item.name,
        quantity: line.quantity,
        unit: line.item.unit,
        subtotalMinor: line.subtotalMinor,
        taxMinor: line.taxMinor,
        totalMinor: line.totalMinor,
      })),
    })
  }
  const resetKey = () => {
    setIdempotencyKey('')
    setReceipt(null)
  }
  if (!enabled) return <SetupRequired />
  return (
    <section className="page sales-page">
      <h1>Create sales invoice</h1>
      <form className="panel" onSubmit={submit}>
        <div className="form-grid">
          <label>Customer (optional)
            <select value={partyId} onChange={(event) => { setPartyId(event.target.value); resetKey() }}>
              <option value="">Walk-in customer</option>
              {customers.map((customer) => <option key={customer.id} value={customer.id}>{customer.name}</option>)}
            </select>
          </label>
          <label>Paid now (₹)<input type="number" min="0" step="0.01" value={amountPaid} onChange={(event) => { setAmountPaid(event.target.value); resetKey() }} required /></label>
        </div>
        <div className="document-lines">
          {calculatedLines.map((line) => (
            <div className="document-line" key={line.key}>
              <label>Item
                <select value={line.itemId} onChange={(event) => {
                  const itemId = event.target.value
                  setLines((current) => current.map((entry) => entry.key === line.key ? { ...entry, itemId } : entry))
                  resetKey()
                }} required>
                  <option value="">Select item</option>
                  {(items.data ?? []).map((item) => <option key={item.id} value={item.id}>{item.name} · {formatMoney(item.sale_price_minor)}</option>)}
                </select>
              </label>
              <label>Quantity
                <input type="number" min="0.001" step="0.001" value={line.quantity} onChange={(event) => {
                  const quantity = event.target.value
                  setLines((current) => current.map((entry) => entry.key === line.key ? { ...entry, quantity } : entry))
                  resetKey()
                }} required />
              </label>
              <span className="document-line-total">{formatMoney(line.totalMinor)}</span>
              <button className="text-button" type="button" disabled={lines.length === 1} onClick={() => {
                setLines((current) => current.filter((entry) => entry.key !== line.key))
                resetKey()
              }}>Remove</button>
            </div>
          ))}
          <button className="text-button" type="button" onClick={() => {
            setLines((current) => [...current, { key: crypto.randomUUID(), itemId: '', quantity: '1' }])
            resetKey()
          }}>Add line</button>
        </div>
        <p>Invoice total: <strong>{formatMoney(totalMinor)}</strong></p>
        {paidMinor > totalMinor && <p className="error">Paid amount cannot exceed the invoice total.</p>}
        {(items.data ?? []).length === 0 && <p>Add an item before creating an invoice.</p>}
        {create.isError && <p className="error">{create.error.message}</p>}
        <button className="primary" type="submit" disabled={create.isPending || !allLinesValid || totalMinor <= 0 || !Number.isFinite(paidMinor) || paidMinor > totalMinor}>
          Finalize invoice
        </button>
      </form>
      {receipt && (
        <article className="panel sales-print">
          <h2>BillBook invoice</h2>
          <p><strong>Invoice:</strong> {receipt.document.document_number}</p>
          <p><strong>Customer:</strong> {receipt.partyName}</p>
          <p><strong>Paid:</strong> {formatMoney(receipt.amountPaidMinor)} · <strong>Balance:</strong> {formatMoney(receipt.document.grand_total_minor - receipt.amountPaidMinor)}</p>
          <table>
            <thead><tr><th>Item</th><th>Quantity</th><th>Subtotal</th><th>Tax</th><th>Total</th></tr></thead>
            <tbody>
              {receipt.lines.map((line) => (
                <tr key={line.key}>
                  <td>{line.itemName}</td><td>{line.quantity} {line.unit}</td>
                  <td>{formatMoney(line.subtotalMinor)}</td><td>{formatMoney(line.taxMinor)}</td><td>{formatMoney(line.totalMinor)}</td>
                </tr>
              ))}
              <tr><th colSpan={2}>Totals</th><th>{formatMoney(receipt.document.subtotal_minor)}</th><th>{formatMoney(receipt.document.tax_minor)}</th><th>{formatMoney(receipt.document.grand_total_minor)}</th></tr>
            </tbody>
          </table>
          <button className="primary" type="button" onClick={() => window.print()}>Print invoice</button>
        </article>
      )}
    </section>
  )
}

function Expenses({ enabled }: { enabled: boolean }) {
  const queryClient = useQueryClient()
  const [accountId, setAccountId] = useState('')
  const [amount, setAmount] = useState('')
  const [description, setDescription] = useState('')
  const [paymentMode, setPaymentMode] = useState('cash')
  const [idempotencyKey, setIdempotencyKey] = useState('')
  const accounts = useQuery({ queryKey: ['accounts'], queryFn: () => api<Account[]>('/accounts'), enabled })
  const expenses = useQuery({ queryKey: ['expenses'], queryFn: () => api<Expense[]>('/expenses'), enabled })
  const categories = (accounts.data ?? []).filter((account) => account.account_type === 'expense' && account.code !== '5000')
  const amountMinor = Math.round(Number(amount) * 100)
  const create = useMutation({
    mutationFn: (requestKey: string) => api<Expense>('/expenses', {
      method: 'POST',
      headers: { 'Idempotency-Key': requestKey },
      body: JSON.stringify({
        account_id: accountId,
        amount_minor: amountMinor,
        expense_date: new Date(Date.now() - new Date().getTimezoneOffset() * 60_000).toISOString().slice(0, 10),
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
          <label>Category
            <select value={accountId} onChange={(event) => { setAccountId(event.target.value); resetKey() }} required>
              <option value="">Select category</option>
              {categories.map((account) => <option key={account.id} value={account.id}>{account.name}</option>)}
            </select>
          </label>
          <label>Amount (₹)<input type="number" min="0.01" step="0.01" value={amount} onChange={(event) => { setAmount(event.target.value); resetKey() }} required /></label>
          <label>Paid via
            <select value={paymentMode} onChange={(event) => { setPaymentMode(event.target.value); resetKey() }}>
              <option value="cash">Cash</option><option value="upi">UPI</option><option value="card">Card</option><option value="bank">Bank transfer</option><option value="cheque">Cheque</option>
            </select>
          </label>
          <label>Description<input value={description} onChange={(event) => { setDescription(event.target.value); resetKey() }} maxLength={500} required /></label>
        </div>
        {create.isError && <p className="error">{create.error.message}</p>}
        <button className="primary" type="submit" disabled={create.isPending || !accountId || !Number.isFinite(amountMinor) || amountMinor <= 0 || !description.trim()}>
          Record expense
        </button>
      </form>
      {expenses.isError && <p className="error">{expenses.error.message}</p>}
      <div className="table-wrap">
        <table>
          <thead><tr><th>Date</th><th>Category</th><th>Description</th><th>Paid via</th><th>Amount</th></tr></thead>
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
            {expenses.data?.length === 0 && <tr><td colSpan={5}>No expenses recorded.</td></tr>}
          </tbody>
        </table>
      </div>
    </section>
  )
}

function Reports({ enabled }: { enabled: boolean }) {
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
    queryFn: () => api<FinancialStatements>(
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
        <label>From<input type="date" value={from} onChange={(event) => setFrom(event.target.value)} /></label>
        <label>To<input type="date" value={to} onChange={(event) => setTo(event.target.value)} /></label>
        <label>Balance sheet as of<input type="date" value={asOf} onChange={(event) => setAsOf(event.target.value)} /></label>
      </div>
      <div className="metric-grid">
        <article><span>Sales this month</span><strong>{summary.data ? formatMoney(summary.data.sales_month_minor) : '--'}</strong></article>
        <article><span>Purchases this month</span><strong>{summary.data ? formatMoney(summary.data.purchases_month_minor) : '--'}</strong></article>
        <article><span>Expenses this month</span><strong>{summary.data ? formatMoney(summary.data.expenses_month_minor) : '--'}</strong></article>
        <article><span>Payables</span><strong>{summary.data ? formatMoney(summary.data.payables_minor) : '--'}</strong></article>
        <article><span>GST output this month</span><strong>{summary.data ? formatMoney(summary.data.output_tax_month_minor) : '--'}</strong></article>
        <article><span>GST input this month</span><strong>{summary.data ? formatMoney(summary.data.input_tax_month_minor) : '--'}</strong></article>
      </div>
      <h2>Profit and loss</h2>
      {statements.data?.uncosted_invoice_count ? (
        <p className="warning" role="status">
          {statements.data.uncosted_invoice_count} invoice(s) in this period have missing or zero unit cost. Their cost of goods sold is zero or unknown, so reported profit may be overstated.
        </p>
      ) : null}
      <div className="table-wrap">
        <table>
          <thead><tr><th>Account</th><th>Type</th><th>Amount</th></tr></thead>
          <tbody>
            {statements.data?.income.map((line) => <tr key={`income-${line.code}`}><td>{line.name}</td><td>Income</td><td>{formatMoney(line.balance_minor)}</td></tr>)}
            <tr><th>Total income</th><th></th><th>{statements.data ? formatMoney(statements.data.total_income_minor) : '--'}</th></tr>
            {statements.data?.expenses.map((line) => <tr key={`expense-${line.code}`}><td>{line.name}</td><td>Expense</td><td>{formatMoney(line.balance_minor)}</td></tr>)}
            <tr><th>Total expenses</th><th></th><th>{statements.data ? formatMoney(statements.data.total_expenses_minor) : '--'}</th></tr>
            <tr><th>Net profit</th><th></th><th>{statements.data ? formatMoney(statements.data.net_profit_minor) : '--'}</th></tr>
          </tbody>
        </table>
      </div>
      <h2>Balance sheet as of {asOf}</h2>
      {statements.data?.uncosted_invoice_count_as_of ? (
        <p className="warning" role="status">
          {statements.data.uncosted_invoice_count_as_of} historical invoice(s) on or before this date have missing or zero unit cost. Inventory and retained earnings may be overstated.
        </p>
      ) : null}
      {statements.data && statements.data.balance_difference_minor !== 0 && (
        <p className="warning" role="status">
          Assets do not equal liabilities plus equity. Difference: {formatMoney(statements.data.balance_difference_minor)}.
        </p>
      )}
      <div className="table-wrap">
        <table>
          <thead><tr><th>Section</th><th>Account</th><th>Amount</th></tr></thead>
          <tbody>
            {statements.data?.assets.map((line) => <tr key={`asset-${line.code}`}><td>Asset</td><td>{line.name}</td><td>{formatMoney(line.balance_minor)}</td></tr>)}
            <tr><th colSpan={2}>Total assets</th><th>{statements.data ? formatMoney(statements.data.total_assets_minor) : '--'}</th></tr>
            {statements.data?.liabilities.map((line) => <tr key={`liability-${line.code}`}><td>Liability</td><td>{line.name}</td><td>{formatMoney(line.balance_minor)}</td></tr>)}
            {statements.data?.equity.map((line) => <tr key={`equity-${line.code}`}><td>Equity</td><td>{line.name}</td><td>{formatMoney(line.balance_minor)}</td></tr>)}
            <tr><td>Equity</td><td>Retained earnings</td><td>{statements.data ? formatMoney(statements.data.retained_earnings_minor) : '--'}</td></tr>
            <tr><th colSpan={2}>Total liabilities and equity</th><th>{statements.data ? formatMoney(statements.data.total_liabilities_minor + statements.data.total_equity_minor) : '--'}</th></tr>
            <tr><th colSpan={2}>Balance difference</th><th>{statements.data ? formatMoney(statements.data.balance_difference_minor) : '--'}</th></tr>
          </tbody>
        </table>
      </div>
      <h2>GST registers</h2>
      <p>These internal CSV registers show aggregate tax only; they do not split CGST, SGST, IGST, or cess and are not filing-ready returns.</p>
      <div className="inline-form">
        <button disabled={gstExport.isPending || !from || !to} onClick={() => gstExport.mutate('sales')}>Download sales register CSV</button>
        <button disabled={gstExport.isPending || !from || !to} onClick={() => gstExport.mutate('purchases')}>Download purchase register CSV</button>
      </div>
      <h2>Trial balance</h2>
      <div className="table-wrap">
        <table>
          <thead><tr><th>Code</th><th>Account</th><th>Type</th><th>Debits</th><th>Credits</th><th>Balance</th></tr></thead>
          <tbody>
            {trialBalance.data?.map((row) => (
              <tr key={row.account_id}>
                <td>{row.code}</td><td>{row.name}</td><td>{row.account_type}</td>
                <td>{formatMoney(row.debit_minor)}</td><td>{formatMoney(row.credit_minor)}</td><td>{formatMoney(row.balance_minor)}</td>
              </tr>
            ))}
            {trialBalance.data && <tr><th colSpan={3}>Totals</th><th>{formatMoney(totals.debits)}</th><th>{formatMoney(totals.credits)}</th><th>{formatMoney(totals.debits - totals.credits)}</th></tr>}
          </tbody>
        </table>
      </div>
    </section>
  )
}

function Purchases({ enabled }: { enabled: boolean }) {
  const queryClient = useQueryClient()
  const [supplierId, setSupplierId] = useState('')
  const [lines, setLines] = useState(() => [{ key: crypto.randomUUID(), itemId: '', quantity: '1' }])
  const [amountPaid, setAmountPaid] = useState('0')
  const [idempotencyKey, setIdempotencyKey] = useState('')
  const items = useQuery({ queryKey: ['items'], queryFn: () => api<Item[]>('/items'), enabled })
  const parties = useQuery({ queryKey: ['parties'], queryFn: () => api<Party[]>('/parties'), enabled })
  const suppliers = (parties.data ?? []).filter((party) => party.party_type === 'supplier' || party.party_type === 'both')
  const calculatedLines = lines.map((line) => {
    const item = items.data?.find((entry) => entry.id === line.itemId)
    const quantityValue = Number(line.quantity)
    const validQuantity = Number.isFinite(quantityValue) && quantityValue > 0
    const subtotalMinor = item && validQuantity ? Math.trunc(quantityValue * item.purchase_price_minor) : 0
    const taxMinor = item ? Math.round(subtotalMinor * item.tax_rate_basis_points / 10_000) : 0
    return { ...line, item, quantityValue, validQuantity, subtotalMinor, taxMinor, totalMinor: subtotalMinor + taxMinor }
  })
  const subtotalMinor = calculatedLines.reduce((sum, line) => sum + line.subtotalMinor, 0)
  const taxMinor = calculatedLines.reduce((sum, line) => sum + line.taxMinor, 0)
  const totalMinor = subtotalMinor + taxMinor
  const validLines = calculatedLines.filter(
    (line): line is typeof line & { item: Item } => line.item !== undefined && line.validQuantity,
  )
  const allLinesValid = validLines.length === lines.length && lines.length > 0
  const paidMinor = Math.round(Number(amountPaid || '0') * 100)
  const create = useMutation({
    mutationFn: (variables: {
      requestKey: string
      request: {
        party_id: string
        transaction_date: string
        due_date: null
        place_of_supply: null
        amount_paid_minor: number
        lines: { item_id: string; quantity_minor: number; discount_minor: number }[]
      }
    }) => {
      return api<Invoice>('/purchases/finalize', {
        method: 'POST',
        headers: { 'Idempotency-Key': variables.requestKey },
        body: JSON.stringify(variables.request),
      })
    },
    onSuccess: () => {
      setLines([{ key: crypto.randomUUID(), itemId: '', quantity: '1' }])
      setAmountPaid('0')
      setIdempotencyKey('')
      queryClient.invalidateQueries({ queryKey: ['transactions'] })
      queryClient.invalidateQueries({ queryKey: ['items'] })
      queryClient.invalidateQueries({ queryKey: ['inventory'] })
      queryClient.invalidateQueries({ queryKey: ['report-summary'] })
      queryClient.invalidateQueries({ queryKey: ['trial-balance'] })
    },
  })
  const submit = (event: FormEvent) => {
    event.preventDefault()
    if (!supplierId || !allLinesValid) return
    const requestKey = idempotencyKey || crypto.randomUUID()
    setIdempotencyKey(requestKey)
    create.mutate({
      requestKey,
      request: {
        party_id: supplierId,
        transaction_date: new Date(Date.now() - new Date().getTimezoneOffset() * 60_000).toISOString().slice(0, 10),
        due_date: null,
        place_of_supply: null,
        amount_paid_minor: paidMinor,
        lines: validLines.map((line) => ({
          item_id: line.itemId,
          quantity_minor: Math.round(line.quantityValue * 1000),
          discount_minor: 0,
        })),
      },
    })
  }
  const resetKey = () => setIdempotencyKey('')
  if (!enabled) return <SetupRequired />
  return (
    <section className="page">
      <h1>Record purchase bill</h1>
      <form className="panel" onSubmit={submit}>
        <div className="form-grid">
          <label>Supplier
            <select value={supplierId} onChange={(event) => { setSupplierId(event.target.value); resetKey() }} required>
              <option value="">Select supplier</option>
              {suppliers.map((supplier) => <option key={supplier.id} value={supplier.id}>{supplier.name}</option>)}
            </select>
          </label>
          <label>Paid now (₹)<input type="number" min="0" step="0.01" value={amountPaid} onChange={(event) => { setAmountPaid(event.target.value); resetKey() }} required /></label>
        </div>
        <div className="document-lines">
          {calculatedLines.map((line) => (
            <div className="document-line" key={line.key}>
              <label>Item
                <select value={line.itemId} onChange={(event) => {
                  const itemId = event.target.value
                  setLines((current) => current.map((entry) => entry.key === line.key ? { ...entry, itemId } : entry))
                  resetKey()
                }} required>
                  <option value="">Select item</option>
                  {(items.data ?? []).map((item) => <option key={item.id} value={item.id}>{item.name} · {formatMoney(item.purchase_price_minor)}</option>)}
                </select>
              </label>
              <label>Quantity
                <input type="number" min="0.001" step="0.001" value={line.quantity} onChange={(event) => {
                  const quantity = event.target.value
                  setLines((current) => current.map((entry) => entry.key === line.key ? { ...entry, quantity } : entry))
                  resetKey()
                }} required />
              </label>
              <span className="document-line-total">{formatMoney(line.totalMinor)}</span>
              <button className="text-button" type="button" disabled={lines.length === 1} onClick={() => {
                setLines((current) => current.filter((entry) => entry.key !== line.key))
                resetKey()
              }}>Remove</button>
            </div>
          ))}
          <button className="text-button" type="button" onClick={() => {
            setLines((current) => [...current, { key: crypto.randomUUID(), itemId: '', quantity: '1' }])
            resetKey()
          }}>Add line</button>
        </div>
        <p>Bill total: <strong>{formatMoney(totalMinor)}</strong></p>
        {paidMinor > totalMinor && <p className="error">Paid amount cannot exceed the purchase total.</p>}
        {suppliers.length === 0 && <p>Add a supplier in Parties before recording a bill.</p>}
        {(items.data ?? []).length === 0 && <p>Add an item before recording a bill.</p>}
        {create.isError && <p className="error">{create.error.message}</p>}
        <button className="primary" type="submit" disabled={create.isPending || !supplierId || !allLinesValid || totalMinor <= 0 || !Number.isFinite(paidMinor) || paidMinor > totalMinor}>
          Record purchase
        </button>
      </form>
    </section>
  )
}

function Transactions({ enabled }: { enabled: boolean }) {
  const transactions = useQuery({
    queryKey: ['transactions'],
    queryFn: () => api<Transaction[]>('/transactions'),
    enabled,
  })
  if (!enabled) return <SetupRequired />
  return (
    <section className="page">
      <h1>Transactions</h1>
      {transactions.isError && <p className="error">{transactions.error.message}</p>}
      <div className="table-wrap">
        <table>
          <thead><tr><th>Document</th><th>Date</th><th>Party</th><th>Total</th><th>Paid</th><th>Returned</th><th>Payment status</th></tr></thead>
          <tbody>
            {transactions.data?.map((transaction) => (
              <tr key={transaction.id}>
                <td>{transaction.document_number ?? transaction.document_type}</td>
                <td>{transaction.transaction_date}</td>
                <td>{transaction.party_name ?? 'Walk-in'}</td>
                <td>{formatMoney(transaction.grand_total_minor)}</td>
                <td>{formatMoney(transaction.amount_paid_minor)}</td>
                <td>{formatMoney(transaction.amount_returned_minor)}</td>
                <td><span className={`status-pill status-${transaction.payment_status}`}>{transaction.payment_status}</span></td>
              </tr>
            ))}
            {transactions.data?.length === 0 && <tr><td colSpan={7}>No transactions yet.</td></tr>}
          </tbody>
        </table>
      </div>
    </section>
  )
}

function DocumentReturns({ enabled, kind }: { enabled: boolean; kind: 'purchase' | 'sales' }) {
  const queryClient = useQueryClient()
  const [documentId, setDocumentId] = useState('')
  const [quantities, setQuantities] = useState<Record<string, string>>({})
  const [idempotencyKey, setIdempotencyKey] = useState('')
  const [createdReturn, setCreatedReturn] = useState<Invoice | null>(null)
  const isPurchase = kind === 'purchase'
  const documentLabel = isPurchase ? 'Purchase bill' : 'Customer invoice'
  const documentType = isPurchase ? 'purchase' : 'invoice'
  const transactions = useQuery({
    queryKey: ['transactions'],
    queryFn: () => api<Transaction[]>('/transactions'),
    enabled,
  })
  const sourceDocuments = (transactions.data ?? []).filter(
    (transaction) => transaction.document_type === documentType
      && transaction.status === 'finalized'
      && (isPurchase || transaction.party_id !== null),
  )
  const returnableLines = useQuery({
    queryKey: ['returnable-lines', kind, documentId],
    queryFn: () => api<PurchaseReturnableLine[]>(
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
        valid: Number.isFinite(quantity)
          && Number.isSafeInteger(quantityMinor)
          && quantityMinor > 0
          && quantityMinor <= line.remaining_quantity_minor,
      }
    })
    .filter((line) => line.hasQuantity)
  const allLinesValid = requestedLines.length > 0 && requestedLines.every((line) => line.valid)
  const create = useMutation({
    mutationFn: (requestKey: string) => api<Invoice>(
      isPurchase ? '/purchases/returns' : '/invoices/returns',
      {
        method: 'POST',
        headers: { 'Idempotency-Key': requestKey },
        body: JSON.stringify({
          [isPurchase ? 'purchase_id' : 'invoice_id']: documentId,
          return_date: new Date(Date.now() - new Date().getTimezoneOffset() * 60_000).toISOString().slice(0, 10),
          lines: requestedLines.map(({ source_line_id, quantity_minor }) => ({ source_line_id, quantity_minor })),
        }),
      },
    ),
    onSuccess: (result) => {
      setCreatedReturn(result)
      setQuantities({})
      setIdempotencyKey('')
      queryClient.invalidateQueries({ queryKey: ['transactions'] })
      queryClient.invalidateQueries({ queryKey: ['returnable-lines', kind, documentId] })
      queryClient.invalidateQueries({ queryKey: ['inventory'] })
      queryClient.invalidateQueries({ queryKey: ['report-summary'] })
      queryClient.invalidateQueries({ queryKey: ['trial-balance'] })
    },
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
      <h1>{isPurchase ? 'Record purchase return' : 'Record sales return'}</h1>
      <form className="panel" onSubmit={submit}>
        <label>{documentLabel}
          <select value={documentId} onChange={(event) => {
            setDocumentId(event.target.value)
            setQuantities({})
            resetKey()
          }} required>
            <option value="">Select {isPurchase ? 'a purchase bill' : 'a customer invoice'}</option>
            {sourceDocuments.map((document) => (
              <option key={document.id} value={document.id}>
                {document.document_number ?? documentType} · {document.party_name ?? 'Customer'} · {formatMoney(document.grand_total_minor)}
              </option>
            ))}
          </select>
        </label>
        <p>
          {isPurchase
            ? 'Returned goods reduce stock and the supplier balance; this records supplier credit, not a cash refund.'
            : 'Returned goods increase stock and create a customer credit note, not a cash refund.'}
        </p>
        {transactions.isError && <p className="error">{transactions.error.message}</p>}
        {transactions.isLoading && <p>Loading {isPurchase ? 'purchase bills' : 'customer invoices'}…</p>}
        {returnableLines.isError && <p className="error">{returnableLines.error.message}</p>}
        {returnableLines.isLoading && <p>Loading invoice lines…</p>}
        {documentId && returnableLines.data?.length === 0 && (
          <p>All quantities on this document have already been returned.</p>
        )}
        {returnableLines.data && returnableLines.data.length > 0 && (
          <div className="document-lines">
            {returnableLines.data.map((line) => (
              <div className="document-line" key={line.source_line_id}>
                <div>
                  <strong>{line.item_name}</strong>
                  <small>
                    {formatQuantity(line.remaining_quantity_minor)} {line.unit} remaining · {formatMoney(line.unit_price_minor)} each
                  </small>
                </div>
                <label>Return quantity
                  <input
                    type="number"
                    min="0.001"
                    max={line.remaining_quantity_minor / 1000}
                    step="0.001"
                    value={quantities[line.source_line_id] ?? ''}
                    onChange={(event) => {
                      setQuantities((current) => ({ ...current, [line.source_line_id]: event.target.value }))
                      resetKey()
                    }}
                  />
                </label>
              </div>
            ))}
          </div>
        )}
        {requestedLines.some((line) => !line.valid) && (
          <p className="error">Return quantities must be positive and no greater than the remaining quantity.</p>
        )}
        <p>Return value is calculated from the original document's line prices, discounts, and GST.</p>
        {createdReturn && (
          <p role="status">
            {isPurchase ? 'Return' : 'Credit note'} {createdReturn.document_number} recorded for {formatMoney(createdReturn.grand_total_minor)}.
          </p>
        )}
        {create.isError && <p className="error">{create.error.message}</p>}
        {transactions.data && sourceDocuments.length === 0 && (
          <p>{isPurchase
            ? 'Record a finalized purchase bill before creating a return.'
            : 'Assign an invoice to a customer to create a credit note.'}</p>
        )}
        <button className="primary" type="submit" disabled={create.isPending || !documentId || !allLinesValid}>
          {isPurchase ? 'Record return' : 'Issue credit note'}
        </button>
      </form>
    </section>
  )
}

function Payments({ enabled }: { enabled: boolean }) {
  const queryClient = useQueryClient()
  const [invoiceId, setInvoiceId] = useState('')
  const [purchaseId, setPurchaseId] = useState('')
  const [supplierId, setSupplierId] = useState('')
  const [amount, setAmount] = useState('')
  const [paymentMode, setPaymentMode] = useState('cash')
  const [paymentType, setPaymentType] = useState<'payment_in' | 'payment_out'>('payment_in')
  const [idempotencyKey, setIdempotencyKey] = useState('')
  const transactions = useQuery({
    queryKey: ['transactions'],
    queryFn: () => api<Transaction[]>('/transactions'),
    enabled,
  })
  const parties = useQuery({
    queryKey: ['parties'],
    queryFn: () => api<Party[]>('/parties'),
    enabled,
  })
  const invoices = (transactions.data ?? []).filter(
    (transaction) => transaction.document_type === 'invoice'
      && transaction.party_id !== null
      && transaction.status === 'finalized'
      && outstandingMinor(transaction) > 0,
  )
  const purchases = (transactions.data ?? []).filter(
    (transaction) => transaction.document_type === 'purchase'
      && transaction.party_id === supplierId
      && transaction.status === 'finalized'
      && outstandingMinor(transaction) > 0,
  )
  const selectedInvoice = invoices.find((invoice) => invoice.id === invoiceId)
  const selectedPurchase = purchases.find((purchase) => purchase.id === purchaseId)
  const suppliers = (parties.data ?? []).filter((party) => party.party_type === 'supplier' || party.party_type === 'both')
  const selectedSupplier = suppliers.find((party) => party.id === supplierId)
  const amountMinor = Math.round(Number(amount) * 100)
  const selectedDocument = paymentType === 'payment_in' ? selectedInvoice : selectedPurchase
  const exceedsOutstanding = selectedDocument !== undefined
    && amountMinor > outstandingMinor(selectedDocument)
  const create = useMutation({
    mutationFn: (requestKey: string) => {
      if (paymentType === 'payment_in' && !selectedInvoice) throw new Error('Choose an unpaid invoice')
      if (paymentType === 'payment_out' && !selectedSupplier) throw new Error('Choose a supplier')
      if (paymentType === 'payment_out' && purchaseId && !selectedPurchase) throw new Error('Choose a purchase bill belonging to this supplier')
      return api<PaymentResponse>('/payments', {
        method: 'POST',
        headers: { 'Idempotency-Key': requestKey },
        body: JSON.stringify({
          party_id: paymentType === 'payment_in' ? selectedInvoice?.party_id : selectedSupplier?.id,
          payment_type: paymentType,
          payment_mode: paymentMode,
          amount_minor: amountMinor,
          payment_date: new Date(Date.now() - new Date().getTimezoneOffset() * 60_000).toISOString().slice(0, 10),
          reference: null,
          allocations: selectedDocument
            ? [{ transaction_id: selectedDocument.id, amount_minor: amountMinor }]
            : [],
        }),
      })
    },
    onSuccess: () => {
      setInvoiceId('')
      setPurchaseId('')
      setSupplierId('')
      setAmount('')
      setIdempotencyKey('')
      queryClient.invalidateQueries({ queryKey: ['transactions'] })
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
      <h1>Record payment</h1>
      <form className="panel" onSubmit={submit}>
        <div className="form-grid">
          <label>Direction
            <select value={paymentType} onChange={(event) => {
              setPaymentType(event.target.value === 'payment_out' ? 'payment_out' : 'payment_in')
              setInvoiceId('')
              setPurchaseId('')
              setSupplierId('')
              setAmount('')
              resetKey()
            }}>
              <option value="payment_in">Receive from customer</option>
              <option value="payment_out">Pay supplier</option>
            </select>
          </label>
          {paymentType === 'payment_in' ? (
            <label>Invoice
              <select value={invoiceId} onChange={(event) => {
                const nextInvoiceId = event.target.value
                setInvoiceId(nextInvoiceId)
                const invoice = invoices.find((entry) => entry.id === nextInvoiceId)
                if (invoice) setAmount((outstandingMinor(invoice) / 100).toFixed(2))
                resetKey()
              }} required>
                <option value="">Select an outstanding invoice</option>
                {invoices.map((invoice) => (
                  <option key={invoice.id} value={invoice.id}>
                    {invoice.document_number ?? 'Invoice'} · {invoice.party_name ?? 'Walk-in'} · {formatMoney(outstandingMinor(invoice))} due
                  </option>
                ))}
              </select>
            </label>
          ) : (
            <label>Supplier
              <select value={supplierId} onChange={(event) => { setSupplierId(event.target.value); setPurchaseId(''); resetKey() }} required>
                <option value="">Select supplier</option>
                {suppliers.map((supplier) => <option key={supplier.id} value={supplier.id}>{supplier.name}</option>)}
              </select>
            </label>
          )}
          {paymentType === 'payment_out' && (
            <label>Purchase bill (optional)
              <select value={purchaseId} onChange={(event) => {
                const nextPurchaseId = event.target.value
                setPurchaseId(nextPurchaseId)
                const purchase = purchases.find((entry) => entry.id === nextPurchaseId)
                if (purchase) setAmount((outstandingMinor(purchase) / 100).toFixed(2))
                resetKey()
              }}>
                <option value="">Record as supplier advance</option>
                {purchases.map((purchase) => (
                  <option key={purchase.id} value={purchase.id}>
                    {purchase.document_number ?? 'Purchase'} · {formatMoney(outstandingMinor(purchase))} due
                  </option>
                ))}
              </select>
            </label>
          )}
          <label>Amount (₹)<input type="number" min="0.01" step="0.01" value={amount} onChange={(event) => { setAmount(event.target.value); resetKey() }} required /></label>
          <label>Mode
            <select value={paymentMode} onChange={(event) => { setPaymentMode(event.target.value); resetKey() }}>
              <option value="cash">Cash</option><option value="upi">UPI</option><option value="card">Card</option><option value="bank">Bank transfer</option><option value="cheque">Cheque</option>
            </select>
          </label>
        </div>
        {exceedsOutstanding && (
          <p className="error">Payment cannot exceed the selected document balance.</p>
        )}
        {create.isError && <p className="error">{create.error.message}</p>}
        {paymentType === 'payment_in' && invoices.length === 0 && <p>No outstanding invoices available.</p>}
        {paymentType === 'payment_out' && suppliers.length === 0 && <p>Add a supplier party before recording a payment-out.</p>}
        <button className="primary" type="submit" disabled={create.isPending || (paymentType === 'payment_in' ? !selectedInvoice : !selectedSupplier) || !Number.isFinite(amountMinor) || amountMinor <= 0 || exceedsOutstanding}>
          {paymentType === 'payment_in' ? 'Record receipt' : selectedPurchase ? 'Record supplier payment' : 'Record supplier advance'}
        </button>
      </form>
    </section>
  )
}

function formatMoney(minor: number) {
  return new Intl.NumberFormat('en-IN', {
    style: 'currency',
    currency: 'INR',
  }).format(minor / 100)
}

function formatQuantity(minor: number) {
  return new Intl.NumberFormat('en-IN', { maximumFractionDigits: 3 }).format(minor / 1000)
}

function outstandingMinor(transaction: Transaction) {
  return Math.max(
    0,
    transaction.grand_total_minor - transaction.amount_paid_minor - transaction.amount_returned_minor,
  )
}

function SetupRequired() {
  return <section className="page"><h1>Set up a business</h1><p>Open the dashboard and create a business before adding data.</p></section>
}

function AuthScreen({ sessionExpired, onAuthenticated }: {
  sessionExpired: boolean
  onAuthenticated: (auth: AuthResponse) => void
}) {
  const [mode, setMode] = useState<'login' | 'signup'>('login')
  const [email, setEmail] = useState('')
  const [password, setPassword] = useState('')
  const [displayName, setDisplayName] = useState('')
  const auth = useMutation({
    mutationFn: () => api<AuthResponse>(mode === 'login' ? '/auth/login' : '/auth/signup', {
      method: 'POST',
      body: JSON.stringify(
        mode === 'login'
          ? { email, password }
          : { email, password, display_name: displayName },
      ),
    }),
    onSuccess: onAuthenticated,
  })
  return (
    <main className="auth-shell">
      <form className="auth-card" onSubmit={(event) => { event.preventDefault(); auth.mutate() }}>
        <p className="eyebrow">BillBook</p>
        <h1>{mode === 'login' ? 'Welcome back' : 'Create your account'}</h1>
        {sessionExpired && <p className="error">Session expired. Please sign in again.</p>}
        {mode === 'signup' && (
          <label>Display name<input value={displayName} onChange={(event) => setDisplayName(event.target.value)} required /></label>
        )}
        <label>Email<input type="email" value={email} onChange={(event) => setEmail(event.target.value)} required /></label>
        <label>Password<input type="password" minLength={mode === 'signup' ? 8 : 1} value={password} onChange={(event) => setPassword(event.target.value)} required /></label>
        {auth.isError && <p className="error">{auth.error.message}</p>}
        <button className="primary" type="submit" disabled={auth.isPending}>
          {mode === 'login' ? 'Sign in' : 'Create account'}
        </button>
        <button className="text-button" type="button" onClick={() => setMode(mode === 'login' ? 'signup' : 'login')}>
          {mode === 'login' ? 'Create a new account' : 'Already have an account? Sign in'}
        </button>
      </form>
    </main>
  )
}

export default App
