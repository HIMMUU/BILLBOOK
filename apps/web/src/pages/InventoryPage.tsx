import { useQuery } from '@tanstack/react-query'
import { SetupRequired } from '../components/SetupRequired'
import { api } from '../lib/api'
import type { StockSummary } from '../types'

export function InventoryPage({ enabled }: { enabled: boolean }) {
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
          <thead>
            <tr>
              <th>Item</th>
              <th>On hand</th>
              <th>Low-stock level</th>
              <th>Status</th>
            </tr>
          </thead>
          <tbody>
            {inventory.data?.map((item) => (
              <tr key={item.item_id}>
                <td>
                  {item.name}
                  {item.item_code ? ` · ${item.item_code}` : ''}
                </td>
                <td>
                  {(item.on_hand_quantity_minor / 1000).toFixed(3)} {item.unit}
                </td>
                <td>
                  {(item.low_stock_quantity_minor / 1000).toFixed(3)} {item.unit}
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
            {inventory.data?.length === 0 && (
              <tr>
                <td colSpan={4}>No inventory items yet.</td>
              </tr>
            )}
          </tbody>
        </table>
      </div>
    </section>
  )
}
