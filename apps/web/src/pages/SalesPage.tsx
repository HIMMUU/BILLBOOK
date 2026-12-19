import { DocumentBuilderPage } from './DocumentBuilderPage'
import type { BusinessMembership } from '../types'

export function SalesPage({
  enabled,
  business,
}: {
  enabled: boolean
  business?: BusinessMembership
}) {
  return <DocumentBuilderPage enabled={enabled} mode="invoice" business={business} />
}
