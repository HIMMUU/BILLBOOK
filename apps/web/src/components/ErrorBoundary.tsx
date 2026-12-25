import { Component } from 'react'
import type { ErrorInfo, ReactNode } from 'react'

type ErrorBoundaryProps = {
  children: ReactNode
}

type ErrorBoundaryState = {
  hasError: boolean
  message: string
}

export class ErrorBoundary extends Component<ErrorBoundaryProps, ErrorBoundaryState> {
  state: ErrorBoundaryState = { hasError: false, message: '' }

  static getDerivedStateFromError(error: Error): ErrorBoundaryState {
    return {
      hasError: true,
      message: error.message || 'An unexpected error occurred.',
    }
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    console.error('BillBook UI error:', error, info)
  }

  render() {
    if (this.state.hasError) {
      return (
        <section className="page">
          <div className="panel">
            <h1>Something went wrong</h1>
            <p className="error">{this.state.message}</p>
            <button
              className="primary"
              type="button"
              onClick={() => window.location.reload()}
            >
              Reload BillBook
            </button>
          </div>
        </section>
      )
    }

    return this.props.children
  }
}
