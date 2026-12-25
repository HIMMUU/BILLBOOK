import type { AuthResponse, Transaction } from '../types'

export const API_URL = import.meta.env.VITE_API_URL ?? 'http://localhost:3000/api/v1'
export const LOCAL_TODAY = new Date(Date.now() - new Date().getTimezoneOffset() * 60_000)
  .toISOString()
  .slice(0, 10)

export const PAYMENT_MODES = [
  { value: 'cash', label: 'Cash' },
  { value: 'upi', label: 'UPI' },
  { value: 'card', label: 'Card' },
  { value: 'bank', label: 'Bank transfer' },
  { value: 'cheque', label: 'Cheque' },
] as const

export const GST_RATE_OPTIONS = [
  { value: '0', label: 'No GST (0%)' },
  { value: '5', label: '5%' },
  { value: '12', label: '12%' },
  { value: '18', label: '18%' },
  { value: '28', label: '28%' },
] as const

export const INDIAN_STATES = [
  { code: '01', name: 'Jammu and Kashmir' },
  { code: '02', name: 'Himachal Pradesh' },
  { code: '03', name: 'Punjab' },
  { code: '04', name: 'Chandigarh' },
  { code: '05', name: 'Uttarakhand' },
  { code: '06', name: 'Haryana' },
  { code: '07', name: 'Delhi' },
  { code: '08', name: 'Rajasthan' },
  { code: '09', name: 'Uttar Pradesh' },
  { code: '10', name: 'Bihar' },
  { code: '11', name: 'Sikkim' },
  { code: '12', name: 'Arunachal Pradesh' },
  { code: '13', name: 'Nagaland' },
  { code: '14', name: 'Manipur' },
  { code: '15', name: 'Mizoram' },
  { code: '16', name: 'Tripura' },
  { code: '17', name: 'Meghalaya' },
  { code: '18', name: 'Assam' },
  { code: '19', name: 'West Bengal' },
  { code: '20', name: 'Jharkhand' },
  { code: '21', name: 'Odisha' },
  { code: '22', name: 'Chhattisgarh' },
  { code: '23', name: 'Madhya Pradesh' },
  { code: '24', name: 'Gujarat' },
  { code: '26', name: 'Dadra and Nagar Haveli and Daman and Diu' },
  { code: '27', name: 'Maharashtra' },
  { code: '29', name: 'Karnataka' },
  { code: '30', name: 'Goa' },
  { code: '31', name: 'Lakshadweep' },
  { code: '32', name: 'Kerala' },
  { code: '33', name: 'Tamil Nadu' },
  { code: '34', name: 'Puducherry' },
  { code: '35', name: 'Andaman and Nicobar Islands' },
  { code: '36', name: 'Telangana' },
  { code: '37', name: 'Andhra Pradesh' },
  { code: '38', name: 'Ladakh' },
  { code: '97', name: 'Other Territory' },
] as const

export class SessionExpiredError extends Error {}

let refreshInFlight: Promise<string> | null = null

export async function refreshAccessToken(): Promise<string> {
  if (!refreshInFlight) {
    refreshInFlight = (async () => {
      const refreshToken = localStorage.getItem('billbook-refresh-token')
      if (!refreshToken) throw new SessionExpiredError('Session expired. Please sign in again.')
      const response = await fetch(`${API_URL}/auth/refresh`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ refresh_token: refreshToken }),
      })
      if (response.status === 401) {
        throw new SessionExpiredError('Session expired. Please sign in again.')
      }
      if (!response.ok) throw new Error('Could not refresh the session. Please retry.')
      const auth = (await response.json()) as AuthResponse
      localStorage.setItem('billbook-access-token', auth.access_token)
      localStorage.setItem('billbook-refresh-token', auth.refresh_token)
      return auth.access_token
    })()
  }
  try {
    return await refreshInFlight
  } finally {
    refreshInFlight = null
  }
}

function friendlyHttpError(status: number): string {
  switch (status) {
    case 400:
      return 'Invalid request. Please check your entered values.'
    case 403:
      return 'You do not have permission to perform this action.'
    case 404:
      return 'The requested item was not found.'
    case 409:
      return 'This action conflicts with an existing record.'
    case 413:
      return 'Uploaded image or request is too large (max 2 MB).'
    case 422:
      return 'Some fields have invalid values. Please check and retry.'
    case 429:
      return 'Too many requests. Please wait a minute and try again.'
    case 502:
    case 503:
    case 504:
      return 'Server is waking up or temporarily unavailable. Please retry in a few seconds.'
    default:
      return 'Request failed. Please try again.'
  }
}

export async function api<T>(path: string, init?: RequestInit): Promise<T> {
  if (!navigator.onLine) {
    throw new Error('You are offline. Check your internet connection and try again.')
  }
  const url = `${API_URL}${path}`
  const isPdf = path.includes('/pdf')
  const timeoutMs = isPdf ? 60_000 : 45_000

  const request = async (accessToken: string | null) => {
    const controller = new AbortController()
    const timer = window.setTimeout(() => controller.abort(), timeoutMs)
    const headers = new Headers(init?.headers)
    if (!headers.has('Content-Type') && init?.body) {
      headers.set('Content-Type', 'application/json')
    }
    const businessId = localStorage.getItem('billbook-business-id')
    if (businessId) headers.set('X-Business-ID', businessId)
    if (accessToken) headers.set('Authorization', `Bearer ${accessToken}`)
    try {
      return await fetch(url, { ...init, headers, signal: controller.signal })
    } catch (err) {
      if (err instanceof DOMException && err.name === 'AbortError') {
        throw new Error('Request timed out. The server may be waking up — please retry.')
      }
      throw new Error('Cannot reach the server. Check your connection or try again in a moment.')
    } finally {
      window.clearTimeout(timer)
    }
  }
  let response = await request(localStorage.getItem('billbook-access-token'))
  if (response.status === 401 && !path.startsWith('/auth/')) {
    try {
      response = await request(await refreshAccessToken())
    } catch (error) {
      if (error instanceof SessionExpiredError) {
        localStorage.removeItem('billbook-access-token')
        localStorage.removeItem('billbook-refresh-token')
        window.dispatchEvent(new Event('billbook:auth-expired'))
      }
      throw error
    }
    if (response.status === 401) {
      localStorage.removeItem('billbook-access-token')
      localStorage.removeItem('billbook-refresh-token')
      window.dispatchEvent(new Event('billbook:auth-expired'))
      throw new SessionExpiredError('Session expired. Please sign in again.')
    }
  }
  if (!response.ok) {
    const fallback = friendlyHttpError(response.status)
    const body = await response.json().catch(() => null)
    const message =
      body && typeof body.error === 'string' && body.error.trim() ? body.error : fallback
    throw new Error(message)
  }
  const contentType = response.headers.get('content-type') ?? ''
  if (contentType.includes('text/csv') || contentType.includes('application/pdf')) {
    return (await response.blob()) as T
  }
  return response.json()
}

export async function downloadFile(path: string, filename: string) {
  const blob = await api<Blob>(path)
  const url = URL.createObjectURL(blob)
  const link = document.createElement('a')
  link.href = url
  link.download = filename
  document.body.appendChild(link)
  link.click()
  link.remove()
  window.setTimeout(() => URL.revokeObjectURL(url), 0)
}

export function formatMoney(minor: number) {
  return new Intl.NumberFormat('en-IN', {
    style: 'currency',
    currency: 'INR',
  }).format(minor / 100)
}

export function formatQuantity(minor: number) {
  return new Intl.NumberFormat('en-IN', { maximumFractionDigits: 3 }).format(minor / 1000)
}

export function outstandingMinor(transaction: Transaction) {
  return Math.max(
    0,
    transaction.grand_total_minor - transaction.amount_paid_minor - transaction.amount_returned_minor,
  )
}

/**
 * Loads any browser-supported image (PNG, JPEG, WebP, GIF), composites onto white
 * background (for transparent logos/stamps), resizes to fit maxW×maxH, and exports
 * a compact JPEG data URL compatible with server-side PDF DCTDecode embedding.
 */
export async function fileToNormalizedJpegDataUrl(
  file: File,
  maxWidth: number,
  maxHeight: number,
): Promise<string> {
  if (!file.type.startsWith('image/')) {
    throw new Error('Please choose an image file (PNG, JPG, or WebP).')
  }
  const objectUrl = URL.createObjectURL(file)
  try {
    const img = await new Promise<HTMLImageElement>((resolve, reject) => {
      const el = new Image()
      el.onload = () => resolve(el)
      el.onerror = () => reject(new Error('Could not read the selected image file.'))
      el.src = objectUrl
    })
    const scale = Math.min(1, maxWidth / img.width, maxHeight / img.height)
    const width = Math.max(1, Math.round(img.width * scale))
    const height = Math.max(1, Math.round(img.height * scale))
    const canvas = document.createElement('canvas')
    canvas.width = width
    canvas.height = height
    const ctx = canvas.getContext('2d')
    if (!ctx) throw new Error('Canvas is unavailable in this browser.')
    ctx.fillStyle = '#ffffff'
    ctx.fillRect(0, 0, width, height)
    ctx.drawImage(img, 0, 0, width, height)

    // Guarantee output fits comfortably under backend's 512 KB binary limit.
    const maxDataUrlLen = 640_000
    for (const quality of [0.85, 0.72, 0.58]) {
      const dataUrl = canvas.toDataURL('image/jpeg', quality)
      if (dataUrl.startsWith('data:image/jpeg;base64,') && dataUrl.length <= maxDataUrlLen) {
        return dataUrl
      }
    }
    throw new Error('Image is still too large after compression. Please pick a smaller image.')
  } finally {
    URL.revokeObjectURL(objectUrl)
  }
}
