use std::{
    sync::{
        Arc,
        atomic::{AtomicI64, AtomicU64, Ordering},
    },
    time::Instant,
};

use serde::Serialize;

use crate::{
    cache::CacheSnapshot,
    jobs::JobStatsSnapshot,
    resilience::CircuitBreakerSnapshot,
};

/// Upper bounds in milliseconds for Prometheus request latency histogram.
pub const LATENCY_BUCKETS_MS: [u64; 7] = [10, 50, 100, 250, 500, 1000, 5000];

#[derive(Debug, Clone, Serialize)]
pub struct PoolSnapshot {
    pub connected: bool,
    pub total_connections: u32,
    pub idle_connections: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct SystemStatus {
    pub instance_id: String,
    pub status: &'static str,
    pub draining: bool,
    pub uptime_secs: u64,
    pub in_flight_requests: usize,
    pub max_concurrent_requests: usize,
    pub available_request_permits: usize,
    pub max_concurrent_pdfs: usize,
    pub available_pdf_permits: usize,
    pub total_requests: u64,
    pub status_2xx: u64,
    pub status_4xx: u64,
    pub status_5xx: u64,
    pub rate_limited_429: u64,
    pub load_shed_503: u64,
    pub circuit_open_503: u64,
    pub pdf_renders: u64,
    pub db_pool: PoolSnapshot,
    pub db_circuit_breaker: CircuitBreakerSnapshot,
    pub cache: CacheSnapshot,
    pub jobs: JobStatsSnapshot,
}

#[derive(Clone)]
pub struct Metrics {
    started_at: Instant,
    total_requests: Arc<AtomicU64>,
    active_requests: Arc<AtomicI64>,
    status_2xx: Arc<AtomicU64>,
    status_4xx: Arc<AtomicU64>,
    status_5xx: Arc<AtomicU64>,
    rate_limited_429: Arc<AtomicU64>,
    load_shed_503: Arc<AtomicU64>,
    circuit_open_503: Arc<AtomicU64>,
    latency_buckets: Arc<[AtomicU64; 8]>,
    latency_sum_ms: Arc<AtomicU64>,
    pdf_renders: Arc<AtomicU64>,
    pdf_latency_sum_ms: Arc<AtomicU64>,
}

impl Default for Metrics {
    fn default() -> Self {
        Self::new()
    }
}

impl Metrics {
    pub fn new() -> Self {
        Self {
            started_at: Instant::now(),
            total_requests: Arc::new(AtomicU64::new(0)),
            active_requests: Arc::new(AtomicI64::new(0)),
            status_2xx: Arc::new(AtomicU64::new(0)),
            status_4xx: Arc::new(AtomicU64::new(0)),
            status_5xx: Arc::new(AtomicU64::new(0)),
            rate_limited_429: Arc::new(AtomicU64::new(0)),
            load_shed_503: Arc::new(AtomicU64::new(0)),
            circuit_open_503: Arc::new(AtomicU64::new(0)),
            latency_buckets: Arc::new(std::array::from_fn(|_| AtomicU64::new(0))),
            latency_sum_ms: Arc::new(AtomicU64::new(0)),
            pdf_renders: Arc::new(AtomicU64::new(0)),
            pdf_latency_sum_ms: Arc::new(AtomicU64::new(0)),
        }
    }

    pub fn uptime_secs(&self) -> u64 {
        self.started_at.elapsed().as_secs()
    }

    pub fn inc_active(&self) {
        self.active_requests.fetch_add(1, Ordering::Relaxed);
    }

    pub fn dec_active(&self) {
        self.active_requests.fetch_sub(1, Ordering::Relaxed);
    }

    pub fn record_request(&self, status_code: u16, elapsed_ms: u64) {
        self.total_requests.fetch_add(1, Ordering::Relaxed);
        match status_code {
            200..=399 => {
                self.status_2xx.fetch_add(1, Ordering::Relaxed);
            }
            400..=499 => {
                self.status_4xx.fetch_add(1, Ordering::Relaxed);
            }
            500..=599 => {
                self.status_5xx.fetch_add(1, Ordering::Relaxed);
            }
            _ => {}
        }

        // Cumulative Prometheus histogram buckets
        for (idx, bound) in LATENCY_BUCKETS_MS.iter().enumerate() {
            if elapsed_ms <= *bound {
                self.latency_buckets[idx].fetch_add(1, Ordering::Relaxed);
            }
        }
        self.latency_buckets[7].fetch_add(1, Ordering::Relaxed);
        self.latency_sum_ms.fetch_add(elapsed_ms, Ordering::Relaxed);
    }

    pub fn record_rate_limited(&self) {
        self.rate_limited_429.fetch_add(1, Ordering::Relaxed);
    }

    pub fn record_load_shed(&self) {
        self.load_shed_503.fetch_add(1, Ordering::Relaxed);
    }

    pub fn record_circuit_open(&self) {
        self.circuit_open_503.fetch_add(1, Ordering::Relaxed);
    }

    pub fn record_pdf_render(&self, elapsed_ms: u64) {
        self.pdf_renders.fetch_add(1, Ordering::Relaxed);
        self.pdf_latency_sum_ms
            .fetch_add(elapsed_ms, Ordering::Relaxed);
    }

    pub fn total_requests(&self) -> u64 {
        self.total_requests.load(Ordering::Relaxed)
    }

    pub fn status_counts(&self) -> (u64, u64, u64) {
        (
            self.status_2xx.load(Ordering::Relaxed),
            self.status_4xx.load(Ordering::Relaxed),
            self.status_5xx.load(Ordering::Relaxed),
        )
    }

    pub fn rate_limited_count(&self) -> u64 {
        self.rate_limited_429.load(Ordering::Relaxed)
    }

    pub fn load_shed_count(&self) -> u64 {
        self.load_shed_503.load(Ordering::Relaxed)
    }

    pub fn circuit_open_count(&self) -> u64 {
        self.circuit_open_503.load(Ordering::Relaxed)
    }

    pub fn pdf_render_count(&self) -> u64 {
        self.pdf_renders.load(Ordering::Relaxed)
    }

    pub fn render_prometheus(&self, status: &SystemStatus) -> String {
        let mut out = String::with_capacity(2048);
        let inst = &status.instance_id;

        out.push_str("# HELP billbook_uptime_seconds Seconds since this API instance started.\n");
        out.push_str("# TYPE billbook_uptime_seconds gauge\n");
        out.push_str(&format!(
            "billbook_uptime_seconds{{instance=\"{inst}\"}} {}\n",
            status.uptime_secs
        ));

        out.push_str("# HELP billbook_draining Whether the instance is draining for shutdown.\n");
        out.push_str("# TYPE billbook_draining gauge\n");
        out.push_str(&format!(
            "billbook_draining{{instance=\"{inst}\"}} {}\n",
            u8::from(status.draining)
        ));

        out.push_str("# HELP billbook_http_requests_active Current in-flight HTTP requests.\n");
        out.push_str("# TYPE billbook_http_requests_active gauge\n");
        out.push_str(&format!(
            "billbook_http_requests_active{{instance=\"{inst}\"}} {}\n",
            self.active_requests.load(Ordering::Relaxed).max(0)
        ));

        out.push_str("# HELP billbook_http_requests_total Total HTTP requests handled.\n");
        out.push_str("# TYPE billbook_http_requests_total counter\n");
        out.push_str(&format!(
            "billbook_http_requests_total{{instance=\"{inst}\",class=\"2xx_3xx\"}} {}\n",
            status.status_2xx
        ));
        out.push_str(&format!(
            "billbook_http_requests_total{{instance=\"{inst}\",class=\"4xx\"}} {}\n",
            status.status_4xx
        ));
        out.push_str(&format!(
            "billbook_http_requests_total{{instance=\"{inst}\",class=\"5xx\"}} {}\n",
            status.status_5xx
        ));

        out.push_str("# HELP billbook_http_rate_limited_total Total HTTP 429 rejections.\n");
        out.push_str("# TYPE billbook_http_rate_limited_total counter\n");
        out.push_str(&format!(
            "billbook_http_rate_limited_total{{instance=\"{inst}\"}} {}\n",
            status.rate_limited_429
        ));

        out.push_str("# HELP billbook_http_load_shed_total Total HTTP 503 load-shed rejections.\n");
        out.push_str("# TYPE billbook_http_load_shed_total counter\n");
        out.push_str(&format!(
            "billbook_http_load_shed_total{{instance=\"{inst}\"}} {}\n",
            status.load_shed_503
        ));

        out.push_str("# HELP billbook_db_circuit_open_rejections_total Total fast-fail rejections from open DB circuit breaker.\n");
        out.push_str("# TYPE billbook_db_circuit_open_rejections_total counter\n");
        out.push_str(&format!(
            "billbook_db_circuit_open_rejections_total{{instance=\"{inst}\"}} {}\n",
            status.circuit_open_503
        ));

        out.push_str("# HELP billbook_http_request_duration_ms HTTP request latency histogram in milliseconds.\n");
        out.push_str("# TYPE billbook_http_request_duration_ms histogram\n");
        for (idx, bound) in LATENCY_BUCKETS_MS.iter().enumerate() {
            out.push_str(&format!(
                "billbook_http_request_duration_ms_bucket{{instance=\"{inst}\",le=\"{bound}\"}} {}\n",
                self.latency_buckets[idx].load(Ordering::Relaxed)
            ));
        }
        let total_count = self.latency_buckets[7].load(Ordering::Relaxed);
        out.push_str(&format!(
            "billbook_http_request_duration_ms_bucket{{instance=\"{inst}\",le=\"+Inf\"}} {total_count}\n"
        ));
        out.push_str(&format!(
            "billbook_http_request_duration_ms_sum{{instance=\"{inst}\"}} {}\n",
            self.latency_sum_ms.load(Ordering::Relaxed)
        ));
        out.push_str(&format!(
            "billbook_http_request_duration_ms_count{{instance=\"{inst}\"}} {total_count}\n"
        ));

        out.push_str("# HELP billbook_pdf_renders_total Total PDF documents rendered.\n");
        out.push_str("# TYPE billbook_pdf_renders_total counter\n");
        out.push_str(&format!(
            "billbook_pdf_renders_total{{instance=\"{inst}\"}} {}\n",
            status.pdf_renders
        ));
        out.push_str(&format!(
            "billbook_pdf_render_duration_ms_sum{{instance=\"{inst}\"}} {}\n",
            self.pdf_latency_sum_ms.load(Ordering::Relaxed)
        ));

        out.push_str("# HELP billbook_db_pool_connections PostgreSQL pool connection stats.\n");
        out.push_str("# TYPE billbook_db_pool_connections gauge\n");
        out.push_str(&format!(
            "billbook_db_pool_connections{{instance=\"{inst}\",state=\"total\"}} {}\n",
            status.db_pool.total_connections
        ));
        out.push_str(&format!(
            "billbook_db_pool_connections{{instance=\"{inst}\",state=\"idle\"}} {}\n",
            status.db_pool.idle_connections
        ));

        out.push_str("# HELP billbook_cache_requests_total In-memory TTL cache lookup stats.\n");
        out.push_str("# TYPE billbook_cache_requests_total counter\n");
        out.push_str(&format!(
            "billbook_cache_requests_total{{instance=\"{inst}\",result=\"hit\"}} {}\n",
            status.cache.hits
        ));
        out.push_str(&format!(
            "billbook_cache_requests_total{{instance=\"{inst}\",result=\"miss\"}} {}\n",
            status.cache.misses
        ));
        out.push_str(&format!(
            "billbook_cache_entries{{instance=\"{inst}\"}} {}\n",
            status.cache.entries
        ));

        out.push_str("# HELP billbook_jobs_total Background worker job counters.\n");
        out.push_str("# TYPE billbook_jobs_total counter\n");
        out.push_str(&format!(
            "billbook_jobs_total{{instance=\"{inst}\",state=\"enqueued\"}} {}\n",
            status.jobs.enqueued
        ));
        out.push_str(&format!(
            "billbook_jobs_total{{instance=\"{inst}\",state=\"completed\"}} {}\n",
            status.jobs.completed
        ));
        out.push_str(&format!(
            "billbook_jobs_total{{instance=\"{inst}\",state=\"retried\"}} {}\n",
            status.jobs.retried
        ));
        out.push_str(&format!(
            "billbook_jobs_total{{instance=\"{inst}\",state=\"dead_lettered\"}} {}\n",
            status.jobs.dead_lettered
        ));
        out.push_str(&format!(
            "billbook_jobs_queue_depth{{instance=\"{inst}\"}} {}\n",
            status.jobs.queue_depth
        ));

        out
    }
}
