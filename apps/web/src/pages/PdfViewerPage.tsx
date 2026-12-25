import { useCallback, useEffect, useRef, useState } from 'react'
import { IconAlert, IconDownload, IconReceipt, IconRotateCcw } from '../components/Icons'
import { api, downloadFile } from '../lib/api'
import { subscribeDocumentUpdated } from '../lib/pdfSync'
import type { DocumentDetail } from '../types'

async function fetchPdfBundle(documentId: string) {
  const token = localStorage.getItem('billbook-access-token')
  if (!token) {
    throw new Error('Please sign in to BillBook in your main tab, then click Refresh.')
  }
  const [blob, detail] = await Promise.all([
    api<Blob>(`/documents/${documentId}/pdf?inline=true&t=${Date.now()}`),
    api<DocumentDetail>(`/documents/${documentId}`).catch(() => null),
  ])
  if (!blob || blob.size === 0) {
    throw new Error('Received an empty PDF from the server. Please click Refresh.')
  }
  const pdfBlob =
    blob.type === 'application/pdf' ? blob : new Blob([blob], { type: 'application/pdf' })
  return { blob: pdfBlob, detail }
}

export function PdfViewerPage({ documentId }: { documentId: string }) {
  const [blobUrl, setBlobUrl] = useState<string | null>(null)
  const [docMeta, setDocMeta] = useState<{ number: string; type: string } | null>(null)
  const [loading, setLoading] = useState(true)
  const [refreshing, setRefreshing] = useState(false)
  const [error, setError] = useState('')
  const [lastUpdated, setLastUpdated] = useState<string>('')
  const [justUpdated, setJustUpdated] = useState(false)
  const [downloading, setDownloading] = useState(false)
  const blobUrlRef = useRef<string | null>(null)
  const flashTimerRef = useRef<number | null>(null)

  const applyBundle = useCallback(
    (
      blob: Blob,
      detail: DocumentDetail | null,
      isLiveRefresh: boolean,
    ) => {
      const nextUrl = URL.createObjectURL(blob)
      if (blobUrlRef.current) {
        URL.revokeObjectURL(blobUrlRef.current)
      }
      blobUrlRef.current = nextUrl
      setBlobUrl(nextUrl)

      const label = detail?.document_number ?? documentId.slice(0, 8)
      const type = detail?.document_type ?? 'document'
      setDocMeta({ number: label, type })
      document.title = `${label} — BillBook PDF`

      setLastUpdated(
        new Date().toLocaleTimeString('en-IN', {
          hour: '2-digit',
          minute: '2-digit',
          second: '2-digit',
        }),
      )

      if (isLiveRefresh) {
        setJustUpdated(true)
        if (flashTimerRef.current) window.clearTimeout(flashTimerRef.current)
        flashTimerRef.current = window.setTimeout(() => setJustUpdated(false), 3000)
      }
    },
    [documentId],
  )

  const refreshPdf = useCallback(async () => {
    setRefreshing(true)
    setError('')
    try {
      const { blob, detail } = await fetchPdfBundle(documentId)
      applyBundle(blob, detail, true)
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Failed to load PDF preview.')
    } finally {
      setLoading(false)
      setRefreshing(false)
    }
  }, [documentId, applyBundle])

  useEffect(() => {
    let active = true
    fetchPdfBundle(documentId)
      .then(({ blob, detail }) => {
        if (!active) return
        applyBundle(blob, detail, false)
      })
      .catch((err: unknown) => {
        if (!active) return
        setError(err instanceof Error ? err.message : 'Failed to load PDF preview.')
      })
      .finally(() => {
        if (active) setLoading(false)
      })

    return () => {
      active = false
      if (blobUrlRef.current) {
        URL.revokeObjectURL(blobUrlRef.current)
        blobUrlRef.current = null
      }
      if (flashTimerRef.current) {
        window.clearTimeout(flashTimerRef.current)
      }
    }
  }, [documentId, applyBundle])

  useEffect(() => {
    return subscribeDocumentUpdated(documentId, () => {
      void refreshPdf()
    })
  }, [documentId, refreshPdf])

  const handleDownload = async () => {
    setDownloading(true)
    try {
      const safe = (docMeta?.number ?? documentId).replace(/[^A-Za-z0-9-]/g, '_')
      await downloadFile(
        `/documents/${documentId}/pdf?t=${Date.now()}`,
        `${docMeta?.type ?? 'document'}-${safe}.pdf`,
      )
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Failed to download PDF.')
    } finally {
      setDownloading(false)
    }
  }

  return (
    <div className="pdf-viewer-shell">
      <header className="pdf-viewer-bar">
        <div className="pdf-viewer-title">
          <span className="brand-mark" style={{ width: 28, height: 28 }} aria-hidden="true">
            <IconReceipt size={15} />
          </span>
          <div>
            <strong>{docMeta?.number ?? 'PDF Preview'}</strong>
            <div className="pdf-viewer-sub">
              {docMeta ? docMeta.type.replace('_', ' ') : 'Live document'}
              {lastUpdated ? ` · Updated ${lastUpdated}` : ''}
            </div>
          </div>
        </div>

        <div className="pdf-viewer-actions">
          <span
            className={`pdf-live-pill ${refreshing ? 'syncing' : justUpdated ? 'updated' : ''}`}
            role="status"
          >
            <span className="health-dot" aria-hidden="true" />
            {refreshing ? 'Updating PDF…' : justUpdated ? 'Auto-updated' : 'Live sync on'}
          </span>

          <button
            className="pdf-bar-btn"
            type="button"
            disabled={loading || refreshing}
            onClick={() => void refreshPdf()}
          >
            <IconRotateCcw size={14} />
            Refresh
          </button>

          <button
            className="primary"
            type="button"
            style={{ minHeight: 34, padding: '6px 12px', fontSize: 13 }}
            disabled={downloading || loading}
            onClick={() => void handleDownload()}
          >
            {downloading ? (
              <span className="btn-spinner" aria-hidden="true" />
            ) : (
              <IconDownload size={14} />
            )}
            Download
          </button>
        </div>
      </header>

      <main className="pdf-viewer-stage">
        {error && blobUrl && (
          <div
            className="warning"
            role="alert"
            style={{
              position: 'absolute',
              top: 12,
              left: 12,
              right: 12,
              zIndex: 10,
              marginBottom: 0,
              justifyContent: 'space-between',
            }}
          >
            <span className="inline-actions">
              <IconAlert size={16} />
              <span>{error}</span>
            </span>
            <button className="text-button" type="button" onClick={() => void refreshPdf()}>
              Retry
            </button>
          </div>
        )}

        {loading && !blobUrl && (
          <div className="pdf-viewer-state" role="status">
            <span className="btn-spinner" style={{ width: 26, height: 26 }} aria-hidden="true" />
            <p>Generating PDF preview…</p>
          </div>
        )}

        {error && !blobUrl && (
          <div className="pdf-viewer-state" role="alert">
            <IconAlert size={28} />
            <p>{error}</p>
            <button className="primary" type="button" onClick={() => void refreshPdf()}>
              Retry
            </button>
          </div>
        )}

        {blobUrl && (
          <iframe
            className={`pdf-viewer-frame ${refreshing ? 'is-updating' : ''}`}
            src={blobUrl}
            title={`${docMeta?.number ?? 'Document'} PDF preview`}
          />
        )}
      </main>
    </div>
  )
}
