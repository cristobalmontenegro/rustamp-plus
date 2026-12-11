//! Sliding-window (LRU) cache for remote track bytes.
//!
//! Only recently used remote tracks stay resident. Opening a new track
//! evicts least-recently-used entries until the global budget fits — so a
//! multi-hundred-MB Drive folder can still be played track-by-track.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use parking_lot::Mutex;

/// Total bytes allowed for cached remote audio (default 256 MiB).
pub const CACHE_BUDGET_BYTES: u64 = 256 * 1024 * 1024;

/// Safety ceiling for a single remote file (default 512 MiB).
pub const MAX_SINGLE_FILE_BYTES: u64 = 512 * 1024 * 1024;

struct CacheEntry {
    bytes: Arc<Vec<u8>>,
    /// Higher = more recently used.
    last_used: u64,
}

struct CacheInner {
    map: HashMap<String, CacheEntry>,
    total_bytes: u64,
    clock: u64,
    budget: u64,
}

impl CacheInner {
    fn new(budget: u64) -> Self {
        Self {
            map: HashMap::new(),
            total_bytes: 0,
            clock: 1,
            budget,
        }
    }

    fn touch(&mut self, id: &str) -> Option<Arc<Vec<u8>>> {
        let entry = self.map.get_mut(id)?;
        self.clock = self.clock.wrapping_add(1);
        entry.last_used = self.clock;
        Some(Arc::clone(&entry.bytes))
    }

    fn insert(&mut self, id: String, bytes: Vec<u8>) -> Arc<Vec<u8>> {
        let size = bytes.len() as u64;
        if let Some(old) = self.map.remove(&id) {
            self.total_bytes = self.total_bytes.saturating_sub(old.bytes.len() as u64);
        }

        // Evict LRU peers until the new entry fits (bounded by map size).
        let mut guard = self.map.len() + 1;
        while self.total_bytes + size > self.budget && !self.map.is_empty() && guard > 0 {
            guard -= 1;
            let victim = self
                .map
                .iter()
                .min_by_key(|(_, e)| e.last_used)
                .map(|(k, _)| k.clone());
            let Some(key) = victim else {
                break;
            };
            if let Some(removed) = self.map.remove(&key) {
                self.total_bytes = self
                    .total_bytes
                    .saturating_sub(removed.bytes.len() as u64);
            } else {
                break;
            }
        }

        // Single file larger than budget: keep only this track.
        if size > self.budget {
            self.map.clear();
            self.total_bytes = 0;
        }

        self.clock = self.clock.wrapping_add(1);
        let arc = Arc::new(bytes);
        self.map.insert(
            id,
            CacheEntry {
                bytes: Arc::clone(&arc),
                last_used: self.clock,
            },
        );
        self.total_bytes = self.total_bytes.saturating_add(size);
        arc
    }

    fn stats(&self) -> (usize, u64) {
        (self.map.len(), self.total_bytes)
    }
}

/// Process-wide remote track cache.
pub struct RemoteTrackCache {
    inner: Mutex<CacheInner>,
    hits: AtomicU64,
    misses: AtomicU64,
}

impl RemoteTrackCache {
    pub fn new(budget: u64) -> Self {
        Self {
            inner: Mutex::new(CacheInner::new(budget)),
            hits: AtomicU64::new(0),
            misses: AtomicU64::new(0),
        }
    }

    pub fn global() -> &'static RemoteTrackCache {
        use std::sync::OnceLock;
        static CACHE: OnceLock<RemoteTrackCache> = OnceLock::new();
        CACHE.get_or_init(|| RemoteTrackCache::new(CACHE_BUDGET_BYTES))
    }

    pub fn get(&self, file_id: &str) -> Option<Arc<Vec<u8>>> {
        let hit = self.inner.lock().touch(file_id);
        if hit.is_some() {
            self.hits.fetch_add(1, Ordering::Relaxed);
        }
        hit
    }

    pub fn insert(&self, file_id: String, bytes: Vec<u8>) -> Arc<Vec<u8>> {
        self.misses.fetch_add(1, Ordering::Relaxed);
        self.inner.lock().insert(file_id, bytes)
    }

    pub fn get_or_insert_with<E>(
        &self,
        file_id: &str,
        loader: impl FnOnce() -> Result<Vec<u8>, E>,
    ) -> Result<Arc<Vec<u8>>, E> {
        if let Some(bytes) = self.get(file_id) {
            return Ok(bytes);
        }
        let bytes = loader()?;
        Ok(self.insert(file_id.to_string(), bytes))
    }

    pub fn stats(&self) -> (usize, u64, u64, u64) {
        let (n, total) = self.inner.lock().stats();
        (
            n,
            total,
            self.hits.load(Ordering::Relaxed),
            self.misses.load(Ordering::Relaxed),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evicts_lru_when_budget_exceeded() {
        let cache = RemoteTrackCache::new(100);
        cache.insert("a".into(), vec![0u8; 60]);
        cache.insert("b".into(), vec![1u8; 60]);
        assert!(cache.get("a").is_none());
        assert!(cache.get("b").is_some());
        let (n, total, _, _) = cache.stats();
        assert_eq!(n, 1);
        assert_eq!(total, 60);
    }

    #[test]
    fn single_large_track_replaces_all() {
        let cache = RemoteTrackCache::new(100);
        cache.insert("a".into(), vec![0u8; 40]);
        cache.insert("b".into(), vec![1u8; 40]);
        cache.insert("big".into(), vec![2u8; 150]);
        assert!(cache.get("a").is_none());
        assert!(cache.get("b").is_none());
        assert_eq!(cache.get("big").unwrap().len(), 150);
    }

    #[test]
    fn get_or_insert_hits_second_time() {
        let cache = RemoteTrackCache::new(1000);
        let mut loads = 0;
        let _ = cache
            .get_or_insert_with("x", || {
                loads += 1;
                Ok::<_, ()>(vec![9u8; 10])
            })
            .unwrap();
        let _ = cache
            .get_or_insert_with("x", || {
                loads += 1;
                Ok::<_, ()>(vec![9u8; 10])
            })
            .unwrap();
        assert_eq!(loads, 1);
    }
}
