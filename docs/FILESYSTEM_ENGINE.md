# Filesystem engine

The current engine uses Rust filesystem APIs and explicit workers/cancellation. Desktop commands are integrations around that engine; GIO asynchronous file objects and a persistent index are not the core implementation.

## Source map

| File | Current responsibility |
| --- | --- |
| [`scanner.rs`](../src/filesystem/scanner.rs) | Incremental directory listing and recursive filename search |
| [`cache.rs`](../src/filesystem/cache.rs) | Directory snapshots and modification-time freshness checks |
| [`monitor.rs`](../src/filesystem/monitor.rs) | Directory modification-time polling |
| [`metadata.rs`](../src/filesystem/metadata.rs), [`file_entry.rs`](../src/models/file_entry.rs) | Entry construction; `metadata.rs` is currently a placeholder |
| [`operations.rs`](../src/filesystem/operations.rs) | Basic filesystem helpers and desktop opening |
| [`jobs.rs`](../src/filesystem/jobs.rs) | Cancellable staged transfers, progress, Trash, restore and undo |
| [`tools.rs`](../src/filesystem/tools.rs) | Search expressions, bulk rename, duplicate hashes and permission changes |
| [`desktop.rs`](../src/filesystem/desktop.rs) | Archives, volumes, network helpers and previews |
| [`applications.rs`](../src/filesystem/applications.rs) | XDG application discovery and launching |
| [`storage.rs`](../src/filesystem/storage.rs) | Filesystem capacity and allocated-byte category analysis |

## Directory scanning

`scan_directory_async` runs `read_dir` on a worker and emits `ScanMessage::Batch`, `Completed`, or `Error`. The initial screenful is sent before subsequent batches. The window accumulates entries and maintains indices for sorting/filtering.

Cancellation uses `Arc<AtomicBool>` and is checked during traversal. Native paths remain `PathBuf`; display strings can be lossy for non-UTF-8 names. Individual entries that cannot be constructed may be skipped. A successful directory total therefore describes successfully enumerated entries, not an independently verified inventory of every inode.

Recursive search uses a directory stack, case-insensitive filename matching and streamed results. It skips recursive descent through directory symlinks. UI hidden-file and advanced filters apply to results. Permission failures inside a tree can result in incomplete coverage; search is not an index or content search engine.

## Cache and change detection

`DirectoryCache` stores snapshots for up to 64 directories. Freshness compares directory modification times. When full, it evicts an existing hash-map entry; this is not a strict LRU cache and the limit is not a byte budget. A single very large directory can still consume significant memory.

`DirectoryMonitor` polls directory modification time approximately every 1.5 seconds. It is not inotify/GIO event watching, and does not guarantee detection of every file-content change. Explicit Refresh invalidates/reloads browsing data through the UI path.

File operations invalidate relevant cache state. Avoid caching recursive-search results as ordinary directory contents.

## Thumbnails and Quick Look

`ThumbnailCache` checks an in-memory path lookup, then disk-backed thumbnail paths, and queues supported generation work. Generated thumbnails currently use `$HOME/.cache/thumbnails/normal`. Its request and ready channels are bounded, and it starts four worker threads. The lookup map itself has no strict byte budget or LRU policy; disk-cache lifetime is also not a blanket bounded-memory guarantee.

The request policy includes supported media below the configured size threshold and a separate AppImage icon path. Visible rows request thumbnails. AppImage icons are read from the image archive without launching the AppImage. PDF/video previews rely on optional desktop tools; Quick Look does not provide a full embedded document editor or media player.

## Folder size and duplicates

Folder-size calculation is cancellable background traversal and skips symbolic links. These browsing sizes are logical content sizes; they are separate from Storage's allocated-block accounting.

Duplicate comparison groups candidate files by size, streams SHA-256 hashes and checks metadata around reads. It skips links and additional hard links to the same inode. Results are candidates for explicit manual review; nothing is automatically selected or deleted. Files can still change after comparison, so a scan is not a permanent identity guarantee.

## Storage analysis

`capacity` resolves the containing mount root from `/proc/self/mountinfo` and reads `statvfs` counters. The UI distinguishes used, available and filesystem-reserved blocks. A virtual filesystem with no reported capacity produces an error instead of an invented total.

`analyze` traverses readable entries on the root device, counts `st_blocks * 512`, skips symbolic links and other device IDs, and deduplicates visited directories/hard links. Directory iterators form the traversal stack instead of collecting every sibling path at once. Updates are throttled and the UI channel is bounded.

The summary retains category byte totals, file/unreadable counts, and at most 30 large readable files per category. Classification uses filename/path heuristics, so category labels are estimates. Unclassified space can include inaccessible data, unscanned data and filesystem overhead. Reflinks, compression, snapshots and concurrent changes can complicate the relationship between allocated-file sums and volume usage; the UI bounds displayed segments to capacity.

Closing/replacing a scan cancels it. Stop Scan keeps partial results; Rescan starts a new scan. Neither action deletes caches or other files. The cached dither graphics are a UI concern described in [architecture](ARCHITECTURE.md).

## Validation

Backend tests use temporary fixtures for scanning, cancellation, link handling, folder sizes, duplicate comparison, transfer failures, capacity consistency and mount-root parsing. Broad permission, disconnection, unusual filesystem and large-tree benchmarks still require targeted coverage. See [feature status](FEATURE_STATUS.md).

## Read-only inspection

`filesystem/inspect.rs` provides streamed regular-file SHA-256 checks and bounded recursive comparison. Hash reads use a reusable 128 KiB buffer, refuse symlinks/special files, check metadata around reads and report cancellable byte progress. Folder inventories stop at 50,000 entries per root. Quick comparison labels same-size files unverified; content mode hashes them. Neither mode synchronizes files.

`desktop::archive_members` captures `bsdtar` listing output with cancellation, a timeout and a listing-size limit. Parsing rejects unsafe member paths; the UI builds virtual folder rows without extracting member contents. See [browser tools](BROWSER_TOOLS.md) for limits and usage.
