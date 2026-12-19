import { useState } from 'react'
import type { FormEvent } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { SetupRequired } from '../components/SetupRequired'
import { api, formatMoney } from '../lib/api'
import type { Item } from '../types'

export function ItemsPage({ enabled }: { enabled: boolean }) {
  const queryClient = useQueryClient()
  const [search, setSearch] = useState('')
  const [editingId, setEditingId] = useState<string | null>(null)
  const [name, setName] = useState('')
  const [itemCode, setItemCode] = useState('')
  const [hsnSac, setHsnSac] = useState('')
  const [unit, setUnit] = useState('pcs')
  const [price, setPrice] = useState('')
  const [purchasePrice, setPurchasePrice] = useState('')
  const [taxRate, setTaxRate] = useState('0')
  const [lowStock, setLowStock] = useState('0')

  const items = useQuery({
    queryKey: ['items', search],
    queryFn: () =>
      api<Item[]>(search.trim() ? `/items?q=${encodeURIComponent(search.trim())}` : '/items'),
    enabled,
  })

  const resetForm = () => {
    setEditingId(null)
    setName('')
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
    onSuccess: () => {
      resetForm()
      queryClient.invalidateQueries({ queryKey: ['items'] })
      queryClient.invalidateQueries({ queryKey: ['inventory'] })
    },
  })

  const startEdit = (item: Item) => {
    setEditingId(item.id)
    setName(item.name)
    setItemCode(item.item_code ?? '')
    setHsnSac(item.hsn_sac ?? '')
    setUnit(item.unit)
    setPrice((item.sale_price_minor / 100).toFixed(2))
    setPurchasePrice((item.purchase_price_minor / 100).toFixed(2))
    setTaxRate((item.tax_rate_basis_points / 100).toFixed(2))
    setLowStock((item.low_stock_quantity_minor / 1000).toString())
  }

  if (!enabled) return <SetupRequired />
  return (
    <section className="page">
      <h1>Items</h1>
      <form
        className="panel"
        onSubmit={(event: FormEvent) => {
          event.preventDefault()
          save.mutate()
        }}
      >
        <div className="form-grid">
          <label>
            Item name
            <input
              placeholder="Item name"
              value={name}
              onChange={(event) => setName(event.target.value)}
              required
            />
          </label>
          <label>
            Item code
            <input
              placeholder="SKU / code (optional)"
              value={itemCode}
              onChange={(event) => setItemCode(event.target.value)}
            />
          </label>
          <label>
            HSN / SAC
            <input
              placeholder="e.g. 1006"
              value={hsnSac}
              onChange={(event) => setHsnSac(event.target.value)}
            />
          </label>
          <label>
            Unit
            <input
              placeholder="pcs, kg, box"
              value={unit}
              onChange={(event) => setUnit(event.target.value)}
              required
            />
          </label>
          <label>
            Sale price (₹)
            <input
              placeholder="Sale price"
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
              placeholder="Purchase price"
              type="number"
              min="0"
              step="0.01"
              value={purchasePrice}
              onChange={(event) => setPurchasePrice(event.target.value)}
            />
          </label>
          <label>
            GST rate (%)
            <input
              placeholder="GST rate %"
              type="number"
              min="0"
              max="100"
              step="0.01"
              value={taxRate}
              onChange={(event) => setTaxRate(event.target.value)}
              required
            />
          </label>
          <label>
            Low-stock level
            <input
              placeholder="Low-stock level"
              type="number"
              min="0"
              step="0.001"
              value={lowStock}
              onChange={(event) => setLowStock(event.target.value)}
              required
            />
          </label>
        </div>
        <div className="inline-actions">
          <button className="primary" disabled={save.isPending}>
            {editingId ? 'Save item' : 'Add item'}
          </button>
          {editingId && (
            <button className="text-button" type="button" onClick={resetForm}>
              Cancel
            </button>
          )}
        </div>
      </form>
      {save.isError && <p className="error">{save.error.message}</p>}
      <div className="panel">
        <input
          aria-label="Search items"
          placeholder="Search items by name, code, barcode, or HSN"
          value={search}
          onChange={(event) => setSearch(event.target.value)}
        />
      </div>
      <div className="table-wrap">
        <table>
          <thead>
            <tr>
              <th>Name</th>
              <th>Code</th>
              <th>HSN</th>
              <th>Unit</th>
              <th>Sale price</th>
              <th>GST</th>
              <th></th>
            </tr>
          </thead>
          <tbody>
            {items.data?.map((item) => (
              <tr key={item.id}>
                <td>{item.name}</td>
                <td>{item.item_code ?? '-'}</td>
                <td>{item.hsn_sac ?? '-'}</td>
                <td>{item.unit}</td>
                <td>{formatMoney(item.sale_price_minor)}</td>
                <td>{(item.tax_rate_basis_points / 100).toFixed(2)}%</td>
                <td>
                  <button className="text-button" type="button" onClick={() => startEdit(item)}>
                    Edit
                  </button>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </section>
  )
}
