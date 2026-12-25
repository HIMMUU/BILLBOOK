import { IconChevronLeft, IconChevronRight } from './Icons'

export function Pagination({
  page,
  pageSize,
  itemCount,
  isFetching,
  onPageChange,
  onPageSizeChange,
  pageSizeOptions = [20, 50, 100],
  onPrefetchNext,
}: {
  page: number
  pageSize: number
  itemCount: number
  isFetching?: boolean
  onPageChange: (nextPage: number) => void
  onPageSizeChange: (nextSize: number) => void
  pageSizeOptions?: number[]
  onPrefetchNext?: () => void
}) {
  const hasPrev = page > 0
  const hasNext = itemCount === pageSize
  const start = itemCount === 0 ? 0 : page * pageSize + 1
  const end = page * pageSize + itemCount

  if (page === 0 && itemCount === 0) return null

  return (
    <nav className="pagination-bar" aria-label="Pagination">
      <span>
        {itemCount === 0
          ? 'No records on this page'
          : `Showing ${start}–${end}${hasNext ? '+' : ''}`}
        {isFetching ? ' · Updating…' : ''}
      </span>
      <div className="pagination-controls">
        <label className="pagination-size">
          Rows
          <select
            aria-label="Rows per page"
            value={pageSize}
            onChange={(event) => onPageSizeChange(Number(event.target.value))}
          >
            {pageSizeOptions.map((size) => (
              <option key={size} value={size}>
                {size}
              </option>
            ))}
          </select>
        </label>
        <button
          className="ghost-btn"
          type="button"
          disabled={!hasPrev}
          onClick={() => onPageChange(page - 1)}
          aria-label="Previous page"
        >
          <IconChevronLeft size={16} />
          Prev
        </button>
        <span style={{ fontWeight: 600, color: 'var(--text-primary)', padding: '0 4px' }}>
          Page {page + 1}
        </span>
        <button
          className="ghost-btn"
          type="button"
          disabled={!hasNext}
          onMouseEnter={() => hasNext && onPrefetchNext?.()}
          onFocus={() => hasNext && onPrefetchNext?.()}
          onClick={() => onPageChange(page + 1)}
          aria-label="Next page"
        >
          Next
          <IconChevronRight size={16} />
        </button>
      </div>
    </nav>
  )
}
