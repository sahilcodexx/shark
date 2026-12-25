//! In-memory directory cache for instant folder switching and zero-latency navigation.
//! Inspired by KDE Dolphin's KDirLister and GNOME Files architecture.

use crate::models::file_entry::FileEntry;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::SystemTime;

const MAX_CACHED_DIRS: usize = 64;

/// Cached directory snapshot holding immutable file entries and metadata.
#[derive(Clone, Debug)]
pub struct CachedDirectory {
    pub entries: Arc<Vec<FileEntry>>,
    pub total_items: usize,
    pub total_bytes: u64,
    pub mtime: Option<SystemTime>,
}

struct CacheEntry {
    dir: CachedDirectory,
    last_used: AtomicU64,
}

/// Thread-safe directory cache with LRU eviction and background pre-warming.
#[derive(Clone)]
pub struct DirectoryCache {
    storage: Arc<RwLock<HashMap<PathBuf, CacheEntry>>>,
    tick: Arc<AtomicU64>,
    capacity: usize,
}

impl Default for DirectoryCache {
    fn default() -> Self {
        Self::new()
    }
}

impl DirectoryCache {
    /// Create a new, empty directory cache.
    pub fn new() -> Self {
        Self::with_capacity(MAX_CACHED_DIRS)
    }

    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            storage: Arc::new(RwLock::new(HashMap::with_capacity(capacity.min(32)))),
            tick: Arc::new(AtomicU64::new(1)),
            capacity: capacity.max(1),
        }
    }

    /// Retrieve cached directory contents if present and mark it as recently used.
    pub fn get(&self, path: &Path) -> Option<CachedDirectory> {
        let lock = self.storage.read().ok()?;
        let entry = lock.get(path)?;
        entry
            .last_used
            .store(self.tick.fetch_add(1, Ordering::Relaxed), Ordering::Relaxed);
        Some(entry.dir.clone())
    }

    /// Check if the cache is still fresh by comparing the directory's filesystem mtime.
    pub fn is_fresh(&self, path: &Path) -> bool {
        if let Some(cached) = self.get(path) {
            if let Ok(meta) = path.metadata() {
                if let Ok(current_mtime) = meta.modified() {
                    return cached.mtime == Some(current_mtime);
                }
            }
        }
        false
    }

    /// Insert or update a directory cache entry with bounded LRU capacity.
    pub fn insert(&self, path: PathBuf, entries: Vec<FileEntry>, total_items: usize, total_bytes: u64) {
        let mtime = path.metadata().and_then(|m| m.modified()).ok();
        let now = self.tick.fetch_add(1, Ordering::Relaxed);
        if let Ok(mut lock) = self.storage.write() {
            if lock.len() >= self.capacity && !lock.contains_key(&path) {
                if let Some(oldest_key) = lock
                    .iter()
                    .min_by_key(|(_, entry)| entry.last_used.load(Ordering::Relaxed))
                    .map(|(key, _)| key.clone())
                {
                    lock.remove(&oldest_key);
                }
            }
            lock.insert(
                path,
                CacheEntry {
                    dir: CachedDirectory {
                        entries: Arc::new(entries),
                        total_items,
                        total_bytes,
                        mtime,
                    },
                    last_used: AtomicU64::new(now),
                },
            );
        }
    }

    /// Invalidate a directory from the cache (e.g. after file changes or write operations).
    pub fn invalidate(&self, path: &Path) {
        if let Ok(mut lock) = self.storage.write() {
            lock.remove(path);
        }
    }

    /// Pre-warm common sidebar favorite directories in a low-priority background thread.
    pub fn warm_favorites(&self) {
        let cache = self.clone();
        std::thread::Builder::new()
            .name("shark-cache-prewarmer".into())
            .spawn(move || {
                let mut favorites = Vec::new();
                if let Some(p) = dirs::home_dir() { favorites.push(p); }
                if let Some(p) = dirs::download_dir() { favorites.push(p); }
                if let Some(p) = dirs::document_dir() { favorites.push(p); }
                if let Some(p) = dirs::desktop_dir() { favorites.push(p); }
                if let Some(p) = dirs::picture_dir() { favorites.push(p); }
                if let Some(p) = dirs::video_dir() { favorites.push(p); }
                if let Some(p) = dirs::audio_dir() { favorites.push(p); }

                for dir in favorites {
                    if !dir.exists() || cache.get(&dir).is_some() {
                        continue;
                    }
                    if let Ok(read_dir) = std::fs::read_dir(&dir) {
                        let mut entries = Vec::with_capacity(128);
                        let mut total_items = 0;
                        let mut total_bytes = 0;
                        for res in read_dir.flatten() {
                            if let Ok(entry) = FileEntry::from_dir_entry(&res) {
                                total_items += 1;
                                total_bytes += entry.size;
                                entries.push(entry);
                            }
                        }
                        cache.insert(dir, entries, total_items, total_bytes);
                    }
                }
            })
            .ok();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evicts_least_recently_used_entry() {
        let cache = DirectoryCache::with_capacity(2);
        let a = PathBuf::from("/tmp/a");
        let b = PathBuf::from("/tmp/b");
        let c = PathBuf::from("/tmp/c");
        cache.insert(a.clone(), Vec::new(), 0, 0);
        cache.insert(b.clone(), Vec::new(), 0, 0);
        // Touch `a` so `b` becomes least recently used.
        assert!(cache.get(&a).is_some());
        cache.insert(c.clone(), Vec::new(), 0, 0);
        assert!(cache.get(&a).is_some());
        assert!(cache.get(&c).is_some());
        assert!(cache.get(&b).is_none());
    }
}
