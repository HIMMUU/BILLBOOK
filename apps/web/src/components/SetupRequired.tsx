import { IconBuilding } from './Icons'

export function SetupRequired({ onGoDashboard }: { onGoDashboard?: () => void }) {
  return (
    <section className="page">
      <div className="panel">
        <div className="empty-state">
          <div className="empty-state-icon">
            <IconBuilding size={22} />
          </div>
          <h3>Set up your business first</h3>
          <p>Create or select an active business on the Dashboard before adding records here.</p>
          {onGoDashboard && (
            <button className="primary" type="button" onClick={onGoDashboard}>
              Go to Dashboard
            </button>
          )}
        </div>
      </div>
    </section>
  )
}
