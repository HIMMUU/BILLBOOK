import { DocumentBuilderPage } from './DocumentBuilderPage'
import type { BusinessMembership } from '../types'

export function QuotationsPage({
  enabled,
  business,
  editingDocumentId,
  onEditQuotation,
  onCancelEdit,
}: {
  enabled: boolean
  business?: BusinessMembership
  editingDocumentId?: string | null
  onEditQuotation?: (id: string) => void
  onCancelEdit?: () => void
}) {
  return (
    <DocumentBuilderPage
      enabled={enabled}
      mode="quotation"
      business={business}
      editingDocumentId={editingDocumentId}
      onEditDocument={onEditQuotation}
      onCancelEdit={onCancelEdit}
    />
  )
}
