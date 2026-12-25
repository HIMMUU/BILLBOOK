import { Suspense, lazy, useCallback, useEffect, useMemo, useState } from 'react'
import type { ReactNode } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import './App.css'
import { AuthScreen } from './components/AuthScreen'
import { CommandPalette } from './components/CommandPalette'
import {
  IconBarChart,
  IconCreditCard,
  IconDashboard,
  IconFileText,
  IconList,
  IconLogOut,
  IconMenu,
  IconPackage,
  IconPalette,
  IconReceipt,
  IconRotateCcw,
  IconSearch,
  IconShoppingBag,
  IconUsers,
  IconWallet,
  IconWarehouse,
  IconWifiOff,
  IconX,
} from './components/Icons'
import { PageSkeleton } from './components/Skeleton'
import { useToast } from './lib/useToast'
import { api } from './lib/api'
import type { AppTab, BusinessMembership } from './types'

const loadDashboard = () => import('./pages/DashboardPage')
const loadReturns = () => import('./pages/DocumentReturnsPage')
const loadExpenses = () => import('./pages/ExpensesPage')
const loadInventory = () => import('./pages/InventoryPage')
const loadItems = () => import('./pages/ItemsPage')
const loadParties = () => import('./pages/PartiesPage')
const loadPayments = () => import('./pages/PaymentsPage')
const loadPurchases = () => import('./pages/PurchasesPage')
const loadQuotations = () => import('./pages/QuotationsPage')
const loadReports = () => import('./pages/ReportsPage')
const loadSales = () => import('./pages/SalesPage')
const loadTransactions = () => import('./pages/TransactionsPage')
const loadDesign = () => import('./pages/InvoiceDesignPage')
const loadPdfViewer = () => import('./pages/PdfViewerPage')

const PdfViewerPage = lazy(() => loadPdfViewer().then((m) => ({ default: m.PdfViewerPage })))

const DashboardPage = lazy(() => loadDashboard().then((m) => ({ default: m.DashboardPage })))
const DocumentReturnsPage = lazy(() =>
  loadReturns().then((m) => ({ default: m.DocumentReturnsPage })),
)
const ExpensesPage = lazy(() => loadExpenses().then((m) => ({ default: m.ExpensesPage })))
const InventoryPage = lazy(() => loadInventory().then((m) => ({ default: m.InventoryPage })))
const ItemsPage = lazy(() => loadItems().then((m) => ({ default: m.ItemsPage })))
const PartiesPage = lazy(() => loadParties().then((m) => ({ default: m.PartiesPage })))
const PaymentsPage = lazy(() => loadPayments().then((m) => ({ default: m.PaymentsPage })))
const PurchasesPage = lazy(() => loadPurchases().then((m) => ({ default: m.PurchasesPage })))
const QuotationsPage = lazy(() => loadQuotations().then((m) => ({ default: m.QuotationsPage })))
const ReportsPage = lazy(() => loadReports().then((m) => ({ default: m.ReportsPage })))
const SalesPage = lazy(() => loadSales().then((m) => ({ default: m.SalesPage })))
const TransactionsPage = lazy(() =>
  loadTransactions().then((m) => ({ default: m.TransactionsPage })),
)
const InvoiceDesignPage = lazy(() =>
  loadDesign().then((m) => ({ default: m.InvoiceDesignPage })),
)

const PRELOADERS: Record<AppTab, () => Promise<unknown>> = {
  dashboard: loadDashboard,
  parties: loadParties,
  items: loadItems,
  inventory: loadInventory,
  quotations: loadQuotations,
  sales: loadSales,
  purchases: loadPurchases,
  returns: loadReturns,
  'sales-returns': loadReturns,
  expenses: loadExpenses,
  reports: loadReports,
  transactions: loadTransactions,
  payments: loadPayments,
  design: loadDesign,
}

type NavEntry = {
  id: AppTab
  label: string
  icon: ReactNode
}

const NAV_GROUPS: { label: string; items: NavEntry[] }[] = [
  {
    label: 'Overview',
    items: [{ id: 'dashboard', label: 'Dashboard', icon: <IconDashboard size={17} /> }],
  },
  {
    label: 'Masters',
    items: [
      { id: 'parties', label: 'Parties', icon: <IconUsers size={17} /> },
      { id: 'items', label: 'Products & Services', icon: <IconPackage size={17} /> },
      { id: 'inventory', label: 'Inventory', icon: <IconWarehouse size={17} /> },
    ],
  },
  {
    label: 'Billing',
    items: [
      { id: 'quotations', label: 'Quotations', icon: <IconFileText size={17} /> },
      { id: 'sales', label: 'Sales Invoices', icon: <IconReceipt size={17} /> },
      { id: 'purchases', label: 'Purchases', icon: <IconShoppingBag size={17} /> },
      { id: 'sales-returns', label: 'Sales Returns', icon: <IconRotateCcw size={17} /> },
      { id: 'returns', label: 'Purchase Returns', icon: <IconRotateCcw size={17} /> },
    ],
  },
  {
    label: 'Finance',
    items: [
      { id: 'transactions', label: 'Transactions', icon: <IconList size={17} /> },
      { id: 'payments', label: 'Payments', icon: <IconWallet size={17} /> },
      { id: 'expenses', label: 'Expenses', icon: <IconCreditCard size={17} /> },
      { id: 'reports', label: 'Reports & GST', icon: <IconBarChart size={17} /> },
    ],
  },
  {
    label: 'Customize',
    items: [{ id: 'design', label: 'Invoice Design', icon: <IconPalette size={17} /> }],
  },
]

const ALL_NAV_ITEMS = NAV_GROUPS.flatMap((g) => g.items.map((item) => ({ ...item, group: g.label })))

const PREVIEW_PATH_RE = /^\/documents\/([0-9a-fA-F-]+)\/preview\/?$/

function App() {
  const previewMatch = window.location.pathname.match(PREVIEW_PATH_RE)
  if (previewMatch) {
    return (
      <Suspense fallback={<PageSkeleton />}>
        <PdfViewerPage documentId={previewMatch[1]} />
      </Suspense>
    )
  }
  return <BillBookWorkspace />
}

function BillBookWorkspace() {
  const queryClient = useQueryClient()
  const toast = useToast()
  const [tab, setTab] = useState<AppTab>('dashboard')
  const [editingDoc, setEditingDoc] = useState<{
    id: string
    mode: 'invoice' | 'quotation'
  } | null>(null)
  const [drawerOpen, setDrawerOpen] = useState(false)
  const [paletteOpen, setPaletteOpen] = useState(false)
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
    const updateOnlineStatus = () => {
      const online = navigator.onLine
      setIsOnline(online)
      if (online) toast.info('Back online.')
    }
    window.addEventListener('online', updateOnlineStatus)
    window.addEventListener('offline', updateOnlineStatus)
    return () => {
      window.removeEventListener('online', updateOnlineStatus)
      window.removeEventListener('offline', updateOnlineStatus)
    }
  }, [toast])

  useEffect(() => {
    if (!accessToken) return
    const onKeyDown = (event: KeyboardEvent) => {
      if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === 'k') {
        event.preventDefault()
        setPaletteOpen((prev) => !prev)
      } else if (event.key === 'Escape' && drawerOpen) {
        setDrawerOpen(false)
      }
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [accessToken, drawerOpen])

  const health = useQuery({
    queryKey: ['health'],
    queryFn: () => api<{ status: string; service: string }>('/health'),
    refetchInterval: 60_000,
  })

  const businesses = useQuery({
    queryKey: ['businesses'],
    queryFn: () => api<BusinessMembership[]>('/businesses'),
    enabled: Boolean(accessToken),
  })

  const navigate = useCallback((nextTab: AppTab) => {
    setEditingDoc(null)
    setTab(nextTab)
    setDrawerOpen(false)
    window.scrollTo({ top: 0, behavior: 'smooth' })
  }, [])

  const openEditDocument = useCallback((id: string, mode: 'invoice' | 'quotation') => {
    setEditingDoc({ id, mode })
    setTab(mode === 'quotation' ? 'quotations' : 'sales')
    setDrawerOpen(false)
    window.scrollTo({ top: 0, behavior: 'smooth' })
  }, [])

  const selectBusiness = useCallback(
    (nextId: string) => {
      if (nextId) {
        localStorage.setItem('billbook-business-id', nextId)
      } else {
        localStorage.removeItem('billbook-business-id')
      }
      setBusinessId(nextId)
      queryClient.invalidateQueries({
        predicate: (query) => query.queryKey[0] !== 'health' && query.queryKey[0] !== 'businesses',
      })
    },
    [queryClient],
  )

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

  const preloadRoute = useCallback(
    (target: AppTab) => {
      PRELOADERS[target]().catch(() => undefined)
      if (!resolvedBusinessId) return
      if (target === 'dashboard') {
        queryClient.prefetchQuery({
          queryKey: ['report-summary', resolvedBusinessId],
          queryFn: () => api('/reports/summary'),
        })
      } else if (target === 'parties') {
        queryClient.prefetchQuery({
          queryKey: ['parties', '', 0, 20],
          queryFn: () => api('/parties?limit=20&offset=0'),
        })
      } else if (target === 'items') {
        queryClient.prefetchQuery({
          queryKey: ['items', '', 0, 20],
          queryFn: () => api('/items?limit=20&offset=0'),
        })
      } else if (target === 'inventory') {
        queryClient.prefetchQuery({
          queryKey: ['inventory', 0, 20],
          queryFn: () => api('/inventory?limit=20&offset=0'),
        })
      } else if (target === 'transactions') {
        queryClient.prefetchQuery({
          queryKey: ['transactions', '', 0, 20],
          queryFn: () => api('/transactions?limit=20&offset=0'),
        })
      }
    },
    [queryClient, resolvedBusinessId],
  )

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
      toast.info('Signed out safely.')
    },
  })

  const commandActions = useMemo(
    () =>
      ALL_NAV_ITEMS.map((item) => ({
        id: item.id,
        label: item.label,
        group: item.group,
        icon: item.icon,
        onSelect: () => navigate(item.id),
      })),
    [navigate],
  )

  if (!accessToken) {
    return (
      <AuthScreen
        sessionExpired={sessionExpired}
        onAuthenticated={(auth) => {
          localStorage.setItem('billbook-access-token', auth.access_token)
          localStorage.setItem('billbook-refresh-token', auth.refresh_token)
          setSessionExpired(false)
          setAccessToken(auth.access_token)
          toast.success('Welcome to BillBook!')
        }}
      />
    )
  }

  const activeBusiness = businessList.find((b) => b.id === resolvedBusinessId)
  const activeNav = ALL_NAV_ITEMS.find((item) => item.id === tab)
  const healthStatus = health.isError ? 'down' : health.data ? 'ok' : ''

  return (
    <div className={`app-shell ${drawerOpen ? 'nav-open' : ''}`}>
      <a className="skip-link" href="#main-content">
        Skip to main content
      </a>

      <div
        className="drawer-backdrop"
        aria-hidden="true"
        onClick={() => setDrawerOpen(false)}
      />

      <aside className="sidebar" aria-label="Sidebar">
        <div className="sidebar-header">
          <div className="brand">
            <span className="brand-mark" aria-hidden="true">
              <IconReceipt size={17} />
            </span>
            BillBook
          </div>
          <button
            className="sidebar-close"
            type="button"
            aria-label="Close navigation"
            onClick={() => setDrawerOpen(false)}
          >
            <IconX size={18} />
          </button>
        </div>

        <nav className="sidebar-nav" aria-label="Primary navigation">
          {NAV_GROUPS.map((group) => (
            <div key={group.label} className="nav-group">
              <div className="nav-group-label">{group.label}</div>
              {group.items.map((item) => (
                <button
                  key={item.id}
                  type="button"
                  className={`nav-item ${tab === item.id ? 'active' : ''}`}
                  aria-current={tab === item.id ? 'page' : undefined}
                  onMouseEnter={() => preloadRoute(item.id)}
                  onFocus={() => preloadRoute(item.id)}
                  onClick={() => navigate(item.id)}
                >
                  {item.icon}
                  <span>{item.label}</span>
                </button>
              ))}
            </div>
          ))}
        </nav>

        <div className="sidebar-footer">
          <button
            type="button"
            className="sidebar-shortcut-hint"
            onClick={() => setPaletteOpen(true)}
          >
            <span>
              <IconSearch size={14} /> Quick jump
            </span>
            <span className="kbd">⌘K</span>
          </button>
        </div>
      </aside>

      <div className="app-main">
        {!isOnline && (
          <p className="offline-banner" role="status">
            <IconWifiOff size={16} />
            You are offline. Changes cannot be saved until you reconnect.
          </p>
        )}

        <header className="topbar">
          <div className="topbar-left">
            <button
              className="menu-toggle"
              type="button"
              aria-label="Open navigation menu"
              onClick={() => setDrawerOpen(true)}
            >
              <IconMenu size={18} />
            </button>
            <span className="topbar-title">{activeNav?.label ?? 'BillBook'}</span>
            <button
              type="button"
              className="cmd-trigger"
              onClick={() => setPaletteOpen(true)}
              aria-label="Open quick navigation (Command+K)"
            >
              <IconSearch size={14} />
              <span className="cmd-trigger-label">Jump to…</span>
              <span className="kbd kbd-light">⌘K</span>
            </button>
          </div>

          <div className="topbar-actions">
            <span className={`health-chip ${healthStatus}`} role="status">
              <span className="health-dot" aria-hidden="true" />
              {health.isError ? 'API offline' : health.data ? 'Live' : 'Connecting'}
            </span>
            {businessList.length > 0 && (
              <select
                aria-label="Active business"
                className="business-select"
                value={resolvedBusinessId}
                onChange={(event) => {
                  const nextId = event.target.value
                  selectBusiness(nextId)
                  const nextBiz = businessList.find((b) => b.id === nextId)
                  if (nextBiz) toast.info(`Switched to ${nextBiz.name}`)
                }}
              >
                {businessList.map((business) => (
                  <option key={business.id} value={business.id}>
                    {business.name}
                  </option>
                ))}
              </select>
            )}
            {activeBusiness && <span className="role-badge">{activeBusiness.role}</span>}
            <button
              className="ghost-btn"
              type="button"
              disabled={logout.isPending}
              onClick={() => logout.mutate()}
              aria-label="Sign out"
            >
              <IconLogOut size={16} />
              <span className="cmd-trigger-label">Sign out</span>
            </button>
          </div>
        </header>

        <main id="main-content" key={tab}>
          <Suspense fallback={<PageSkeleton />}>
            {tab === 'dashboard' && (
              <DashboardPage
                enabled={Boolean(resolvedBusinessId)}
                businesses={businessList}
                businessesLoading={businesses.isLoading}
                activeBusinessId={resolvedBusinessId}
                onSelectBusiness={selectBusiness}
                onBusinessCreated={selectBusiness}
                onNavigate={navigate}
              />
            )}
            {tab === 'parties' && (
              <PartiesPage
                enabled={Boolean(resolvedBusinessId)}
                onGoDashboard={() => navigate('dashboard')}
              />
            )}
            {tab === 'items' && (
              <ItemsPage
                enabled={Boolean(resolvedBusinessId)}
                onGoDashboard={() => navigate('dashboard')}
              />
            )}
            {tab === 'inventory' && (
              <InventoryPage
                enabled={Boolean(resolvedBusinessId)}
                onGoDashboard={() => navigate('dashboard')}
              />
            )}
            {tab === 'quotations' && (
              <QuotationsPage
                enabled={Boolean(resolvedBusinessId)}
                business={activeBusiness}
                editingDocumentId={editingDoc?.mode === 'quotation' ? editingDoc.id : null}
                onEditQuotation={(id) => openEditDocument(id, 'quotation')}
                onCancelEdit={() => setEditingDoc(null)}
              />
            )}
            {tab === 'sales' && (
              <SalesPage
                enabled={Boolean(resolvedBusinessId)}
                business={activeBusiness}
                editingDocumentId={editingDoc?.mode === 'invoice' ? editingDoc.id : null}
                onCancelEdit={() => setEditingDoc(null)}
              />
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
            {tab === 'transactions' && (
              <TransactionsPage
                enabled={Boolean(resolvedBusinessId)}
                onEditDocument={openEditDocument}
              />
            )}
            {tab === 'payments' && <PaymentsPage enabled={Boolean(resolvedBusinessId)} />}
            {tab === 'design' && (
              <InvoiceDesignPage
                enabled={Boolean(resolvedBusinessId)}
                activeBusiness={activeBusiness}
              />
            )}
          </Suspense>
        </main>
      </div>

      {paletteOpen && (
        <CommandPalette
          open
          onClose={() => setPaletteOpen(false)}
          navActions={commandActions}
          businesses={businessList}
          activeBusinessId={resolvedBusinessId}
          onSelectBusiness={(nextId) => {
            selectBusiness(nextId)
            const nextBiz = businessList.find((b) => b.id === nextId)
            if (nextBiz) toast.info(`Switched to ${nextBiz.name}`)
          }}
        />
      )}
    </div>
  )
}

export default App
