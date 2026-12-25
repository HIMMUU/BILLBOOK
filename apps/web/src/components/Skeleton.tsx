export function Skeleton({
  className = '',
  width,
  height,
}: {
  className?: string
  width?: string | number
  height?: string | number
}) {
  return (
    <span
      className={`skeleton ${className}`}
      style={{ width, height }}
      aria-hidden="true"
    />
  )
}

export function MetricGridSkeleton({ count = 3 }: { count?: number }) {
  return (
    <div className="metric-grid" role="status" aria-label="Loading metrics">
      {Array.from({ length: count }).map((_, idx) => (
        <div key={idx} className="metric-card">
          <div className="metric-card-top">
            <Skeleton width="55%" height={13} />
            <Skeleton width={32} height={32} />
          </div>
          <Skeleton className="skeleton-value" />
          <Skeleton width="42%" height={11} />
        </div>
      ))}
    </div>
  )
}

export function TableSkeleton({
  rows = 6,
  cols = 5,
}: {
  rows?: number
  cols?: number
}) {
  const gridTemplateColumns = `repeat(${cols}, minmax(0, 1fr))`
  return (
    <div className="table-card" role="status" aria-label="Loading table rows">
      <div
        className="skeleton-table-row"
        style={{ gridTemplateColumns, background: 'var(--bg-canvas)' }}
      >
        {Array.from({ length: cols }).map((_, idx) => (
          <Skeleton key={idx} width="65%" height={11} />
        ))}
      </div>
      {Array.from({ length: rows }).map((_, rIdx) => (
        <div key={rIdx} className="skeleton-table-row" style={{ gridTemplateColumns }}>
          {Array.from({ length: cols }).map((_, cIdx) => (
            <Skeleton
              key={cIdx}
              width={cIdx === 0 ? '85%' : cIdx === cols - 1 ? '45%' : '68%'}
              height={14}
            />
          ))}
        </div>
      ))}
    </div>
  )
}

export function PageSkeleton() {
  return (
    <section className="page" role="status" aria-label="Loading page">
      <div className="page-header">
        <div className="page-header-copy" style={{ gap: 8 }}>
          <Skeleton className="skeleton-title" />
          <Skeleton width={280} height={14} />
        </div>
        <Skeleton width={132} height={40} />
      </div>
      <MetricGridSkeleton count={3} />
      <TableSkeleton rows={5} cols={5} />
    </section>
  )
}
