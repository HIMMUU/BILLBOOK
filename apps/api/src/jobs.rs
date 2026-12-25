use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
    time::Duration,
};

use serde::Serialize;
use sqlx::PgPool;
use tokio::{sync::mpsc, task::JoinHandle};

use crate::cache::TtlCache;

#[derive(Debug, Clone)]
pub enum BackgroundJob {
    PruneRefreshSessions,
    PruneIdempotencyRecords,
    EvictExpiredCache,
}

impl BackgroundJob {
    pub fn name(&self) -> &'static str {
        match self {
            Self::PruneRefreshSessions => "prune_refresh_sessions",
            Self::PruneIdempotencyRecords => "prune_idempotency_records",
            Self::EvictExpiredCache => "evict_expired_cache",
        }
    }
}

struct JobEnvelope {
    job: BackgroundJob,
    attempt: u32,
    max_attempts: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct JobStatsSnapshot {
    pub workers: usize,
    pub queue_capacity: usize,
    pub queue_depth: usize,
    pub enqueued: u64,
    pub completed: u64,
    pub retried: u64,
    pub failed: u64,
    pub dead_lettered: u64,
}

#[derive(Clone)]
pub struct JobQueue {
    tx: Arc<Mutex<Option<mpsc::Sender<JobEnvelope>>>>,
    workers: usize,
    capacity: usize,
    queue_depth: Arc<AtomicUsize>,
    enqueued: Arc<AtomicU64>,
    completed: Arc<AtomicU64>,
    retried: Arc<AtomicU64>,
    failed: Arc<AtomicU64>,
    dead_lettered: Arc<AtomicU64>,
    handles: Arc<Mutex<Vec<JoinHandle<()>>>>,
}

impl JobQueue {
    pub fn start(
        workers: usize,
        capacity: usize,
        db: Option<PgPool>,
        cache: TtlCache,
    ) -> Self {
        let worker_count = workers.max(1);
        let queue_capacity = capacity.max(8);
        let (tx, rx) = mpsc::channel::<JobEnvelope>(queue_capacity);
        let shared_rx = Arc::new(tokio::sync::Mutex::new(rx));

        let queue_depth = Arc::new(AtomicUsize::new(0));
        let enqueued = Arc::new(AtomicU64::new(0));
        let completed = Arc::new(AtomicU64::new(0));
        let retried = Arc::new(AtomicU64::new(0));
        let failed = Arc::new(AtomicU64::new(0));
        let dead_lettered = Arc::new(AtomicU64::new(0));
        let mut handles = Vec::with_capacity(worker_count);

        for worker_id in 0..worker_count {
            let rx = Arc::clone(&shared_rx);
            let retry_tx = tx.clone();
            let worker_db = db.clone();
            let worker_cache = cache.clone();
            let q_depth = Arc::clone(&queue_depth);
            let done_cnt = Arc::clone(&completed);
            let retry_cnt = Arc::clone(&retried);
            let fail_cnt = Arc::clone(&failed);
            let dlq_cnt = Arc::clone(&dead_lettered);

            let handle = tokio::spawn(async move {
                loop {
                    let next = {
                        let mut guard = rx.lock().await;
                        guard.recv().await
                    };
                    let Some(env) = next else {
                        tracing::debug!(worker_id, "background job worker stopped");
                        break;
                    };
                    q_depth.fetch_sub(1, Ordering::Relaxed);
                    let job_name = env.job.name();

                    match execute_job(&env.job, worker_db.as_ref(), &worker_cache).await {
                        Ok(()) => {
                            done_cnt.fetch_add(1, Ordering::Relaxed);
                        }
                        Err(err) => {
                            fail_cnt.fetch_add(1, Ordering::Relaxed);
                            if env.attempt < env.max_attempts {
                                retry_cnt.fetch_add(1, Ordering::Relaxed);
                                let next_attempt = env.attempt + 1;
                                let delay_ms = 250_u64 * (1_u64 << env.attempt.min(5));
                                tracing::warn!(
                                    worker_id,
                                    job = job_name,
                                    attempt = next_attempt,
                                    delay_ms,
                                    error = %err,
                                    "retrying background job"
                                );
                                tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                                q_depth.fetch_add(1, Ordering::Relaxed);
                                if retry_tx
                                    .try_send(JobEnvelope {
                                        job: env.job,
                                        attempt: next_attempt,
                                        max_attempts: env.max_attempts,
                                    })
                                    .is_err()
                                {
                                    q_depth.fetch_sub(1, Ordering::Relaxed);
                                    dlq_cnt.fetch_add(1, Ordering::Relaxed);
                                    tracing::error!(
                                        worker_id,
                                        job = job_name,
                                        "dropped retried job because queue is full"
                                    );
                                }
                            } else {
                                dlq_cnt.fetch_add(1, Ordering::Relaxed);
                                tracing::error!(
                                    worker_id,
                                    job = job_name,
                                    attempts = env.attempt,
                                    error = %err,
                                    "background job exhausted retries"
                                );
                            }
                        }
                    }
                }
            });
            handles.push(handle);
        }

        Self {
            tx: Arc::new(Mutex::new(Some(tx))),
            workers: worker_count,
            capacity: queue_capacity,
            queue_depth,
            enqueued,
            completed,
            retried,
            failed,
            dead_lettered,
            handles: Arc::new(Mutex::new(handles)),
        }
    }

    pub fn enqueue(&self, job: BackgroundJob) -> Result<(), &'static str> {
        let sender = {
            let guard = match self.tx.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            guard.clone()
        };
        let Some(tx) = sender else {
            return Err("job queue is shutting down");
        };
        self.queue_depth.fetch_add(1, Ordering::Relaxed);
        match tx.try_send(JobEnvelope {
            job,
            attempt: 1,
            max_attempts: 3,
        }) {
            Ok(()) => {
                self.enqueued.fetch_add(1, Ordering::Relaxed);
                Ok(())
            }
            Err(_) => {
                self.queue_depth.fetch_sub(1, Ordering::Relaxed);
                Err("job queue is saturated")
            }
        }
    }

    pub async fn shutdown(&self, timeout: Duration) {
        {
            let mut guard = match self.tx.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            guard.take();
        }
        let handles = {
            let mut guard = match self.handles.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            std::mem::take(&mut *guard)
        };
        let wait_all = async move {
            for handle in handles {
                let _ = handle.await;
            }
        };
        if tokio::time::timeout(timeout, wait_all).await.is_err() {
            tracing::warn!("background job worker shutdown timed out");
        }
    }

    pub fn snapshot(&self) -> JobStatsSnapshot {
        JobStatsSnapshot {
            workers: self.workers,
            queue_capacity: self.capacity,
            queue_depth: self.queue_depth.load(Ordering::Relaxed),
            enqueued: self.enqueued.load(Ordering::Relaxed),
            completed: self.completed.load(Ordering::Relaxed),
            retried: self.retried.load(Ordering::Relaxed),
            failed: self.failed.load(Ordering::Relaxed),
            dead_lettered: self.dead_lettered.load(Ordering::Relaxed),
        }
    }
}

async fn execute_job(
    job: &BackgroundJob,
    db: Option<&PgPool>,
    cache: &TtlCache,
) -> Result<(), String> {
    match job {
        BackgroundJob::PruneRefreshSessions => {
            let Some(pool) = db else {
                return Ok(());
            };
            let result = sqlx::query(
                r#"DELETE FROM refresh_sessions
                   WHERE (revoked_at IS NOT NULL AND revoked_at < NOW() - INTERVAL '30 days')
                      OR expires_at < NOW() - INTERVAL '30 days'"#,
            )
            .execute(pool)
            .await
            .map_err(|e| e.to_string())?;
            tracing::info!(
                deleted = result.rows_affected(),
                "pruned stale refresh sessions"
            );
            Ok(())
        }
        BackgroundJob::PruneIdempotencyRecords => {
            let Some(pool) = db else {
                return Ok(());
            };
            let result = sqlx::query(
                r#"DELETE FROM idempotency_records
                   WHERE created_at < NOW() - INTERVAL '14 days'"#,
            )
            .execute(pool)
            .await
            .map_err(|e| e.to_string())?;
            tracing::info!(
                deleted = result.rows_affected(),
                "pruned stale idempotency records"
            );
            Ok(())
        }
        BackgroundJob::EvictExpiredCache => {
            let removed = cache.evict_expired();
            if removed > 0 {
                tracing::debug!(removed, "evicted expired cache entries");
            }
            Ok(())
        }
    }
}

/// Schedules recurring maintenance jobs onto the bounded worker pool.
pub fn spawn_scheduler(queue: JobQueue, has_db: bool) {
    tokio::spawn(async move {
        let mut cache_tick = tokio::time::interval(Duration::from_secs(5 * 60));
        let mut db_tick = tokio::time::interval(Duration::from_secs(6 * 60 * 60));
        // Skip immediate startup ticks so cold boot stays fast & Neon stays asleep when idle.
        cache_tick.tick().await;
        db_tick.tick().await;
        loop {
            tokio::select! {
                _ = cache_tick.tick() => {
                    let _ = queue.enqueue(BackgroundJob::EvictExpiredCache);
                }
                _ = db_tick.tick(), if has_db => {
                    let _ = queue.enqueue(BackgroundJob::PruneRefreshSessions);
                    let _ = queue.enqueue(BackgroundJob::PruneIdempotencyRecords);
                }
            }
        }
    });
}
