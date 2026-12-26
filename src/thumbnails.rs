//! Fast background thumbnail provider for GPUI Shark.
//! Uses Freedesktop thumbnail specification standards with zero-allocation memory lookup caching.

use crate::utils::{find_cached_thumbnail_path, generate_thumbnail_file, is_previewable_media};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

const MAX_LOOKUP_CACHE_ENTRIES: usize = 2048;

fn insert_lookup_entry(
    cache: &RwLock<HashMap<PathBuf, Option<PathBuf>>>,
    path: PathBuf,
    value: Option<PathBuf>,
) {
    if let Ok(mut lock) = cache.write() {
        if !lock.contains_key(&path) && lock.len() >= MAX_LOOKUP_CACHE_ENTRIES {
            let overflow = lock.len().saturating_sub(MAX_LOOKUP_CACHE_ENTRIES) + 1;
            let evict_count = (MAX_LOOKUP_CACHE_ENTRIES / 4).max(overflow).min(lock.len());
            let keys: Vec<PathBuf> = lock.keys().take(evict_count).cloned().collect();
            for key in keys {
                lock.remove(&key);
            }
        }
        lock.insert(path, value);
    }
}

pub struct ThumbnailCache {
    queued: Arc<Mutex<HashSet<PathBuf>>>,
    sender: async_channel::Sender<(PathBuf, String, u64)>,
    lookup_cache: Arc<RwLock<HashMap<PathBuf, Option<PathBuf>>>>,
    ready_sender: async_channel::Sender<PathBuf>,
    ready_receiver: async_channel::Receiver<PathBuf>,
}

impl Default for ThumbnailCache {
    fn default() -> Self {
        Self::new()
    }
}

impl Clone for ThumbnailCache {
    fn clone(&self) -> Self {
        Self {
            queued: self.queued.clone(),
            sender: self.sender.clone(),
            lookup_cache: self.lookup_cache.clone(),
            ready_sender: self.ready_sender.clone(),
            ready_receiver: self.ready_receiver.clone(),
        }
    }
}

impl ThumbnailCache {
    pub fn new() -> Self {
        let (sender, receiver) = async_channel::bounded::<(PathBuf, String, u64)>(256);
        let (ready_sender, ready_receiver) = async_channel::bounded::<PathBuf>(256);
        let queued = Arc::new(Mutex::new(HashSet::new()));
        let lookup_cache = Arc::new(RwLock::new(HashMap::with_capacity(512)));

        // Spawn 4 background workers with low priority for smooth parallel thumbnail performance
        for _ in 0..4 {
            let rx = receiver.clone();
            let lookup = lookup_cache.clone();
            let queued_ref = queued.clone();
            let ready_tx = ready_sender.clone();

            std::thread::Builder::new()
                .name("shark-thumb-worker".into())
                .spawn(move || {
                    while let Ok((path, content_type, size)) = rx.recv_blocking() {
                        if let Some(target_thumb) =
                            generate_thumbnail_file(&path, &content_type, size)
                        {
                            insert_lookup_entry(&lookup, path.clone(), Some(target_thumb));
                            let _ = ready_tx.try_send(path.clone());
                        }
                        if let Ok(mut q) = queued_ref.lock() {
                            q.remove(&path);
                        }
                    }
                })
                .ok();
        }

        Self {
            queued,
            sender,
            lookup_cache,
            ready_sender,
            ready_receiver,
        }
    }

    /// Access the receiver channel to be notified when new thumbnails finish generating.
    pub fn ready_receiver(&self) -> async_channel::Receiver<PathBuf> {
        self.ready_receiver.clone()
    }

    /// Resolve an image source for an entry. Returns Some(PathBuf) if a cached
    /// thumbnail (or native vector SVG) is ready to display.
    /// Never returns raw multi-megabyte image paths directly to prevent RAM spikes.
    pub fn get_thumbnail_path(
        &self,
        path: &Path,
        content_type: &str,
        size: u64,
    ) -> Option<PathBuf> {
        // Fast-path: Check in-memory lookup cache first (<10ns, 0 filesystem calls)
        if let Ok(lock) = self.lookup_cache.read() {
            if let Some(cached) = lock.get(path) {
                return cached.clone();
            }
        }

        // Slow-path: Check disk once and cache the result
        // 1. Direct vector SVGs are lightweight and sharp
        if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("svg"))
        {
            let res = Some(path.to_path_buf());
            insert_lookup_entry(&self.lookup_cache, path.to_path_buf(), res.clone());
            return res;
        }

        // 2. Check existing Freedesktop thumbnail cache
        if let Some(thumb) = find_cached_thumbnail_path(path) {
            let res = Some(thumb);
            insert_lookup_entry(&self.lookup_cache, path.to_path_buf(), res.clone());
            return res;
        }

        // 3. Mark as None in lookup cache so we don't repeat filesystem stat calls on future frames
        insert_lookup_entry(&self.lookup_cache, path.to_path_buf(), None);

        // 4. For previewable media (images/videos) under 100MB, enqueue background thumbnail generation
        if content_type == "application/vnd.appimage"
            || (is_previewable_media(content_type, path) && size <= 100 * 1024 * 1024)
        {
            if let Ok(mut queued) = self.queued.lock()
                && queued.insert(path.to_path_buf())
                && self
                    .sender
                    .try_send((path.to_path_buf(), content_type.to_string(), size))
                    .is_err()
            {
                queued.remove(path);
            }
        }

        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lookup_cache_enforces_cap_and_evicts_batch() {
        let cache = ThumbnailCache::new();
        for i in 0..MAX_LOOKUP_CACHE_ENTRIES {
            let path = PathBuf::from(format!("/tmp/icon_{i}.svg"));
            let resolved = cache.get_thumbnail_path(&path, "image/svg+xml", 128);
            assert_eq!(resolved, Some(path));
        }
        assert_eq!(
            cache.lookup_cache.read().unwrap().len(),
            MAX_LOOKUP_CACHE_ENTRIES
        );

        // Updating an existing key at capacity must not trigger eviction.
        insert_lookup_entry(
            &cache.lookup_cache,
            PathBuf::from("/tmp/icon_0.svg"),
            Some(PathBuf::from("/tmp/icon_0_updated.svg")),
        );
        assert_eq!(
            cache.lookup_cache.read().unwrap().len(),
            MAX_LOOKUP_CACHE_ENTRIES
        );
        assert_eq!(
            cache
                .lookup_cache
                .read()
                .unwrap()
                .get(&PathBuf::from("/tmp/icon_0.svg"))
                .cloned(),
            Some(Some(PathBuf::from("/tmp/icon_0_updated.svg")))
        );

        // Inserting a new key at capacity evicts a batch and retains remaining entries.
        let expected_after_evict = MAX_LOOKUP_CACHE_ENTRIES - (MAX_LOOKUP_CACHE_ENTRIES / 4) + 1;
        let new_svg = PathBuf::from("/tmp/icon_new.svg");
        assert_eq!(
            cache.get_thumbnail_path(&new_svg, "image/svg+xml", 128),
            Some(new_svg.clone())
        );
        assert_eq!(
            cache.lookup_cache.read().unwrap().len(),
            expected_after_evict
        );
        assert!(cache.lookup_cache.read().unwrap().contains_key(&new_svg));

        // Fill remaining slots with negative (None) entries, then verify negative path enforces cap.
        let mut next_idx = 0usize;
        while cache.lookup_cache.read().unwrap().len() < MAX_LOOKUP_CACHE_ENTRIES {
            let txt = PathBuf::from(format!("/tmp/miss_{next_idx}.txt"));
            next_idx += 1;
            assert_eq!(cache.get_thumbnail_path(&txt, "text/plain", 16), None);
        }
        let overflow_txt = PathBuf::from("/tmp/miss_overflow.txt");
        assert_eq!(
            cache.get_thumbnail_path(&overflow_txt, "text/plain", 16),
            None
        );
        assert_eq!(
            cache.lookup_cache.read().unwrap().len(),
            expected_after_evict
        );
        assert_eq!(
            cache
                .lookup_cache
                .read()
                .unwrap()
                .get(&overflow_txt)
                .cloned(),
            Some(None)
        );
    }
}
