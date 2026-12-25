use std::time::Duration;

use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub instance_id: String,
    pub bind_address: String,
    pub is_production: bool,
    pub db_min_connections: u32,
    pub db_max_connections: u32,
    pub db_acquire_timeout: Duration,
    pub db_idle_timeout: Duration,
    pub db_cb_failure_threshold: u32,
    pub db_cb_reset_timeout: Duration,
    pub max_concurrent_requests: usize,
    pub max_concurrent_pdfs: usize,
    pub api_rate_limit_per_min: usize,
    pub auth_rate_limit_per_min: usize,
    pub request_timeout: Duration,
    pub shutdown_drain_delay: Duration,
    pub shutdown_timeout: Duration,
    pub job_workers: usize,
    pub job_queue_capacity: usize,
    pub summary_cache_ttl: Duration,
    pub summary_cache_max_entries: usize,
    pub metrics_token: Option<String>,
}

fn parse_usize_env(key: &str, default: usize, min: usize, max: usize) -> usize {
    std::env::var(key)
        .ok()
        .and_then(|raw| raw.trim().parse::<usize>().ok())
        .map(|val| val.clamp(min, max))
        .unwrap_or(default)
}

fn parse_u32_env(key: &str, default: u32, min: u32, max: u32) -> u32 {
    std::env::var(key)
        .ok()
        .and_then(|raw| raw.trim().parse::<u32>().ok())
        .map(|val| val.clamp(min, max))
        .unwrap_or(default)
}

fn parse_u64_env(key: &str, default: u64, min: u64, max: u64) -> u64 {
    std::env::var(key)
        .ok()
        .and_then(|raw| raw.trim().parse::<u64>().ok())
        .map(|val| val.clamp(min, max))
        .unwrap_or(default)
}

fn resolve_instance_id() -> String {
    for key in ["INSTANCE_ID", "RENDER_INSTANCE_ID", "HOSTNAME"] {
        if let Ok(value) = std::env::var(key) {
            let trimmed = value.trim();
            if !trimmed.is_empty() {
                return trimmed.chars().take(64).collect();
            }
        }
    }
    let short = Uuid::new_v4().simple().to_string();
    format!("api-{}", &short[..8])
}

impl AppConfig {
    pub fn from_env() -> Self {
        let is_production = std::env::var("BILLBOOK_ENV")
            .is_ok_and(|env| env.eq_ignore_ascii_case("production"));
        let bind_address = std::env::var("API_ADDRESS").unwrap_or_else(|_| {
            let port = std::env::var("PORT").unwrap_or_else(|_| "3000".to_owned());
            format!("0.0.0.0:{port}")
        });
        let metrics_token = std::env::var("METRICS_TOKEN")
            .ok()
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty());
        let db_min = parse_u32_env("DB_MIN_CONNECTIONS", 0, 0, 50);
        let db_max = parse_u32_env("DB_MAX_CONNECTIONS", 10, 1, 100).max(db_min.max(1));

        Self {
            instance_id: resolve_instance_id(),
            bind_address,
            is_production,
            db_min_connections: db_min,
            db_max_connections: db_max,
            db_acquire_timeout: Duration::from_secs(parse_u64_env(
                "DB_ACQUIRE_TIMEOUT_SECS",
                10,
                1,
                60,
            )),
            db_idle_timeout: Duration::from_secs(parse_u64_env(
                "DB_IDLE_TIMEOUT_SECS",
                300,
                10,
                3600,
            )),
            db_cb_failure_threshold: parse_u32_env("DB_CB_FAILURE_THRESHOLD", 5, 1, 50),
            db_cb_reset_timeout: Duration::from_secs(parse_u64_env(
                "DB_CB_RESET_SECS",
                15,
                1,
                300,
            )),
            max_concurrent_requests: parse_usize_env("MAX_CONCURRENT_REQUESTS", 256, 4, 10_000),
            max_concurrent_pdfs: parse_usize_env("MAX_CONCURRENT_PDFS", 8, 1, 128),
            api_rate_limit_per_min: parse_usize_env("API_RATE_LIMIT_PER_MIN", 300, 10, 50_000),
            auth_rate_limit_per_min: parse_usize_env("AUTH_RATE_LIMIT_PER_MIN", 20, 5, 1_000),
            request_timeout: Duration::from_secs(parse_u64_env("REQUEST_TIMEOUT_SECS", 30, 5, 300)),
            shutdown_drain_delay: Duration::from_secs(parse_u64_env(
                "SHUTDOWN_DRAIN_SECS",
                2,
                0,
                30,
            )),
            shutdown_timeout: Duration::from_secs(parse_u64_env(
                "SHUTDOWN_TIMEOUT_SECS",
                15,
                1,
                120,
            )),
            job_workers: parse_usize_env("JOB_WORKERS", 2, 1, 16),
            job_queue_capacity: parse_usize_env("JOB_QUEUE_CAPACITY", 256, 16, 10_000),
            summary_cache_ttl: Duration::from_secs(parse_u64_env(
                "SUMMARY_CACHE_TTL_SECS",
                5,
                0,
                300,
            )),
            summary_cache_max_entries: parse_usize_env(
                "SUMMARY_CACHE_MAX_ENTRIES",
                500,
                16,
                20_000,
            ),
            metrics_token,
        }
    }

    #[cfg(test)]
    pub fn test_defaults() -> Self {
        Self {
            instance_id: "test-node".to_owned(),
            bind_address: "127.0.0.1:0".to_owned(),
            is_production: false,
            db_min_connections: 0,
            db_max_connections: 5,
            db_acquire_timeout: Duration::from_secs(5),
            db_idle_timeout: Duration::from_secs(60),
            db_cb_failure_threshold: 3,
            db_cb_reset_timeout: Duration::from_secs(10),
            max_concurrent_requests: 64,
            max_concurrent_pdfs: 4,
            api_rate_limit_per_min: 300,
            auth_rate_limit_per_min: 20,
            request_timeout: Duration::from_secs(30),
            shutdown_drain_delay: Duration::from_secs(0),
            shutdown_timeout: Duration::from_secs(5),
            job_workers: 2,
            job_queue_capacity: 64,
            summary_cache_ttl: Duration::from_secs(5),
            summary_cache_max_entries: 100,
            metrics_token: None,
        }
    }
}
