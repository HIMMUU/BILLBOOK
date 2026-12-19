import { DocumentBuilderPage } from './DocumentBuilderPage'
import type { BusinessMembership } from '../types'

export function QuotationsPage({
  enabled,
  business,
}: {
  enabled: boolean
  business?: BusinessMembership
}) {
  return <DocumentBuilderPage enabled={enabled} mode="quotation" business={business} />
}
