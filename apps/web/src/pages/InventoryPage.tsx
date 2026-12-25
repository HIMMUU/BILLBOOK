import { useState } from 'react'
import { keepPreviousData, useQuery, useQueryClient } from '@tanstack/react-query'
import { EmptyState } from '../components/EmptyState'
import { IconAlert, IconWarehouse } from '../components/Icons'
import { Pagination } from '../components/Pagination'
import { SetupRequired } from '../components/SetupRequired'
import { TableSkeleton } from '../components/Skeleton'
import { api } from '../lib/api'
import type { StockSummary } from '../types'

function buildInventoryPath(page: number, pageSize: number) {
  return `/inventory?limit=${pageSize}&offset=${page * pageSize}`
}

export function InventoryPage({
  enabled,
  onGoDashboard,
}: {
  enabled: boolean
  onGoDashboard?: () => void
}) {
  const queryClient = useQueryClient()
  const [page, setPage] = useState(0)
  const [pageSize, setPageSize] = useState(20)
  const [onlyLow, setOnlyLow] = useState(false)

  const inventory = useQuery({
    queryKey: ['inventory', page, pageSize],
    queryFn: () => api<StockSummary[]>(buildInventoryPath(page, pageSize)),
    placeholderData: keepPreviousData,
    enabled,
  })

  const prefetchNext = () => {
    queryClient.prefetchQuery({
      queryKey: ['inventory', page + 1, pageSize],
      queryFn: () => api<StockSummary[]>(buildInventoryPath(page + 1, pageSize)),
    })
  }

  if (!enabled) return <SetupRequired onGoDashboard={onGoDashboard} />
  const rawRows = inventory.data ?? []
  const lowCount = rawRows.filter((i) => i.is_low_stock).length
  const rows = onlyLow ? rawRows.filter((i) => i.is_low_stock) : rawRows

  return (
    <section className="page">
      <div className="page-header">
        <div className="page-header-copy">
          <h1>Inventory</h1>
          <p className="page-subtitle">
            Real-time stock balances computed directly from the stock movement ledger.
          </p>
        </div>
        <div className="filter-pills" role="group" aria-label="Filter stock status">
          <button
            type="button"
            className={`filter-pill ${!onlyLow ? 'active' : ''}`}
            onClick={() => setOnlyLow(false)}
          >
            All ({rawRows.length})
          </button>
          <button
            type="button"
            className={`filter-pill ${onlyLow ? 'active' : ''}`}
            onClick={() => setOnlyLow(true)}
          >
            Low stock ({lowCount})
          </button>
        </div>
      </div>

      {inventory.isError && (
        <div className="error-banner" role="alert">
          <IconAlert size={16} />
          <span>{inventory.error.message}</span>
        </div>
      )}

      {inventory.isLoading ? (
        <TableSkeleton rows={6} cols={4} />
      ) : (
        <div className={`table-card ${inventory.isPlaceholderData ? 'is-refetching' : ''}`}>
          {rows.length === 0 ? (
            <EmptyState
              icon={<IconWarehouse size={22} />}
              title={onlyLow ? 'No low-stock items on this page' : 'No inventory items yet'}
              description={
                onlyLow
                  ? 'Every item shown on this page is above its reorder threshold.'
                  : 'Add products and record purchases or sales to see live stock movements.'
              }
            />
          ) : (
            <div className="table-wrap">
              <table>
                <thead>
                  <tr>
                    <th>Item</th>
                    <th className="num">On hand</th>
                    <th className="num">Low-stock level</th>
                    <th>Status</th>
                  </tr>
                </thead>
                <tbody>
                  {rows.map((item) => (
                    <tr key={item.item_id}>
                      <td>
                        <strong>{item.name}</strong>
                        {item.item_code && (
                          <span className="muted mono" style={{ marginLeft: 8 }}>
                            {item.item_code}
                          </span>
                        )}
                      </td>
                      <td className="num">
                        <strong>{(item.on_hand_quantity_minor / 1000).toFixed(3)}</strong>{' '}
                        <span className="muted">{item.unit}</span>
                      </td>
                      <td className="num">
                        {(item.low_stock_quantity_minor / 1000).toFixed(3)}{' '}
                        <span className="muted">{item.unit}</span>
                      </td>
                      <td>
                        <span
                          className={`status-pill ${item.is_low_stock ? 'status-overdue' : 'status-paid'}`}
                        >
                          {item.is_low_stock ? 'Low stock' : 'In stock'}
                        </span>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
          <Pagination
            page={page}
            pageSize={pageSize}
            itemCount={rawRows.length}
            isFetching={inventory.isFetching}
            onPageChange={setPage}
            onPageSizeChange={(next) => {
              setPageSize(next)
              setPage(0)
            }}
            onPrefetchNext={prefetchNext}
          />
        </div>
      )}
    </section>
  )
}
