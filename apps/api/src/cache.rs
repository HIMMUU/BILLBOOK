use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use serde::Serialize;
use uuid::Uuid;

#[derive(Clone)]
struct CacheEntry {
    value: serde_json::Value,
    expires_at: Instant,
}

#[derive(Debug, Clone, Serialize)]
pub struct CacheSnapshot {
    pub enabled: bool,
    pub ttl_secs: u64,
    pub entries: usize,
    pub max_entries: usize,
    pub hits: u64,
    pub misses: u64,
    pub evictions: u64,
    pub invalidations: u64,
}

#[derive(Clone)]
pub struct TtlCache {
    entries: Arc<Mutex<HashMap<(Uuid, String), CacheEntry>>>,
    ttl: Duration,
    max_entries: usize,
    hits: Arc<AtomicU64>,
    misses: Arc<AtomicU64>,
    evictions: Arc<AtomicU64>,
    invalidations: Arc<AtomicU64>,
}

impl TtlCache {
    pub fn new(ttl: Duration, max_entries: usize) -> Self {
        Self {
            entries: Arc::new(Mutex::new(HashMap::new())),
            ttl,
            max_entries: max_entries.max(1),
            hits: Arc::new(AtomicU64::new(0)),
            misses: Arc::new(AtomicU64::new(0)),
            evictions: Arc::new(AtomicU64::new(0)),
            invalidations: Arc::new(AtomicU64::new(0)),
        }
    }

    pub fn is_enabled(&self) -> bool {
        !self.ttl.is_zero()
    }

    pub fn get_json<T: serde::de::DeserializeOwned>(&self, business_id: Uuid, key: &str) -> Option<T> {
        if !self.is_enabled() {
            return None;
        }
        let now = Instant::now();
        let lookup_key = (business_id, key.to_owned());
        let mut map = match self.entries.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        if let Some(entry) = map.get(&lookup_key) {
            if entry.expires_at > now {
                if let Ok(parsed) = serde_json::from_value::<T>(entry.value.clone()) {
                    self.hits.fetch_add(1, Ordering::Relaxed);
                    return Some(parsed);
                }
            } else {
                map.remove(&lookup_key);
                self.evictions.fetch_add(1, Ordering::Relaxed);
            }
        }
        self.misses.fetch_add(1, Ordering::Relaxed);
        None
    }

    pub fn set_json<T: Serialize>(&self, business_id: Uuid, key: &str, value: &T) {
        if !self.is_enabled() {
            return;
        }
        let Ok(json) = serde_json::to_value(value) else {
            return;
        };
        let now = Instant::now();
        let mut map = match self.entries.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        if map.len() >= self.max_entries {
            let before = map.len();
            map.retain(|_, entry| entry.expires_at > now);
            let removed = before.saturating_sub(map.len());
            if removed > 0 {
                self.evictions.fetch_add(removed as u64, Ordering::Relaxed);
            } else if let Some(oldest_key) = map
                .iter()
                .min_by_key(|(_, entry)| entry.expires_at)
                .map(|(k, _)| k.clone())
            {
                map.remove(&oldest_key);
                self.evictions.fetch_add(1, Ordering::Relaxed);
            }
        }
        map.insert(
            (business_id, key.to_owned()),
            CacheEntry {
                value: json,
                expires_at: now + self.ttl,
            },
        );
    }

    pub fn invalidate_business(&self, business_id: Uuid) {
        if !self.is_enabled() {
            return;
        }
        let mut map = match self.entries.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        let before = map.len();
        map.retain(|(biz, _), _| *biz != business_id);
        let removed = before.saturating_sub(map.len());
        if removed > 0 {
            self.invalidations
                .fetch_add(removed as u64, Ordering::Relaxed);
        }
    }

    pub fn evict_expired(&self) -> usize {
        if !self.is_enabled() {
            return 0;
        }
        let now = Instant::now();
        let mut map = match self.entries.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        let before = map.len();
        map.retain(|_, entry| entry.expires_at > now);
        let removed = before.saturating_sub(map.len());
        if removed > 0 {
            self.evictions.fetch_add(removed as u64, Ordering::Relaxed);
        }
        removed
    }

    pub fn snapshot(&self) -> CacheSnapshot {
        let len = match self.entries.lock() {
            Ok(g) => g.len(),
            Err(poisoned) => poisoned.into_inner().len(),
        };
        CacheSnapshot {
            enabled: self.is_enabled(),
            ttl_secs: self.ttl.as_secs(),
            entries: len,
            max_entries: self.max_entries,
            hits: self.hits.load(Ordering::Relaxed),
            misses: self.misses.load(Ordering::Relaxed),
            evictions: self.evictions.load(Ordering::Relaxed),
            invalidations: self.invalidations.load(Ordering::Relaxed),
        }
    }
}
