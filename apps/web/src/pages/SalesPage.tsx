import { DocumentBuilderPage } from './DocumentBuilderPage'
import type { BusinessMembership } from '../types'

export function SalesPage({
  enabled,
  business,
  editingDocumentId,
  onCancelEdit,
}: {
  enabled: boolean
  business?: BusinessMembership
  editingDocumentId?: string | null
  onCancelEdit?: () => void
}) {
  return (
    <DocumentBuilderPage
      enabled={enabled}
      mode="invoice"
      business={business}
      editingDocumentId={editingDocumentId}
      onCancelEdit={onCancelEdit}
    />
  )
}
