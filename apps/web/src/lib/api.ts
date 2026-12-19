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

export async function api<T>(path: string, init?: RequestInit): Promise<T> {
  if (!navigator.onLine) {
    throw new Error('You are offline. This change has not been saved.')
  }
  const url = `${API_URL}${path}`
  const request = (accessToken: string | null) => {
    const headers = new Headers(init?.headers)
    headers.set('Content-Type', 'application/json')
    const businessId = localStorage.getItem('billbook-business-id')
    if (businessId) headers.set('X-Business-ID', businessId)
    if (accessToken) headers.set('Authorization', `Bearer ${accessToken}`)
    return fetch(url, { ...init, headers })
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
    const body = await response.json().catch(() => ({ error: 'Request failed' }))
    throw new Error(body.error ?? 'Request failed')
  }
  if (response.headers.get('content-type')?.includes('text/csv')) {
    return (await response.blob()) as T
  }
  return response.json()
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
