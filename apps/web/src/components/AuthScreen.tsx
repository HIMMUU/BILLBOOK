import { useState } from 'react'
import type { FormEvent } from 'react'
import { useMutation } from '@tanstack/react-query'
import { api } from '../lib/api'
import { IconAlert, IconReceipt, IconShield, IconTrendingUp, IconZap } from './Icons'
import type { AuthResponse } from '../types'

export function AuthScreen({
  sessionExpired,
  onAuthenticated,
}: {
  sessionExpired: boolean
  onAuthenticated: (auth: AuthResponse) => void
}) {
  const [mode, setMode] = useState<'login' | 'signup'>('login')
  const [email, setEmail] = useState('')
  const [password, setPassword] = useState('')
  const [showPassword, setShowPassword] = useState(false)
  const [displayName, setDisplayName] = useState('')
  const auth = useMutation({
    mutationFn: () =>
      api<AuthResponse>(mode === 'login' ? '/auth/login' : '/auth/signup', {
        method: 'POST',
        body: JSON.stringify(
          mode === 'login'
            ? { email, password }
            : { email, password, display_name: displayName },
        ),
      }),
    onSuccess: onAuthenticated,
  })

  const submit = (event: FormEvent) => {
    event.preventDefault()
    auth.mutate()
  }

  return (
    <main className="auth-shell">
      <section className="auth-hero" aria-label="About BillBook">
        <div className="brand" style={{ fontSize: 22 }}>
          <span className="brand-mark" aria-hidden="true">
            <IconReceipt size={18} />
          </span>
          BillBook
        </div>
        <div>
          <h2>GST billing and real books, built for speed.</h2>
          <p>
            Create branded tax invoices and quotations in seconds, track partial payments and
            stock accurately, and export clean monthly &amp; yearly GST summaries.
          </p>
          <div className="auth-features">
            <div className="auth-feature">
              <span className="auth-feature-icon">
                <IconZap size={17} />
              </span>
              <span>Instant PDFs with your logo, bank/IFSC, terms &amp; stamp</span>
            </div>
            <div className="auth-feature">
              <span className="auth-feature-icon">
                <IconTrendingUp size={17} />
              </span>
              <span>Automatic CGST/SGST/IGST splits &amp; double-entry ledgers</span>
            </div>
            <div className="auth-feature">
              <span className="auth-feature-icon">
                <IconShield size={17} />
              </span>
              <span>Multi-firm isolation, audit trails, and role-based access</span>
            </div>
          </div>
        </div>
        <p style={{ fontSize: 13, color: '#64748b', margin: 0 }}>
          Built for Indian SMBs, wholesalers, and service businesses.
        </p>
      </section>

      <section className="auth-form-pane">
        <form className="auth-card" onSubmit={submit}>
          <div>
            <h1>{mode === 'login' ? 'Welcome back' : 'Create your account'}</h1>
            <p className="muted" style={{ margin: '6px 0 0' }}>
              {mode === 'login'
                ? 'Sign in to manage invoices, stock, and GST reports.'
                : 'Start billing in under a minute. No credit card required.'}
            </p>
          </div>

          <div className="auth-mode-tabs" role="tablist" aria-label="Authentication mode">
            <button
              type="button"
              role="tab"
              aria-selected={mode === 'login'}
              className={mode === 'login' ? 'active' : ''}
              onClick={() => {
                setMode('login')
                auth.reset()
              }}
            >
              Sign in
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={mode === 'signup'}
              className={mode === 'signup' ? 'active' : ''}
              onClick={() => {
                setMode('signup')
                auth.reset()
              }}
            >
              Create account
            </button>
          </div>

          {sessionExpired && (
            <div className="warning" role="status" style={{ marginBottom: 0 }}>
              <IconAlert size={16} />
              <span>Your session expired. Please sign in again.</span>
            </div>
          )}

          {mode === 'signup' && (
            <label>
              Your name
              <input
                autoComplete="name"
                placeholder="e.g. Himesh Patel"
                value={displayName}
                onChange={(event) => setDisplayName(event.target.value)}
                required
              />
            </label>
          )}
          <label>
            Work email
            <input
              type="email"
              autoComplete="email"
              placeholder="you@company.in"
              value={email}
              onChange={(event) => setEmail(event.target.value)}
              required
            />
          </label>
          <label>
            Password
            <div style={{ position: 'relative' }}>
              <input
                type={showPassword ? 'text' : 'password'}
                autoComplete={mode === 'login' ? 'current-password' : 'new-password'}
                placeholder={mode === 'signup' ? 'At least 8 characters' : 'Enter your password'}
                minLength={mode === 'signup' ? 8 : 1}
                maxLength={128}
                value={password}
                onChange={(event) => setPassword(event.target.value)}
                style={{ paddingRight: 64 }}
                required
              />
              <button
                type="button"
                className="text-button"
                onClick={() => setShowPassword((prev) => !prev)}
                style={{
                  position: 'absolute',
                  right: 6,
                  top: '50%',
                  transform: 'translateY(-50%)',
                  fontSize: 12,
                }}
              >
                {showPassword ? 'Hide' : 'Show'}
              </button>
            </div>
          </label>

          {auth.isError && (
            <div className="error-banner" role="alert" style={{ marginBottom: 0 }}>
              <IconAlert size={16} />
              <span>{auth.error.message}</span>
            </div>
          )}

          <button className="primary" type="submit" disabled={auth.isPending}>
            {auth.isPending && <span className="btn-spinner" aria-hidden="true" />}
            {mode === 'login' ? 'Sign in' : 'Create account'}
          </button>
        </form>
      </section>
    </main>
  )
}
