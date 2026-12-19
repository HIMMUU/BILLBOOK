import { useState } from 'react'
import type { FormEvent } from 'react'
import { useMutation } from '@tanstack/react-query'
import { api } from '../lib/api'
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
      <form className="auth-card" onSubmit={submit}>
        <p className="eyebrow">BillBook</p>
        <h1>{mode === 'login' ? 'Welcome back' : 'Create your account'}</h1>
        {sessionExpired && <p className="error">Session expired. Please sign in again.</p>}
        {mode === 'signup' && (
          <label>
            Display name
            <input
              value={displayName}
              onChange={(event) => setDisplayName(event.target.value)}
              required
            />
          </label>
        )}
        <label>
          Email
          <input
            type="email"
            value={email}
            onChange={(event) => setEmail(event.target.value)}
            required
          />
        </label>
        <label>
          Password
          <input
            type="password"
            minLength={mode === 'signup' ? 8 : 1}
            value={password}
            onChange={(event) => setPassword(event.target.value)}
            required
          />
        </label>
        {auth.isError && <p className="error">{auth.error.message}</p>}
        <button className="primary" type="submit" disabled={auth.isPending}>
          {mode === 'login' ? 'Sign in' : 'Create account'}
        </button>
        <button
          className="text-button"
          type="button"
          onClick={() => setMode(mode === 'login' ? 'signup' : 'login')}
        >
          {mode === 'login' ? 'Create a new account' : 'Already have an account? Sign in'}
        </button>
      </form>
    </main>
  )
}
