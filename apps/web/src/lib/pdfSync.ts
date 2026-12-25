const CHANNEL_NAME = 'billbook-pdf-sync'
const STORAGE_KEY = 'billbook-pdf-sync-event'

type SyncMessage = {
  documentId: string
  updatedAt: number
}

/**
 * Notifies any open live PDF preview tabs that a document changed so they
 * immediately re-fetch and display the updated PDF.
 */
export function notifyDocumentUpdated(documentId: string) {
  const payload: SyncMessage = { documentId, updatedAt: Date.now() }

  if (typeof BroadcastChannel !== 'undefined') {
    try {
      const channel = new BroadcastChannel(CHANNEL_NAME)
      channel.postMessage(payload)
      channel.close()
    } catch {
      // Fall back to localStorage event below.
    }
  }

  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(payload))
  } catch {
    // Ignore storage quota/privacy mode errors.
  }
}

/**
 * Subscribes to cross-tab updates for a specific document ID.
 */
export function subscribeDocumentUpdated(
  documentId: string,
  onUpdate: (updatedAt: number) => void,
): () => void {
  let channel: BroadcastChannel | null = null
  if (typeof BroadcastChannel !== 'undefined') {
    try {
      channel = new BroadcastChannel(CHANNEL_NAME)
      channel.onmessage = (event: MessageEvent<SyncMessage>) => {
        if (event.data?.documentId === documentId) {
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
      if (msg?.documentId === documentId) {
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
