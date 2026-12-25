import { useEffect, useMemo, useRef, useState } from 'react'
import type { ReactNode } from 'react'
import { IconBuilding, IconSearch } from './Icons'
import type { AppTab, BusinessMembership } from '../types'

export type CommandItem = {
  id: string
  group: string
  label: string
  keywords?: string
  icon: ReactNode
  shortcut?: string
  run: () => void
}

export function CommandPalette({
  open,
  onClose,
  navActions,
  businesses,
  activeBusinessId,
  onSelectBusiness,
}: {
  open: boolean
  onClose: () => void
  navActions: { id: AppTab; label: string; group: string; icon: ReactNode; onSelect: () => void }[]
  businesses: BusinessMembership[]
  activeBusinessId: string
  onSelectBusiness: (id: string) => void
}) {
  const [query, setQuery] = useState('')
  const [selectedIndex, setSelectedIndex] = useState(0)
  const inputRef = useRef<HTMLInputElement>(null)

  const items = useMemo<CommandItem[]>(() => {
    const base: CommandItem[] = navActions.map((nav) => ({
      id: `nav-${nav.id}`,
      group: nav.group,
      label: nav.label,
      keywords: nav.group,
      icon: nav.icon,
      run: () => {
        nav.onSelect()
        onClose()
      },
    }))
    const bizItems: CommandItem[] = businesses
      .filter((b) => b.id !== activeBusinessId)
      .map((b) => ({
        id: `biz-${b.id}`,
        group: 'Switch business',
        label: `${b.name} (${b.role})`,
        keywords: b.gstin ?? '',
        icon: <IconBuilding size={16} />,
        run: () => {
          onSelectBusiness(b.id)
          onClose()
        },
      }))
    return [...base, ...bizItems]
  }, [navActions, businesses, activeBusinessId, onSelectBusiness, onClose])

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase()
    if (!q) return items
    return items.filter(
      (item) =>
        item.label.toLowerCase().includes(q) ||
        item.group.toLowerCase().includes(q) ||
        (item.keywords ?? '').toLowerCase().includes(q),
    )
  }, [items, query])

  const safeIndex = filtered.length === 0 ? 0 : Math.min(selectedIndex, filtered.length - 1)

  useEffect(() => {
    if (!open) return
    const timer = window.setTimeout(() => inputRef.current?.focus(), 10)
    return () => window.clearTimeout(timer)
  }, [open])

  useEffect(() => {
    if (!open) return
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault()
        onClose()
      } else if (event.key === 'ArrowDown') {
        event.preventDefault()
        setSelectedIndex((prev) => (filtered.length ? (prev + 1) % filtered.length : 0))
      } else if (event.key === 'ArrowUp') {
        event.preventDefault()
        setSelectedIndex((prev) =>
          filtered.length ? (prev - 1 + filtered.length) % filtered.length : 0,
        )
      } else if (event.key === 'Enter' && filtered[safeIndex]) {
        event.preventDefault()
        filtered[safeIndex].run()
      }
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [open, filtered, safeIndex, onClose])

  if (!open) return null

  const grouped = new Map<string, { item: CommandItem; flatIndex: number }[]>()
  filtered.forEach((item, flatIndex) => {
    const list = grouped.get(item.group) ?? []
    list.push({ item, flatIndex })
    grouped.set(item.group, list)
  })

  return (
    <div
      className="cmd-overlay"
      role="dialog"
      aria-modal="true"
      aria-label="Quick navigation"
      onClick={(event) => {
        if (event.target === event.currentTarget) onClose()
      }}
    >
      <div className="cmd-dialog">
        <div className="cmd-input-row">
          <IconSearch size={18} />
          <input
            ref={inputRef}
            placeholder="Jump to a page or switch business…"
            value={query}
            onChange={(event) => {
              setQuery(event.target.value)
              setSelectedIndex(0)
            }}
          />
          <span className="kbd kbd-light">Esc</span>
        </div>
        <div className="cmd-list">
          {filtered.length === 0 ? (
            <p className="muted" style={{ padding: '20px 12px', textAlign: 'center', margin: 0 }}>
              No matching pages or businesses.
            </p>
          ) : (
            Array.from(grouped.entries()).map(([group, entries]) => (
              <div key={group}>
                <div className="cmd-group-label">{group}</div>
                {entries.map(({ item, flatIndex }) => (
                  <button
                    key={item.id}
                    type="button"
                    className={`cmd-item ${flatIndex === safeIndex ? 'selected' : ''}`}
                    onMouseEnter={() => setSelectedIndex(flatIndex)}
                    onClick={item.run}
                  >
                    <span className="cmd-item-left">
                      {item.icon}
                      {item.label}
                    </span>
                  </button>
                ))}
              </div>
            ))
          )}
        </div>
        <div className="cmd-footer">
          <span>↑↓ Navigate</span>
          <span>↵ Select</span>
          <span>Esc Close</span>
        </div>
      </div>
    </div>
  )
}
