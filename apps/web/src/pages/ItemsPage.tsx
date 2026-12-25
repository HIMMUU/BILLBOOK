import { useRef, useState } from 'react'
import type { FormEvent } from 'react'
import { keepPreviousData, useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { EmptyState } from '../components/EmptyState'
import { IconAlert, IconEdit, IconPackage, IconPlus, IconSearch, IconX } from '../components/Icons'
import { Pagination } from '../components/Pagination'
import { SetupRequired } from '../components/SetupRequired'
import { TableSkeleton } from '../components/Skeleton'
import { useToast } from '../lib/useToast'
import { GST_RATE_OPTIONS, api, formatMoney } from '../lib/api'
import { useDebouncedValue } from '../lib/useDebouncedValue'
import type { Item } from '../types'

function buildItemsPath(q: string, page: number, pageSize: number) {
  const params = new URLSearchParams()
  if (q.trim()) params.set('q', q.trim())
  params.set('limit', String(pageSize))
  params.set('offset', String(page * pageSize))
  return `/items?${params.toString()}`
}

export function ItemsPage({
  enabled,
  onGoDashboard,
}: {
  enabled: boolean
  onGoDashboard?: () => void
}) {
  const queryClient = useQueryClient()
  const toast = useToast()
  const formRef = useRef<HTMLFormElement>(null)
  const [search, setSearch] = useState('')
  const debouncedSearch = useDebouncedValue(search, 250)
  const [page, setPage] = useState(0)
  const [pageSize, setPageSize] = useState(20)
  const [formOpen, setFormOpen] = useState(false)
  const [editingId, setEditingId] = useState<string | null>(null)
  const [name, setName] = useState('')
  const [description, setDescription] = useState('')
  const [itemCode, setItemCode] = useState('')
  const [hsnSac, setHsnSac] = useState('')
  const [unit, setUnit] = useState('pcs')
  const [price, setPrice] = useState('')
  const [purchasePrice, setPurchasePrice] = useState('')
  const [taxRate, setTaxRate] = useState('0')
  const [lowStock, setLowStock] = useState('0')

  const items = useQuery({
    queryKey: ['items', debouncedSearch, page, pageSize],
    queryFn: () => api<Item[]>(buildItemsPath(debouncedSearch, page, pageSize)),
    placeholderData: keepPreviousData,
    enabled,
  })

  const prefetchNext = () => {
    queryClient.prefetchQuery({
      queryKey: ['items', debouncedSearch, page + 1, pageSize],
      queryFn: () => api<Item[]>(buildItemsPath(debouncedSearch, page + 1, pageSize)),
    })
  }

  const resetForm = () => {
    setEditingId(null)
    setFormOpen(false)
    setName('')
    setDescription('')
    setItemCode('')
    setHsnSac('')
    setUnit('pcs')
    setPrice('')
    setPurchasePrice('')
    setTaxRate('0')
    setLowStock('0')
  }

  const save = useMutation({
    mutationFn: () => {
      const payload = {
        name,
        description: description.trim() || null,
        item_code: itemCode || null,
        barcode: null,
        hsn_sac: hsnSac || null,
        unit: unit || 'pcs',
        sale_price_minor: Math.round(Number(price) * 100),
        purchase_price_minor: Math.round(Number(purchasePrice || '0') * 100),
        tax_rate_basis_points: Math.round(Number(taxRate) * 100),
        low_stock_quantity_minor: Math.round(Number(lowStock) * 1000),
      }
      return editingId
        ? api<Item>(`/items/${editingId}`, {
            method: 'PUT',
            body: JSON.stringify(payload),
          })
        : api<Item>('/items', {
            method: 'POST',
            body: JSON.stringify(payload),
          })
    },
    onSuccess: (item) => {
      const wasEdit = Boolean(editingId)
      resetForm()
      queryClient.invalidateQueries({ queryKey: ['items'] })
      queryClient.invalidateQueries({ queryKey: ['inventory'] })
      toast.success(wasEdit ? `Updated "${item.name}".` : `Added "${item.name}".`)
    },
    onError: (err: Error) => toast.error(err.message),
  })

  const startEdit = (item: Item) => {
    setEditingId(item.id)
    setFormOpen(true)
    setName(item.name)
    setDescription(item.description ?? '')
    setItemCode(item.item_code ?? '')
    setHsnSac(item.hsn_sac ?? '')
    setUnit(item.unit)
    setPrice((item.sale_price_minor / 100).toFixed(2))
    setPurchasePrice((item.purchase_price_minor / 100).toFixed(2))
    setTaxRate((item.tax_rate_basis_points / 100).toString())
    setLowStock((item.low_stock_quantity_minor / 1000).toString())
    window.setTimeout(() => {
      formRef.current?.scrollIntoView({ behavior: 'smooth', block: 'start' })
    }, 60)
  }

  if (!enabled) return <SetupRequired onGoDashboard={onGoDashboard} />
  const rows = items.data ?? []

  return (
    <section className="page">
      <div className="page-header">
        <div className="page-header-copy">
          <h1>Products &amp; Services</h1>
          <p className="page-subtitle">
            Store HSN/SAC codes, GST percentages, 4–5 line descriptions, and reorder thresholds.
          </p>
        </div>
        <button
          className={formOpen ? 'secondary-btn' : 'primary'}
          type="button"
          onClick={() => (formOpen ? resetForm() : setFormOpen(true))}
        >
          {formOpen ? (
            <>
              <IconX size={16} /> Close form
            </>
          ) : (
            <>
              <IconPlus size={16} /> Add product
            </>
          )}
        </button>
      </div>

      {formOpen && (
        <form
          ref={formRef}
          className="panel"
          onSubmit={(event: FormEvent) => {
            event.preventDefault()
            save.mutate()
          }}
        >
          <h2>{editingId ? 'Edit product' : 'New product or service'}</h2>
          <div className="form-grid">
            <label>
              Product name
              <input
                placeholder="Product or service name"
                value={name}
                onChange={(event) => setName(event.target.value)}
                required
              />
            </label>
            <label>
              HSN / SAC code
              <input
                placeholder="e.g. 8471 or 9983"
                value={hsnSac}
                onChange={(event) => setHsnSac(event.target.value)}
              />
            </label>
            <label>
              Unit
              <input
                placeholder="pcs, kg, box, hrs"
                value={unit}
                onChange={(event) => setUnit(event.target.value)}
                required
              />
            </label>
            <label>
              Rate / Sale price (₹)
              <input
                placeholder="0.00"
                type="number"
                min="0"
                step="0.01"
                value={price}
                onChange={(event) => setPrice(event.target.value)}
                required
              />
            </label>
            <label>
              Purchase price (₹)
              <input
                placeholder="0.00"
                type="number"
                min="0"
                step="0.01"
                value={purchasePrice}
                onChange={(event) => setPurchasePrice(event.target.value)}
              />
            </label>
            <label>
              GST percentage
              <select
                value={GST_RATE_OPTIONS.some((o) => o.value === taxRate) ? taxRate : 'custom'}
                onChange={(event) => {
                  if (event.target.value !== 'custom') setTaxRate(event.target.value)
                }}
              >
                {GST_RATE_OPTIONS.map((option) => (
                  <option key={option.value} value={option.value}>
                    {option.label}
                  </option>
                ))}
                {!GST_RATE_OPTIONS.some((o) => o.value === taxRate) && (
                  <option value="custom">Custom ({taxRate}%)</option>
                )}
              </select>
            </label>
            <label>
              Custom GST (%)
              <input
                placeholder="0 for No GST"
                type="number"
                min="0"
                max="100"
                step="0.01"
                value={taxRate}
                onChange={(event) => setTaxRate(event.target.value)}
              />
            </label>
            <label>
              Item code (optional)
              <input
                placeholder="SKU / code"
                value={itemCode}
                onChange={(event) => setItemCode(event.target.value)}
              />
            </label>
            <label>
              Low-stock alert level
              <input
                placeholder="0"
                type="number"
                min="0"
                step="0.001"
                value={lowStock}
                onChange={(event) => setLowStock(event.target.value)}
              />
            </label>
          </div>
          <label className="full-width-field">
            Product detail (4–5 line short summary printed on Invoice &amp; Quotation PDF)
            <textarea
              rows={4}
              placeholder="Write a 4–5 line summary covering key specifications, scope, warranty, or delivery details…"
              value={description}
              onChange={(event) => setDescription(event.target.value)}
            />
          </label>
          {save.isError && (
            <div className="error-banner" role="alert">
              <IconAlert size={16} />
              <span>{save.error.message}</span>
            </div>
          )}
          <div className="inline-actions">
            <button className="primary" type="submit" disabled={save.isPending}>
              {save.isPending && <span className="btn-spinner" aria-hidden="true" />}
              {editingId ? 'Save changes' : 'Create product'}
            </button>
            <button className="secondary-btn" type="button" onClick={resetForm}>
              Cancel
            </button>
          </div>
        </form>
      )}

      <div className="panel-toolbar">
        <div className="search-field">
          <IconSearch size={16} />
          <input
            aria-label="Search items"
            placeholder="Search by name, details, SKU, barcode, or HSN/SAC…"
            value={search}
            onChange={(event) => {
              setSearch(event.target.value)
              setPage(0)
            }}
          />
          {search && (
            <button
              type="button"
              className="search-clear"
              aria-label="Clear search"
              onClick={() => {
                setSearch('')
                setPage(0)
              }}
            >
              <IconX size={14} />
            </button>
          )}
        </div>
      </div>

      {items.isError && (
        <div className="error-banner" role="alert">
          <IconAlert size={16} />
          <span>{items.error.message}</span>
        </div>
      )}

      {items.isLoading ? (
        <TableSkeleton rows={6} cols={6} />
      ) : (
        <div className={`table-card ${items.isPlaceholderData ? 'is-refetching' : ''}`}>
          {rows.length === 0 ? (
            <EmptyState
              icon={<IconPackage size={22} />}
              title={debouncedSearch.trim() ? 'No matching products' : 'No products added yet'}
              description={
                debouncedSearch.trim()
                  ? `No catalog items match "${debouncedSearch.trim()}".`
                  : 'Create your product or service catalog for one-click billing and stock tracking.'
              }
              action={
                !debouncedSearch.trim() && (
                  <button className="primary" type="button" onClick={() => setFormOpen(true)}>
                    <IconPlus size={16} /> Add your first product
                  </button>
                )
              }
            />
          ) : (
            <div className="table-wrap">
              <table>
                <thead>
                  <tr>
                    <th>Product &amp; Detail</th>
                    <th>HSN / SAC</th>
                    <th>Unit</th>
                    <th className="num">Sale price</th>
                    <th>GST</th>
                    <th style={{ textAlign: 'right' }}>Actions</th>
                  </tr>
                </thead>
                <tbody>
                  {rows.map((item) => (
                    <tr key={item.id}>
                      <td>
                        <strong>{item.name}</strong>
                        {item.item_code && (
                          <span className="muted mono" style={{ marginLeft: 8 }}>
                            {item.item_code}
                          </span>
                        )}
                        {item.description && <div className="item-summary">{item.description}</div>}
                      </td>
                      <td className="mono">{item.hsn_sac ?? <span className="muted">—</span>}</td>
                      <td>{item.unit}</td>
                      <td className="num">
                        <strong>{formatMoney(item.sale_price_minor)}</strong>
                      </td>
                      <td>
                        {item.tax_rate_basis_points === 0 ? (
                          <span className="status-pill">No GST</span>
                        ) : (
                          <span className="status-pill status-settled">
                            {(item.tax_rate_basis_points / 100).toFixed(
                              item.tax_rate_basis_points % 100 === 0 ? 0 : 2,
                            )}
                            %
                          </span>
                        )}
                      </td>
                      <td style={{ textAlign: 'right' }}>
                        <button
                          className="text-button"
                          type="button"
                          onClick={() => startEdit(item)}
                        >
                          <IconEdit size={14} /> Edit
                        </button>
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
            itemCount={rows.length}
            isFetching={items.isFetching}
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
