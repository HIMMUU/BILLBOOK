import { Suspense, lazy, useEffect, useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import './App.css'
import { AuthScreen } from './components/AuthScreen'
import { api } from './lib/api'
import type { AppTab, BusinessMembership } from './types'

const DashboardPage = lazy(() =>
  import('./pages/DashboardPage').then((m) => ({ default: m.DashboardPage })),
)
const DocumentReturnsPage = lazy(() =>
  import('./pages/DocumentReturnsPage').then((m) => ({ default: m.DocumentReturnsPage })),
)
const ExpensesPage = lazy(() =>
  import('./pages/ExpensesPage').then((m) => ({ default: m.ExpensesPage })),
)
const InventoryPage = lazy(() =>
  import('./pages/InventoryPage').then((m) => ({ default: m.InventoryPage })),
)
const ItemsPage = lazy(() => import('./pages/ItemsPage').then((m) => ({ default: m.ItemsPage })))
const PartiesPage = lazy(() =>
  import('./pages/PartiesPage').then((m) => ({ default: m.PartiesPage })),
)
const PaymentsPage = lazy(() =>
  import('./pages/PaymentsPage').then((m) => ({ default: m.PaymentsPage })),
)
const PurchasesPage = lazy(() =>
  import('./pages/PurchasesPage').then((m) => ({ default: m.PurchasesPage })),
)
const QuotationsPage = lazy(() =>
  import('./pages/QuotationsPage').then((m) => ({ default: m.QuotationsPage })),
)
const ReportsPage = lazy(() =>
  import('./pages/ReportsPage').then((m) => ({ default: m.ReportsPage })),
)
const SalesPage = lazy(() => import('./pages/SalesPage').then((m) => ({ default: m.SalesPage })))
const TransactionsPage = lazy(() =>
  import('./pages/TransactionsPage').then((m) => ({ default: m.TransactionsPage })),
)

const NAV_ITEMS: { id: AppTab; label: string }[] = [
  { id: 'dashboard', label: 'Dashboard' },
  { id: 'parties', label: 'Parties' },
  { id: 'items', label: 'Items' },
  { id: 'inventory', label: 'Inventory' },
  { id: 'quotations', label: 'Quotations' },
  { id: 'sales', label: 'Sales' },
  { id: 'purchases', label: 'Purchases' },
  { id: 'returns', label: 'Purchase returns' },
  { id: 'sales-returns', label: 'Sales returns' },
  { id: 'expenses', label: 'Expenses' },
  { id: 'reports', label: 'Reports' },
  { id: 'transactions', label: 'Transactions' },
  { id: 'payments', label: 'Payments' },
]

function App() {
  const queryClient = useQueryClient()
  const [tab, setTab] = useState<AppTab>('dashboard')
  const [businessId, setBusinessId] = useState(localStorage.getItem('billbook-business-id') ?? '')
  const [accessToken, setAccessToken] = useState(
    localStorage.getItem('billbook-access-token') ?? '',
  )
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

  const businesses = useQuery({
    queryKey: ['businesses'],
    queryFn: () => api<BusinessMembership[]>('/businesses'),
    enabled: Boolean(accessToken),
  })

  const selectBusiness = (nextId: string) => {
    if (nextId) {
      localStorage.setItem('billbook-business-id', nextId)
    } else {
      localStorage.removeItem('billbook-business-id')
    }
    setBusinessId(nextId)
    queryClient.invalidateQueries({
      predicate: (query) => query.queryKey[0] !== 'health' && query.queryKey[0] !== 'businesses',
    })
  }

  const businessList = businesses.data ?? []
  const resolvedBusinessId = businesses.isSuccess
    ? businessList.some((b) => b.id === businessId)
      ? businessId
      : (businessList[0]?.id ?? '')
    : businessId

  useEffect(() => {
    if (!businesses.isSuccess) return
    if (resolvedBusinessId) {
      localStorage.setItem('billbook-business-id', resolvedBusinessId)
    } else {
      localStorage.removeItem('billbook-business-id')
    }
  }, [businesses.isSuccess, resolvedBusinessId])

  const logout = useMutation({
    mutationFn: async () => {
      const refreshToken = localStorage.getItem('billbook-refresh-token')
      if (refreshToken && navigator.onLine) {
        await api('/auth/logout', {
          method: 'POST',
          body: JSON.stringify({ refresh_token: refreshToken }),
        }).catch(() => undefined)
      }
    },
    onSettled: () => {
      localStorage.removeItem('billbook-access-token')
      localStorage.removeItem('billbook-refresh-token')
      localStorage.removeItem('billbook-business-id')
      queryClient.clear()
      setBusinessId('')
      setSessionExpired(false)
      setAccessToken('')
    },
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

  const activeBusiness = businessList.find((b) => b.id === resolvedBusinessId)

  return (
    <div className="app-shell">
      <aside>
        <div className="brand">BillBook</div>
        <nav aria-label="Primary navigation">
          {NAV_ITEMS.map((item) => (
            <button
              key={item.id}
              className={tab === item.id ? 'active' : ''}
              onClick={() => setTab(item.id)}
            >
              {item.label}
            </button>
          ))}
        </nav>
      </aside>
      <main>
        {!isOnline && (
          <p className="offline-banner" role="status">
            You are offline. BillBook does not queue financial changes; unsent changes are not
            saved.
          </p>
        )}
        <header className="topbar">
          <span>{health.data ? `${health.data.service}: ${health.data.status}` : 'Connecting...'}</span>
          <div className="topbar-actions">
            {businessList.length > 0 ? (
              <select
                aria-label="Active business"
                className="business-select"
                value={resolvedBusinessId}
                onChange={(event) => selectBusiness(event.target.value)}
              >
                {businessList.map((business) => (
                  <option key={business.id} value={business.id}>
                    {business.name} ({business.role})
                  </option>
                ))}
              </select>
            ) : (
              resolvedBusinessId && <span className="business-id">Business connected</span>
            )}
            {activeBusiness && (
              <span className="business-id">{activeBusiness.role}</span>
            )}
            <button
              className="text-button"
              type="button"
              disabled={logout.isPending}
              onClick={() => logout.mutate()}
            >
              Sign out
            </button>
          </div>
        </header>
        <Suspense fallback={<p className="page muted">Loading...</p>}>
          {tab === 'dashboard' && (
            <DashboardPage
              enabled={Boolean(resolvedBusinessId)}
              businesses={businessList}
              activeBusinessId={resolvedBusinessId}
              onSelectBusiness={selectBusiness}
              onBusinessCreated={selectBusiness}
            />
          )}
          {tab === 'parties' && <PartiesPage enabled={Boolean(resolvedBusinessId)} />}
          {tab === 'items' && <ItemsPage enabled={Boolean(resolvedBusinessId)} />}
          {tab === 'inventory' && <InventoryPage enabled={Boolean(resolvedBusinessId)} />}
          {tab === 'quotations' && (
            <QuotationsPage enabled={Boolean(resolvedBusinessId)} business={activeBusiness} />
          )}
          {tab === 'sales' && (
            <SalesPage enabled={Boolean(resolvedBusinessId)} business={activeBusiness} />
          )}
          {tab === 'purchases' && <PurchasesPage enabled={Boolean(resolvedBusinessId)} />}
          {tab === 'returns' && (
            <DocumentReturnsPage enabled={Boolean(resolvedBusinessId)} kind="purchase" />
          )}
          {tab === 'sales-returns' && (
            <DocumentReturnsPage enabled={Boolean(resolvedBusinessId)} kind="sales" />
          )}
          {tab === 'expenses' && <ExpensesPage enabled={Boolean(resolvedBusinessId)} />}
          {tab === 'reports' && <ReportsPage enabled={Boolean(resolvedBusinessId)} />}
          {tab === 'transactions' && <TransactionsPage enabled={Boolean(resolvedBusinessId)} />}
          {tab === 'payments' && <PaymentsPage enabled={Boolean(resolvedBusinessId)} />}
        </Suspense>
      </main>
    </div>
  )
}

export default App
