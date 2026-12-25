use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use axum::http::HeaderMap;
use serde::Serialize;
use tokio::sync::Notify;

#[derive(Debug, Clone, Copy)]
pub struct RateLimitDecision {
    pub allowed: bool,
    pub limit: usize,
    pub remaining: usize,
    pub retry_after_secs: u64,
}

#[derive(Clone)]
pub struct SlidingWindowLimiter {
    buckets: Arc<Mutex<HashMap<String, Vec<Instant>>>>,
    max_requests: usize,
    window: Duration,
}

impl SlidingWindowLimiter {
    pub fn new(max_requests: usize, window: Duration) -> Self {
        Self {
            buckets: Arc::new(Mutex::new(HashMap::new())),
            max_requests: max_requests.max(1),
            window,
        }
    }

    pub fn check(&self, key: &str) -> RateLimitDecision {
        let now = Instant::now();
        let cutoff = now.checked_sub(self.window).unwrap_or(now);
        let mut map = match self.buckets.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };

        // Keep memory bounded under spoofed/high-cardinality client IPs.
        if map.len() > 4_000 {
            map.retain(|_, hits| {
                hits.retain(|&ts| ts > cutoff);
                !hits.is_empty()
            });
        }

        let hits = map.entry(key.to_owned()).or_default();
        hits.retain(|&ts| ts > cutoff);

        if hits.len() >= self.max_requests {
            let retry_after_secs = hits
                .first()
                .map(|oldest| {
                    let elapsed = now.saturating_duration_since(*oldest);
                    self.window
                        .saturating_sub(elapsed)
                        .as_secs()
                        .saturating_add(1)
                })
                .unwrap_or(1);
            return RateLimitDecision {
                allowed: false,
                limit: self.max_requests,
                remaining: 0,
                retry_after_secs,
            };
        }

        hits.push(now);
        RateLimitDecision {
            allowed: true,
            limit: self.max_requests,
            remaining: self.max_requests.saturating_sub(hits.len()),
            retry_after_secs: 0,
        }
    }

    pub fn allow(&self, key: &str) -> bool {
        self.check(key).allowed
    }
}

pub fn extract_client_ip(headers: &HeaderMap) -> &str {
    headers
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(',').next())
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 64)
        .or_else(|| {
            headers
                .get("x-real-ip")
                .and_then(|v| v.to_str().ok())
                .map(str::trim)
                .filter(|s| !s.is_empty() && s.len() <= 64)
        })
        .unwrap_or("unknown")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BreakerMode {
    Closed,
    Open,
    HalfOpen,
}

struct BreakerInner {
    mode: BreakerMode,
    consecutive_failures: u32,
    opened_at: Option<Instant>,
    half_open_in_flight: bool,
    total_trips: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct CircuitBreakerSnapshot {
    pub state: BreakerMode,
    pub consecutive_failures: u32,
    pub failure_threshold: u32,
    pub total_trips: u64,
}

#[derive(Clone)]
pub struct CircuitBreaker {
    inner: Arc<Mutex<BreakerInner>>,
    failure_threshold: u32,
    reset_timeout: Duration,
}

impl CircuitBreaker {
    pub fn new(failure_threshold: u32, reset_timeout: Duration) -> Self {
        Self {
            inner: Arc::new(Mutex::new(BreakerInner {
                mode: BreakerMode::Closed,
                consecutive_failures: 0,
                opened_at: None,
                half_open_in_flight: false,
                total_trips: 0,
            })),
            failure_threshold: failure_threshold.max(1),
            reset_timeout,
        }
    }

    pub fn allow_request(&self) -> bool {
        let mut guard = match self.inner.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        match guard.mode {
            BreakerMode::Closed => true,
            BreakerMode::Open => {
                if let Some(opened_at) = guard.opened_at
                    && opened_at.elapsed() >= self.reset_timeout
                {
                    guard.mode = BreakerMode::HalfOpen;
                    guard.half_open_in_flight = true;
                    tracing::info!("database circuit breaker transitioned to half_open probe");
                    true
                } else {
                    false
                }
            }
            BreakerMode::HalfOpen => {
                if !guard.half_open_in_flight {
                    guard.half_open_in_flight = true;
                    true
                } else {
                    false
                }
            }
        }
    }

    pub fn record_success(&self) {
        let mut guard = match self.inner.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        if guard.mode != BreakerMode::Closed {
            tracing::info!("database circuit breaker recovered and closed");
        }
        guard.mode = BreakerMode::Closed;
        guard.consecutive_failures = 0;
        guard.opened_at = None;
        guard.half_open_in_flight = false;
    }

    pub fn record_failure(&self) {
        let mut guard = match self.inner.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        guard.consecutive_failures = guard.consecutive_failures.saturating_add(1);
        match guard.mode {
            BreakerMode::HalfOpen => {
                guard.mode = BreakerMode::Open;
                guard.opened_at = Some(Instant::now());
                guard.half_open_in_flight = false;
                guard.total_trips = guard.total_trips.saturating_add(1);
                tracing::warn!("database circuit breaker re-opened after failed probe");
            }
            BreakerMode::Closed if guard.consecutive_failures >= self.failure_threshold => {
                guard.mode = BreakerMode::Open;
                guard.opened_at = Some(Instant::now());
                guard.total_trips = guard.total_trips.saturating_add(1);
                tracing::error!(
                    failures = guard.consecutive_failures,
                    "database circuit breaker opened to protect backend"
                );
            }
            _ => {}
        }
    }

    pub fn is_open(&self) -> bool {
        let guard = match self.inner.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        guard.mode == BreakerMode::Open
    }

    pub fn snapshot(&self) -> CircuitBreakerSnapshot {
        let guard = match self.inner.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        CircuitBreakerSnapshot {
            state: guard.mode,
            consecutive_failures: guard.consecutive_failures,
            failure_threshold: self.failure_threshold,
            total_trips: guard.total_trips,
        }
    }
}

pub fn is_transient_db_error(err: &sqlx::Error) -> bool {
    matches!(
        err,
        sqlx::Error::PoolTimedOut | sqlx::Error::PoolClosed | sqlx::Error::Io(_)
    )
}

#[derive(Clone)]
pub struct ShutdownState {
    draining: Arc<AtomicBool>,
    in_flight: Arc<AtomicUsize>,
    idle_notify: Arc<Notify>,
}

impl Default for ShutdownState {
    fn default() -> Self {
        Self::new()
    }
}

impl ShutdownState {
    pub fn new() -> Self {
        Self {
            draining: Arc::new(AtomicBool::new(false)),
            in_flight: Arc::new(AtomicUsize::new(0)),
            idle_notify: Arc::new(Notify::new()),
        }
    }

    pub fn begin_drain(&self) {
        self.draining.store(true, Ordering::SeqCst);
    }

    pub fn is_draining(&self) -> bool {
        self.draining.load(Ordering::SeqCst)
    }

    pub fn in_flight_count(&self) -> usize {
        self.in_flight.load(Ordering::SeqCst)
    }

    pub fn track_request(&self) -> InFlightGuard {
        self.in_flight.fetch_add(1, Ordering::SeqCst);
        InFlightGuard {
            state: self.clone(),
        }
    }

    pub async fn wait_for_in_flight(&self, timeout: Duration) {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            if self.in_flight_count() == 0 {
                return;
            }
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                tracing::warn!(
                    remaining_in_flight = self.in_flight_count(),
                    "shutdown drain timeout reached with requests still active"
                );
                return;
            }
            let _ = tokio::time::timeout(remaining, self.idle_notify.notified()).await;
        }
    }
}

pub struct InFlightGuard {
    state: ShutdownState,
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        let prev = self.state.in_flight.fetch_sub(1, Ordering::SeqCst);
        if prev == 1 && self.state.is_draining() {
            self.state.idle_notify.notify_waiters();
        }
    }
}
