const CHANNEL_NAME = 'billbook-pdf-sync'
const STORAGE_KEY = 'billbook-pdf-sync-event'
const ALL_DOCS = '*'

type SyncMessage = {
  documentId: string
  updatedAt: number
}

function broadcast(message: SyncMessage) {
  if (typeof BroadcastChannel !== 'undefined') {
    try {
      const channel = new BroadcastChannel(CHANNEL_NAME)
      channel.postMessage(message)
      channel.close()
    } catch {
      // Fall back to localStorage event below.
    }
  }

  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(message))
  } catch {
    // Ignore storage quota/privacy mode errors.
  }
}

/**
 * Notifies any open live PDF preview tab for a specific document.
 */
export function notifyDocumentUpdated(documentId: string) {
  broadcast({ documentId, updatedAt: Date.now() })
}

/**
 * Notifies ALL open live PDF preview tabs (e.g. after updating company logo,
 * stamp/signature, GSTIN, bank details, or terms & conditions).
 */
export function notifyAllDocumentsUpdated() {
  broadcast({ documentId: ALL_DOCS, updatedAt: Date.now() })
}

/**
 * Subscribes to cross-tab updates for a specific document ID (or global branding updates).
 */
export function subscribeDocumentUpdated(
  documentId: string,
  onUpdate: (updatedAt: number) => void,
): () => void {
  const matches = (target?: string) => target === documentId || target === ALL_DOCS

  let channel: BroadcastChannel | null = null
  if (typeof BroadcastChannel !== 'undefined') {
    try {
      channel = new BroadcastChannel(CHANNEL_NAME)
      channel.onmessage = (event: MessageEvent<SyncMessage>) => {
        if (matches(event.data?.documentId)) {
          onUpdate(event.data.updatedAt || Date.now())
        }
      }
    } catch {
      channel = null
    }
  }

  const onStorage = (event: StorageEvent) => {
    if (event.key !== STORAGE_KEY || !event.newValue) return
    try {
      const msg = JSON.parse(event.newValue) as SyncMessage
      if (matches(msg?.documentId)) {
        onUpdate(msg.updatedAt || Date.now())
      }
    } catch {
      // Ignore malformed payloads.
    }
  }
  window.addEventListener('storage', onStorage)

  return () => {
    if (channel) {
      channel.close()
    }
    window.removeEventListener('storage', onStorage)
  }
}

/**
 * Opens the live auto-updating PDF viewer in a new browser tab.
 */
export function openPdfPreviewTab(documentId: string) {
  const url = `${window.location.origin}/documents/${encodeURIComponent(documentId)}/preview`
  window.open(url, `billbook-pdf-${documentId}`, 'noopener')
}
